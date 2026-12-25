//! Navigation Bar Component
//!
//! Waybar-style flat navigation bar with three sections:
//! - Left: the app menu, library-filter trigger, navigation tabs (Queue, Albums, etc.) - flat, no 3D effect
//! - Center: Track info text
//! - Right: Audio format info

use iced::{
    Alignment, Element, Length, Widget as _,
    font::Weight,
    widget::{Space, column, container, mouse_area, row, text, text::Wrapping},
};
use nokkvi_data::types::{hotkey_config::HotkeyAction, player_settings::NavDisplayMode};

use crate::{
    theme,
    widgets::{
        checkbox_dropdown::ViewRow,
        hamburger_menu::{HamburgerMenu, MenuAction},
        nav_tab::{TabPlace, TabState, tab_face, tab_look},
        view_header::{ToolbarRoom, cell_divider},
    },
};

// ============================================================================
// Types & Responsive Breakpoints
// ============================================================================

// Responsive breakpoints — metadata fields collapse progressively (album → artist → title)
const BREAKPOINT_SHOW_ALBUM: f32 = 900.0;
const BREAKPOINT_SHOW_ARTIST: f32 = 750.0;
const BREAKPOINT_SHOW_TITLE: f32 = 600.0;

/// Navigation view options (mirrors app::View)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NavView {
    Queue,
    Albums,
    Artists,
    Songs,
    Genres,
    Playlists,
    Radios,
}

impl NavView {
    /// Every tab, in the built-in order.
    pub const ALL: [NavView; 7] = [
        NavView::Queue,
        NavView::Albums,
        NavView::Artists,
        NavView::Songs,
        NavView::Genres,
        NavView::Playlists,
        NavView::Radios,
    ];
}

impl NavView {
    /// The key a tab's place persists under (`nav_tab_order` in config.toml).
    /// Wire strings: never rename one.
    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Queue => "queue",
            Self::Albums => "albums",
            Self::Artists => "artists",
            Self::Songs => "songs",
            Self::Genres => "genres",
            Self::Playlists => "playlists",
            Self::Radios => "radio",
        }
    }

    /// The tab a hand-edited key names: any case, and `radios` too, the name
    /// the CLI's `switch-view` takes.
    fn from_key(key: &str) -> Option<Self> {
        let key = key.trim();
        if key.eq_ignore_ascii_case("radios") {
            return Some(Self::Radios);
        }
        Self::ALL
            .into_iter()
            .find(|view| view.key().eq_ignore_ascii_case(key))
    }

    /// The hotkey action that opens this tab's view.
    pub(crate) const fn hotkey_action(self) -> HotkeyAction {
        match self {
            Self::Queue => HotkeyAction::SwitchToQueue,
            Self::Albums => HotkeyAction::SwitchToAlbums,
            Self::Artists => HotkeyAction::SwitchToArtists,
            Self::Songs => HotkeyAction::SwitchToSongs,
            Self::Genres => HotkeyAction::SwitchToGenres,
            Self::Playlists => HotkeyAction::SwitchToPlaylists,
            Self::Radios => HotkeyAction::SwitchToRadios,
        }
    }

    /// The tab whose view `action` opens, `None` for every other action.
    pub(crate) fn from_hotkey_action(action: HotkeyAction) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|view| view.hotkey_action() == action)
    }

    /// This tab's `(label, icon_path)` from [`NAV_TABS`].
    pub(crate) fn tab(self) -> (&'static str, &'static str) {
        NAV_TABS
            .iter()
            .find(|(_, _, view)| *view == self)
            .map_or(("", ""), |&(label, icon, _)| (label, icon))
    }
}

/// The order the navigation's items show in: the user's, set by dragging
/// (`nav_tab_order`). The seven tabs are always a permutation of
/// [`NavView::ALL`], and Harbour has a place among them (`harbour`: how many
/// tabs come before it, all seven as shipped). A hidden item ([`NavHidden`])
/// keeps its place here; the navigation draws [`Self::items`] wherever it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NavTabOrder {
    tabs: [NavView; NavView::ALL.len()],
    harbour: usize,
}

impl Default for NavTabOrder {
    fn default() -> Self {
        Self {
            tabs: NavView::ALL,
            harbour: NavView::ALL.len(),
        }
    }
}

impl NavTabOrder {
    /// Read a persisted order: known keys in their order (a repeat counts
    /// once), then any tab the list misses in the built-in order, so a hand
    /// edit or a tab added in a later version never hides a tab. Harbour's
    /// key (`harbour`) puts it after the tabs listed before it; a list
    /// without the key (every list an older build wrote) leaves it last.
    pub(crate) fn from_keys(keys: &[String]) -> Self {
        let mut tabs = Self::default().tabs;
        let mut placed = 0;
        let mut harbour = None;
        let mut place = |view: NavView, placed: &mut usize| {
            if !tabs[..*placed].contains(&view) {
                tabs[*placed] = view;
                *placed += 1;
            }
        };
        for key in keys {
            if let Some(view) = NavView::from_key(key) {
                place(view, &mut placed);
            } else if harbour.is_none() && key.trim().eq_ignore_ascii_case(NavItem::Harbour.key()) {
                harbour = Some(placed);
            }
        }
        for view in NavView::ALL {
            place(view, &mut placed);
        }
        Self {
            tabs,
            harbour: harbour.unwrap_or(NavView::ALL.len()),
        }
    }

    /// The keys to persist: the tabs', with Harbour's among them unless it
    /// is last, which is what a list without it means (so an order that
    /// never moved Harbour is written as older builds wrote it, and they
    /// skip the key when they read one).
    pub(crate) fn keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = self
            .tabs
            .iter()
            .map(|view| view.key().to_string())
            .collect();
        if self.harbour < keys.len() {
            keys.insert(self.harbour, NavItem::Harbour.key().to_string());
        }
        keys
    }

    /// The full order of the tabs, hidden ones too.
    #[cfg(test)]
    pub(crate) fn views(&self) -> &[NavView; 7] {
        &self.tabs
    }

    /// The tabs that show: this order less the tabs `hidden` leaves out, and
    /// without Harbour, which the number keys do not count.
    pub(crate) fn shown(&self, hidden: &NavHidden) -> ShownTabs {
        let mut views = self.tabs;
        let mut len = 0;
        for view in self.tabs {
            if !hidden.hides(NavItem::Tab(view)) {
                views[len] = view;
                len += 1;
            }
        }
        ShownTabs { views, len }
    }

    /// The items the navigation draws, in order: the tabs `hidden` leaves in,
    /// with Harbour at its place among them while it shows.
    pub(crate) fn items(&self, hidden: &NavHidden) -> ShownItems {
        let mut shown = ShownItems::EMPTY;
        let harbour = !hidden.hides(NavItem::Harbour);
        for (place, view) in self.tabs.iter().enumerate() {
            if harbour && place == self.harbour {
                shown.push(NavFocus::Harbour);
            }
            if !hidden.hides(NavItem::Tab(*view)) {
                shown.push(NavFocus::Tab(*view));
            }
        }
        if harbour && self.harbour >= self.tabs.len() {
            shown.push(NavFocus::Harbour);
        }
        shown
    }

    /// Where each tab that shows sits in this (full) order: entry `i` is the
    /// place of the `i`th one on screen.
    pub(crate) fn shown_places(&self, hidden: &NavHidden) -> Vec<usize> {
        self.tabs
            .iter()
            .enumerate()
            .filter(|(_, view)| !hidden.hides(NavItem::Tab(**view)))
            .map(|(place, _)| place)
            .collect()
    }

    /// `item` dragged to index `to` among the items the navigation draws
    /// ([`Self::items`]: what a `DragStrip` index counts). The shown tabs take
    /// their new order in the places shown tabs hold ([`Self::shown_places`]);
    /// every hidden tab keeps its own place, and showing it again puts it back
    /// where it was. Harbour dropped first lands before every tab, last after
    /// them all, and otherwise right behind the tab before it; a tab dragged
    /// past it moves it no further than that takes, so the hidden tabs beside
    /// it stay on their side. A hidden item, an index past the items or a drop
    /// in place changes nothing.
    pub(crate) fn moved_item(mut self, item: NavFocus, to: usize, hidden: &NavHidden) -> Self {
        let mut shown = self.items(hidden).to_vec();
        let Some(from) = shown.iter().position(|i| *i == item) else {
            return self;
        };
        if to == from || to >= shown.len() {
            return self;
        }
        shown.remove(from);
        shown.insert(to, item);

        let places = self.shown_places(hidden);
        let tabs = shown.iter().filter_map(|item| match item {
            NavFocus::Tab(view) => Some(*view),
            NavFocus::Harbour => None,
        });
        for (place, view) in places.iter().zip(tabs) {
            self.tabs[*place] = view;
        }
        // How many shown tabs come before Harbour; hidden, it keeps its place.
        if let Some(before) = shown.iter().position(|i| *i == NavFocus::Harbour) {
            let behind = before.checked_sub(1).map_or(0, |last| places[last] + 1);
            let ahead = places.get(before).copied().unwrap_or(self.tabs.len());
            self.harbour = if item != NavFocus::Harbour {
                self.harbour.clamp(behind, ahead)
            } else if before == places.len() {
                ahead
            } else {
                behind
            };
        }
        self
    }
}

/// A nav bar item the user can hide (`nav_hidden_items`): a tab, Harbour or
/// the library picker. The app-menu button is not one: it always
/// stays, the mouse's way to Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavItem {
    Tab(NavView),
    /// Harbour's item among the tabs.
    Harbour,
    /// The library picker (the multi-library selector's trigger).
    Libraries,
}

impl NavItem {
    /// Every item, the tabs in the built-in order first.
    pub(crate) const ALL: [Self; 9] = [
        Self::Tab(NavView::Queue),
        Self::Tab(NavView::Albums),
        Self::Tab(NavView::Artists),
        Self::Tab(NavView::Songs),
        Self::Tab(NavView::Genres),
        Self::Tab(NavView::Playlists),
        Self::Tab(NavView::Radios),
        Self::Harbour,
        Self::Libraries,
    ];

    /// The key the item is hidden under (`nav_hidden_items` in config.toml):
    /// a tab's own key, as `nav_tab_order` spells it. Wire strings: never
    /// rename one.
    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Tab(view) => view.key(),
            Self::Harbour => "harbour",
            Self::Libraries => "libraries",
        }
    }

    /// The item a hand-edited key names: any case, and `radios` for the
    /// Radio tab, as the order reads it.
    fn from_key(key: &str) -> Option<Self> {
        let key = key.trim();
        NavView::from_key(key).map(Self::Tab).or_else(|| {
            [Self::Harbour, Self::Libraries]
                .into_iter()
                .find(|item| item.key().eq_ignore_ascii_case(key))
        })
    }

    /// The item's name on its Settings badge.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Tab(view) => view.tab().0,
            Self::Harbour => HARBOUR_TAB.0,
            Self::Libraries => "Library Picker",
        }
    }

    /// The key of the item's badge in the Visible Tabs / Visible Buttons
    /// rows (Settings → Interface → Navigation): a `general.` key, so the
    /// badge's write reaches `handle_settings_general`, which hands it to
    /// `Nokkvi::set_nav_item_hidden` instead of the settings tables.
    pub(crate) const fn setting_key(self) -> &'static str {
        match self {
            Self::Tab(NavView::Queue) => "general.nav_show_queue",
            Self::Tab(NavView::Albums) => "general.nav_show_albums",
            Self::Tab(NavView::Artists) => "general.nav_show_artists",
            Self::Tab(NavView::Songs) => "general.nav_show_songs",
            Self::Tab(NavView::Genres) => "general.nav_show_genres",
            Self::Tab(NavView::Playlists) => "general.nav_show_playlists",
            Self::Tab(NavView::Radios) => "general.nav_show_radio",
            Self::Harbour => "general.nav_show_harbour",
            Self::Libraries => "general.nav_show_libraries",
        }
    }

    /// The item whose badge `key` is, `None` for every other settings key.
    pub(crate) fn from_setting_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|item| item.setting_key() == key)
    }

    fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|item| *item == self)
            .unwrap_or_default()
    }
}

/// The nav items the user hid (`nav_hidden_items`), in both bars. Empty by
/// default: everything shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct NavHidden([bool; NavItem::ALL.len()]);

impl NavHidden {
    /// Read a persisted list: each key that names an item hides it; anything
    /// else (a typo, an item of a later version) is skipped.
    pub(crate) fn from_keys(keys: &[String]) -> Self {
        keys.iter()
            .filter_map(|key| NavItem::from_key(key))
            .fold(Self::default(), |hidden, item| hidden.with(item, true))
    }

    /// The keys to persist, in [`NavItem::ALL`] order. Empty when nothing is
    /// hidden, which config.toml leaves out (unless verbose config is on).
    pub(crate) fn keys(&self) -> Vec<String> {
        NavItem::ALL
            .into_iter()
            .filter(|item| self.hides(*item))
            .map(|item| item.key().to_string())
            .collect()
    }

    pub(crate) fn hides(&self, item: NavItem) -> bool {
        self.0[item.index()]
    }

    /// This set with `item` hidden or shown.
    #[must_use]
    pub(crate) fn with(mut self, item: NavItem, hidden: bool) -> Self {
        self.0[item.index()] = hidden;
        self
    }
}

/// The tabs that show, in the order they are drawn: the user's
/// [`NavTabOrder`] less the hidden tabs ([`NavTabOrder::shown`]). What the
/// number keys count (Number Keys Follow Tab Order); the navigation draws
/// [`ShownItems`], which has Harbour too. May be empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ShownTabs {
    views: [NavView; NavView::ALL.len()],
    len: usize,
}

impl Default for ShownTabs {
    /// Every tab, in the built-in order.
    fn default() -> Self {
        NavTabOrder::default().shown(&NavHidden::default())
    }
}

impl ShownTabs {
    pub(crate) fn views(&self) -> &[NavView] {
        &self.views[..self.len]
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.len
    }
}

/// The items the navigation draws, in the order it draws them: the shown tabs
/// with Harbour at its place among them ([`NavTabOrder::items`]). Every bar,
/// the Navigation pane, the view button's menu and the keyboard highlight
/// read this one list. May be empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ShownItems {
    items: [NavFocus; NavView::ALL.len() + 1],
    len: usize,
}

impl ShownItems {
    const EMPTY: Self = Self {
        items: [NavFocus::Harbour; NavView::ALL.len() + 1],
        len: 0,
    };

    /// Each item is pushed once, so there is always a place for it.
    fn push(&mut self, item: NavFocus) {
        self.items[self.len] = item;
        self.len += 1;
    }
}

impl std::ops::Deref for ShownItems {
    type Target = [NavFocus];

    fn deref(&self) -> &[NavFocus] {
        &self.items[..self.len]
    }
}

/// An item of the navigation with a place in its order: a tab, or Harbour.
///
/// Also the nav item the keyboard highlights (`Nokkvi.nav_focus`): how a TV
/// remote, which has arrows and OK but no pointer or number keys, reaches the
/// views.
/// Focus Navigation (a remote's Menu) puts it on the current view's item; the
/// arrows walk [`ShownItems`], the on-screen order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NavFocus {
    Tab(NavView),
    Harbour,
}

impl NavFocus {
    /// The item as one the user can hide.
    pub(crate) const fn item(self) -> NavItem {
        match self {
            Self::Tab(view) => NavItem::Tab(view),
            Self::Harbour => NavItem::Harbour,
        }
    }

    /// Its `(label, icon_path)`.
    pub(crate) fn tab(self) -> (&'static str, &'static str) {
        match self {
            Self::Tab(view) => view.tab(),
            Self::Harbour => HARBOUR_TAB,
        }
    }

    /// The hotkey action that opens its view.
    pub(crate) const fn hotkey_action(self) -> HotkeyAction {
        match self {
            Self::Tab(view) => view.hotkey_action(),
            Self::Harbour => HotkeyAction::SwitchToHarbour,
        }
    }

    /// Where the highlight goes when it is raised for `self`, the current
    /// view's item: that item while the bar draws it, else the bar's first
    /// item. A view whose tab is hidden is then treated like a view that
    /// never had one, and the highlight starts where the bar starts, with
    /// every item one way from it. `None` when the bar has nothing to
    /// highlight.
    pub(crate) fn landing(self, ring: &[Self]) -> Option<Self> {
        if ring.contains(&self) {
            Some(self)
        } else {
            ring.first().copied()
        }
    }

    /// The neighbouring item, stopping at either end (the bar doesn't wrap).
    /// An item the bar no longer draws (hidden while highlighted) steps onto
    /// the bar's first item; with nothing to highlight it stays put.
    pub(crate) fn step(self, forward: bool, ring: &[Self]) -> Self {
        let Some(i) = ring.iter().position(|f| *f == self) else {
            return ring.first().copied().unwrap_or(self);
        };
        let next = if forward {
            (i + 1).min(ring.len() - 1)
        } else {
            i.saturating_sub(1)
        };
        ring[next]
    }
}

/// What the app menu's button on a bar is drawn from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct AppMenuState {
    /// Whether its menu is open (controlled state).
    pub open: bool,
    /// Where its right-click menu (Move to Other End) is open.
    pub right_click: Option<iced::Point>,
    /// The light mode in force (the menu's toggle names the other one).
    pub light_mode: bool,
    /// Whether the menu lists Close to Tray (the tray icon is on).
    pub close_to_tray: bool,
    /// Whether private mode is on (the button wears its hat).
    pub private_mode: bool,
}

/// Pure view data passed from root for nav bar rendering
#[derive(Debug, Clone)]
pub(crate) struct NavBarViewData {
    /// The item of the view the bar belongs to, lit as the current one: the
    /// keyboard's, or on One Strip's line its list's (`Nokkvi::lit_nav_item`).
    /// `None` under Settings and the editor, whose own cells say so, and while
    /// no pane shows the keyboard's view.
    pub lit: Option<NavFocus>,
    /// The tabs and Harbour, in order (`nav_tab_order` less the hidden ones);
    /// dragging one changes the order.
    pub items: ShownItems,
    /// Whether the library picker shows (`nav_hidden_items`; it also hides
    /// itself on a server with one library).
    pub show_library_picker: bool,
    /// Whether the app menu button sits at the bar's right end, after
    /// everything else (`nav_menu_at_end`), in place of its left end.
    pub menu_at_end: bool,
    pub app_menu: AppMenuState,
    /// The item whose right-click menu (hide it) is open, and where.
    pub tab_menu: Option<(NavFocus, iced::Point)>,
    /// Whether any menu is open, the bar's or not: no tooltip opens over it.
    pub menu_open: bool,
    /// The keyboard-highlighted item (Focus Navigation), drawn as an inverted
    /// chip (`nav_tab::tab_look`).
    pub nav_focus: Option<NavFocus>,
    /// Whether the bar is docked along a bottom edge, so its content is above
    /// it (`Nokkvi::chrome_place`).
    pub at_bottom: bool,
    /// A playlist-edit session is active — render the contextual "Editing"
    /// pill so the editor view is reachable without disturbing the Queue tab.
    pub editor_session_active: bool,
    /// The editor view is the current destination — highlight the pill.
    pub editor_active: bool,
    /// The item of the view the keys act on, while the bar is a line that
    /// belongs to another pane's list (One Strip), which is then the
    /// [`Self::lit`] one ([`TabState::KeysElsewhere`]).
    pub keys_elsewhere: Option<NavFocus>,
    /// Whether the bar is One Strip's line with one view button and a menu in
    /// place of the tabs (Single View Button).
    pub view_button: bool,
    /// The button's bounds while its menu is open.
    pub views_menu_at: Option<iced::Rectangle>,
    /// The key that opens each shown item's view, for the open menu's rows;
    /// empty while it is shut.
    pub view_keys: Vec<(NavFocus, String)>,
    /// The item of the view the keys act on, on screen or not.
    pub keys_on: Option<NavFocus>,
    /// Whether the search of the toolbar on the line is in use (it holds a
    /// query or the keyboard): it takes the name slot's room (One Strip).
    pub search_in_use: bool,
    pub track_title: String,
    pub track_artist: String,
    pub track_album: String,
    /// Whether a track is actively loaded (playing or paused)
    pub is_playing: bool,
    /// Audio format suffix (e.g., "flac", "mp3")
    pub format_suffix: String,
    /// Sample rate in kHz (e.g., 44.1, 48.0, 96.0)
    pub sample_rate_khz: f32,
    /// Honest bit-perfect status for the MiniPlayer strip's badge.
    pub bit_perfect_status: crate::state::BitPerfectStatus,
    /// When resampled, the app holding the device (inline `· Zen`).
    pub bit_perfect_holder: Option<String>,
    /// The bit-perfect setting: the status reads Off whenever nothing plays,
    /// so the badge's room goes by this ([`Self::format_reserve`]).
    pub bit_perfect_mode: nokkvi_data::types::player_settings::BitPerfectMode,
    /// Bitrate in kbps (e.g., 320, 1411)
    pub bitrate_kbps: u32,
    /// Current window width for responsive breakpoints
    pub window_width: f32,
    /// Whether the settings view is currently open (disables nav tab highlighting)
    pub settings_open: bool,
    /// Local music path for "Show in File Manager" (empty = not configured)
    pub local_music_path: String,
    /// Whether the currently playing track is starred
    pub is_current_starred: bool,
    pub radio_name: Option<String>,
    pub radio_url: Option<String>,
    pub icy_artist: Option<String>,
    pub icy_title: Option<String>,
    /// Whether the now-playing strip's right-click context menu is open
    /// (controlled state).
    pub strip_context_open: bool,
    /// Anchor position for the strip context menu when open.
    pub strip_context_position: Option<iced::Point>,
    /// Total libraries known to the client (the popover's row count).
    /// `<= 1` suppresses the trigger entirely — see the design lock
    /// "Hidden at N ≤ 1" in `libraries_imp_plan.md` §2.
    pub library_count: usize,
    /// Subset of `library_count` currently in the active selection.
    /// `0` (the empty-set-as-all default) and `library_count` render
    /// identically (neutral icon); strict subsets show the count badge
    /// and pip.
    pub active_library_count: usize,
    /// Whether the library-filter popover is currently open (controlled
    /// state — mirrors `Nokkvi.open_menu == Some(OpenMenu::LibrarySelector { .. })`).
    pub library_selector_open: bool,
}

/// Messages emitted by nav bar interactions
#[derive(Debug, Clone)]
pub(crate) enum NavBarMessage {
    /// Open an item's view: a tab's, or Harbour.
    Open(NavFocus),
    /// A tab or Harbour was dragged to index `to` among the items drawn
    /// (`DragStrip`); bubbled to root, which persists the order.
    MoveItem {
        item: NavFocus,
        to: usize,
    },
    /// The Escape being pressed dropped a dragged tab back.
    TabDragCancelled,
    /// A nav item's right-click menu: hide it (a tab, Harbour).
    HideItem(NavItem),
    /// The app menu button's right-click menu: move it to the bar's other end.
    MoveMenuButton,
    /// Navigate to the contextual playlist-editor view (the "Editing" pill).
    /// Carries no `NavView` — the editor has no permanent tab.
    SwitchToEditor,
    ToggleLightMode,
    OpenSettings,
    /// The Settings tab, shown while Settings is open: back to the view
    /// Settings was opened from.
    CloseSettings,
    /// Track info strip was clicked — dispatch depends on strip_click_action setting
    StripClicked,
    StripContextAction(super::context_menu::StripContextEntry),
    /// Hamburger menu open/close request — bubbled to root `Message::SetOpenMenu`.
    SetOpenMenu(Option<crate::app_message::OpenMenu>),
    /// Library-filter trigger open/close request — bubbled to root as
    /// `Message::Library(LibraryMessage::OpenChange { open, trigger_bounds })`.
    /// Open requests carry the trigger's screen-space bounds so the popover
    /// can anchor below the button; close requests carry `None`.
    LibraryOpenChange {
        open: bool,
        trigger_bounds: Option<iced::Rectangle>,
    },
    /// The hamburger's "Switch Account…": open the account switcher.
    SwitchAccount,
    /// Turn private mode on or off.
    TogglePrivateMode,
    /// The hamburger's "Edit Layout…": open the layout editor.
    EditLayout,
    About,
    /// The hamburger's "Close to Tray": close the window to the tray.
    CloseToTray,
    Quit,
}

// ============================================================================
// Navigation Bar Component
// ============================================================================

/// Tray padding (px) inside the rounded-mode top nav bar — the rounded
/// design tucks the pill tabs into a 6 px vertical / 8 px horizontal
/// inset so the active pill never kisses the chrome bottom border.
const NAV_TRAY_PAD_V: f32 = 6.0;
const NAV_TRAY_PAD_H: f32 = 8.0;

/// Spacing (px) between pill tabs in rounded mode. Flat mode keeps
/// 0-spacing since the tabs are 1 px `border()`-separated cells.
const NAV_TRAY_GAP: f32 = 4.0;

/// Height (px) of the rounded-mode pill tab — 32 px matches the design
/// tray (`6 + 32 + 6 = 44 = nav_bar_height(rounded)`).
const NAV_PILL_HEIGHT: f32 = 32.0;

/// Vertical divider (px) drawn between the hamburger/library left
/// cluster and the tab strip in rounded mode (matches design's 22 px
/// divider centered in the tray).
const NAV_DIVIDER_HEIGHT: f32 = 22.0;

/// How many of `items` split the lane evenly with the Settings / Editing
/// cells: the tabs, and Harbour too where they are icons (`display`, what the
/// bar draws and not the setting: [`TabFit`]), a cell like theirs. Beside
/// words it is an icon cell of a fixed size.
fn sharing_cells(items: &ShownItems, display: NavDisplayMode) -> usize {
    let icons_only = display == NavDisplayMode::IconsOnly;
    items
        .iter()
        .filter(|item| icons_only || **item != NavFocus::Harbour)
        .count()
}

/// The length a strip of items takes along a lane its cells split with the
/// Settings / Editing cells (each `FillPortion(1)`): one share per cell that
/// splits it ([`sharing_cells`]), so they are all the same size however many
/// show. `None` for a strip with none, which takes no share.
pub(crate) fn strip_portion(items: &ShownItems, display: NavDisplayMode) -> Option<Length> {
    u16::try_from(sharing_cells(items, display))
        .ok()
        .filter(|shown| *shown > 0)
        .map(Length::FillPortion)
}

/// Each navigation tab's label and icon, in the built-in order (both bars draw
/// them in the user's `NavTabOrder`).
/// Each entry: (label, icon_path, NavView).
pub(crate) const NAV_TABS: &[(&str, &str, NavView)] = &[
    // Queue deliberately uses Lucide `list-video`: it renders as list rows with
    // a play arrow, matching this app's Phosphor `queue-regular` counterpart.
    // It is NOT a mislabel — keep it here rather than "correcting" it back to a
    // note/`music-*` glyph (which reads as a playlist, not a play queue).
    ("Queue", "assets/icons/list-video.svg", NavView::Queue),
    ("Albums", "assets/icons/disc-3.svg", NavView::Albums),
    ("Artists", "assets/icons/mic.svg", NavView::Artists),
    ("Songs", "assets/icons/music-2.svg", NavView::Songs),
    ("Genres", "assets/icons/tags.svg", NavView::Genres),
    (
        "Playlists",
        "assets/icons/list-music.svg",
        NavView::Playlists,
    ),
    (
        "Radio",
        super::track_info_strip::RADIO_TOWER_ICON_PATH,
        NavView::Radios,
    ),
];

/// Harbour's label and icon, wherever an icon stands for the view. (The
/// anchor is Trawl's, the longship the app menu's.)
pub(crate) const HARBOUR_TAB: (&str, &str) = ("Harbour", "assets/icons/house.svg");

/// Build a colored SVG icon widget at the given size.
///
/// Shared helper to eliminate repeated boilerplate across nav bars.
pub(crate) fn colored_icon<'a>(path: &str, size: f32, color: iced::Color) -> iced::widget::Svg<'a> {
    crate::embedded_svg::svg_widget(path)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_, _| iced::widget::svg::Style { color: Some(color) })
}

/// 1 px vertical `theme::border()` separator between flat-mode nav cells.
/// In rounded mode the tabs are free-floating pills, so the separators
/// hide by default — pass `force_visible = true` for the in-tray divider
/// between the left cluster and the tabs (the only sided rule the rounded
/// design preserves).
fn tab_separator<'a, M: 'a>(force_visible: bool) -> Element<'a, M> {
    let visible = force_visible || !theme::is_rounded_mode();
    let height = if theme::is_rounded_mode() && force_visible {
        Length::Fixed(NAV_DIVIDER_HEIGHT)
    } else {
        Length::Fill
    };
    container(Space::new())
        .width(Length::Fixed(1.0))
        .height(height)
        .style(move |_| container::Style {
            background: if visible {
                Some(theme::border().into())
            } else {
                None
            },
            ..Default::default()
        })
        .boxed()
}

/// 1 px vertical `theme::border()` separator for the metadata info row
/// — always visible, both modes (the metadata fields read as distinct
/// columns regardless of chrome style, mirroring the design's hard
/// vertical rules between value bands).
fn info_separator<'a, M: 'a>() -> Element<'a, M> {
    container(Space::new())
        .width(Length::Fixed(1.0))
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(theme::border().into()),
            ..Default::default()
        })
        .boxed()
}

/// The most a tab's label gets at `window_width`, whatever its font: the
/// ceiling [`largest_label_size`] starts from. It knows no label's width, so
/// it says nothing about what fits; on its own it drew PLAYLISTS over its
/// neighbour's icon.
///
/// The settings' narrow chips start from the same one.
pub(crate) fn tab_text_size(window_width: f32) -> f32 {
    if window_width >= 800.0 {
        14.0
    } else if window_width >= 650.0 {
        12.0
    } else if window_width >= 500.0 {
        10.0
    } else {
        9.0
    }
}

/// The window width the tab strip's cells would need with all seven tabs for
/// each cell to be as wide as it is with `cells` of them (the shown tabs plus
/// the Settings / Editing cells): what [`tab_text_size`]'s bands, tuned for
/// seven, are read at. Seven cells or more read the width as it is.
fn seven_cell_width(window_width: f32, cells: usize) -> f32 {
    /// The hamburger + library + divider cluster beside the strip, as
    /// [`tab_text_size`]'s bands count it.
    const CLUSTER: f32 = 120.0;
    const SEVEN: usize = NavView::ALL.len();
    if cells == 0 || cells >= SEVEN {
        return window_width;
    }
    (window_width - CLUSTER).max(0.0) * SEVEN as f32 / cells as f32 + CLUSTER
}

/// [`tab_text_size`] for a strip whose lane is split into `cells` equal
/// cells: with fewer than seven, each cell is wider, so the labels keep
/// their full size down to a narrower window.
fn nav_tab_text_size(window_width: f32, cells: usize) -> f32 {
    tab_text_size(seven_cell_width(window_width, cells))
}

/// What the cells of a bar of its own are drawn as, so that every label fits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TabFit {
    /// The setting, or icons where no word fits.
    pub display: NavDisplayMode,
    pub text_size: f32,
    /// Padding beside what a cell shows (px, each side).
    pub padding_x: u16,
    /// Whether the format info keeps its place at the bar's end.
    pub format_info: bool,
}

/// The label sizes a strip steps through as it narrows, largest first. Under
/// the last a label is no longer legible and icons take its place.
const LABEL_SIZES: [f32; 4] = [14.0, 12.0, 10.0, LEAST_LABEL_SIZE];
/// The smallest a tab's name is drawn at.
pub(super) const LEAST_LABEL_SIZE: f32 = 9.0;

/// The largest of [`LABEL_SIZES`] up to `ceiling` that `fits`; `None` where
/// none does and the strip shows icons.
pub(crate) fn largest_label_size(ceiling: f32, fits: impl Fn(f32) -> bool) -> Option<f32> {
    LABEL_SIZES
        .into_iter()
        .filter(|size| *size <= ceiling)
        .find(|size| fits(*size))
}

/// The least padding beside a label (px, each side): what the labels give up
/// before they shrink.
pub(super) const LEAST_LABEL_PAD: u16 = 6;

/// An icon tab's padding (px, each side), which only the narrowest windows
/// cut into.
const ICON_TAB_PAD: u16 = 6;

/// The widest padding up to `most` that `fits`, none where even that does not.
fn widest_pad(most: u16, fits: impl Fn(u16) -> bool) -> u16 {
    (0..=most).rev().find(|pad| fits(*pad)).unwrap_or(0)
}

/// The room a bar of its own has for its tabs, from the sizes `nav_bar`
/// builds its parts with (`update/tests/nav_tabs.rs` lays both out).
#[derive(Debug, Clone, Copy)]
struct TabLane {
    /// The width left for the tabs, Harbour, and the Settings and Editing
    /// cells, less the rules closing a rounded run.
    width: f32,
    /// What a cell holds beside its tab: a flat one's rule, a rounded one's
    /// gaps.
    gap: f32,
    /// The rounded strip's own spacing, all of it.
    between: f32,
}

impl TabLane {
    fn of(data: &NavBarViewData) -> Self {
        let rounded = theme::is_rounded_mode();
        let library = data.library_shows();
        let menu_first = !data.menu_at_end;
        let divider = menu_first || library;
        let picker = if library {
            super::library_filter_trigger::bar_trigger_width(
                data.library_count,
                data.active_library_count,
                NAV_PILL_HEIGHT,
            )
        } else {
            0.0
        };
        let one = |shows: bool| f32::from(u8::from(shows));
        // The app menu is on the bar at either end.
        let cluster = NAV_PILL_HEIGHT + picker + one(divider);
        if !rounded {
            return Self {
                width: data.window_width - cluster,
                gap: 1.0,
                between: 0.0,
            };
        }
        // The picker keeps its place in the cluster with nothing to draw.
        let cluster_gaps = NAV_TRAY_GAP * (one(menu_first) + one(divider));
        let closing = one(!data.settings_open && !data.items.is_empty())
            + one(data.settings_open)
            + one(data.editor_session_active);
        Self {
            width: data.window_width - 2.0 * NAV_TRAY_PAD_H - cluster - cluster_gaps - closing,
            gap: 2.0 * NAV_TRAY_GAP,
            between: data.items.len().saturating_sub(1) as f32,
        }
    }

    /// The narrowest cell where the cells, drawn as `display`, split the lane.
    fn shared_cell(self, data: &NavBarViewData, display: NavDisplayMode) -> f32 {
        LaneShare {
            lane: self.width,
            gap: self.gap,
            between: self.between,
            harbour: harbour_cell_width(),
        }
        .cell(&data.items, data.other_cells().count(), display)
    }

    /// The width the cells take together at their natural size, drawn as
    /// `display` with `padding_x` either side.
    fn natural_width(
        self,
        data: &NavBarViewData,
        display: NavDisplayMode,
        text_size: f32,
        padding_x: u16,
    ) -> f32 {
        let words: f32 = data
            .words()
            .map(|label| {
                tab_content_width(label, display, text_size) + 2.0 * f32::from(padding_x) + self.gap
            })
            .sum();
        let harbour = match (data.has_harbour(), display) {
            (false, _) => 0.0,
            (true, NavDisplayMode::IconsOnly) => {
                TAB_ICON_SIZE + 2.0 * f32::from(padding_x) + self.gap
            }
            (true, NavDisplayMode::TextOnly | NavDisplayMode::TextAndIcons) => {
                harbour_cell_width() + self.gap
            }
        };
        words + harbour + self.between
    }
}

/// A lane its cells split evenly, the top bar's across or the sidebar's down.
#[derive(Debug, Clone, Copy)]
pub(super) struct LaneShare {
    /// The length the strip and the Settings and Editing cells split.
    pub lane: f32,
    /// What a cell holds beside its tab: its gaps and its rule.
    pub gap: f32,
    /// The strip's own spacing, all of it.
    pub between: f32,
    /// Harbour's icon cell beside words, less its gap.
    pub harbour: f32,
}

impl LaneShare {
    /// The shortest cell of `items` and `others` more, drawn as `display`. The
    /// strip takes one share a tab and holds Harbour's icon cell beside words
    /// in them, so its tabs are a little shorter than the Settings and Editing
    /// cells.
    pub(super) fn cell(self, items: &ShownItems, others: usize, display: NavDisplayMode) -> f32 {
        let tabs = sharing_cells(items, display) as f32;
        let others = others as f32;
        let apart = display != NavDisplayMode::IconsOnly && items.contains(&NavFocus::Harbour);
        let harbour = if apart { self.harbour + self.gap } else { 0.0 };
        let cell = if tabs > 0.0 {
            let strip = self.lane * tabs / (tabs + others);
            (strip - self.between - harbour) / tabs
        } else {
            (self.lane - harbour) / others.max(1.0)
        };
        cell - self.gap
    }
}

/// The labels of the cells after the tabs, Settings' and the editor's, while
/// they show.
pub(super) fn other_labels(settings: bool, editing: bool) -> impl Iterator<Item = &'static str> {
    settings
        .then_some(SETTINGS_TAB.0)
        .into_iter()
        .chain(editing.then_some(EDITING_TAB.0))
}

/// The labels of the tabs that are words where the tabs are: all but
/// Harbour's.
pub(super) fn tab_labels(items: &ShownItems) -> impl Iterator<Item = &'static str> {
    items
        .iter()
        .filter(|item| **item != NavFocus::Harbour)
        .map(|item| item.tab().0)
}

/// Harbour's icon cell beside word tabs.
fn harbour_cell_width() -> f32 {
    TAB_ICON_SIZE + 2.0 * f32::from(ICON_CELL_PAD)
}

impl NavBarViewData {
    fn has_harbour(&self) -> bool {
        self.items.contains(&NavFocus::Harbour)
    }

    /// The labels of the cells after the tabs: Settings' and the editor's
    /// while they show.
    fn other_cells(&self) -> impl Iterator<Item = &'static str> {
        other_labels(self.settings_open, self.editor_session_active)
    }

    /// The label of every cell that is a word where the tabs are.
    fn words(&self) -> impl Iterator<Item = &'static str> {
        tab_labels(&self.items).chain(self.other_cells())
    }

    /// How a bar of its own draws its cells: the setting's words at the
    /// largest size they all fit in, else icons, which name themselves in
    /// tooltips. The window's width sets the most a label gets
    /// ([`tab_text_size`]); the labels as measured in the user's font decide
    /// what fits. It reads the bar's width and never its own last answer: the
    /// bar is one height in every form, so nothing it decides comes back to it.
    pub(crate) fn tab_fit(&self) -> TabFit {
        let display = theme::nav_display_mode();
        let lane = TabLane::of(self);
        if song_in_bar() {
            return self.fit_beside_song(display, lane);
        }
        let icon_cell = lane.shared_cell(self, NavDisplayMode::IconsOnly);
        let icons = TabFit {
            display: NavDisplayMode::IconsOnly,
            text_size: tab_text_size(self.window_width),
            padding_x: widest_pad(ICON_TAB_PAD, |pad| {
                TAB_ICON_SIZE + 2.0 * f32::from(pad) <= icon_cell
            }),
            format_info: false,
        };
        if display == NavDisplayMode::IconsOnly {
            return icons;
        }
        let cells = sharing_cells(&self.items, display) + self.other_cells().count();
        // The labels are centred in their cells, so the least padding shows
        // only where a label needs it.
        let room = lane.shared_cell(self, display) - 2.0 * f32::from(LEAST_LABEL_PAD);
        largest_label_size(nav_tab_text_size(self.window_width, cells), |size| {
            self.words()
                .all(|label| tab_content_width(label, display, size) <= room)
        })
        .map_or(icons, |text_size| TabFit {
            display,
            text_size,
            padding_x: LEAST_LABEL_PAD,
            ..icons
        })
    }

    /// [`Self::tab_fit`] with the song in the bar: the cells are as wide as
    /// what they show, beside fixed room for the song and the format info.
    /// What plays decides none of it, or the tabs would move with the bitrate.
    fn fit_beside_song(&self, display: NavDisplayMode, lane: TabLane) -> TabFit {
        let format = self.format_reserve();
        let song =
            if theme::strip_show_title() || theme::strip_show_artist() || theme::strip_show_album()
            {
                SONG_LEAST
            } else {
                0.0
            };
        let beside = song + format;
        // One wider than its room takes the song's, then goes: no tab is cut
        // for it, and none moves.
        let drawn = self
            .format_info()
            .map_or(format, |info| info.width().max(format));
        let ceiling = tab_text_size(self.window_width);
        let fits = |display, size, padding_x, beside: f32| {
            lane.natural_width(self, display, size, padding_x) + beside <= lane.width
        };
        let words = (display != NavDisplayMode::IconsOnly)
            .then(|| {
                largest_label_size(ceiling, |size| fits(display, size, LEAST_LABEL_PAD, beside))
            })
            .flatten();
        if let Some(text_size) = words {
            // At least the padding the size was found at.
            let padding_x = widest_pad(tab_padding_x(display), |pad| {
                fits(display, text_size, pad, beside)
            })
            .max(LEAST_LABEL_PAD);
            return TabFit {
                display,
                text_size,
                padding_x,
                format_info: fits(display, text_size, padding_x, drawn),
            };
        }
        let icons = NavDisplayMode::IconsOnly;
        // The ways to a view outrank the bitrate.
        let format_info = fits(icons, ceiling, ICON_TAB_PAD, drawn);
        TabFit {
            display: icons,
            text_size: ceiling,
            padding_x: widest_pad(ICON_TAB_PAD, |pad| {
                format_info || fits(icons, ceiling, pad, 0.0)
            }),
            format_info,
        }
    }

    /// The room kept for the format info, playing or not: the widest a common
    /// file's is, so no bitrate, next song or pause moves a tab. A rarer one
    /// (a five-digit bitrate, the app that holds the device in the badge)
    /// takes the rest from the song beside it.
    fn format_reserve(&self) -> f32 {
        use nokkvi_data::types::player_settings::BitPerfectMode;
        if !theme::strip_show_format_info() {
            return 0.0;
        }
        let badges: &[&str] = if self.bit_perfect_mode == BitPerfectMode::Off {
            &[]
        } else {
            &["BIT-PERFECT", "RESAMPLED→176.4k"]
        };
        let badge = badges
            .iter()
            .map(|badge| FormatInfo::part(badge, Weight::Bold))
            .fold(0.0, f32::max);
        FormatInfo::part("FLAC 176.4kHz · 8888kbps", Weight::Medium) + badge
    }

    /// The format info at the bar's end, while it has any to show.
    fn format_info(&self) -> Option<FormatInfo> {
        if !(self.is_playing && song_in_bar() && theme::strip_show_format_info()) {
            return None;
        }
        let (left, right) = super::format_info::format_audio_info_split(
            &self.format_suffix,
            self.sample_rate_khz,
            self.bitrate_kbps,
        )?;
        Some(FormatInfo {
            text: match right {
                Some(right) => format!("{left} · {right}"),
                None => left,
            },
            badge: super::track_info_strip::bit_perfect_badge(
                self.bit_perfect_status,
                self.bit_perfect_holder.as_deref(),
            )
            .map(|(label, _)| label),
        })
    }
}

/// Whether the top bar holds the song's own info beside the tabs, by the
/// setting (whether the bar is drawn is `theme::is_top_nav`'s).
pub(crate) fn song_in_bar() -> bool {
    use nokkvi_data::types::player_settings::TrackInfoDisplay;
    theme::track_info_display() == TrackInfoDisplay::TopBar
}

/// What the format info at the bar's end says.
struct FormatInfo {
    text: String,
    badge: Option<String>,
}

/// The format info's text size, the gap between its parts and its padding at
/// the bar's end.
const FORMAT_TEXT: f32 = 10.0;
const FORMAT_GAP: f32 = 6.0;

/// The least room the song keeps before the tabs are words: a few words of
/// its title, and "No track loaded".
const SONG_LEAST: f32 = 120.0;

impl FormatInfo {
    /// The width it is drawn at.
    fn width(&self) -> f32 {
        Self::part(&self.text, Weight::Medium)
            + self
                .badge
                .as_deref()
                .map_or(0.0, |badge| Self::part(badge, Weight::Bold))
    }

    /// The width of one part, with the rule before it.
    fn part(label: &str, weight: Weight) -> f32 {
        use crate::widgets::text_measure::{TextFace, text_width};
        let face = TextFace::new(FORMAT_TEXT, theme::weighted_ui_font(weight));
        1.0 + FORMAT_GAP + text_width(label, face) + FORMAT_GAP
    }
}

/// Icon size (px) inside a tab.
const TAB_ICON_SIZE: f32 = 14.0;

/// Gap (px) between a tab's icon and its label.
const TAB_ICON_GAP: f32 = 4.0;

/// The padding (px, each side) of Harbour's icon cell beside word tabs on a
/// bar of its own: a 32 px cell, as wide as the app menu's.
const ICON_CELL_PAD: u16 = ((NAV_PILL_HEIGHT - TAB_ICON_SIZE) / 2.0) as u16;

/// A tab's horizontal padding (px, each side).
fn tab_padding_x(display_mode: NavDisplayMode) -> u16 {
    match display_mode {
        NavDisplayMode::IconsOnly => ICON_TAB_PAD,
        NavDisplayMode::TextOnly | NavDisplayMode::TextAndIcons => 14,
    }
}

/// A lower bound (px) on the width `view`'s tab takes: its natural size, its
/// padding, its icon and its label measured as the tab draws it (bold
/// capitals at `text_size`). A cell that splits the lane can be wider.
fn tab_min_width(view: NavView, display_mode: NavDisplayMode, text_size: f32) -> f32 {
    2.0 * f32::from(tab_padding_x(display_mode))
        + tab_content_width(view.tab().0, display_mode, text_size)
}

/// The width of what a tab shows: its icon, its label, or both.
pub(super) fn tab_content_width(label: &str, display_mode: NavDisplayMode, text_size: f32) -> f32 {
    use crate::widgets::text_measure::{TextFace, text_width};
    let face = TextFace::new(text_size, theme::weighted_ui_font(Weight::Bold));
    let label = || text_width(&label.to_uppercase(), face);
    match display_mode {
        NavDisplayMode::IconsOnly => TAB_ICON_SIZE,
        NavDisplayMode::TextOnly => label(),
        NavDisplayMode::TextAndIcons => TAB_ICON_SIZE + TAB_ICON_GAP + label(),
    }
}

/// The width the metadata breakpoints are read at. They were tuned with all
/// seven tabs beside the metadata, so every hidden tab hands the metadata the
/// width it would have taken, and the fields collapse that much later.
/// Counted from a lower bound of each tab's width ([`tab_min_width`]), so a
/// field never shows in less room than it has with seven tabs.
fn metadata_breakpoint_width(
    window_width: f32,
    items: &ShownItems,
    display_mode: NavDisplayMode,
    text_size: f32,
) -> f32 {
    let hidden: f32 = NavView::ALL
        .into_iter()
        .filter(|view| !items.contains(&NavFocus::Tab(*view)))
        .map(|view| tab_min_width(view, display_mode, text_size))
        .sum();
    window_width + hidden
}

/// Build tab content based on display mode (text, icon+text, icon-only).
///
/// Shared between nav tab rendering and the settings indicator.
/// `text_size` is one size for every cell of the strip, picked so that each
/// label fits ([`NavBarViewData::tab_fit`]). Nothing here clips: a label wider
/// than its cell is drawn over the next one, to the right only under Text +
/// Icons (the row is held to the cell, so there is no overflow to centre).
fn tab_content<'a>(
    label: &'static str,
    icon_path: &'static str,
    display_mode: NavDisplayMode,
    text_color: iced::Color,
    text_size: f32,
) -> Element<'a, NavBarMessage> {
    let icon_size = TAB_ICON_SIZE;
    match display_mode {
        // Both inner wrappers use `Length::Fill` so the inner cell has a
        // defined width that matches the outer's padded content area. With a
        // `Length::Shrink` inner the centering broke when the label was wider
        // than the available space — iced anchored the Shrink child at the
        // content area's left edge instead of centering its overflow. Fill
        // gives the inner a real lane, and the text/row inside it stays
        // visually centered via the inner's `align_x(Center)`.
        //
        // The text widget itself also gets `align_x(Horizontal::Center)` and
        // `wrapping(None)` so iced's text layout draws the glyphs centered
        // within its bounds rather than left-anchored when the bounds clip
        // the natural width.
        NavDisplayMode::TextOnly => container(
            text(label.to_uppercase())
                .size(text_size)
                .font(theme::weighted_ui_font(Weight::Bold))
                .align_x(iced::alignment::Horizontal::Center)
                .wrapping(iced::widget::text::Wrapping::None)
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .boxed(),
        NavDisplayMode::IconsOnly => container(colored_icon(icon_path, icon_size, text_color))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .boxed(),
        NavDisplayMode::TextAndIcons => container(
            row![
                colored_icon(icon_path, icon_size, text_color),
                text(label.to_uppercase())
                    .size(text_size)
                    .font(theme::weighted_ui_font(Weight::Bold))
                    .wrapping(iced::widget::text::Wrapping::None),
            ]
            .spacing(TAB_ICON_GAP)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .boxed(),
    }
}

/// One entry of a nav item's right-click menu. An item has the same entries
/// wherever it is drawn (the top bar, the sidebar, a Navigation pane), and
/// each does what its Settings → Interface → Navigation row does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NavMenuEntry {
    /// Hide the item; Visible Tabs shows it again.
    Hide(NavFocus),
    /// Move the app menu's button to the navigation's other end.
    MoveToOtherEnd,
}

impl NavMenuEntry {
    /// A tab's menu, and Harbour's.
    pub(crate) fn for_item(item: NavFocus) -> Vec<Self> {
        vec![Self::Hide(item)]
    }

    /// The app menu button's. It has no Hide: the button always stays, the
    /// mouse's way to Settings.
    pub(crate) fn for_menu_button() -> Vec<Self> {
        vec![Self::MoveToOtherEnd]
    }

    pub(crate) const fn icon(self) -> &'static str {
        match self {
            Self::Hide(_) => "assets/icons/eye-off.svg",
            Self::MoveToOtherEnd => "assets/icons/arrow-down-up.svg",
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Hide(NavFocus::Tab(_)) => "Hide Tab",
            Self::Hide(NavFocus::Harbour) => "Hide Harbour",
            Self::MoveToOtherEnd => "Move to Other End",
        }
    }

    /// What a pick of the entry sends.
    pub(crate) const fn message(self) -> NavBarMessage {
        match self {
            Self::Hide(item) => NavBarMessage::HideItem(item.item()),
            Self::MoveToOtherEnd => NavBarMessage::MoveMenuButton,
        }
    }

    /// The entry's row in a menu, sending `message` when picked.
    pub(crate) fn row<'a, Message: Clone + 'a>(self, message: Message) -> Element<'a, Message> {
        super::context_menu::menu_button(Some(self.icon()), self.label(), message)
    }
}

/// `content` under a nav item's right-click menu of `entries`, open at `open`
/// under `id`.
fn with_nav_menu(
    content: Element<'static, NavBarMessage>,
    entries: Vec<NavMenuEntry>,
    id: crate::app_message::ContextMenuId,
    open: Option<iced::Point>,
) -> Element<'static, NavBarMessage> {
    super::context_menu::context_menu(
        content,
        entries,
        |entry, _length| entry.row(entry.message()),
        open.is_some(),
        open,
        move |position| {
            NavBarMessage::SetOpenMenu(position.map(|position| {
                crate::app_message::OpenMenu::Context {
                    id: id.clone(),
                    position,
                }
            }))
        },
    )
    .boxed()
}

impl NavBarMessage {
    /// What an entry of the application menu sends: the menu is the same
    /// wherever its button sits (a bar, a Navigation pane).
    pub(crate) fn from_menu_action(action: MenuAction) -> Self {
        match action {
            MenuAction::ToggleLightMode => NavBarMessage::ToggleLightMode,
            MenuAction::SwitchAccount => NavBarMessage::SwitchAccount,
            MenuAction::TogglePrivateMode => NavBarMessage::TogglePrivateMode,
            MenuAction::OpenSettings => NavBarMessage::OpenSettings,
            MenuAction::EditLayout => NavBarMessage::EditLayout,
            MenuAction::About => NavBarMessage::About,
            MenuAction::CloseToTray => NavBarMessage::CloseToTray,
            MenuAction::Quit => NavBarMessage::Quit,
        }
    }
}

/// The empty strip both bars push their items into: a click opens the item, a
/// drag moves it.
pub(crate) fn tab_strip(
    axis: super::drag_strip::StripAxis,
) -> super::drag_strip::DragStrip<'static, NavFocus, NavBarMessage> {
    super::drag_strip::DragStrip::new(
        axis,
        NavBarMessage::Open,
        |item, to| NavBarMessage::MoveItem { item, to },
        NavBarMessage::TabDragCancelled,
    )
}

/// An item's cell under its right-click menu (`NavMenuEntry::for_item`: hide
/// it; Settings → Interface → Navigation shows it again), on both bars. `open`
/// is the item whose menu is up and where (`Nokkvi.open_menu`). The strip the
/// cell rides in acts on the left button and touch only, so a right press
/// reaches this wrapper, and its own cursor (the pointer the strip presses by)
/// is the cell's.
pub(crate) fn tab_with_menu(
    item: NavFocus,
    tab: Element<'static, NavBarMessage>,
    open: Option<(NavFocus, iced::Point)>,
) -> Element<'static, NavBarMessage> {
    let position = open
        .filter(|(open, _)| *open == item)
        .map(|(_, position)| position);
    with_nav_menu(
        tab,
        NavMenuEntry::for_item(item),
        crate::app_message::ContextMenuId::NavTab(item),
        position,
    )
}

/// How a bar sizes its tab cells.
#[derive(Debug, Clone, Copy)]
struct TabCells {
    width: TabWidth,
    /// What a cell shows: the setting, or on a narrow line the icons alone.
    display: NavDisplayMode,
    text_size: f32,
    /// Padding beside what a cell shows (px, each side).
    padding_x: u16,
    /// Whether the cells are a run closed off by rules: a flat one after each
    /// cell, a rounded one after the last.
    ruled: bool,
    place: TabPlace,
    /// The padding of an icon cell among cells of words (Harbour's).
    icon_pad: u16,
    /// Whether a menu is open anywhere: no cell has a tooltip then.
    menu_open: bool,
}

impl TabCells {
    /// The cell of `item`: Harbour's is always its icon alone, beside word
    /// tabs one of a fixed size.
    fn of(self, item: NavFocus) -> Self {
        if item != NavFocus::Harbour || self.names_itself() {
            return self;
        }
        Self {
            width: TabWidth::Measured,
            display: NavDisplayMode::IconsOnly,
            padding_x: self.icon_pad,
            ..self
        }
    }

    /// Whether a cell has a tooltip with its name: an icon alone does not say
    /// it (Queue's and Playlists' glyphs are alike).
    fn names_itself(self) -> bool {
        self.display == NavDisplayMode::IconsOnly
    }
}

/// How wide a tab's cell is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TabWidth {
    /// The cells split the lane they stand in evenly.
    Share,
    /// As wide as what it shows, laid out.
    Natural,
    /// As wide as what it shows, measured: whole pixels, so every cell's place
    /// is known without laying the bar out.
    Measured,
}

/// One cell: a tab, the Settings indicator or the editor's. The tabs pass no
/// `on_press`: their `DragStrip` owns the click.
fn nav_tab(
    cells: TabCells,
    label: &'static str,
    icon_path: &'static str,
    state: TabState,
    on_press: Option<NavBarMessage>,
) -> Element<'static, NavBarMessage> {
    let is_rounded = theme::is_rounded_mode();
    let display_mode = cells.display;
    let mark = tab_content_width(label, display_mode, cells.text_size);
    let tab_width = match cells.width {
        TabWidth::Share => Length::FillPortion(1),
        TabWidth::Natural => Length::Shrink,
        TabWidth::Measured => Length::Fixed(mark + 2.0 * f32::from(cells.padding_x)),
    };

    // Rounded mode: a 32 px pill inside the tray's padding. Flat mode: a
    // full-height cell; the 1 px rules between cells are `tab_separator()`'s
    // at the assembly level. Hover comes from `HoverOverlay`, scoped to the
    // cell's radius so the tint follows the pill.
    let height = if is_rounded {
        Length::Fixed(NAV_PILL_HEIGHT)
    } else {
        Length::Fill
    };
    let cell = container(tab_content(
        label,
        icon_path,
        display_mode,
        tab_look(state).ink,
        cells.text_size,
    ))
    .padding([2, cells.padding_x])
    .height(height)
    .width(tab_width)
    .align_x(Alignment::Center);
    let tab = mouse_area(
        super::hover_overlay::HoverOverlay::new(tab_face(cell, state, cells.place, mark))
            .border_radius(cells.place.radius()),
    )
    .interaction(iced::mouse::Interaction::Pointer);
    let tab = match on_press {
        Some(message) => tab.on_press(message).boxed(),
        None => tab.boxed(),
    };
    if !cells.names_itself() {
        return tab;
    }
    super::menu_chrome::tooltip_unless_open(tab, label, cells.place.tip(), cells.menu_open)
}

/// A tab in the cell that holds its own gaps, so the cells pack with no
/// spacing between them.
/// Flat mode → the cell is the tab and, on a ruled run, its trailing 1 px
///   `border()` rule (the design's `border-right`), which travels with a
///   dragged tab.
/// Rounded mode → the cell is the pill with `NAV_TRAY_GAP` either side, and
///   1 px more between cells; only the dividers at the cluster and the end
///   of the strip are visible.
fn tab_cell(
    cells: TabCells,
    tab: Element<'static, NavBarMessage>,
) -> Element<'static, NavBarMessage> {
    let width = match cells.width {
        TabWidth::Share => Length::FillPortion(1),
        TabWidth::Natural | TabWidth::Measured => Length::Shrink,
    };
    if theme::is_rounded_mode() {
        container(tab)
            .padding([0.0, NAV_TRAY_GAP])
            .width(width)
            .boxed()
    } else {
        row![tab]
            .extend(cells.ruled.then(|| tab_separator(false)))
            .width(width)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .boxed()
    }
}

/// `lane` with the tabs and Harbour after what it holds, then the Settings
/// indicator and the editor's cell while they show.
fn with_tabs(
    mut lane: iced::widget::Row<Element<'static, NavBarMessage>>,
    data: &NavBarViewData,
    cells: TabCells,
) -> iced::widget::Row<Element<'static, NavBarMessage>> {
    let is_rounded = theme::is_rounded_mode();
    // A strip with every item hidden stays in the row (the tree keeps its
    // shape) and takes no width.
    let strip_width = match cells.width {
        TabWidth::Share => strip_portion(&data.items, cells.display).unwrap_or(Length::Shrink),
        TabWidth::Natural | TabWidth::Measured => Length::Shrink,
    };
    // The tabs ride in a `DragStrip`: press and drag one along the bar to
    // move it (`MoveItem`), a click (press and release) switches the view.
    let mut strip = tab_strip(super::drag_strip::StripAxis::Horizontal)
        .spacing(if is_rounded { 1.0 } else { 0.0 })
        .height(Length::Fill)
        .width(strip_width)
        .align(Alignment::Center);
    for &item in data.items.iter() {
        let (label, icon_path) = item.tab();
        let cells = cells.of(item);
        let tab = nav_tab(cells, label, icon_path, data.item_state(item), None);
        strip = strip.push(
            item,
            tab_cell(cells, tab_with_menu(item, tab, data.tab_menu)),
        );
    }
    lane = lane.push(strip.boxed());

    // The divider closing a run of pills before what follows it; a flat cell
    // brings its own rule.
    let closing_divider = || (is_rounded && cells.ruled).then(|| tab_separator(true));
    // With every item hidden the cluster's own divider already ends the run.
    if !data.settings_open && !data.items.is_empty() {
        lane = lane.extend(closing_divider());
    }

    // Settings indicator: always active; clicking it closes Settings.
    if data.settings_open {
        lane = lane
            .push(tab_cell(
                cells,
                nav_tab(
                    cells,
                    SETTINGS_TAB.0,
                    SETTINGS_TAB.1,
                    TabState::Current,
                    Some(NavBarMessage::CloseSettings),
                ),
            ))
            .extend(closing_divider());
    }

    // Contextual editor pill: present only while an edit session is active.
    // Clicking it returns to the editor view; it highlights when the editor is
    // the current destination. The Queue tab is never replaced, so the user can
    // always switch back to their live queue.
    if data.editor_session_active {
        lane = lane
            .push(tab_cell(
                cells,
                nav_tab(
                    cells,
                    EDITING_TAB.0,
                    EDITING_TAB.1,
                    TabState::current(data.editor_active),
                    Some(NavBarMessage::SwitchToEditor),
                ),
            ))
            .extend(closing_divider());
    }
    lane
}

/// The Settings indicator's label and icon.
pub(super) const SETTINGS_TAB: (&str, &str) = ("Settings", "assets/icons/settings.svg");
/// The playlist editor's.
const EDITING_TAB: (&str, &str) = ("Editing", "assets/icons/pencil.svg");

/// The application menu's button (the longship) under its right-click menu,
/// `cell` in size, on both bars. `menu_open`: some menu is, its own or not.
pub(crate) fn app_menu_button(
    state: AppMenuState,
    menu_open: bool,
    cell: iced::Size,
    place: TabPlace,
) -> Element<'static, NavBarMessage> {
    let button = super::hover_overlay::HoverOverlay::new(
        HamburgerMenu::new(
            NavBarMessage::from_menu_action,
            |open| {
                NavBarMessage::SetOpenMenu(open.then_some(crate::app_message::OpenMenu::Hamburger))
            },
            state.open,
            state.light_mode,
        )
        .close_to_tray(state.close_to_tray)
        .private_mode(state.private_mode)
        .on_nav()
        .chassis(cell.width, cell.height),
    )
    .border_radius(theme::ui_radius_pill())
    .boxed();
    with_nav_menu(
        super::menu_chrome::tooltip_unless_open(button, "Menu", place.tip(), menu_open),
        NavMenuEntry::for_menu_button(),
        crate::app_message::ContextMenuId::NavMenuButton,
        state.right_click,
    )
}

/// The library picker's `trigger`, saying what it is for while it rests: its
/// books are an icon alone, on a bar and on the shared line.
pub(super) fn named_library_trigger(
    trigger: Element<'static, NavBarMessage>,
    place: TabPlace,
    menu_open: bool,
) -> Element<'static, NavBarMessage> {
    let name = super::library_filter_trigger::LIBRARY_TOOLTIP;
    super::menu_chrome::tooltip_unless_open(trigger, name, place.tip(), menu_open)
}

/// The library-filter trigger, `height` tall (its popover is the root's:
/// `library_popover`). It is the icon, the N/M label and the filtered-state
/// pip, and emits `LibraryOpenChange` on left-click with the captured
/// screen-space bounds.
///
/// Its slot is an `Element` in every case (it draws nothing on a server with
/// one library, and while the user hides it), so the surrounding row's
/// widget-tree shape never churns across renders (the iced re-render trap that
/// destroys `text_input` focus, `.claude/rules/gotchas/view-tree.md`).
fn library_trigger(data: &NavBarViewData, height: f32) -> Element<'static, NavBarMessage> {
    let trigger = super::hover_overlay::HoverOverlay::new(
        super::library_filter_trigger::library_filter_trigger(
            // Hidden by the user (`nav_hidden_items`): the trigger suppresses
            // itself as on a one-library server, and its popover stays shut.
            if data.show_library_picker {
                data.library_count
            } else {
                0
            },
            data.active_library_count,
            data.library_selector_open && data.show_library_picker,
            // Match the adjacent nav-tab pill height; widen the filtered
            // chassis so the `N/M` count fits beside the icon. The caller's
            // height keeps the open-state accent fill inside the bar.
            iced::Size::new(NAV_PILL_HEIGHT, height),
            iced::Size::new(
                super::library_filter_trigger::FILTERED_CHASSIS_WIDTH,
                height,
            ),
            |open, trigger_bounds| NavBarMessage::LibraryOpenChange {
                open,
                trigger_bounds,
            },
        ),
    )
    .border_radius(theme::ui_radius_pill())
    .boxed();
    if data.library_shows() {
        let at_bottom = data.at_bottom;
        named_library_trigger(trigger, TabPlace::TopBar { at_bottom }, data.menu_open)
    } else {
        trigger
    }
}

impl NavBarViewData {
    /// How `item`'s cell is drawn.
    fn item_state(&self, item: NavFocus) -> TabState {
        if self.nav_focus == Some(item) {
            TabState::new(self.lit == Some(item), true)
        } else {
            self.row_state(item)
        }
    }

    /// How `item` is marked where the keyboard highlight does not go: the row
    /// of the view button's menu.
    fn row_state(&self, item: NavFocus) -> TabState {
        let current = self.lit == Some(item);
        if self.keys_elsewhere == Some(item) && !current {
            TabState::KeysElsewhere
        } else {
            TabState::current(current)
        }
    }

    /// Whether the library trigger draws anything.
    fn library_shows(&self) -> bool {
        self.line_shape().library_shows()
    }

    /// What of the bar a line's form is planned by.
    pub(crate) fn line_shape(&self) -> LineShape {
        LineShape {
            items: self.items,
            at_bottom: self.at_bottom,
            menu_at_end: self.menu_at_end,
            show_library_picker: self.show_library_picker,
            library_count: self.library_count,
            view_button: self.view_button,
        }
    }

    /// What a line draws now beyond its shape.
    fn line_now(&self) -> LineNow {
        LineNow {
            settings_open: self.settings_open,
            editor_session_active: self.editor_session_active,
            active_library_count: self.active_library_count,
        }
    }
}

/// What of the navigation a line's form is planned by: the cells it shows,
/// the same for every view ([`line_needs`]). The app reads it off its state
/// (`Nokkvi::line_shape`) without the bar's whole view data, so the form is
/// settled after every message for little.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LineShape {
    pub items: ShownItems,
    pub at_bottom: bool,
    pub menu_at_end: bool,
    pub show_library_picker: bool,
    pub library_count: usize,
    /// One view button with a menu in place of the tabs (Single View Button).
    pub view_button: bool,
}

impl LineShape {
    /// Whether the library trigger draws anything: not while the user hides
    /// it, nor on a server with one library.
    fn library_shows(&self) -> bool {
        self.show_library_picker && super::library_filter_trigger::has_picker(self.library_count)
    }
}

/// What a line draws now beyond its [`LineShape`], which its form is not
/// planned by: Settings' and the editor's cells, and the libraries in force.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LineNow {
    settings_open: bool,
    editor_session_active: bool,
    active_library_count: usize,
}

/// The text size of the tabs on the line they share with a list's toolbar. One
/// size at every width: a narrow line changes form instead.
///
/// It is the toolbar's own 11 px: the tabs' bold capitals and the raised fill
/// set them above the tools, the tools get the most room, and it is one of the
/// two sizes a pixel font like Departure Mono is sharp at.
const LINE_TAB_TEXT: f32 = super::view_header::STRIP_TEXT_SIZE;
/// A tab's padding on that line (px, each side): the toolbar's text cells'.
const LINE_TAB_PAD: u16 = super::view_header::LINE_TEXT_PAD;
/// An icon tab's padding on that line (px, each side): the icon in the
/// toolbar's own 28 px cell, the least a target is wide (the research), so
/// the owner's 566 px window keeps the name slot beside the playlist's menu,
/// search and "more".
const LINE_ICON_PAD: u16 = ((super::view_header::LINE_CELL_WIDTH - TAB_ICON_SIZE) / 2.0) as u16;
const _: () = assert!(
    LINE_ICON_PAD == 7,
    "an icon tab on the line is a 28 px cell"
);

/// What the tabs on a line shared with a list's toolbar are drawn as. One
/// answer for every view: the line's width, the font, the scale, the display
/// mode and the shown tabs decide it ([`plan_line_form`]), so a tab click
/// never moves a tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum LineForm {
    /// Each tab hugs its label (and its icon under Text + Icons). Never under
    /// Icons Only, which has no labels.
    #[default]
    Labels,
    /// Equal icon cells, then one slot naming the view the line belongs to,
    /// as wide as the widest name: the tabs keep their places, whichever is
    /// current.
    Icons,
    /// The icon cells alone: too narrow for the name slot.
    ///
    /// The one view button (Single View Button) has two forms only: `Labels`
    /// is the whole button, `Bare` its icon and arrow.
    Bare,
}

impl LineForm {
    /// Wider forms rank higher.
    const fn rank(self) -> u8 {
        match self {
            Self::Labels => 2,
            Self::Icons => 1,
            Self::Bare => 0,
        }
    }
}

/// The least width a line needs for each form ([`line_needs`]). Fixed for a
/// font, a scale, a display mode and the shown tabs: nothing a view's tools
/// do enters it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LineNeeds {
    /// The labelled tabs and [`line_tools_reserve`]; `None` under Icons Only.
    ///
    /// [`line_tools_reserve`]: super::view_header::line_tools_reserve
    pub labels: Option<f32>,
    /// The icon cells, the name slot and the least the tools keep; out of
    /// reach (infinite) with the one view button, which has no such form.
    pub icons: f32,
}

/// How far (px) a line grows past a form's need before it takes that wider
/// form back, so a window resized across the edge pixel by pixel does not
/// flip the tabs back and forth.
pub(crate) const LINE_FORM_HYSTERESIS: f32 = 8.0;

/// The form of the tabs on a line `width` wide, `previous` the form it had.
/// A wider form comes back only [`LINE_FORM_HYSTERESIS`] past its need.
pub(crate) fn plan_line_form(width: f32, needs: LineNeeds, previous: LineForm) -> LineForm {
    let fits = |form: LineForm, need: f32| {
        let margin = if form.rank() > previous.rank() {
            LINE_FORM_HYSTERESIS
        } else {
            0.0
        };
        width >= need + margin
    };
    if needs
        .labels
        .is_some_and(|need| fits(LineForm::Labels, need))
    {
        LineForm::Labels
    } else if fits(LineForm::Icons, needs.icons) {
        LineForm::Icons
    } else {
        LineForm::Bare
    }
}

/// The square buttons' edge on the line, and its padding at either end.
fn line_cell_and_edge() -> (f32, f32) {
    if theme::is_rounded_mode() {
        (NAV_PILL_HEIGHT, NAV_TRAY_PAD_H)
    } else {
        (line_inner_height(), 0.0)
    }
}

/// How the tabs' cells are sized on the line in `form`.
fn line_cells(form: LineForm, at_bottom: bool) -> TabCells {
    let (display, padding_x) = match form {
        LineForm::Labels => (theme::nav_display_mode(), LINE_TAB_PAD),
        LineForm::Icons | LineForm::Bare => (NavDisplayMode::IconsOnly, LINE_ICON_PAD),
    };
    TabCells {
        width: TabWidth::Measured,
        display,
        text_size: LINE_TAB_TEXT,
        padding_x,
        ruled: false,
        place: TabPlace::TopBar { at_bottom },
        icon_pad: LINE_ICON_PAD,
        menu_open: false,
    }
}

/// The names the name slot can show: every tab's, and the Settings, Editing
/// and Harbour cells'.
fn line_names() -> impl Iterator<Item = &'static str> {
    NavView::ALL.into_iter().map(|view| view.tab().0).chain([
        SETTINGS_TAB.0,
        EDITING_TAB.0,
        NavItem::Harbour.label(),
    ])
}

/// The name slot's width: the widest name it can show, in the current font,
/// so it is one width whichever view is current.
fn name_slot_width() -> f32 {
    widest_line_name() + 2.0 * f32::from(LINE_TAB_PAD)
}

/// The widest of [`line_names`] in the current font, in whole pixels.
fn widest_line_name() -> f32 {
    line_names()
        .map(|name| tab_content_width(name, NavDisplayMode::TextOnly, LINE_TAB_TEXT))
        .fold(0.0, f32::max)
        .ceil()
}

/// The arrow at the end of the view button, and the gap before it.
const VIEW_ARROW_SIZE: f32 = 10.0;
const VIEW_ARROW_GAP: f32 = 6.0;

/// The width of what the view button shows in `display`: the icon, the widest
/// name it can show, the arrow. One width whatever it names, so nothing on
/// the line moves with the view or the keyboard highlight.
fn view_button_content_width(display: NavDisplayMode) -> f32 {
    let face = match display {
        NavDisplayMode::IconsOnly => TAB_ICON_SIZE,
        NavDisplayMode::TextOnly => widest_line_name(),
        NavDisplayMode::TextAndIcons => TAB_ICON_SIZE + TAB_ICON_GAP + widest_line_name(),
    };
    face + VIEW_ARROW_GAP + VIEW_ARROW_SIZE
}

/// The view button's own width: [`view_button_content_width`] in the cell's
/// padding.
fn view_button_width(cells: TabCells) -> f32 {
    view_button_content_width(cells.display) + 2.0 * f32::from(cells.padding_x)
}

/// What the view button shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ViewButtonFace {
    label: &'static str,
    icon: &'static str,
    state: TabState,
}

impl ViewButtonFace {
    fn of(item: NavFocus, state: TabState) -> Self {
        Self::named(item.tab(), state)
    }

    fn named((label, icon): (&'static str, &'static str), state: TabState) -> Self {
        Self { label, icon, state }
    }
}

impl NavBarViewData {
    /// What the view button says: the line's own view, which the tools beside
    /// it belong to. While the keyboard highlight is up it shows the item that
    /// is on, so the arrows leaf through the names in place.
    fn view_button_face(&self) -> ViewButtonFace {
        if let Some(item) = self.nav_focus {
            return ViewButtonFace::of(item, self.item_state(item));
        }
        if self.settings_open {
            ViewButtonFace::named(SETTINGS_TAB, TabState::Current)
        } else if self.editor_active {
            ViewButtonFace::named(EDITING_TAB, TabState::Current)
        } else if let Some(item) = self.lit {
            ViewButtonFace::of(item, TabState::Current)
        } else {
            // Nothing on screen is the current view: the one the keys are on,
            // unmarked.
            let on = self.keys_on.unwrap_or(NavFocus::Tab(NavView::Queue));
            ViewButtonFace::of(on, TabState::Idle)
        }
    }

    /// Whether the view button is drawn with a menu to open: what an open one
    /// stands by (`Nokkvi::settle_open_menu`).
    pub(crate) fn opens_views(&self) -> bool {
        self.view_button && !self.view_rows().is_empty()
    }

    /// The rows of the view button's menu: the way out of Settings while it
    /// is open, the shown tabs and Harbour in their order, and the playlist
    /// editor during an edit. Each sends what its cell on the line sends.
    fn view_rows(&self) -> Vec<ViewRow<NavBarMessage>> {
        let close = self.settings_open.then_some(ViewRow {
            message: NavBarMessage::CloseSettings,
            icon: "assets/icons/x.svg",
            label: "Close Settings",
            hotkey: None,
            state: TabState::Idle,
        });
        let items = self.items.iter().map(|&item| {
            let (label, icon) = item.tab();
            ViewRow {
                message: NavBarMessage::Open(item),
                icon,
                label,
                hotkey: self
                    .view_keys
                    .iter()
                    .find(|(of, _)| *of == item)
                    .map(|(_, key)| key.clone()),
                state: self.row_state(item),
            }
        });
        let editing = self.editor_session_active.then_some(ViewRow {
            message: NavBarMessage::SwitchToEditor,
            icon: EDITING_TAB.1,
            label: EDITING_TAB.0,
            hotkey: None,
            state: TabState::current(self.editor_active),
        });
        close.into_iter().chain(items).chain(editing).collect()
    }
}

/// The one button that stands for the tabs (Single View Button): what
/// [`NavBarViewData::view_button_face`] says and an arrow, over the menu of
/// the views. The icon and the name start at the left and the arrow keeps the
/// right end, so neither moves with the name. With no rows to open it is a
/// plain label: no arrow, no hover, no press.
fn view_button(data: &NavBarViewData, cells: TabCells) -> Element<'static, NavBarMessage> {
    let ViewButtonFace { label, icon, state } = data.view_button_face();
    let rows = data.view_rows();
    let opens = !rows.is_empty();
    let ink = tab_look(state).ink;
    let gap = |width| Space::new().width(Length::Fixed(width)).boxed();

    let (shows_icon, shows_name) = match cells.display {
        NavDisplayMode::IconsOnly => (true, false),
        NavDisplayMode::TextOnly => (false, true),
        NavDisplayMode::TextAndIcons => (true, true),
    };
    let glyph = shows_icon.then(|| colored_icon(icon, TAB_ICON_SIZE, ink).boxed());
    let name = shows_name.then(|| {
        text(label.to_uppercase())
            .size(cells.text_size)
            .font(theme::weighted_ui_font(Weight::Bold))
            .wrapping(Wrapping::None)
            .width(Length::Fixed(widest_line_name()))
            .boxed()
    });
    // Always down: One Strip's line is on a top edge (`Nokkvi::nav_line`).
    let arrow = if opens {
        colored_icon("assets/icons/chevron-down.svg", VIEW_ARROW_SIZE, ink).boxed()
    } else {
        gap(VIEW_ARROW_SIZE)
    };
    let content = iced::widget::Row::<Element<'static, NavBarMessage>>::new()
        .extend(glyph)
        .extend((shows_icon && shows_name).then(|| gap(TAB_ICON_GAP)))
        .extend(name)
        .push(gap(VIEW_ARROW_GAP))
        .push(arrow)
        .align_y(Alignment::Center);

    let height = if theme::is_rounded_mode() {
        Length::Fixed(NAV_PILL_HEIGHT)
    } else {
        Length::Fill
    };
    let cell = container(content)
        .padding([0, cells.padding_x])
        .width(Length::Fixed(view_button_width(cells)))
        .height(height)
        .align_y(Alignment::Center);
    let mark = view_button_content_width(cells.display);
    let face = tab_face(cell, state, cells.place, mark);
    let trigger = if opens {
        super::hover_overlay::HoverOverlay::new(face)
            .border_radius(cells.place.radius())
            .boxed()
    } else {
        face.boxed()
    };
    // Inside the dropdown: it comes and goes with the open menu.
    let trigger = if cells.names_itself() {
        super::menu_chrome::tooltip_unless_open(trigger, label, cells.place.tip(), cells.menu_open)
    } else {
        trigger
    };
    super::checkbox_dropdown::view_menu(
        trigger,
        rows,
        |at| {
            NavBarMessage::SetOpenMenu(
                at.map(|trigger_bounds| crate::app_message::OpenMenu::NavViews { trigger_bounds }),
            )
        },
        data.views_menu_at,
    )
    .boxed()
}

/// The least widths a line needs for each form of its tabs, from its
/// `shape`. Settings' and the editor's cells and the library filter in force
/// are not in it (the picker counted at its widest), so opening Settings or
/// filtering a library never changes the form.
pub(crate) fn line_needs(shape: &LineShape) -> LineNeeds {
    use std::hash::{DefaultHasher, Hash, Hasher};
    // Measured once for what they are measured from: the fonts (the text
    // sizes are fixed), the display mode, the corners and the shown cells.
    // The plan asks on every message and every frame.
    let mut hasher = DefaultHasher::new();
    theme::ui_font().hash(&mut hasher);
    theme::weighted_ui_font(Weight::Bold).hash(&mut hasher);
    std::mem::discriminant(&theme::nav_display_mode()).hash(&mut hasher);
    theme::is_rounded_mode().hash(&mut hasher);
    shape.items.hash(&mut hasher);
    (
        shape.at_bottom,
        shape.menu_at_end,
        shape.library_shows(),
        shape.library_count,
        shape.view_button,
    )
        .hash(&mut hasher);
    let key = hasher.finish();
    thread_local! {
        static NEEDS: std::cell::Cell<Option<(u64, LineNeeds)>> =
            const { std::cell::Cell::new(None) };
    }
    NEEDS.with(|memo| match memo.get() {
        Some((seen, needs)) if seen == key => needs,
        Some(_) | None => {
            let needs = measure_line_needs(shape);
            memo.set(Some((key, needs)));
            needs
        }
    })
}

/// [`line_needs`] measured.
fn measure_line_needs(shape: &LineShape) -> LineNeeds {
    let (cell, edge) = line_cell_and_edge();
    let room = ToolbarRoom::line(0.0, cell);
    let width = |form| {
        let LineWidths { lead, tail } = nav_line_widths(
            shape,
            None,
            shape.library_shows(),
            line_cells(form, shape.at_bottom),
            cell,
            edge,
        );
        lead + tail
    };
    if shape.view_button {
        // The name outranks the unfolded tools, being all that says where you
        // are: it needs the tools' least room, and a search in use its own.
        let tools = super::view_header::line_tools_least(room)
            + super::view_header::line_search_growth(room);
        return LineNeeds {
            labels: (theme::nav_display_mode() != NavDisplayMode::IconsOnly)
                .then(|| width(LineForm::Labels) + tools),
            icons: f32::INFINITY,
        };
    }
    LineNeeds {
        labels: (theme::nav_display_mode() != NavDisplayMode::IconsOnly)
            .then(|| width(LineForm::Labels) + super::view_header::line_tools_reserve(room)),
        icons: width(LineForm::Icons)
            + name_slot_width()
            + super::view_header::line_tools_least(room),
    }
}

impl NavBarViewData {
    /// What the name slot says: the view the line's lit cell stands for.
    fn line_name(&self) -> &'static str {
        if self.settings_open {
            SETTINGS_TAB.0
        } else if self.editor_active {
            EDITING_TAB.0
        } else {
            self.lit.map_or("", |item| item.tab().0)
        }
    }
}

/// The name slot: the current view's name after the icon cells, in the lit
/// tab's ink. `width` zero leaves it out and keeps its place in the tree.
fn name_slot(data: &NavBarViewData, width: f32) -> Element<'static, NavBarMessage> {
    container(
        text(data.line_name().to_uppercase())
            .size(LINE_TAB_TEXT)
            .font(theme::weighted_ui_font(Weight::Bold))
            .color(tab_look(TabState::Current).ink)
            .wrapping(Wrapping::None),
    )
    .padding([0, LINE_TAB_PAD])
    .width(Length::Fixed(width))
    .height(Length::Fill)
    .align_y(Alignment::Center)
    .clip(true)
    .boxed()
}

/// Whether anything follows the tools, closed off from them by a 1 px rule:
/// the library picker while the line draws it (`library`), the app menu kept
/// at the end.
fn tail_shows(library: bool, shape: &LineShape) -> bool {
    library || shape.menu_at_end
}

/// The navigation's share of the line it has in common with a list's toolbar
/// (One Strip): what goes before the tools and what goes after them.
pub(crate) struct NavLineParts {
    /// The app menu, the tabs and Harbour, and the name slot in the icon form.
    lead: Element<'static, NavBarMessage>,
    /// The library picker (the app menu last while it is kept at the end).
    tail: Element<'static, NavBarMessage>,
}

/// The numbers [`NavLineParts`] are laid out by, and the room they leave the
/// tools: what the state side reads of the line without building it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LinePlan {
    cells: TabCells,
    /// The square buttons' edge, and the padding at either end.
    cell: f32,
    edge: f32,
    /// Whether the library picker is drawn: a line too narrow for the tools'
    /// least room leaves it out.
    library: bool,
    /// The name slot's width as drawn, and the part a search in use took.
    name: f32,
    lent: f32,
    /// The lead's width while the tabs are clipped to it.
    clipped_to: Option<f32>,
    /// The width the navigation's parts take together.
    width: f32,
    /// The line's own.
    line: f32,
}

impl LinePlan {
    /// The plan with the tabs in `form` on a line `line` wide. A search in
    /// use in the toolbar (`data.search_in_use`) takes the name slot's room.
    ///
    /// The tools keep their least room ([`line_tools_least`]), so their
    /// search never goes: on a line too narrow for it (a pane under ~330 px
    /// with the navigation docked on it, in the bare form) the library picker
    /// leaves, and then the tabs are clipped. Harbour is one of the tabs: a
    /// strip that left it out would read a drop one place off. The app menu
    /// stays at every width.
    ///
    /// [`line_tools_least`]: super::view_header::line_tools_least
    pub(crate) fn new(data: &NavBarViewData, form: LineForm, line: f32) -> Self {
        let cells = TabCells {
            menu_open: data.menu_open,
            ..line_cells(form, data.at_bottom)
        };
        // The buttons are as tall as the line inside its hairline, and square:
        // the first one's glyph is as far from the window's edge as from the
        // line's.
        let (cell, edge) = line_cell_and_edge();

        let slot = match form {
            // The one view button says the name itself.
            LineForm::Icons if !data.view_button => name_slot_width(),
            LineForm::Icons | LineForm::Labels | LineForm::Bare => 0.0,
        };
        let (name, lent) = if data.search_in_use {
            (0.0, slot)
        } else {
            (slot, 0.0)
        };
        let least = super::view_header::line_tools_least(ToolbarRoom::line(0.0, cell));
        let shape = data.line_shape();
        let now = Some(data.line_now());
        let widths = |library| nav_line_widths(&shape, now, library, cells, cell, edge);
        let mut library = shape.library_shows();
        let LineWidths { lead, tail } = widths(library);
        library = library && line - lead - name - tail >= least;
        let LineWidths { lead, tail } = widths(library);
        // The tabs are clipped last, at the tools' least room; the app menu
        // never is.
        let menu_first = if data.menu_at_end { 0.0 } else { cell };
        let lead_room = (line - tail - least).max(edge + menu_first);
        let clipped_to = (lead + name > lead_room).then_some(lead_room);
        Self {
            cells,
            cell,
            edge,
            library,
            name,
            lent,
            clipped_to,
            width: clipped_to.unwrap_or(lead + name) + tail,
            line,
        }
    }

    /// What is left of the line for the tools.
    pub(crate) fn tools_width(&self) -> f32 {
        (self.line - self.width).max(0.0)
    }

    /// The tools' room on the line, the name slot a search in use took
    /// counted as lent.
    pub(crate) fn room(&self) -> ToolbarRoom {
        ToolbarRoom::line(self.tools_width(), line_inner_height()).lending(self.lent)
    }
}

impl NavLineParts {
    /// The parts drawn by `plan` from `data`.
    pub(crate) fn new(data: &NavBarViewData, plan: LinePlan) -> Self {
        let LinePlan {
            cells,
            cell,
            edge,
            library,
            name,
            clipped_to,
            ..
        } = plan;
        // The library picker is one of the tools here, in their sizes.
        let room = ToolbarRoom::line(0.0, cell);

        let menu = app_menu_button(
            data.app_menu,
            data.menu_open,
            iced::Size::new(cell, cell),
            cells.place,
        );
        let (start_menu, end_menu) = if data.menu_at_end {
            (None, Some(menu))
        } else {
            (Some(menu), None)
        };

        let lane = row![
            iced::widget::Row::<Element<'static, NavBarMessage>>::new()
                .extend(start_menu)
                .height(Length::Fill)
                .align_y(Alignment::Center)
                .boxed()
        ];
        let lead_row = if data.view_button {
            lane.push(tab_cell(cells, view_button(data, cells)))
        } else {
            with_tabs(lane, data, cells)
        }
        .push(name_slot(data, name))
        .padding(iced::Padding {
            left: edge,
            ..iced::Padding::ZERO
        })
        .width(clipped_to.map_or(Length::Shrink, Length::Fixed))
        .clip(clipped_to.is_some())
        .height(Length::Fill)
        .align_y(Alignment::Center)
        .boxed();

        let library = library.then(|| {
            super::library_filter_trigger::line_library_trigger(
                data.library_count,
                data.active_library_count,
                data.library_selector_open,
                room,
                |open, trigger_bounds| NavBarMessage::LibraryOpenChange {
                    open,
                    trigger_bounds,
                },
            )
            .map(|trigger| {
                let trigger = super::hover_overlay::HoverOverlay::new(trigger)
                    .border_radius(theme::ui_radius_pill())
                    .boxed();
                named_library_trigger(trigger, cells.place, data.menu_open)
            })
        });
        let tail_row = iced::widget::Row::<Element<'static, NavBarMessage>>::new()
            .extend(tail_shows(plan.library, &data.line_shape()).then(|| cell_divider(room)))
            .extend(library.flatten())
            .extend(end_menu)
            .padding(iced::Padding {
                right: edge,
                ..iced::Padding::ZERO
            })
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .boxed();

        Self {
            lead: lead_row,
            tail: tail_row,
        }
    }
}

/// The height inside the line's hairline: the tools', and a flat button's.
pub(crate) fn line_inner_height() -> f32 {
    theme::nav_line_height() - 1.0
}

/// The widths of the two [`NavLineParts`] but the name slot.
#[derive(Debug, Clone, Copy, PartialEq)]
struct LineWidths {
    /// The app menu, the tabs and Harbour before the tools.
    lead: f32,
    /// The rule, the picker and the app menu after them.
    tail: f32,
}

/// The widths of both [`NavLineParts`] but the name slot, the picker drawn or
/// not (`library`), from the same numbers they are built with (a test lays them
/// out and compares). With no `now` they are what the form is planned by: no
/// Settings or Editing cell, and the library picker at its widest.
fn nav_line_widths(
    shape: &LineShape,
    now: Option<LineNow>,
    library: bool,
    cells: TabCells,
    cell: f32,
    edge: f32,
) -> LineWidths {
    let gaps = if theme::is_rounded_mode() {
        2.0 * NAV_TRAY_GAP
    } else {
        0.0
    };
    let tab = |cells: TabCells, label: &str| {
        tab_content_width(label, cells.display, cells.text_size)
            + 2.0 * f32::from(cells.padding_x)
            + gaps
    };
    let tabs: f32 = shape
        .items
        .iter()
        .map(|item| tab(cells.of(*item), item.tab().0))
        .sum();
    // One button in the tabs' place, and in Settings' and the editor's.
    let (tabs, now) = if shape.view_button {
        let button = view_button_width(cells) + gaps;
        (
            button,
            now.map(|now| LineNow {
                settings_open: false,
                editor_session_active: false,
                ..now
            }),
        )
    } else {
        (tabs, now)
    };
    // The strip's own spacing in rounded mode.
    let between = if theme::is_rounded_mode() && !shape.view_button {
        shape.items.len().saturating_sub(1) as f32
    } else {
        0.0
    };
    let indicators = [
        (now.is_some_and(|now| now.settings_open), SETTINGS_TAB.0),
        (
            now.is_some_and(|now| now.editor_session_active),
            EDITING_TAB.0,
        ),
    ]
    .into_iter()
    .filter(|(shows, _)| *shows)
    .map(|(_, label)| tab(cells, label))
    .sum::<f32>();
    let picker = if library {
        // Planned at its widest: the filtered look's `N/M`.
        let active = now.map_or_else(
            || 1.min(shape.library_count),
            |now| now.active_library_count,
        );
        super::library_filter_trigger::line_trigger_width(
            shape.library_count,
            active,
            ToolbarRoom::line(0.0, cell),
        )
    } else {
        0.0
    };
    let (lead_menu, tail_menu) = if shape.menu_at_end {
        (0.0, cell)
    } else {
        (cell, 0.0)
    };
    LineWidths {
        lead: edge + lead_menu + tabs + between + indicators,
        tail: f32::from(u8::from(tail_shows(library, shape))) + picker + tail_menu + edge,
    }
}

/// The line itself: the navigation's parts around `tools`, on the bar's ground
/// over its hairline. `map` takes the parts to the caller's message.
pub(crate) fn nav_line<'a, Message: 'static>(
    parts: NavLineParts,
    tools: Element<'a, Message>,
    map: fn(NavBarMessage) -> Message,
) -> Element<'a, Message> {
    container(column![
        container(
            row![parts.lead.map(map), tools, parts.tail.map(map)]
                .align_y(Alignment::Center)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(theme::container_bg0_hard),
        theme::horizontal_separator::<Message>(1.0),
    ])
    .height(Length::Fixed(theme::nav_line_height()))
    .boxed()
}

/// Build the Waybar-style navigation bar
///
/// Three-section layout:
/// - Left: Hamburger menu, library-filter trigger, flat navigation tabs with active highlight
/// - Center: Track info text
/// - Right: Audio format info
pub(crate) fn nav_bar(data: NavBarViewData) -> Element<'static, NavBarMessage> {
    // -------------------------------------------------------------------------
    // Left Section: Hamburger + Library Filter + Navigation Tabs
    // -------------------------------------------------------------------------
    let window_width = data.window_width;

    // Whenever the metadata strip lives elsewhere (Off / Player Bar / Mini
    // Player), the tabs grow to consume the otherwise-empty center lane
    // instead of huddling at the left edge — irrespective of display mode.
    // `nav_bar` is only called from the top-nav layout (`app_view.rs`
    // dispatches to `widgets::side_nav_bar` for side mode and emits no
    // nav widget at all in none mode), so historical `is_side_nav`
    // branches in here were dead. The merged-mode marquee gate stays:
    // when `TrackInfoDisplay::TopBar` is active the tabs surrender lane
    // width so the metadata strip can take it.
    let show_nav_metadata = song_in_bar();
    let tabs_expand = !show_nav_metadata;
    // One answer for every cell of the strip, so their labels shrink
    // together (no jagged staircase across it) and turn to icons together.
    let fit = data.tab_fit();

    let place = TabPlace::TopBar {
        at_bottom: data.at_bottom,
    };
    let cells = TabCells {
        width: if tabs_expand {
            TabWidth::Share
        } else {
            TabWidth::Natural
        },
        display: fit.display,
        text_size: fit.text_size,
        padding_x: fit.padding_x,
        ruled: true,
        place,
        icon_pad: ICON_CELL_PAD,
        menu_open: data.menu_open,
    };

    // -------------------------------------------------------------------------
    // Hamburger Menu (head of left_section, beside library filter)
    // -------------------------------------------------------------------------
    // Pill chassis matches the nav-tab band: rounded mode uses the 32 px
    // pill (overshoot lands in the tray padding and is invisible against
    // the matching tray bg), flat mode shrinks to the bar's actual
    // content height so the open-state accent_bright pill doesn't escape
    // past the bar's top/bottom edges (flat mode has zero tray padding).
    let cluster_pill_h = if theme::is_rounded_mode() {
        NAV_PILL_HEIGHT
    } else {
        theme::nav_bar_height() - 1.0
    };
    let hamburger = app_menu_button(
        data.app_menu,
        data.menu_open,
        iced::Size::new(NAV_PILL_HEIGHT, cluster_pill_h),
        place,
    );

    // Library-filter trigger: at the LEFT edge of the top nav, BEFORE the
    // first tab, so it's always visible regardless of nav-bar contents on
    // narrow windows and matches the side-nav placement above the tabs.
    let library_trigger_slot = library_trigger(&data, cluster_pill_h);

    // Layout: `[hamburger] [library] [divider] [cell] [cell] ... [cell]`.
    // Every tab sits in a cell holding its own gaps (`tab_cell`), and the
    // strip's tabs and the Settings / Editing cells beside it split the lane
    // evenly.
    let is_rounded = theme::is_rounded_mode();
    let tab_spacing: f32 = if is_rounded { NAV_TRAY_GAP } else { 0.0 };
    // When `tabs_expand`, the row claims the entire outer lane so its
    // `FillPortion(1)` cells have remaining-width to split. Otherwise the row
    // stays Shrink and the center_section absorbs the leftover lane (the
    // original behavior, preserved for every non-expanding combination).
    let left_row_width = if tabs_expand {
        Length::Fill
    } else {
        Length::Shrink
    };

    // The app menu sits at one end of the bar: it leads the cluster, or closes
    // the bar.
    let (start_menu, end_menu) = if data.menu_at_end {
        (None, Some(hamburger))
    } else {
        (Some(hamburger), None)
    };
    // The cluster's divider closes it off from the tabs; with nothing in
    // the cluster there is nothing to close off.
    let cluster_has_items = start_menu.is_some() || data.library_shows();
    let cluster = iced::widget::Row::<Element<'static, NavBarMessage>>::new()
        .extend(start_menu)
        .push(library_trigger_slot)
        .extend(cluster_has_items.then(|| tab_separator(true)))
        .spacing(tab_spacing)
        .height(Length::Fill)
        .align_y(Alignment::Center);
    let left_section = with_tabs(
        row![cluster.boxed()]
            .height(Length::Fill)
            .width(left_row_width)
            .align_y(Alignment::Center),
        &data,
        cells,
    );

    // `show_nav_metadata` is computed up front (alongside `tabs_expand`) so
    // both the closure and the layout assembly see the same flag.
    //
    // In merged mode the marquee scrolls any-length text, so breakpoints are
    // irrelevant — all user-enabled fields stay visible regardless of window
    // width.  In non-merged mode fields are separate labeled elements that each
    // need their own lane, so the responsive breakpoints still apply.
    let merged_mode_active = theme::strip_merged_mode();
    // Hidden tabs leave their width to the metadata, so the fields collapse
    // that much later than with all seven.
    // Read for the setting's tabs at the window's own label size, not as they
    // are fitted, so the fields come and go at the widths they always did.
    let metadata_width = metadata_breakpoint_width(
        data.window_width,
        &data.items,
        theme::nav_display_mode(),
        tab_text_size(window_width),
    );

    let show_title = show_nav_metadata
        && (merged_mode_active || metadata_width >= BREAKPOINT_SHOW_TITLE)
        && theme::strip_show_title();
    let show_artist = show_nav_metadata
        && (merged_mode_active || metadata_width >= BREAKPOINT_SHOW_ARTIST)
        && theme::strip_show_artist();
    let show_album = show_nav_metadata
        && (merged_mode_active || metadata_width >= BREAKPOINT_SHOW_ALBUM)
        && theme::strip_show_album();
    let show_labels = theme::strip_show_labels();
    let title_label = if show_labels { "title:" } else { "" };
    let artist_label = if show_labels { "artist:" } else { "" };
    let album_label = if show_labels { "album:" } else { "" };

    // Helper: labeled field (dimmed label: + scrolling value) — delegates to shared helper
    let info_field = |label: &'static str,
                      value: String,
                      value_color: iced::Color|
     -> Element<'static, NavBarMessage> {
        super::track_info_strip::info_field_widget(label, value, value_color)
    };

    // Nav-bar strip text is painted over the `bg0_hard()` chrome surface
    // (`nav_content` below uses `container_bg0_hard`), so legibility is
    // measured against it — the single source of "this strip's surface".
    let nav_strip_text = |color: iced::Color| theme::legible_strip_text(color, theme::bg0_hard());

    // -------------------------------------------------------------------------
    // Center Section: Track Info (hidden below breakpoint)
    // -------------------------------------------------------------------------
    // Layout: │ title: xxx │ artist: xxx │ album: xxx │ [fill] │ FLAC 44.1kHz · 1411kbps │
    let is_playing = data.is_playing;

    let center_section: Element<'static, NavBarMessage> =
        if !show_title && !show_artist && !show_album {
            // All metadata hidden (narrow window OR all user toggles off).
            // When the tabs have already claimed the lane (`tabs_expand`),
            // collapse the center to a zero-width spacer so it doesn't
            // compete with the Fill `left_section` for the row's remaining
            // space. Otherwise keep the historical Fill spacer that absorbs
            // the lane.
            if tabs_expand {
                Space::new().boxed()
            } else {
                Space::new().width(Length::Fill).boxed()
            }
        } else if !is_playing {
            // Stopped state - no track loaded
            container(
                text("No track loaded")
                    .size(13.0)
                    .font(theme::weighted_ui_font(Weight::Semibold))
                    .color(theme::fg4())
                    .wrapping(Wrapping::None),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .clip(true)
            .boxed()
        } else {
            // Playing or paused - build nav-bar-specific track info
            let title = data.track_title.clone();
            let artist = data.track_artist.clone();
            let album = data.track_album.clone();

            let info_sep = info_separator;

            let mut info_row = iced::widget::Row::<Element<'_, _>>::new()
                .spacing(6)
                .align_y(Alignment::Center)
                .height(Length::Fill);

            // Merged mode wants the marquee to span the full lane (matching
            // `track_info_strip::build_merged_centered_strip`); flanking Fill
            // spacers would compete with it and shrink the scroll lane.
            let is_merged_layout = merged_mode_active;

            if !is_merged_layout {
                // Fill spacer → center the metadata fields
                info_row = info_row.push(Space::new().width(Length::Fill).boxed());
            }

            // Progressive metadata: each field independently toggleable
            let mut has_prev_field = false;

            if let Some(radio_name) = &data.radio_name {
                let icy_title = data.icy_title.as_deref().unwrap_or("");
                let icy_artist = data.icy_artist.as_deref().unwrap_or("");
                let radio_url = data.radio_url.as_deref().unwrap_or("");

                let radio_icon = || {
                    colored_icon(
                        super::track_info_strip::RADIO_TOWER_ICON_PATH,
                        12.0,
                        theme::fg4(),
                    )
                };

                if merged_mode_active {
                    // Merged radio: single marquee containing station + ICY fields,
                    // bracketed by separators with the radio-tower icon prepended.
                    info_row = info_row.push(info_sep());
                    info_row = info_row.push(radio_icon().boxed());

                    let merged = super::track_info_strip::merged_radio_strip_string(
                        radio_name,
                        icy_title,
                        icy_artist,
                        radio_url,
                        show_labels,
                        theme::strip_separator().as_join_str(),
                    );
                    if !merged.is_empty() {
                        info_row = info_row.push(
                            iced::widget::row![
                                super::marquee_text::marquee_text(merged)
                                    .size(10.0)
                                    .font(theme::ui_font())
                                    .color(nav_strip_text(theme::fg2()))
                                    .align_x(iced::alignment::Horizontal::Center),
                            ]
                            .align_y(Alignment::Center)
                            .width(Length::Fill)
                            .boxed(),
                        );
                    }
                    info_row = info_row.push(info_sep());
                } else {
                    // Columnar radio: shared builder so the nav-bar path and
                    // the track_info_strip path stay in lockstep on field
                    // labels, ordering, and URL fallback (audit Tier 2 #2.11).
                    info_row = super::track_info_strip::columnar_radio_strip(
                        info_row,
                        radio_name,
                        icy_title,
                        icy_artist,
                        data.radio_url.as_deref(),
                        info_sep,
                    );
                }
            } else if merged_mode_active {
                let merged = super::track_info_strip::MergedStripFields {
                    title: &title,
                    artist: &artist,
                    album: &album,
                    show_title,
                    show_artist,
                    show_album,
                    show_labels,
                    separator: theme::strip_separator().as_join_str(),
                }
                .merged();
                if !merged.is_empty() {
                    info_row = info_row.push(
                        iced::widget::row![
                            super::marquee_text::marquee_text(merged)
                                .size(10.0)
                                .font(theme::ui_font())
                                .color(nav_strip_text(theme::fg2()))
                                .align_x(iced::alignment::Horizontal::Center),
                        ]
                        .align_y(Alignment::Center)
                        .width(Length::Fill)
                        .boxed(),
                    );
                }
            } else {
                if show_title {
                    info_row = info_row.push(info_sep());
                    info_row =
                        info_row.push(info_field(title_label, title, nav_strip_text(theme::fg2())));
                    has_prev_field = true;
                }

                if show_artist {
                    info_row = info_row.push(info_sep());
                    info_row = info_row.push(info_field(
                        artist_label,
                        artist,
                        nav_strip_text(theme::fg3()),
                    ));
                    has_prev_field = true;
                }

                if show_album {
                    info_row = info_row.push(info_sep());
                    info_row =
                        info_row.push(info_field(album_label, album, nav_strip_text(theme::fg2())));
                    has_prev_field = true;
                }

                if has_prev_field {
                    info_row = info_row.push(info_sep());
                }
            }

            if !is_merged_layout {
                // Fill spacer → push format info away
                info_row = info_row.push(Space::new().width(Length::Fill).boxed());
            }

            let clickable = container(mouse_area(info_row).on_press(NavBarMessage::StripClicked))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_y(Length::Fill);

            let wrapped: Element<'static, NavBarMessage> =
                super::context_menu::wrap_strip_context_menu(
                    clickable.boxed(),
                    data.radio_name.is_some(),
                    !data.local_music_path.is_empty(),
                    data.is_current_starred,
                    (data.strip_context_open, data.strip_context_position),
                    NavBarMessage::StripContextAction,
                    NavBarMessage::SetOpenMenu,
                );
            wrapped
        };

    // -------------------------------------------------------------------------
    // Format Info (independent of metadata — stays visible at narrow widths,
    // until the icon tabs need its room: `TabFit::format_info`)
    // -------------------------------------------------------------------------
    let format_section: Element<'static, NavBarMessage> =
        if let Some(FormatInfo { text: combined, .. }) =
            data.format_info().filter(|_| fit.format_info)
        {
            let fmt_sep = info_separator;
            let mut fmt_row = row![
                fmt_sep(),
                text(combined)
                    .size(FORMAT_TEXT)
                    .font(theme::weighted_ui_font(Weight::Medium))
                    .color(nav_strip_text(theme::fg3()))
                    .wrapping(Wrapping::None),
            ];
            // Honest bit-perfect badge — the MiniPlayer strip renders its
            // metadata inline (not via track_info_strip), so it reuses the
            // shared `bit_perfect_badge_widget` here too (one source for the
            // badge's font/size/color), placed after the format text exactly
            // like track_info_strip, or the badge is invisible in MiniPlayer
            // mode. `nav_strip_text` adapts the color to this strip's bg.
            if let Some(badge) = super::track_info_strip::bit_perfect_badge_widget(
                data.bit_perfect_status,
                data.bit_perfect_holder.as_deref(),
                nav_strip_text,
            ) {
                fmt_row = fmt_row.push(fmt_sep());
                fmt_row = fmt_row.push(badge);
            }
            fmt_row
                .spacing(FORMAT_GAP)
                .align_y(Alignment::Center)
                .height(Length::Fill)
                .padding(iced::Padding {
                    top: 0.0,
                    right: FORMAT_GAP,
                    bottom: 0.0,
                    left: 0.0,
                })
                .boxed()
        } else {
            Space::new().width(Length::Shrink).boxed()
        };

    // -------------------------------------------------------------------------
    // Assemble Layout: Hamburger + LibraryFilter + Tabs | Track Info | Format Info
    // -------------------------------------------------------------------------
    //
    // Rounded mode adds 6 px vertical / 8 px horizontal tray padding so
    // the 32-px pill tabs float inside the 44-px chrome bar with even
    // breathing space (matches the design's `padding: 6px 8px` rule).
    // Flat mode keeps zero padding — the cells are wall-to-wall, 1-px
    // `border()`-divided.
    let tray_padding = if theme::is_rounded_mode() {
        iced::Padding {
            top: NAV_TRAY_PAD_V,
            bottom: NAV_TRAY_PAD_V,
            left: NAV_TRAY_PAD_H,
            right: NAV_TRAY_PAD_H,
        }
    } else {
        iced::Padding::ZERO
    };

    let nav_content = container(
        row![
            // Left: Hamburger + Library filter trigger + navigation tabs
            left_section,
            // Center: Track info (collapses at narrow widths)
            center_section,
            // Format info (stays visible independently)
            format_section,
        ]
        // Right end: the app menu, unless it sits at the left end.
        .extend(end_menu)
        .align_y(Alignment::Center)
        .padding(tray_padding)
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(theme::container_bg0_hard);

    // Bottom separator: single 1 px `theme::border()` rule, sided. Flat
    // and rounded both render it (the design CSS sets
    // `border-bottom: 1px solid #1a2024` in both modes) so the chrome
    // divides cleanly from the page background below.
    let bottom_separator: Element<'static, NavBarMessage> = container(Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(theme::border().into()),
            ..Default::default()
        })
        .boxed();

    // Total bar height comes from `theme::nav_bar_height()` (32 px flat /
    // 44 px rounded) — the 1 px bottom separator counts toward it so the
    // chrome math in `slot_list::chrome_height_with_header()` stays
    // honest. Content fills `nav_bar_height() - 1`.
    let total_height = theme::nav_bar_height();

    container(column![nav_content, bottom_separator])
        .height(Length::Fixed(total_height))
        .boxed()
}

#[cfg(test)]
mod nav_items {
    //! The nav items the user can hide: the hidden list's keys, the tabs the
    //! bars draw, a drag among them, the keyboard highlight's ring, and the
    //! top bar's widths with fewer tabs.
    use nokkvi_data::types::player_settings::NavDisplayMode;

    use super::{
        BREAKPOINT_SHOW_ALBUM, NavFocus, NavHidden, NavItem, NavTabOrder, NavView, ShownItems,
        ShownTabs, metadata_breakpoint_width, nav_tab_text_size, seven_cell_width, strip_portion,
        tab_min_width, tab_text_size,
    };

    fn keys(keys: &[&str]) -> Vec<String> {
        keys.iter().map(|key| (*key).to_string()).collect()
    }

    fn hiding(items: &[NavItem]) -> NavHidden {
        items
            .iter()
            .fold(NavHidden::default(), |set, item| set.with(*item, true))
    }

    fn hiding_tabs(views: &[NavView]) -> NavHidden {
        views.iter().fold(NavHidden::default(), |set, view| {
            set.with(NavItem::Tab(*view), true)
        })
    }

    use NavView::{Albums, Artists, Genres, Playlists, Queue, Radios, Songs};

    #[test]
    fn every_item_has_its_own_keys_and_they_round_trip() {
        for (i, item) in NavItem::ALL.into_iter().enumerate() {
            assert_eq!(NavItem::from_key(item.key()), Some(item), "{item:?}");
            assert_eq!(
                NavItem::from_setting_key(item.setting_key()),
                Some(item),
                "{item:?}"
            );
            assert!(
                item.setting_key().starts_with("general.nav_show_"),
                "a badge's write is routed by its `general.` key: {item:?}"
            );
            assert!(!item.label().is_empty(), "{item:?}");
            for other in &NavItem::ALL[i + 1..] {
                assert_ne!(item.key(), other.key());
                assert_ne!(item.setting_key(), other.setting_key());
            }
        }
        // A tab hides under the key its place is saved under.
        for view in NavView::ALL {
            assert_eq!(NavItem::Tab(view).key(), view.key());
        }
        assert_eq!(NavItem::from_setting_key("general.nav_layout"), None);
    }

    #[test]
    fn nothing_is_hidden_by_default() {
        let hidden = NavHidden::default();
        for item in NavItem::ALL {
            assert!(!hidden.hides(item), "{item:?}");
        }
        assert!(hidden.keys().is_empty());
        assert_eq!(NavHidden::from_keys(&[]), hidden);
    }

    #[test]
    fn the_hidden_keys_round_trip() {
        for item in NavItem::ALL {
            let hidden = NavHidden::default().with(item, true);
            assert!(hidden.hides(item), "{item:?}");
            assert_eq!(hidden.keys(), keys(&[item.key()]));
            assert_eq!(NavHidden::from_keys(&hidden.keys()), hidden, "{item:?}");
            assert_eq!(hidden.with(item, false), NavHidden::default(), "{item:?}");
        }
        let all = hiding(&NavItem::ALL);
        assert_eq!(NavHidden::from_keys(&all.keys()), all);
        assert_eq!(all.keys().len(), NavItem::ALL.len());
    }

    /// A hand-edited list: any case, the CLI's `radios`, a repeat counts
    /// once, and a key that names nothing hides nothing.
    #[test]
    fn a_hand_edited_hidden_list_skips_what_it_cannot_read() {
        let hidden = NavHidden::from_keys(&keys(&[
            " Radios",
            "GENRES",
            "genres",
            "bogus",
            "",
            "Harbour",
            "hamburger",
            "settings",
        ]));
        assert_eq!(
            hidden,
            hiding(&[NavItem::Tab(Radios), NavItem::Tab(Genres), NavItem::Harbour])
        );
        assert_eq!(hidden.keys(), keys(&["genres", "radio", "harbour"]));
    }

    #[test]
    fn the_bars_draw_the_order_less_the_hidden_tabs() {
        let order = NavTabOrder::from_keys(&keys(&["radio", "albums", "queue"]));
        assert_eq!(
            order.shown(&NavHidden::default()).views(),
            order.views().as_slice()
        );
        let shown = order.shown(&hiding_tabs(&[Albums, Songs]));
        assert_eq!(shown.views(), [Radios, Queue, Artists, Genres, Playlists]);
        assert_eq!(shown.len(), 5);
        // The buttons are not tabs: hiding them leaves the tabs alone.
        let buttons = hiding(&[NavItem::Harbour, NavItem::Libraries]);
        assert_eq!(order.shown(&buttons).views(), order.views().as_slice());
        assert_eq!(ShownTabs::default().views(), NavView::ALL.as_slice());
    }

    #[test]
    fn hiding_all_seven_draws_no_tab() {
        let shown = NavTabOrder::default().shown(&hiding_tabs(&NavView::ALL));
        assert!(shown.views().is_empty());
        assert_eq!(shown.len(), 0);
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let items = NavTabOrder::default().items(&hiding_tabs(&NavView::ALL));
        assert_eq!(items.to_vec(), [NavFocus::Harbour]);
        crate::theme::set_nav_display_mode(NavDisplayMode::TextOnly);
        assert_eq!(strip_portion(&items, NavDisplayMode::TextOnly), None);
    }

    /// Queue, Songs and Radios hidden: one before, one between and one after
    /// the tabs on screen (Albums, Artists, Genres, Playlists).
    fn hidden_around() -> NavHidden {
        hiding_tabs(&[Queue, Songs, Radios])
    }

    #[test]
    fn a_strip_index_names_a_shown_tabs_place_in_the_full_order() {
        let order = NavTabOrder::default();
        let hidden = hidden_around();
        assert_eq!(order.shown_places(&hidden), [1, 2, 4, 5]);
        assert_eq!(
            order.shown_places(&NavHidden::default()),
            [0, 1, 2, 3, 4, 5, 6]
        );
        assert!(order.shown_places(&hiding_tabs(&NavView::ALL)).is_empty());
        // The strip's tabs are the tabs in those places.
        let on_strip: Vec<NavView> = order
            .shown_places(&hidden)
            .into_iter()
            .map(|place| order.views()[place])
            .collect();
        assert_eq!(on_strip, order.shown(&hidden).views());
    }

    #[test]
    fn a_drop_among_the_shown_tabs_leaves_every_hidden_tab_in_its_place() {
        let order = NavTabOrder::default();
        let hidden = hidden_around();

        // Playlists dragged to the front of the strip.
        let moved = order.moved_item(NavFocus::Tab(Playlists), 0, &hidden);
        assert_eq!(
            moved.views(),
            &[Queue, Playlists, Albums, Songs, Artists, Genres, Radios]
        );
        assert_eq!(
            moved.shown(&hidden).views(),
            [Playlists, Albums, Artists, Genres]
        );

        // Albums dragged to the end of the strip.
        let moved = order.moved_item(NavFocus::Tab(Albums), 3, &hidden);
        assert_eq!(
            moved.views(),
            &[Queue, Artists, Genres, Songs, Playlists, Albums, Radios]
        );

        // Artists dragged one place on, past the hidden Songs.
        let moved = order.moved_item(NavFocus::Tab(Artists), 2, &hidden);
        assert_eq!(
            moved.views(),
            &[Queue, Albums, Genres, Songs, Artists, Playlists, Radios]
        );
    }

    // --- Harbour's place in the order ---

    const H: NavFocus = NavFocus::Harbour;

    fn tabs_and_harbour(items: &[NavFocus]) -> Vec<&'static str> {
        items
            .iter()
            .map(|item| match item {
                NavFocus::Tab(view) => view.key(),
                NavFocus::Harbour => "harbour",
            })
            .collect()
    }

    #[test]
    fn harbour_is_last_unless_the_order_names_its_place() {
        let none = NavHidden::default();
        let shipped = NavTabOrder::default();
        assert_eq!(shipped.items(&none).last(), Some(&H));
        assert_eq!(shipped.items(&none).len(), 8);
        // Last is what a list without the key means, so none is written:
        // an order that never moved Harbour reads as older builds wrote it.
        assert_eq!(shipped.keys().len(), 7);
        assert!(!shipped.keys().contains(&"harbour".to_string()));

        // After the tabs listed before it, any case, a repeat counted once.
        let order = NavTabOrder::from_keys(&keys(&["queue", " Harbour", "albums", "harbour"]));
        assert_eq!(
            tabs_and_harbour(&order.items(&none)),
            [
                "queue",
                "harbour",
                "albums",
                "artists",
                "songs",
                "genres",
                "playlists",
                "radio"
            ]
        );
        assert_eq!(order.views(), &NavView::ALL);
        // And it reads back as itself.
        assert_eq!(order.keys()[1], "harbour");
        assert_eq!(NavTabOrder::from_keys(&order.keys()), order);
        let first = NavTabOrder::from_keys(&keys(&["harbour"]));
        assert_eq!(first.items(&none).first(), Some(&H));
        assert_eq!(NavTabOrder::from_keys(&first.keys()), first);

        // Hidden, it is not an item, and keeps its place.
        let hidden = hiding(&[NavItem::Harbour]);
        assert!(!order.items(&hidden).contains(&H));
        assert_eq!(order.items(&hidden).len(), 7);
    }

    #[test]
    fn a_drop_moves_harbour_like_a_tab() {
        let none = NavHidden::default();
        let order = NavTabOrder::default();

        let moved = order.moved_item(H, 2, &none);
        assert_eq!(
            tabs_and_harbour(&moved.items(&none))[..4],
            ["queue", "albums", "harbour", "artists"]
        );
        assert_eq!(moved.views(), &NavView::ALL);

        // A tab dragged past it: Harbour stays behind the tab it was behind.
        let moved = moved.moved_item(NavFocus::Tab(Radios), 0, &none);
        assert_eq!(
            tabs_and_harbour(&moved.items(&none))[..4],
            ["radio", "queue", "albums", "harbour"]
        );

        // To the front, and back to the end, which is the shipped place.
        let front = order.moved_item(H, 0, &none);
        assert_eq!(front.items(&none).first(), Some(&H));
        assert_eq!(front.moved_item(H, 7, &none), order);

        // A drop in place, one past the items and a hidden item change nothing.
        assert_eq!(order.moved_item(H, 7, &none), order);
        assert_eq!(order.moved_item(H, 8, &none), order);
        assert_eq!(order.moved_item(H, 0, &hiding(&[NavItem::Harbour])), order);
    }

    #[test]
    fn harbour_dropped_at_an_end_is_at_that_end_of_the_whole_order() {
        // Albums, Artists, Genres, Playlists and Harbour show.
        let hidden = hidden_around();
        let none = NavHidden::default();
        let order = NavTabOrder::default();
        assert_eq!(order.items(&hidden).len(), 5);

        // First on screen: before the hidden Queue too.
        let front = order.moved_item(H, 0, &hidden);
        assert_eq!(front.items(&none).first(), Some(&H));
        // Last on screen: after the hidden Radios too.
        assert_eq!(front.moved_item(H, 4, &hidden), order);
        // In between: right behind the tab it was dropped behind.
        let middle = order.moved_item(H, 2, &hidden);
        assert_eq!(
            tabs_and_harbour(&middle.items(&none)),
            [
                "queue",
                "albums",
                "artists",
                "harbour",
                "songs",
                "genres",
                "playlists",
                "radio"
            ]
        );
        assert_eq!(middle.views(), &NavView::ALL);
    }

    /// Every drop, under every way of hiding the items: the navigation shows
    /// the dragged item at the index it was dropped on with the others in their
    /// order, no hidden tab moves, and the order still holds every
    /// tab once.
    #[test]
    fn every_drop_lands_where_the_navigation_shows_it() {
        let order = NavTabOrder::from_keys(&keys(&["radio", "harbour", "songs", "queue"]));
        for mask in 0u16..256 {
            let mut hidden = NavHidden::default();
            for (bit, view) in NavView::ALL.into_iter().enumerate() {
                hidden = hidden.with(NavItem::Tab(view), mask & (1 << bit) != 0);
            }
            hidden = hidden.with(NavItem::Harbour, mask & 128 != 0);
            let shown = order.items(&hidden);
            for &item in shown.iter() {
                for to in 0..shown.len() {
                    let moved = order.moved_item(item, to, &hidden);
                    let mut expected = shown.to_vec();
                    expected.retain(|i| *i != item);
                    expected.insert(to, item);
                    assert_eq!(
                        moved.items(&hidden).to_vec(),
                        expected,
                        "{mask:08b} {item:?} -> {to}"
                    );
                    for (place, view) in order.views().iter().enumerate() {
                        if hidden.hides(NavItem::Tab(*view)) {
                            assert_eq!(moved.views()[place], *view, "{mask:08b} {item:?} -> {to}");
                        }
                    }
                    for view in NavView::ALL {
                        assert_eq!(
                            moved.views().iter().filter(|v| **v == view).count(),
                            1,
                            "{mask:08b} {item:?} -> {to}"
                        );
                    }
                }
            }
        }
    }

    /// A tab dragged on its own side of Harbour leaves Harbour's saved place
    /// alone, hidden tabs beside it included: shown again, they are on the side
    /// of Harbour they were on.
    #[test]
    fn a_tab_dragged_beside_harbour_leaves_it_among_the_hidden_tabs() {
        let none = NavHidden::default();
        let before = |order: &NavTabOrder, hidden: &NavHidden| {
            let items = order.items(hidden).to_vec();
            items.iter().take_while(|item| **item != H).count()
        };
        for place in 0..=7 {
            let order = NavTabOrder::default().moved_item(H, place, &none);
            for mask in 0u16..128 {
                let mut hidden = NavHidden::default();
                for (bit, view) in NavView::ALL.into_iter().enumerate() {
                    hidden = hidden.with(NavItem::Tab(view), mask & (1 << bit) != 0);
                }
                let shown = order.items(&hidden);
                for &item in shown.iter().filter(|item| **item != H) {
                    for to in 0..shown.len() {
                        let moved = order.moved_item(item, to, &hidden);
                        if before(&moved, &hidden) == before(&order, &hidden) {
                            assert_eq!(before(&moved, &none), place, "{mask:07b} {item:?} -> {to}");
                        }
                    }
                }
            }
        }
        // Artists hidden between Albums and Harbour: Queue and Albums swap,
        // and Artists comes back ahead of Harbour as it was.
        let order = NavTabOrder::default().moved_item(H, 3, &none);
        let moved = order.moved_item(NavFocus::Tab(Queue), 1, &hiding_tabs(&[Artists]));
        assert_eq!(
            tabs_and_harbour(&moved.items(&none))[..4],
            ["albums", "queue", "artists", "harbour"]
        );
    }

    /// With nothing hidden a drop is the item taken out and put back at the
    /// index, and nothing for an index past the items.
    #[test]
    fn with_nothing_hidden_a_drop_is_the_plain_move() {
        let none = NavHidden::default();
        let order = NavTabOrder::from_keys(&keys(&["genres", "harbour", "queue"]));
        for &item in order.items(&none).iter() {
            for to in 0..10 {
                let mut plain = order.items(&none).to_vec();
                if to < plain.len() {
                    plain.retain(|v| *v != item);
                    plain.insert(to, item);
                }
                assert_eq!(
                    order.moved_item(item, to, &none).items(&none).to_vec(),
                    plain,
                    "{item:?} to {to}"
                );
            }
        }
    }

    #[test]
    fn a_hidden_tab_or_an_index_past_the_strip_moves_nothing() {
        let order = NavTabOrder::default();
        let hidden = hidden_around();
        // Four tabs and Harbour show: index 5 is past them, though the order
        // holds eight.
        assert_eq!(order.moved_item(NavFocus::Tab(Albums), 5, &hidden), order);
        assert_eq!(order.moved_item(NavFocus::Tab(Albums), 6, &hidden), order);
        // A hidden tab is not on the strip.
        assert_eq!(order.moved_item(NavFocus::Tab(Songs), 0, &hidden), order);
        // A drop where the tab already is.
        assert_eq!(order.moved_item(NavFocus::Tab(Artists), 1, &hidden), order);
        let none = hiding_tabs(&NavView::ALL);
        assert_eq!(order.moved_item(NavFocus::Tab(Albums), 0, &none), order);
    }

    #[test]
    fn showing_a_tab_again_puts_it_back_where_it_was() {
        let order = NavTabOrder::default();
        let hidden = hiding_tabs(&[Artists]);
        let moved = order
            .moved_item(NavFocus::Tab(Radios), 0, &hidden)
            .moved_item(NavFocus::Tab(Queue), 5, &hidden);
        // Artists is still third.
        assert_eq!(moved.views()[2], Artists);
        assert_eq!(
            moved.shown(&NavHidden::default()).views(),
            moved.views().as_slice()
        );
    }

    fn ring(order: &NavTabOrder, hidden: &NavHidden) -> Vec<NavFocus> {
        order.items(hidden).to_vec()
    }

    /// The arrows walk what is on screen, Harbour at its own place in it.
    #[test]
    fn the_highlight_walks_harbour_where_it_is_drawn() {
        let order = NavTabOrder::from_keys(&keys(&["radio", "harbour", "queue"]));
        let none = NavHidden::default();
        let walk = ring(&order, &none);
        assert_eq!(
            tabs_and_harbour(&walk)[..4],
            ["radio", "harbour", "queue", "albums"]
        );
        assert_eq!(NavFocus::Tab(Radios).step(true, &walk), H);
        assert_eq!(H.step(true, &walk), NavFocus::Tab(Queue));
        assert_eq!(H.step(false, &walk), NavFocus::Tab(Radios));
        // The library picker is no stop on the ring, shown or hidden.
        assert_eq!(ring(&order, &hiding(&[NavItem::Libraries])), walk);
    }

    #[test]
    fn the_highlight_ring_skips_hidden_tabs_and_a_hidden_harbour() {
        let order = NavTabOrder::default();
        let hidden = hiding(&[NavItem::Tab(Albums), NavItem::Tab(Radios), NavItem::Harbour]);
        let ring = ring(&order, &hidden);
        assert_eq!(
            ring,
            [Queue, Artists, Songs, Genres, Playlists].map(NavFocus::Tab)
        );
        // The arrows step over the hidden Albums and stop at the last tab:
        // there is no Harbour stop after it.
        assert_eq!(
            NavFocus::Tab(Queue).step(true, &ring),
            NavFocus::Tab(Artists)
        );
        assert_eq!(
            NavFocus::Tab(Artists).step(false, &ring),
            NavFocus::Tab(Queue)
        );
        assert_eq!(
            NavFocus::Tab(Playlists).step(true, &ring),
            NavFocus::Tab(Playlists)
        );
    }

    #[test]
    fn with_every_tab_hidden_the_ring_is_harbour_alone_or_empty() {
        let order = NavTabOrder::default();
        let tabs = hiding_tabs(&NavView::ALL);
        let only_harbour = ring(&order, &tabs);
        assert_eq!(only_harbour, [NavFocus::Harbour]);
        assert_eq!(
            NavFocus::Harbour.step(true, &only_harbour),
            NavFocus::Harbour
        );
        assert_eq!(
            NavFocus::Harbour.step(false, &only_harbour),
            NavFocus::Harbour
        );

        let nothing = ring(&order, &tabs.with(NavItem::Harbour, true));
        assert!(nothing.is_empty());
        assert_eq!(NavFocus::Harbour.landing(&nothing), None);
        assert_eq!(
            NavFocus::Tab(Queue).step(true, &nothing),
            NavFocus::Tab(Queue)
        );
    }

    /// The highlight starts on the current view's item, or on the bar's first
    /// item when the bar does not draw that one.
    #[test]
    fn the_highlight_lands_on_the_views_item_or_the_bars_first() {
        let order =
            NavTabOrder::default().moved_item(NavFocus::Tab(Songs), 0, &NavHidden::default());
        let shown = ring(&order, &NavHidden::default());
        assert_eq!(
            NavFocus::Tab(Genres).landing(&shown),
            Some(NavFocus::Tab(Genres))
        );
        assert_eq!(NavFocus::Harbour.landing(&shown), Some(NavFocus::Harbour));

        let hidden = hiding(&[NavItem::Tab(Genres), NavItem::Harbour]);
        let ring_hidden = ring(&order, &hidden);
        assert_eq!(
            NavFocus::Tab(Genres).landing(&ring_hidden),
            Some(NavFocus::Tab(Songs)),
            "a hidden tab's view starts on the first tab on screen"
        );
        assert_eq!(
            NavFocus::Harbour.landing(&ring_hidden),
            Some(NavFocus::Tab(Songs))
        );
        // The first tab hidden too: the next one that shows.
        let ring_hidden = ring(&order, &hidden.with(NavItem::Tab(Songs), true));
        assert_eq!(
            NavFocus::Tab(Genres).landing(&ring_hidden),
            Some(NavFocus::Tab(Queue))
        );
        // No tab on screen: Harbour's item.
        let only_harbour = ring(&order, &hiding_tabs(&NavView::ALL));
        assert_eq!(
            NavFocus::Tab(Genres).landing(&only_harbour),
            Some(NavFocus::Harbour)
        );
    }

    /// An item hidden while it was highlighted (a config reload): the next
    /// arrow puts the highlight on the bar's first item.
    #[test]
    fn a_highlight_left_on_a_hidden_item_steps_onto_the_bar() {
        let order = NavTabOrder::default();
        let ring = ring(&order, &hiding_tabs(&[Queue, Genres]));
        for forward in [true, false] {
            assert_eq!(
                NavFocus::Tab(Genres).step(forward, &ring),
                NavFocus::Tab(Albums)
            );
        }
    }

    /// Harbour shares the lane as a cell like the tabs' under Icons Only, and
    /// beside words stands in it at its icon's own width.
    #[test]
    fn the_strip_takes_one_share_of_the_lane_per_cell_that_splits_it() {
        use iced::Length;
        let order = NavTabOrder::default();
        for (mode, extra) in [
            (NavDisplayMode::TextOnly, 0),
            (NavDisplayMode::TextAndIcons, 0),
            (NavDisplayMode::IconsOnly, 1),
        ] {
            for (hidden, tabs) in [
                (NavHidden::default(), 7),
                (hiding_tabs(&[Queue, Genres, Radios]), 4),
            ] {
                assert_eq!(
                    strip_portion(&order.items(&hidden), mode),
                    Some(Length::FillPortion(tabs + extra)),
                    "{mode:?}"
                );
                let without = hidden.with(NavItem::Harbour, true);
                assert_eq!(
                    strip_portion(&order.items(&without), mode),
                    Some(Length::FillPortion(tabs)),
                    "{mode:?}"
                );
            }
        }
    }

    /// Seven cells or more read the window as it is, as they always did;
    /// fewer cells are each wider, so the same window reads as a wider one.
    #[test]
    fn fewer_cells_keep_their_label_size_in_a_narrower_window() {
        for width in [300.0_f32, 499.0, 500.0, 649.0, 650.0, 799.0, 800.0, 1920.0] {
            for cells in [0, 7, 8, 9] {
                assert_eq!(seven_cell_width(width, cells), width, "{cells} at {width}");
                assert_eq!(nav_tab_text_size(width, cells), tab_text_size(width));
            }
            for cells in 1..7 {
                assert!(
                    seven_cell_width(width, cells) > width,
                    "{cells} cells at {width}"
                );
                assert!(
                    seven_cell_width(width, cells) > seven_cell_width(width, cells + 1),
                    "{cells} cells at {width}"
                );
                assert!(nav_tab_text_size(width, cells) >= tab_text_size(width));
            }
        }
        // 600 px: seven tabs are down to the 10 px label, three keep 14 px.
        assert_eq!(tab_text_size(600.0), 10.0);
        assert_eq!(nav_tab_text_size(600.0, 3), 14.0);
        // Each cell of three at 600 px is as wide as each of seven at 1240 px.
        assert!((seven_cell_width(600.0, 3) - 1240.0).abs() < 0.01);
    }

    /// The metadata breakpoints were tuned beside seven tabs: with all seven
    /// they read the window, and each hidden tab gives its width back.
    #[test]
    fn hidden_tabs_hand_their_width_to_the_metadata() {
        // The tab labels are measured in the UI font.
        let _font = crate::theme::THEME_MODE_LOCK.lock();
        let order = NavTabOrder::default();
        let all = order.items(&NavHidden::default());
        let four = order.items(&hiding_tabs(&[Queue, Genres, Radios]));
        let none = order.items(&hiding_tabs(&NavView::ALL));
        for mode in [
            NavDisplayMode::TextOnly,
            NavDisplayMode::TextAndIcons,
            NavDisplayMode::IconsOnly,
        ] {
            for width in [500.0_f32, 760.0, 1000.0] {
                let size = tab_text_size(width);
                let at = |tabs: &ShownItems| metadata_breakpoint_width(width, tabs, mode, size);
                assert_eq!(at(&all), width, "{mode:?}");
                let freed: f32 = [Queue, Genres, Radios]
                    .into_iter()
                    .map(|view| tab_min_width(view, mode, size))
                    .sum();
                assert!((at(&four) - (width + freed)).abs() < 0.01, "{mode:?}");
                assert!(at(&none) > at(&four) && at(&four) > width, "{mode:?}");
            }
        }
        // An icon tab is its icon and padding; a text tab its padding and its
        // label as drawn (bold capitals); the icon adds to the label.
        let bold = crate::widgets::text_measure::TextFace::new(
            14.0,
            crate::theme::weighted_ui_font(iced::font::Weight::Bold),
        );
        let queue_label = crate::widgets::text_measure::text_width("QUEUE", bold);
        assert!(queue_label > 0.0);
        assert_eq!(tab_min_width(Queue, NavDisplayMode::IconsOnly, 14.0), 26.0);
        assert_eq!(
            tab_min_width(Queue, NavDisplayMode::TextOnly, 14.0),
            28.0 + queue_label
        );
        assert_eq!(
            tab_min_width(Queue, NavDisplayMode::TextAndIcons, 14.0),
            28.0 + 14.0 + 4.0 + queue_label
        );
        assert!(
            tab_min_width(Playlists, NavDisplayMode::TextOnly, 14.0)
                > tab_min_width(Queue, NavDisplayMode::TextOnly, 14.0)
        );
        // 760 px with all seven tabs is under the album breakpoint; with
        // three text tabs hidden the album has the room.
        let size = tab_text_size(760.0);
        const _: () = assert!(760.0 < BREAKPOINT_SHOW_ALBUM);
        assert!(
            metadata_breakpoint_width(760.0, &four, NavDisplayMode::TextOnly, size)
                >= BREAKPOINT_SHOW_ALBUM
        );
    }
}

// iced only implements its null renderer `()` under `debug_assertions`, so
// these tests cannot build in a release-profile `cargo test`.
#[cfg(all(test, debug_assertions))]
mod layout_invariants {
    //! Verifies the layout pattern used by `nav_content`'s outer row. The
    //! merged-mode marquee depends on `center_section` being given a max width
    //! equal to the *visible* center area (window − hamburger − tabs − format).
    //!
    //! iced's flex layout caches a `compression.width` flag in `Limits`. A row
    //! with default `Length::Shrink` width forces `compression.width = true`
    //! through `limits.width(Shrink)`, which makes pass 1 lay out *all*
    //! children (Fill or otherwise) sequentially with `available` shrinking
    //! after each. Children declared earlier claim space first; later children
    //! get whatever's left, possibly squeezed to 0.
    //!
    //! Setting the outer row to `Length::Fill` keeps `compression.width = false`
    //! (inherited from the parent `nav_content` Container, which sits inside a
    //! Vertical column that hardcodes `compression.width = false` on its
    //! children — see flex.rs `axis.pack(main_compress, false)`). That flips
    //! `main_compress` to false and routes Fill children through pass 3, which
    //! gives them `remaining = max - sum_of_non_fill_children` as their max.
    //!
    //! These tests pin that contract by running iced's actual layout against
    //! the null renderer (`()`) on a structure that mirrors the nav bar.
    use iced::{
        Element, Length, Size, Widget as _,
        advanced::{
            layout::Limits,
            widget::{Tree, Widget},
        },
        widget::{Container, Row, Space},
    };

    type NullRenderer = ();
    type TestMessage = ();

    /// Build a 3-child row [Fixed(left_w), Fill, Fixed(right_w)] mimicking the
    /// nav bar's [hamburger+library+tabs, center_section, format_section]
    /// layout. `outer_width` is the row's own `.width(...)` setting — the
    /// variable under test.
    fn build_three_child_row(
        outer_width: Length,
        left_w: f32,
        right_w: f32,
    ) -> Row<Element<'static, TestMessage, iced::Theme, NullRenderer>> {
        let left: Element<'static, TestMessage, iced::Theme, NullRenderer> = Space::new()
            .width(Length::Fixed(left_w))
            .height(Length::Fill)
            .boxed();
        let center: Element<'static, TestMessage, iced::Theme, NullRenderer> =
            Container::new(Space::new().width(Length::Fill).height(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fill)
                .boxed();
        let right: Element<'static, TestMessage, iced::Theme, NullRenderer> = Space::new()
            .width(Length::Fixed(right_w))
            .height(Length::Fill)
            .boxed();
        Row::with_children([left, center, right])
            .spacing(0)
            .width(outer_width)
            .height(Length::Fill)
    }

    /// Run `Widget::layout` against the null renderer and return the laid-out
    /// tree (each child's size and offset live in `tree.children`).
    fn layout_row(
        mut row: Row<Element<'static, TestMessage, iced::Theme, NullRenderer>>,
        max_w: f32,
    ) -> Tree {
        let mut tree = Tree::new::<TestMessage, iced::Theme, NullRenderer>(&row);
        let renderer: NullRenderer = ();
        let limits = Limits::new(Size::ZERO, Size::new(max_w, 100.0));
        // iced's `Tree::new` doesn't populate children, so reconcile before
        // layout (matching the runtime's diff-then-layout order) — otherwise
        // `Row::layout` zips against an empty child-state tree.
        tree.diff::<TestMessage, iced::Theme, NullRenderer>(&mut row);
        Widget::<TestMessage, iced::Theme, NullRenderer>::layout(
            &mut row, &mut tree, &renderer, &limits,
        );
        tree
    }

    #[test]
    fn shrink_outer_row_collapses_fill_center_to_zero() {
        // With the row at default Shrink width, compression.width cascades
        // true. The Fill center container resolves to its content's intrinsic,
        // which for a Space::Fill is 0 — exactly the bug the fix addresses.
        let row = build_three_child_row(Length::Shrink, 100.0, 50.0);
        let tree = layout_row(row, 1000.0);
        let center = &tree.children[1];
        assert_eq!(
            center.size.width, 0.0,
            "Shrink outer row leaves Fill center at 0 (intrinsic of Space::Fill)"
        );
    }

    #[test]
    fn fill_outer_row_gives_center_the_remaining_lane() {
        // With the row explicitly Length::Fill, compression.width stays false
        // (inherited). main_compress=false routes the Fill center through
        // pass 3, which awards it remaining = max - non_fill_widths.
        let row = build_three_child_row(Length::Fill, 100.0, 50.0);
        let tree = layout_row(row, 1000.0);
        let center = &tree.children[1];
        assert!(
            (center.size.width - 850.0).abs() < 0.5,
            "Fill outer row gives Fill center the visible lane (1000 - 100 - 50 = 850), got {}",
            center.size.width
        );
    }

    #[test]
    fn nav_tabs_covers_every_nav_view_variant() {
        // `NAV_TABS` must list every `NavView` variant exactly once, and in
        // the same order as `NavView::ALL` (the built-in order): a tab missing
        // here draws with no label or icon.
        use super::{NAV_TABS, NavView};

        assert_eq!(
            NAV_TABS.len(),
            NavView::ALL.len(),
            "NAV_TABS must list every NavView variant",
        );
        for (i, (_, _, nav_view)) in NAV_TABS.iter().enumerate() {
            assert_eq!(
                *nav_view,
                NavView::ALL[i],
                "NAV_TABS[{i}] = {nav_view:?}, expected NavView::ALL[{i}] = {:?}",
                NavView::ALL[i],
            );
        }
    }

    #[test]
    fn fill_outer_row_lane_tracks_window_resize() {
        // Verifies the lane width follows the window width — the resize behavior
        // the user observed as broken in Top Bar mode. With the fix the lane
        // recomputes correctly at every width.
        for window_w in [600.0_f32, 800.0, 1200.0, 1600.0] {
            let row = build_three_child_row(Length::Fill, 100.0, 50.0);
            let tree = layout_row(row, window_w);
            let center = &tree.children[1];
            let expected = window_w - 100.0 - 50.0;
            assert!(
                (center.size.width - expected).abs() < 0.5,
                "window={window_w} expected lane={expected}, got {}",
                center.size.width,
            );
        }
    }
}

#[cfg(test)]
mod view_button {
    //! What One Strip's one view button says, and the rows of its menu.
    use super::{
        LineForm, NavBarMessage, NavBarViewData, NavFocus, NavHidden, NavItem, NavTabOrder,
        NavView, TabState, ViewButtonFace, line_cells, line_names,
    };
    use crate::{View, test_helpers::home_app, update::nav_line::NavLine};

    /// The bar's data with the button on, on `view`'s line.
    fn on(view: View) -> NavBarViewData {
        let mut app = home_app();
        app.settings.nav_view_button = true;
        app.current_view = view;
        app.nav_bar_view_data_on(1200.0, NavLine::Shared(view))
    }

    fn says(face: ViewButtonFace) -> (&'static str, TabState) {
        (face.label, face.state)
    }

    #[test]
    fn it_names_the_lines_view_settings_the_editor_and_harbour() {
        let current = TabState::Current;
        let albums = on(View::Albums);
        assert_eq!(says(albums.view_button_face()), ("Albums", current));
        assert_eq!(
            says(on(View::Harbour).view_button_face()),
            ("Harbour", current)
        );
        let mut data = albums.clone();
        data.settings_open = true;
        assert_eq!(says(data.view_button_face()), ("Settings", current));
        let mut data = albums.clone();
        data.editor_active = true;
        assert_eq!(says(data.view_button_face()), ("Editing", current));
        // An open menu changes nothing: the bar keeps its one line.
        let mut data = albums;
        data.views_menu_at = Some(iced::Rectangle::default());
        assert_eq!(says(data.view_button_face()), ("Albums", current));
    }

    /// Panes up and none of them the current view's: the button names the view
    /// the keys are on, unmarked, and never the Queue it falls back to.
    #[test]
    fn with_no_view_shown_it_names_the_keyboards_unmarked() {
        let mut data = on(View::Harbour);
        data.lit = None;
        assert_eq!(says(data.view_button_face()), ("Harbour", TabState::Idle));
        data.keys_on = Some(NavFocus::Tab(NavView::Songs));
        assert_eq!(says(data.view_button_face()), ("Songs", TabState::Idle));
    }

    /// The highlight leafs through the names in place, Harbour's among them.
    #[test]
    fn the_keyboard_highlight_shows_in_the_button() {
        let mut data = on(View::Albums);
        let chip = |current| TabState::Highlighted { current };
        data.nav_focus = Some(NavFocus::Tab(NavView::Songs));
        assert_eq!(says(data.view_button_face()), ("Songs", chip(false)));
        data.nav_focus = Some(NavFocus::Tab(NavView::Albums));
        assert_eq!(says(data.view_button_face()), ("Albums", chip(true)));
        data.nav_focus = Some(NavFocus::Harbour);
        assert_eq!(says(data.view_button_face()), ("Harbour", chip(false)));
        // Escape: the line's own view is back.
        data.nav_focus = None;
        assert_eq!(says(data.view_button_face()), ("Albums", TabState::Current));
    }

    /// Harbour current: its cell among the tabs is the lit one, as it is the
    /// lit row of the view button's menu.
    #[test]
    fn harbour_is_marked_as_any_view_is() {
        let mut data = on(View::Harbour);
        let harbour = NavFocus::Harbour;
        assert_eq!(data.view_button_face().state, TabState::Current);
        assert_eq!(data.item_state(harbour), TabState::Current);
        for view in NavView::ALL {
            assert_eq!(data.item_state(NavFocus::Tab(view)), TabState::Idle);
        }
        data.nav_focus = Some(harbour);
        assert_eq!(
            data.item_state(harbour),
            TabState::Highlighted { current: true }
        );
        // The keys in a pane showing Harbour, the line another list's.
        let mut data = on(View::Albums);
        data.keys_elsewhere = Some(harbour);
        assert_eq!(data.item_state(harbour), TabState::KeysElsewhere);
        assert_eq!(data.view_button_face().state, TabState::Current);
    }

    /// Every name the button can show is one its fixed width is measured for.
    #[test]
    fn every_name_it_shows_is_in_its_width() {
        let names: Vec<_> = line_names().collect();
        for view in View::ALL {
            let mut data = on(*view);
            data.settings_open = *view == View::Settings;
            data.editor_active = *view == View::PlaylistEditor;
            let label = data.view_button_face().label;
            assert!(names.contains(&label), "{view:?}: {label}");
        }
    }

    fn rows(data: &NavBarViewData) -> Vec<(&'static str, TabState)> {
        data.view_rows()
            .iter()
            .map(|row| (row.label, row.state))
            .collect()
    }

    #[test]
    fn the_menu_lists_the_shown_tabs_in_order_and_marks_the_current() {
        let mut app = home_app();
        app.settings.nav_view_button = true;
        app.settings.nav_tab_order = vec!["radio".into(), "songs".into()];
        app.settings.nav_hidden_items = vec!["genres".into(), "playlists".into()];
        app.current_view = View::Songs;
        let data = app.nav_bar_view_data_on(1200.0, NavLine::Shared(View::Songs));
        let idle = TabState::Idle;
        assert_eq!(
            rows(&data),
            [
                ("Radio", idle),
                ("Songs", TabState::Current),
                ("Queue", idle),
                ("Albums", idle),
                ("Artists", idle),
                ("Harbour", idle),
            ]
        );
        assert!(matches!(
            data.view_rows()[0].message,
            NavBarMessage::Open(NavFocus::Tab(NavView::Radios))
        ));
        // A hidden tab's view is named on the button and marks no row.
        app.current_view = View::Genres;
        let data = app.nav_bar_view_data_on(1200.0, NavLine::Shared(View::Genres));
        assert_eq!(says(data.view_button_face()), ("Genres", TabState::Current));
        assert!(rows(&data).iter().all(|(_, state)| *state == idle));
    }

    /// Harbour is a row like the views', at its own place in the order, lit
    /// while it is the view, and gone while it is hidden.
    #[test]
    fn harbour_is_a_row_at_its_place_in_the_order() {
        let mut app = home_app();
        app.settings.nav_view_button = true;
        app.settings.nav_tab_order = vec!["songs".into(), "harbour".into()];
        app.current_view = View::Harbour;
        let data = app.nav_bar_view_data_on(1200.0, NavLine::Shared(View::Harbour));
        assert_eq!(
            rows(&data)[..3],
            [
                ("Songs", TabState::Idle),
                ("Harbour", TabState::Current),
                ("Queue", TabState::Idle)
            ]
        );
        assert!(matches!(
            data.view_rows()[1].message,
            NavBarMessage::Open(NavFocus::Harbour)
        ));
        app.settings.nav_hidden_items = vec!["harbour".into()];
        let data = app.nav_bar_view_data_on(1200.0, NavLine::Shared(View::Harbour));
        assert_eq!(rows(&data).len(), 7);
        assert!(
            rows(&data)
                .iter()
                .all(|(_, state)| *state == TabState::Idle)
        );
        // Every tab hidden: Harbour's row alone still opens the menu.
        app.settings.nav_hidden_items = NavView::ALL
            .iter()
            .map(|view| view.key().to_string())
            .collect();
        let data = app.nav_bar_view_data_on(1200.0, NavLine::Shared(View::Harbour));
        assert_eq!(rows(&data), [("Harbour", TabState::Current)]);
        assert!(data.opens_views());
    }

    /// Two panes: the row of the view the keys act on has its own mark, beside
    /// the line's list's.
    #[test]
    fn the_menu_marks_the_view_the_keys_act_on_apart() {
        let mut data = on(View::Albums);
        data.keys_elsewhere = Some(NavFocus::Tab(NavView::Queue));
        let marked: Vec<_> = rows(&data)
            .into_iter()
            .filter(|(_, state)| *state != TabState::Idle)
            .collect();
        assert_eq!(
            marked,
            [
                ("Queue", TabState::KeysElsewhere),
                ("Albums", TabState::Current)
            ]
        );
    }

    /// Settings always has its way out and an edit session its way back, also
    /// with every item hidden, when nothing else would open a menu.
    #[test]
    fn settings_and_an_edit_session_have_a_row_with_every_item_hidden() {
        let mut app = home_app();
        app.settings.nav_view_button = true;
        app.settings.nav_hidden_items = NavItem::ALL
            .iter()
            .map(|item| item.key().to_string())
            .collect();
        for (view, expected) in [
            (View::Albums, &[][..]),
            (View::Settings, &["Close Settings"][..]),
        ] {
            app.current_view = view;
            let mut data = app.nav_bar_view_data_on(1200.0, NavLine::Held);
            let labels = |data: &NavBarViewData| -> Vec<_> {
                data.view_rows().iter().map(|row| row.label).collect()
            };
            assert_eq!(labels(&data), expected, "{view:?}");
            // An open menu stands or goes with its rows.
            app.open_menu = Some(crate::app_message::OpenMenu::NavViews {
                trigger_bounds: iced::Rectangle::default(),
            });
            app.settle_open_menu();
            assert_eq!(app.open_menu.is_some(), !expected.is_empty(), "{view:?}");
            app.open_menu = None;
            data.editor_session_active = true;
            assert_eq!(labels(&data).last(), Some(&"Editing"), "{view:?}");
        }
        app.current_view = View::Settings;
        let data = app.nav_bar_view_data_on(1200.0, NavLine::Held);
        assert!(matches!(
            data.view_rows()[0].message,
            NavBarMessage::CloseSettings
        ));
    }

    /// With nothing to open the button is a label: it gives no sign of being
    /// one, under the pointer or pressed.
    #[test]
    fn with_no_rows_it_neither_lights_nor_presses_in() {
        use iced::advanced::widget::Tree;
        fn holds(tree: &Tree, tag: iced::advanced::widget::tree::Tag) -> bool {
            tree.tag == tag || tree.children.iter().any(|child| holds(child, tag))
        }
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let hover = crate::widgets::hover_overlay::HoverOverlay::new(iced::widget::Space::new());
        let hover = Tree::new::<NavBarMessage, iced::Theme, iced::Renderer>(&hover).tag;
        let mut data = on(View::Albums);
        for shown in [true, false] {
            if !shown {
                let all = NavItem::ALL
                    .into_iter()
                    .fold(NavHidden::default(), |set, item| set.with(item, true));
                data.items = NavTabOrder::default().items(&all);
            }
            let cells = line_cells(LineForm::Labels, false);
            let mut button = super::view_button(&data, cells);
            let mut tree = Tree::new(&button);
            tree.diff(&mut button);
            assert_eq!(holds(&tree, hover), shown);
        }
    }

    /// The keys are worked out for an open menu only.
    #[test]
    fn an_open_menu_shows_the_keys() {
        let mut app = home_app();
        app.settings.nav_view_button = true;
        app.current_view = View::Albums;
        let keys = |app: &crate::Nokkvi| -> Vec<_> {
            app.nav_bar_view_data_on(1200.0, NavLine::Shared(View::Albums))
                .view_rows()
                .into_iter()
                .map(|row| row.hotkey)
                .collect()
        };
        assert!(keys(&app).iter().all(Option::is_none));
        app.open_menu = Some(crate::app_message::OpenMenu::NavViews {
            trigger_bounds: iced::Rectangle::default(),
        });
        // Harbour is not one of the counted tabs: its row has its own key.
        let harbour = app
            .hotkey_config
            .get_binding(&nokkvi_data::types::hotkey_config::HotkeyAction::SwitchToHarbour)
            .display();
        let expected: Vec<_> = (1..=7)
            .map(|n: u32| Some(n.to_string()))
            .chain([Some(harbour)])
            .collect();
        assert_eq!(keys(&app), expected);
    }
}

#[cfg(test)]
mod icon_cells {
    use nokkvi_data::types::player_settings::NavDisplayMode;

    use super::{LineForm, NavFocus, NavView, TabCells, TabWidth, line_cells};

    fn cells(display: NavDisplayMode) -> TabCells {
        TabCells {
            display,
            ..line_cells(LineForm::Labels, false)
        }
    }

    /// An icon cell names its view in a tooltip: a first look could not tell
    /// Queue from Playlists by their glyphs. A word says it itself, and
    /// Harbour beside words is an icon.
    #[test]
    fn a_cell_names_itself_where_it_shows_no_word() {
        for form in [LineForm::Icons, LineForm::Bare] {
            assert!(line_cells(form, false).names_itself(), "{form:?}");
        }
        for display in [NavDisplayMode::TextOnly, NavDisplayMode::TextAndIcons] {
            let cells = cells(display);
            assert!(!cells.of(NavFocus::Tab(NavView::Queue)).names_itself());
            assert!(cells.of(NavFocus::Harbour).names_itself(), "{display:?}");
        }
    }

    /// Beside words Harbour's cell is a fixed one; among icons it is the
    /// tabs' own.
    #[test]
    fn harbours_cell_is_the_tabs_own_among_icons() {
        let icons = TabCells {
            width: TabWidth::Share,
            ..cells(NavDisplayMode::IconsOnly)
        };
        assert_eq!(icons.of(NavFocus::Harbour).width, TabWidth::Share);
        let words = TabCells {
            width: TabWidth::Share,
            ..cells(NavDisplayMode::TextAndIcons)
        };
        let harbour = words.of(NavFocus::Harbour);
        assert_eq!(harbour.width, TabWidth::Measured);
        assert_eq!(harbour.padding_x, words.icon_pad);
        assert_eq!(
            words.of(NavFocus::Tab(NavView::Songs)).width,
            TabWidth::Share
        );
    }
}
