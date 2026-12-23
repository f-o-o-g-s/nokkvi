//! Navigation Bar Component
//!
//! Waybar-style flat navigation bar with three sections:
//! - Left: Hamburger menu, library-filter trigger, navigation tabs (Queue, Albums, etc.) - flat, no 3D effect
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
/// keeps its place here; the bars draw [`ShownTabs`] with Harbour at an end
/// ([`Self::harbour_leads`]), a Navigation pane draws [`Self::items`].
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

    pub(crate) fn views(&self) -> &[NavView; 7] {
        &self.tabs
    }

    /// The tabs the bars draw: this order less the tabs `hidden` leaves out.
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

    /// The items a Navigation pane draws, in order: the tabs `hidden` leaves
    /// in, with Harbour at its place among them while its button shows.
    pub(crate) fn items(&self, hidden: &NavHidden) -> Vec<NavFocus> {
        let harbour = !hidden.hides(NavItem::Harbour);
        let mut items = Vec::with_capacity(self.tabs.len() + 1);
        for (place, view) in self.tabs.iter().enumerate() {
            if harbour && place == self.harbour {
                items.push(NavFocus::Harbour);
            }
            if !hidden.hides(NavItem::Tab(*view)) {
                items.push(NavFocus::Tab(*view));
            }
        }
        if harbour && self.harbour >= self.tabs.len() {
            items.push(NavFocus::Harbour);
        }
        items
    }

    /// Whether the bars draw the Harbour button at their start: a bar has
    /// two places for it, so it leads the bar when it leads the order (no
    /// tab that shows comes before it) and closes the bar otherwise. With
    /// no tab showing it leads only when it leads the whole order.
    pub(crate) fn harbour_leads(&self, hidden: &NavHidden) -> bool {
        let shows = |view: &NavView| !hidden.hides(NavItem::Tab(*view));
        self.harbour == 0
            || (self.tabs.iter().any(shows) && !self.tabs[..self.harbour].iter().any(shows))
    }

    /// This order with Harbour before every tab (`leads`) or after them all:
    /// its Move to Other End.
    #[must_use]
    pub(crate) fn with_harbour_leading(mut self, leads: bool) -> Self {
        self.harbour = if leads { 0 } else { self.tabs.len() };
        self
    }

    /// Where each tab the bars draw sits in this (full) order: entry `i` is
    /// the place of the `i`th tab on the strip. This is the map from a
    /// `DragStrip` index, which counts only the tabs the strip holds, to the
    /// saved order, which holds all seven.
    pub(crate) fn shown_places(&self, hidden: &NavHidden) -> Vec<usize> {
        self.tabs
            .iter()
            .enumerate()
            .filter(|(_, view)| !hidden.hides(NavItem::Tab(**view)))
            .map(|(place, _)| place)
            .collect()
    }

    /// `view` dragged to index `to` among the tabs the bars draw (a
    /// `DragStrip` drop). The shown tabs take their new order in the places
    /// shown tabs hold ([`Self::shown_places`]), so the dragged tab lands in
    /// place `shown_places()[to]`; every hidden tab keeps its own place, and
    /// showing it again puts it back where it was. With nothing hidden this
    /// is a plain move to index `to`. A hidden `view`, an index past the
    /// shown tabs or a drop in place changes nothing. Harbour, which the
    /// bars' strips do not hold, keeps as many tabs before it as it had.
    pub(crate) fn moved_shown(self, view: NavView, to: usize, hidden: &NavHidden) -> Self {
        let shown = self.shown(hidden);
        let mut shown = shown.views().to_vec();
        if to >= shown.len() || !shown.contains(&view) {
            return self;
        }
        shown.retain(|v| *v != view);
        shown.insert(to, view);
        self.with_shown_tabs(&shown, hidden)
    }

    /// `item` dragged to index `to` among the items a Navigation pane draws
    /// ([`Self::items`]; its strip holds Harbour beside the tabs). The tabs
    /// move as [`Self::moved_shown`] moves them. Harbour lands before every
    /// tab when it is dropped first and after them all when dropped last
    /// (so the bars, which have only those two places for it, agree), and
    /// otherwise right after the tab it was dropped behind. A hidden item,
    /// an index past the items or a drop in place changes nothing.
    pub(crate) fn moved_item(self, item: NavFocus, to: usize, hidden: &NavHidden) -> Self {
        let mut shown = self.items(hidden);
        if to >= shown.len() || !shown.contains(&item) {
            return self;
        }
        shown.retain(|i| *i != item);
        shown.insert(to, item);
        let tabs: Vec<NavView> = shown
            .iter()
            .filter_map(|item| match item {
                NavFocus::Tab(view) => Some(*view),
                NavFocus::Harbour => None,
            })
            .collect();
        let mut order = self.with_shown_tabs(&tabs, hidden);
        let place_of = |view: NavView| order.tabs.iter().position(|v| *v == view);
        order.harbour = match shown.iter().position(|i| *i == NavFocus::Harbour) {
            // Hidden: it keeps its place.
            None => order.harbour,
            Some(0) => 0,
            Some(at) if at + 1 == shown.len() => order.tabs.len(),
            Some(at) => match shown[at - 1] {
                NavFocus::Tab(before) => place_of(before).map_or(order.harbour, |place| place + 1),
                NavFocus::Harbour => order.harbour,
            },
        };
        order
    }

    /// This order with the tabs that show put in the order `shown` lists
    /// them, in the places shown tabs hold.
    fn with_shown_tabs(mut self, shown: &[NavView], hidden: &NavHidden) -> Self {
        for (place, view) in self.shown_places(hidden).into_iter().zip(shown) {
            self.tabs[place] = *view;
        }
        self
    }
}

/// A nav bar item the user can hide (`nav_hidden_items`): a tab, the Harbour
/// button or the library picker. The app-menu button is not one: it always
/// stays, the mouse's way to Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavItem {
    Tab(NavView),
    /// The pinned Harbour longship button.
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
            Self::Harbour => "Harbour",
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

/// The tabs the bars draw, in the order they draw them: the user's
/// [`NavTabOrder`] less the hidden tabs ([`NavTabOrder::shown`]). The number
/// keys (Number Keys Follow Tab Order) and the keyboard highlight count
/// these, so both match what is on screen. May be empty.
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

    pub(crate) fn len(&self) -> usize {
        self.len
    }
}

/// The nav item the keyboard highlights (`Nokkvi.nav_focus`): how a TV remote,
/// which has arrows and OK but no pointer or number keys, reaches the views.
/// Focus Navigation (a remote's Menu) puts it on the current view's item; the
/// arrows walk [`NavFocus::ring`], the bar's on-screen order in both layouts
/// (the shown tabs, then the pinned Harbour longship while it shows).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavFocus {
    Tab(NavView),
    Harbour,
}

impl NavFocus {
    /// The items the highlight can sit on, in on-screen order: the tabs the
    /// bars draw, then the pinned Harbour longship unless it is hidden. Empty
    /// when every tab and the Harbour button are hidden.
    pub(crate) fn ring(tabs: &ShownTabs, hidden: &NavHidden) -> Vec<Self> {
        let harbour = (!hidden.hides(NavItem::Harbour)).then_some(Self::Harbour);
        tabs.views()
            .iter()
            .copied()
            .map(Self::Tab)
            .chain(harbour)
            .collect()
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

/// Pure view data passed from root for nav bar rendering
#[derive(Debug, Clone)]
pub(crate) struct NavBarViewData {
    pub current_view: NavView,
    /// The tabs to draw, in order (`nav_tab_order` less the hidden ones);
    /// dragging a tab changes the order.
    pub tabs: ShownTabs,
    /// Whether the pinned Harbour longship button shows (`nav_hidden_items`).
    pub show_harbour: bool,
    /// Whether the library picker shows (`nav_hidden_items`; it also hides
    /// itself on a server with one library).
    pub show_library_picker: bool,
    /// Whether the app menu button sits at the bar's right end, after
    /// everything else (`nav_menu_at_end`), in place of its left end.
    pub menu_at_end: bool,
    /// Whether the Harbour button sits at the bar's left end, in the
    /// cluster before the tabs, in place of its right end: it does while it
    /// leads the order (`NavTabOrder::harbour_leads`).
    pub harbour_at_start: bool,
    /// The nav button whose right-click menu (`NavMenuEntry::for_button`)
    /// is open, and where.
    pub button_menu: Option<(NavButton, iced::Point)>,
    /// The tab whose right-click menu (Hide Tab) is open, and where.
    pub tab_menu: Option<(NavView, iced::Point)>,
    /// The keyboard-highlighted item (Focus Navigation), drawn as an inverted
    /// chip (`nav_tab::tab_look`).
    pub nav_focus: Option<NavFocus>,
    /// Whether the bar is docked along a bottom edge, so its content is above
    /// it (`Nokkvi::chrome_place`).
    pub at_bottom: bool,
    /// A playlist-edit session is active — render the contextual "Editing"
    /// pill so the editor view is reachable without disturbing the Queue tab.
    pub editor_session_active: bool,
    /// The editor view is the current destination — highlight the pill (and
    /// suppress the regular tabs' active state, since `current_view` falls back
    /// to `Queue` for the tab-less editor view).
    pub editor_active: bool,
    /// Harbour is the current destination — highlight the pinned longship
    /// button at the right edge of the bar.
    pub harbour_active: bool,
    /// The item of the view the keys act on, while the bar is a line that
    /// belongs to another pane's list (One Strip), which is then
    /// `current_view` ([`TabState::KeysElsewhere`]).
    pub keys_elsewhere: Option<NavItem>,
    /// Whether the bar is One Strip's line with one view button and a menu in
    /// place of the tabs (Single View Button).
    pub view_button: bool,
    /// The button's bounds while its menu is open.
    pub views_menu_at: Option<iced::Rectangle>,
    /// The key that opens each shown tab's view, for the open menu's rows;
    /// empty while it is shut.
    pub view_keys: Vec<(NavView, String)>,
    /// The item of the view the keys act on, on screen or not.
    pub keys_on: Option<NavItem>,
    /// Whether no nav item is the current one: the pane layout is up and no
    /// pane shows the view the keyboard is on (a layout without a main
    /// pane), so no tab is lit.
    pub no_view_shown: bool,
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
    /// Bitrate in kbps (e.g., 320, 1411)
    pub bitrate_kbps: u32,
    /// Current window width for responsive breakpoints
    pub window_width: f32,
    /// Current light mode state (for hamburger menu toggle label)
    pub is_light_mode: bool,
    /// Whether the hamburger lists Close to Tray (the tray icon is on).
    pub show_close_to_tray: bool,
    /// Whether private mode is on (the app menu shows it).
    pub private_mode: bool,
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
    /// Whether the hamburger menu is currently open (controlled state).
    pub hamburger_open: bool,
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
    SwitchView(NavView),
    /// A tab was dragged to index `to` of the new order (`DragStrip`); bubbled
    /// to root, which persists the order.
    MoveTab {
        tab: NavView,
        to: usize,
    },
    /// The Escape being pressed dropped a dragged tab back.
    TabDragCancelled,
    /// A nav item's right-click menu: hide it (a tab, the Harbour button).
    HideItem(NavItem),
    /// A nav button's right-click menu: move it to the bar's other end.
    MoveButton(NavButton),
    /// Navigate to the contextual playlist-editor view (the "Editing" pill).
    /// Carries no `NavView` — the editor has no permanent tab.
    SwitchToEditor,
    /// Navigate to the Harbour home view (the pinned longship button). Carries
    /// no `NavView` — Harbour is not a `NAV_TABS` tab.
    SwitchToHarbour,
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

/// The length a tab strip takes along a lane its tabs split with the
/// Settings / Editing cells (each `FillPortion(1)`): one share per tab it
/// holds, so every cell on the lane is the same size however many tabs show.
/// `None` for a strip with no tabs, which takes no share.
pub(crate) fn strip_portion(tabs: &ShownTabs) -> Option<Length> {
    u16::try_from(tabs.len())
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

/// Tab label font size — scales down at narrow window widths so adjacent
/// `FillPortion(1)` tab cells don't overrun each other when the metadata
/// strip lives elsewhere (`tabs_expand`). Bands are picked so the longest
/// label (`PLAYLISTS`) stays inside its per-tab share, accounting for the
/// hamburger + library + divider cluster (~120 px) and 7-tab division.
/// At very narrow widths (<500 px) some overflow is unavoidable for text
/// modes — the floor of 9 px keeps the labels legible without dipping
/// into illegibility.
///
/// Reused by the settings narrow-mode chip strip so its 6 chips scale on
/// the same curve as the top nav.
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

/// Icon size (px) inside a tab.
const TAB_ICON_SIZE: f32 = 14.0;

/// Gap (px) between a tab's icon and its label.
const TAB_ICON_GAP: f32 = 4.0;

/// A tab's horizontal padding (px, each side).
fn tab_padding_x(display_mode: NavDisplayMode) -> u16 {
    match display_mode {
        NavDisplayMode::IconsOnly => 6,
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
fn tab_content_width(label: &str, display_mode: NavDisplayMode, text_size: f32) -> f32 {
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
    tabs: &ShownTabs,
    display_mode: NavDisplayMode,
    text_size: f32,
) -> f32 {
    let hidden: f32 = NavView::ALL
        .into_iter()
        .filter(|view| !tabs.views().contains(view))
        .map(|view| tab_min_width(view, display_mode, text_size))
        .sum();
    window_width + hidden
}

/// Build tab content based on display mode (text, icon+text, icon-only).
///
/// Shared between nav tab rendering and the settings indicator.
/// `text_size` is the active label size from [`tab_text_size`] — callers
/// resolve it from `window_width` so labels shrink in lockstep with the
/// shrinking tab cells.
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
        // visually centered (with symmetric overflow at very narrow widths)
        // via the inner's `align_x(Center)`.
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

/// The pinned longship nav button's themed SVG handle, cached and rebuilt only
/// when the active theme changes (the mark recolors per theme). Keyed on
/// `theme::theme_generation()` so a theme flip re-rasterizes it exactly once —
/// rebuilding every frame would churn the handle id and force a re-raster each
/// render. `themed_boat_svg(0, false, false)` = the upright, theme-following
/// longship (no tilt/mirror, which are for the animated sprite).
pub(crate) fn harbour_icon_handle() -> iced::widget::svg::Handle {
    use std::cell::RefCell;
    thread_local! {
        static CACHE: RefCell<Option<(u64, iced::widget::svg::Handle)>> =
            const { RefCell::new(None) };
    }
    let build = || {
        iced::widget::svg::Handle::from_memory(
            crate::embedded_svg::themed_boat_svg(0.0, false, false).into_bytes(),
        )
    };
    let generation = theme::theme_generation();
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.as_ref().map(|(g, _)| *g) != Some(generation) {
            *cache = Some((generation, build()));
        }
        cache
            .as_ref()
            .map_or_else(build, |(_, handle)| handle.clone())
    })
}

/// The themed longship, `size` square, on a cell in `state`. Highlighted, the
/// boat is drawn as one silhouette in the chip's ink, as the tabs' labels are:
/// on the `fg0` chip its own `fg0` body would vanish (the dark outline is a
/// fraction of a pixel at this size).
fn harbour_glyph(size: f32, state: TabState) -> iced::widget::Svg<'static> {
    let silhouette = matches!(state, TabState::Highlighted { .. }).then(|| tab_look(state).ink);
    iced::widget::svg(harbour_icon_handle())
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_, _| iced::widget::svg::Style { color: silhouette })
}

/// The pinned Harbour button (the themed longship) shared by both nav layouts.
/// `cell` is the square size; the icon is inset within it. It looks as a tab
/// in the same `state` does; `place` is the bar it is on.
pub(crate) fn harbour_nav_button(
    state: TabState,
    place: TabPlace,
    cell: f32,
) -> Element<'static, NavBarMessage> {
    let icon_px = cell * 0.62;
    let inner = container(harbour_glyph(icon_px, state))
        .width(Length::Fixed(cell))
        .height(Length::Fixed(cell))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center);
    // The highlight is the tabs' chip: a ring alone on this small cell was
    // missed from the couch (Harbour is the start view).
    mouse_area(
        super::hover_overlay::HoverOverlay::new(tab_face(inner, state, place, icon_px))
            .border_radius(place.radius()),
    )
    .on_press(NavBarMessage::SwitchToHarbour)
    .interaction(iced::mouse::Interaction::Pointer)
    .boxed()
}

/// One of the two buttons a navigation bar carries beside its tabs, each at
/// the bar's start or its end (`nav_menu_at_end`; Harbour's place in the
/// order, `NavTabOrder::harbour_leads`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavButton {
    /// The application menu's (hamburger) button.
    Menu,
    /// The Harbour longship button.
    Harbour,
}

/// One entry of a nav item's right-click menu. An item has the same entries
/// wherever it is drawn (the top bar, the sidebar, a Navigation pane), and
/// each does what its Settings → Interface → Navigation row does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NavMenuEntry {
    /// Hide the item; Visible Tabs / Visible Buttons shows it again.
    Hide(NavItem),
    /// Move a button to the navigation's other end.
    MoveToOtherEnd(NavButton),
}

impl NavMenuEntry {
    /// A tab's menu.
    pub(crate) fn for_tab(view: NavView) -> Vec<Self> {
        vec![Self::Hide(NavItem::Tab(view))]
    }

    /// A button's menu. The app menu's button has no Hide: it always stays,
    /// the mouse's way to Settings.
    pub(crate) fn for_button(button: NavButton) -> Vec<Self> {
        match button {
            NavButton::Menu => vec![Self::MoveToOtherEnd(button)],
            NavButton::Harbour => vec![Self::MoveToOtherEnd(button), Self::Hide(NavItem::Harbour)],
        }
    }

    pub(crate) const fn icon(self) -> &'static str {
        match self {
            Self::Hide(_) => "assets/icons/eye-off.svg",
            Self::MoveToOtherEnd(_) => "assets/icons/arrow-down-up.svg",
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Hide(NavItem::Tab(_)) => "Hide Tab",
            Self::Hide(NavItem::Harbour | NavItem::Libraries) => "Hide Button",
            Self::MoveToOtherEnd(_) => "Move to Other End",
        }
    }

    /// What a pick of the entry sends.
    pub(crate) const fn message(self) -> NavBarMessage {
        match self {
            Self::Hide(item) => NavBarMessage::HideItem(item),
            Self::MoveToOtherEnd(button) => NavBarMessage::MoveButton(button),
        }
    }

    /// The entry's row in a menu, sending `message` when picked.
    pub(crate) fn row<'a, Message: Clone + 'a>(self, message: Message) -> Element<'a, Message> {
        super::context_menu::menu_button(Some(self.icon()), self.label(), message)
    }
}

/// A nav button under its right-click menu (`NavMenuEntry::for_button`;
/// both bars). `open` is the button whose menu is up and where.
pub(crate) fn button_with_menu(
    button: NavButton,
    content: Element<'static, NavBarMessage>,
    open: Option<(NavButton, iced::Point)>,
) -> Element<'static, NavBarMessage> {
    use crate::app_message::{ContextMenuId, OpenMenu};

    let position = open
        .filter(|(open_button, _)| *open_button == button)
        .map(|(_, position)| position);
    super::context_menu::context_menu(
        content,
        NavMenuEntry::for_button(button),
        |entry, _length| entry.row(entry.message()),
        position.is_some(),
        position,
        move |position| {
            NavBarMessage::SetOpenMenu(position.map(|position| OpenMenu::Context {
                id: ContextMenuId::NavButton(button),
                position,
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

/// The empty strip both bars push their tabs into: a click opens the tab, a
/// drag moves it.
pub(crate) fn tab_strip(
    axis: super::drag_strip::StripAxis,
) -> super::drag_strip::DragStrip<'static, NavView, NavBarMessage> {
    super::drag_strip::DragStrip::new(
        axis,
        NavBarMessage::SwitchView,
        |tab, to| NavBarMessage::MoveTab { tab, to },
        NavBarMessage::TabDragCancelled,
    )
}

/// A tab under its right-click menu (`NavMenuEntry::for_tab`: Hide Tab, on
/// both bars; Settings → Interface → Navigation shows it again). `open` is the
/// tab whose menu is up and where (`Nokkvi.open_menu`). The strip the tab
/// rides in acts on the left button and touch only, so a right press reaches
/// this wrapper, and its own cursor (the pointer the strip presses by) is the
/// tab's.
pub(crate) fn tab_with_menu(
    view: NavView,
    tab: Element<'static, NavBarMessage>,
    open: Option<(NavView, iced::Point)>,
) -> Element<'static, NavBarMessage> {
    use crate::app_message::{ContextMenuId, OpenMenu};

    let position = open
        .filter(|(open_view, _)| *open_view == view)
        .map(|(_, position)| position);
    super::context_menu::context_menu(
        tab,
        NavMenuEntry::for_tab(view),
        |entry, _length| entry.row(entry.message()),
        position.is_some(),
        position,
        move |position| {
            NavBarMessage::SetOpenMenu(position.map(|position| OpenMenu::Context {
                id: ContextMenuId::NavTab(view),
                position,
            }))
        },
    )
    .boxed()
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
    /// Whether a cell names itself in a tooltip under it: an icon cell on the
    /// line the toolbar shares with the tabs, where only the current view is
    /// named (and Queue's and Playlists' glyphs are alike).
    named_below: bool,
    /// Whether this cell's right-click menu is open: it hangs where the
    /// tooltip would, so the tooltip goes while it shows.
    menu_open: bool,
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
    if !cells.named_below {
        return tab;
    }
    // Under the cell, as every tooltip on the line hangs: above it would
    // leave the window.
    super::menu_chrome::menu_tooltip(
        tab,
        label,
        iced::widget::tooltip::Position::Bottom,
        cells.menu_open,
    )
}

/// Whether `view`'s right-click menu is the open one.
fn tab_menu_open(view: NavView, tab_menu: Option<(NavView, iced::Point)>) -> bool {
    tab_menu.is_some_and(|(open, _)| open == view)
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

/// `lane` with the tabs after what it holds, then the Settings indicator and
/// the editor's cell while they show.
fn with_tabs(
    mut lane: iced::widget::Row<Element<'static, NavBarMessage>>,
    data: &NavBarViewData,
    cells: TabCells,
) -> iced::widget::Row<Element<'static, NavBarMessage>> {
    let is_rounded = theme::is_rounded_mode();
    // A strip with every tab hidden stays in the row (the tree keeps its
    // shape) and takes no width.
    let strip_width = match cells.width {
        TabWidth::Share => strip_portion(&data.tabs).unwrap_or(Length::Shrink),
        TabWidth::Natural | TabWidth::Measured => Length::Shrink,
    };
    // The tabs ride in a `DragStrip`: press and drag one along the bar to
    // move it (`MoveTab`), a click (press and release) switches the view.
    let mut strip = tab_strip(super::drag_strip::StripAxis::Horizontal)
        .spacing(if is_rounded { 1.0 } else { 0.0 })
        .height(Length::Fill)
        .width(strip_width)
        .align(Alignment::Center);
    for &view in data.tabs.views() {
        let (label, icon_path) = view.tab();
        let tab_cells = TabCells {
            menu_open: tab_menu_open(view, data.tab_menu),
            ..cells
        };
        let tab = nav_tab(tab_cells, label, icon_path, data.tab_state(view), None);
        strip = strip.push(
            view,
            tab_cell(cells, tab_with_menu(view, tab, data.tab_menu)),
        );
    }
    lane = lane.push(strip.boxed());

    // The divider closing a run of pills before what follows it; a flat cell
    // brings its own rule.
    let closing_divider = || (is_rounded && cells.ruled).then(|| tab_separator(true));
    // With every tab hidden the cluster's own divider already ends the run.
    if !data.settings_open && data.tabs.len() > 0 {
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
const SETTINGS_TAB: (&str, &str) = ("Settings", "assets/icons/settings.svg");
/// The playlist editor's.
const EDITING_TAB: (&str, &str) = ("Editing", "assets/icons/pencil.svg");

/// The application menu's button (the hamburger) under its right-click menu,
/// `cell` in size.
fn app_menu_button(data: &NavBarViewData, cell: iced::Size) -> Element<'static, NavBarMessage> {
    let hamburger = super::hover_overlay::HoverOverlay::new(
        HamburgerMenu::new(
            NavBarMessage::from_menu_action,
            |open| {
                NavBarMessage::SetOpenMenu(open.then_some(crate::app_message::OpenMenu::Hamburger))
            },
            data.hamburger_open,
            data.is_light_mode,
        )
        .close_to_tray(data.show_close_to_tray)
        .private_mode(data.private_mode)
        .on_nav()
        .chassis(cell.width, cell.height),
    )
    .border_radius(theme::ui_radius_pill())
    .boxed();
    button_with_menu(NavButton::Menu, hamburger, data.button_menu)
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
    super::hover_overlay::HoverOverlay::new(super::library_filter_trigger::library_filter_trigger(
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
    ))
    .border_radius(theme::ui_radius_pill())
    .boxed()
}

/// The Harbour longship under its right-click menu, `cell` square; `None`
/// while it is not drawn (`shows`; a row drops a `None` child).
fn harbour_button(
    data: &NavBarViewData,
    shows: bool,
    place: TabPlace,
    cell: f32,
) -> Option<Element<'static, NavBarMessage>> {
    shows.then(|| {
        button_with_menu(
            NavButton::Harbour,
            harbour_nav_button(data.harbour_state(), place, cell),
            data.button_menu,
        )
    })
}

impl NavBarViewData {
    /// How `view`'s tab is drawn. No tab is the current one under Settings,
    /// the editor or Harbour (`current_view` falls back to `Queue` for a view
    /// that has none): their own cells say so.
    fn tab_state(&self, view: NavView) -> TabState {
        self.item_state(
            NavItem::Tab(view),
            NavFocus::Tab(view),
            self.is_current(view),
        )
    }

    fn is_current(&self, view: NavView) -> bool {
        !self.settings_open
            && !self.editor_active
            && !self.harbour_active
            && !self.no_view_shown
            && self.current_view == view
    }

    /// How the Harbour button is drawn. Beside the one view button, which says
    /// "Harbour" itself then, it is never the current one: the bar shows one
    /// accent line.
    fn harbour_state(&self) -> TabState {
        let current = self.harbour_active && !self.view_button;
        self.item_state(NavItem::Harbour, NavFocus::Harbour, current)
    }

    fn item_state(&self, item: NavItem, focus: NavFocus, current: bool) -> TabState {
        let highlighted = self.nav_focus == Some(focus);
        if self.keys_elsewhere == Some(item) && !current && !highlighted {
            TabState::KeysElsewhere
        } else {
            TabState::new(current, highlighted)
        }
    }

    /// Whether the library trigger draws anything.
    fn library_shows(&self) -> bool {
        self.line_shape().library_shows()
    }

    /// What of the bar a line's form is planned by.
    pub(crate) fn line_shape(&self) -> LineShape {
        LineShape {
            tabs: self.tabs,
            at_bottom: self.at_bottom,
            show_harbour: self.show_harbour,
            harbour_at_start: self.harbour_at_start,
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
    pub tabs: ShownTabs,
    pub at_bottom: bool,
    pub show_harbour: bool,
    pub harbour_at_start: bool,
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
        named_below: matches!(form, LineForm::Icons | LineForm::Bare),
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
    /// `None` is Harbour's, the themed longship.
    icon: Option<&'static str>,
    state: TabState,
}

impl ViewButtonFace {
    fn of(item: NavItem, state: TabState) -> Self {
        match item {
            NavItem::Tab(view) => Self::named(view.tab(), state),
            NavItem::Harbour | NavItem::Libraries => Self {
                label: NavItem::Harbour.label(),
                icon: None,
                state,
            },
        }
    }

    fn named((label, icon): (&'static str, &'static str), state: TabState) -> Self {
        Self {
            label,
            icon: Some(icon),
            state,
        }
    }
}

impl NavBarViewData {
    /// What the view button says: the line's own view, which the tools beside
    /// it belong to. While the keyboard highlight is on a tab it shows that
    /// tab, so the arrows leaf through the names in place, and so it does for
    /// Harbour where a narrow line dropped its button (`harbour_drawn`).
    fn view_button_face(&self, harbour_drawn: bool) -> ViewButtonFace {
        match self.nav_focus {
            Some(NavFocus::Tab(view)) => {
                let current = self.is_current(view);
                return ViewButtonFace::of(NavItem::Tab(view), TabState::Highlighted { current });
            }
            Some(NavFocus::Harbour) if !harbour_drawn => {
                let current = self.harbour_active;
                return ViewButtonFace::of(NavItem::Harbour, TabState::Highlighted { current });
            }
            Some(NavFocus::Harbour) | None => {}
        }
        if self.settings_open {
            ViewButtonFace::named(SETTINGS_TAB, TabState::Current)
        } else if self.editor_active {
            ViewButtonFace::named(EDITING_TAB, TabState::Current)
        } else if self.harbour_active {
            ViewButtonFace::of(NavItem::Harbour, TabState::Current)
        } else if self.no_view_shown {
            // Nothing on screen is the current view: the one the keys are on,
            // unmarked.
            let on = self.keys_on.unwrap_or(NavItem::Tab(self.current_view));
            ViewButtonFace::of(on, TabState::Idle)
        } else {
            ViewButtonFace::of(NavItem::Tab(self.current_view), TabState::Current)
        }
    }

    /// Whether the view button is drawn with a menu to open: what an open one
    /// stands by (`Nokkvi::settle_open_menu`).
    pub(crate) fn opens_views(&self) -> bool {
        self.view_button && !self.view_rows().is_empty()
    }

    /// The rows of the view button's menu: the way out of Settings while it
    /// is open, the shown tabs in their order, and the playlist editor during
    /// an edit. Each sends what its cell on the line of tabs sends.
    fn view_rows(&self) -> Vec<ViewRow<NavBarMessage>> {
        let close = self.settings_open.then_some(ViewRow {
            message: NavBarMessage::CloseSettings,
            icon: "assets/icons/x.svg",
            label: "Close Settings",
            hotkey: None,
            state: TabState::Idle,
        });
        let tabs = self.tabs.views().iter().map(|&view| {
            let (label, icon) = view.tab();
            let current = self.is_current(view);
            ViewRow {
                message: NavBarMessage::SwitchView(view),
                icon,
                label,
                hotkey: self
                    .view_keys
                    .iter()
                    .find(|(of, _)| *of == view)
                    .map(|(_, key)| key.clone()),
                state: if self.keys_elsewhere == Some(NavItem::Tab(view)) && !current {
                    TabState::KeysElsewhere
                } else {
                    TabState::current(current)
                },
            }
        });
        let editing = self.editor_session_active.then_some(ViewRow {
            message: NavBarMessage::SwitchToEditor,
            icon: EDITING_TAB.1,
            label: EDITING_TAB.0,
            hotkey: None,
            state: TabState::current(self.editor_active),
        });
        close.into_iter().chain(tabs).chain(editing).collect()
    }
}

/// The one button that stands for the tabs (Single View Button): what
/// [`NavBarViewData::view_button_face`] says and an arrow, over the menu of
/// the views. The icon and the name start at the left and the arrow keeps the
/// right end, so neither moves with the name. With no rows to open it is a
/// plain label: no arrow, no hover, no press.
fn view_button(
    data: &NavBarViewData,
    cells: TabCells,
    buttons: LineButtons,
) -> Element<'static, NavBarMessage> {
    let ViewButtonFace { label, icon, state } = data.view_button_face(buttons.harbour);
    let rows = data.view_rows();
    let opens = !rows.is_empty();
    let ink = tab_look(state).ink;
    let gap = |width| Space::new().width(Length::Fixed(width)).boxed();

    let (shows_icon, shows_name) = match cells.display {
        NavDisplayMode::IconsOnly => (true, false),
        NavDisplayMode::TextOnly => (false, true),
        NavDisplayMode::TextAndIcons => (true, true),
    };
    let glyph = shows_icon.then(|| match icon {
        Some(path) => colored_icon(path, TAB_ICON_SIZE, ink).boxed(),
        None => harbour_glyph(TAB_ICON_SIZE, state).boxed(),
    });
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
    let trigger = if cells.named_below {
        super::menu_chrome::menu_tooltip(
            trigger,
            label,
            iced::widget::tooltip::Position::Bottom,
            data.views_menu_at.is_some(),
        )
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
    shape.tabs.views().hash(&mut hasher);
    (
        shape.at_bottom,
        shape.show_harbour,
        shape.harbour_at_start,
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
            LineButtons::of(shape),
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
        } else if self.harbour_active {
            NavItem::Harbour.label()
        } else if self.no_view_shown {
            ""
        } else {
            self.current_view.tab().0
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

/// Which of the navigation's own buttons beside the tabs a line draws: the
/// library picker and Harbour. A line too narrow for the tools' least room
/// leaves out the picker, then Harbour (`NavLineParts::new`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LineButtons {
    library: bool,
    harbour: bool,
}

impl LineButtons {
    /// Every button `shape` shows.
    fn of(shape: &LineShape) -> Self {
        Self {
            library: shape.library_shows(),
            harbour: shape.show_harbour,
        }
    }

    /// Whether anything follows the tools, closed off from them by a 1 px
    /// rule: the picker, Harbour at the end, the app menu kept at the end.
    fn tail_shows(self, shape: &LineShape) -> bool {
        self.library || (self.harbour && !shape.harbour_at_start) || shape.menu_at_end
    }
}

/// The navigation's share of the line it has in common with a list's toolbar
/// (One Strip): what goes before the tools and what goes after them.
pub(crate) struct NavLineParts {
    /// The app menu and the tabs (Harbour before them while it leads), and
    /// the name slot in the icon form.
    lead: Element<'static, NavBarMessage>,
    /// The library picker and Harbour (the app menu last while it is kept at
    /// the end).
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
    buttons: LineButtons,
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
    /// leaves, then Harbour, and then the tabs are clipped. The app menu stays
    /// at every width.
    ///
    /// [`line_tools_least`]: super::view_header::line_tools_least
    pub(crate) fn new(data: &NavBarViewData, form: LineForm, line: f32) -> Self {
        let cells = line_cells(form, data.at_bottom);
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
        let widths = |buttons| nav_line_widths(&shape, now, buttons, cells, cell, edge);
        let mut buttons = LineButtons::of(&shape);
        let short = |buttons| {
            let LineWidths { lead, tail } = widths(buttons);
            line - lead - name - tail < least
        };
        if short(buttons) {
            buttons.library = false;
            if short(buttons) {
                buttons.harbour = false;
            }
        }
        let LineWidths { lead, tail } = widths(buttons);
        // The tabs are clipped last, at the tools' least room; the app menu
        // never is.
        let menu_first = if data.menu_at_end { 0.0 } else { cell };
        let lead_room = (line - tail - least).max(edge + menu_first);
        let clipped_to = (lead + name > lead_room).then_some(lead_room);
        Self {
            cells,
            cell,
            edge,
            buttons,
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
            buttons,
            name,
            clipped_to,
            ..
        } = plan;
        // The library picker is one of the tools here, in their sizes.
        let room = ToolbarRoom::line(0.0, cell);

        let menu = app_menu_button(data, iced::Size::new(cell, cell));
        let harbour = harbour_button(data, buttons.harbour, cells.place, cell);
        let (start_menu, end_menu) = if data.menu_at_end {
            (None, Some(menu))
        } else {
            (Some(menu), None)
        };
        let (start_harbour, end_harbour) = if data.harbour_at_start {
            (harbour, None)
        } else {
            (None, harbour)
        };

        let lane = row![
            iced::widget::Row::<Element<'static, NavBarMessage>>::new()
                .extend(start_menu)
                .extend(start_harbour)
                .height(Length::Fill)
                .align_y(Alignment::Center)
                .boxed()
        ];
        let lead_row = if data.view_button {
            lane.push(tab_cell(cells, view_button(data, cells, buttons)))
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

        let library = buttons.library.then(|| {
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
                super::hover_overlay::HoverOverlay::new(trigger)
                    .border_radius(theme::ui_radius_pill())
                    .boxed()
            })
        });
        let tail_row = iced::widget::Row::<Element<'static, NavBarMessage>>::new()
            .extend(
                buttons
                    .tail_shows(&data.line_shape())
                    .then(|| cell_divider(room)),
            )
            .extend(library.flatten())
            .extend(end_harbour)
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
    /// The app menu, Harbour and the tabs before the tools.
    lead: f32,
    /// The rule, the picker, Harbour and the app menu after them.
    tail: f32,
}

/// The widths of both [`NavLineParts`] but the name slot, with `buttons`
/// drawn, from the same numbers they are built with (a test lays them out and
/// compares). With no `now` they are what the form is planned by: no
/// Settings or Editing cell, and the library picker at its widest.
fn nav_line_widths(
    shape: &LineShape,
    now: Option<LineNow>,
    buttons: LineButtons,
    cells: TabCells,
    cell: f32,
    edge: f32,
) -> LineWidths {
    let gaps = if theme::is_rounded_mode() {
        2.0 * NAV_TRAY_GAP
    } else {
        0.0
    };
    let tab = |label: &str| {
        tab_content_width(label, cells.display, cells.text_size)
            + 2.0 * f32::from(cells.padding_x)
            + gaps
    };
    let tabs: f32 = shape
        .tabs
        .views()
        .iter()
        .map(|view| tab(view.tab().0))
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
        shape.tabs.len().saturating_sub(1) as f32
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
    .map(|(_, label)| tab(label))
    .sum::<f32>();
    let library = if buttons.library {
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
    let harbour = if buttons.harbour { cell } else { 0.0 };
    let (lead_harbour, tail_harbour) = if shape.harbour_at_start {
        (harbour, 0.0)
    } else {
        (0.0, harbour)
    };
    let (lead_menu, tail_menu) = if shape.menu_at_end {
        (0.0, cell)
    } else {
        (cell, 0.0)
    };
    LineWidths {
        lead: edge + lead_menu + lead_harbour + tabs + between + indicators,
        tail: f32::from(u8::from(buttons.tail_shows(shape)))
            + library
            + tail_harbour
            + tail_menu
            + edge,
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
/// - Right: Audio format info + the pinned Harbour longship button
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
    let show_nav_metadata = {
        use nokkvi_data::types::player_settings::TrackInfoDisplay;
        theme::track_info_display() == TrackInfoDisplay::TopBar
    };
    let tabs_expand = !show_nav_metadata;
    // Resolved once per render and forwarded into every tab; pinning a
    // single size per pass keeps every cell's label in lockstep so they
    // shrink together (no jagged staircase across the strip). Cells that
    // split the lane are wider with fewer tabs, so their labels shrink
    // later; tabs at their natural width beside the metadata keep the
    // seven-tab sizes, which the metadata breakpoints below count on.
    let text_size = if tabs_expand {
        let cells = data.tabs.len()
            + usize::from(data.settings_open)
            + usize::from(data.editor_session_active);
        nav_tab_text_size(window_width, cells)
    } else {
        tab_text_size(window_width)
    };

    let place = TabPlace::TopBar {
        at_bottom: data.at_bottom,
    };
    let cells = TabCells {
        width: if tabs_expand {
            TabWidth::Share
        } else {
            TabWidth::Natural
        },
        display: theme::nav_display_mode(),
        text_size,
        padding_x: tab_padding_x(theme::nav_display_mode()),
        ruled: true,
        place,
        named_below: false,
        menu_open: false,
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
    let hamburger = app_menu_button(&data, iced::Size::new(NAV_PILL_HEIGHT, cluster_pill_h));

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

    // The Harbour longship: at the bar's right end, where the Fill in
    // `left_section` (or the center track-info) pushes it, or in the
    // cluster at the left end (`harbour_at_start`).
    let harbour_button = harbour_button(&data, data.show_harbour, place, cluster_pill_h);

    // Each of the two buttons sits at one end of the bar. At the left end
    // they lead the cluster (the app menu outermost); at the right end they
    // close the bar (the app menu outermost there too).
    let (start_menu, end_menu) = if data.menu_at_end {
        (None, Some(hamburger))
    } else {
        (Some(hamburger), None)
    };
    let (start_harbour, end_harbour) = if data.harbour_at_start {
        (harbour_button, None)
    } else {
        (None, harbour_button)
    };
    // The cluster's divider closes it off from the tabs; with nothing in
    // the cluster there is nothing to close off.
    let cluster_has_items = start_menu.is_some() || start_harbour.is_some() || data.library_shows();
    let cluster = iced::widget::Row::<Element<'static, NavBarMessage>>::new()
        .extend(start_menu)
        .extend(start_harbour)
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
    let metadata_width = metadata_breakpoint_width(
        data.window_width,
        &data.tabs,
        theme::nav_display_mode(),
        text_size,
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
    // Format Info (independent of metadata — stays visible at narrow widths)
    // -------------------------------------------------------------------------
    let format_section: Element<'static, NavBarMessage> =
        if is_playing && show_nav_metadata && theme::strip_show_format_info() {
            let format_split = super::format_info::format_audio_info_split(
                &data.format_suffix,
                data.sample_rate_khz,
                data.bitrate_kbps,
            );
            if let Some((left, right)) = format_split {
                let combined = match right {
                    Some(r) => format!("{left} · {r}"),
                    None => left,
                };
                let fmt_sep = info_separator;
                let mut fmt_row = row![
                    fmt_sep(),
                    text(combined)
                        .size(10.0)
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
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .height(Length::Fill)
                    .padding(iced::Padding {
                        top: 0.0,
                        right: 6.0,
                        bottom: 0.0,
                        left: 0.0,
                    })
                    .boxed()
            } else {
                Space::new().width(Length::Shrink).boxed()
            }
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
        // Right end: the Harbour longship, then the app menu, each unless
        // it sits at the left end.
        .extend(end_harbour)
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
        BREAKPOINT_SHOW_ALBUM, NavFocus, NavHidden, NavItem, NavTabOrder, NavView, ShownTabs,
        metadata_breakpoint_width, nav_tab_text_size, seven_cell_width, strip_portion,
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
        assert_eq!(strip_portion(&shown), None);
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
        let moved = order.moved_shown(Playlists, 0, &hidden);
        assert_eq!(
            moved.views(),
            &[Queue, Playlists, Albums, Songs, Artists, Genres, Radios]
        );
        assert_eq!(
            moved.shown(&hidden).views(),
            [Playlists, Albums, Artists, Genres]
        );

        // Albums dragged to the end of the strip.
        let moved = order.moved_shown(Albums, 3, &hidden);
        assert_eq!(
            moved.views(),
            &[Queue, Artists, Genres, Songs, Playlists, Albums, Radios]
        );

        // Artists dragged one place on, past the hidden Songs.
        let moved = order.moved_shown(Artists, 2, &hidden);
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
    fn a_drop_in_a_pane_moves_harbour_like_a_tab() {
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

        // First in the pane: before the hidden Queue too, so the bars, which
        // have two places for it, draw it at their start.
        let front = order.moved_item(H, 0, &hidden);
        assert_eq!(front.items(&none).first(), Some(&H));
        assert!(front.harbour_leads(&hidden) && front.harbour_leads(&none));
        // Last in the pane: after the hidden Radios too.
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

    /// Every drop in a pane, under every way of hiding its items: the pane
    /// shows the dragged item at the index it was dropped on with the others
    /// in their order, no hidden tab moves, and the order still holds every
    /// tab once.
    #[test]
    fn every_pane_drop_lands_where_the_pane_shows_it() {
        let order = NavTabOrder::from_keys(&keys(&["radio", "harbour", "songs", "queue"]));
        for mask in 0u16..256 {
            let mut hidden = NavHidden::default();
            for (bit, view) in NavView::ALL.into_iter().enumerate() {
                hidden = hidden.with(NavItem::Tab(view), mask & (1 << bit) != 0);
            }
            hidden = hidden.with(NavItem::Harbour, mask & 128 != 0);
            let shown = order.items(&hidden);
            for item in shown.clone() {
                for to in 0..shown.len() {
                    let moved = order.moved_item(item, to, &hidden);
                    let mut expected = shown.clone();
                    expected.retain(|i| *i != item);
                    expected.insert(to, item);
                    assert_eq!(
                        moved.items(&hidden),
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

    #[test]
    fn the_bars_draw_harbour_at_their_start_when_it_leads_the_order() {
        let none = NavHidden::default();
        assert!(!NavTabOrder::default().harbour_leads(&none));
        assert!(NavTabOrder::from_keys(&keys(&["harbour"])).harbour_leads(&none));
        // Behind a tab it closes the bar, unless that tab is hidden.
        let second = NavTabOrder::from_keys(&keys(&["queue", "harbour"]));
        assert!(!second.harbour_leads(&none));
        assert!(second.harbour_leads(&hiding_tabs(&[Queue])));
        // With no tab showing it leads only when it leads the whole order.
        let all = hiding_tabs(&NavView::ALL);
        assert!(!NavTabOrder::default().harbour_leads(&all));
        assert!(!second.harbour_leads(&all));
        assert!(NavTabOrder::from_keys(&keys(&["harbour"])).harbour_leads(&all));
        // Move to Other End.
        assert!(second.with_harbour_leading(true).harbour_leads(&none));
        assert_eq!(
            second.with_harbour_leading(false).items(&none).last(),
            Some(&H)
        );
    }

    #[test]
    fn a_bars_tab_drop_keeps_as_many_tabs_before_harbour() {
        let none = NavHidden::default();
        let order = NavTabOrder::from_keys(&keys(&["queue", "harbour"]));
        let moved = order.moved_shown(Radios, 0, &none);
        assert_eq!(
            tabs_and_harbour(&moved.items(&none))[..3],
            ["radio", "harbour", "queue"]
        );
    }

    /// Every drop, under every way of hiding tabs: the strip shows the
    /// dragged tab at the index it was dropped on, at the full-order place
    /// that index names; the other shown tabs keep their order; no hidden
    /// tab moves; and the order still holds every tab once.
    #[test]
    fn every_drop_lands_where_the_strip_shows_it() {
        let order = NavTabOrder::from_keys(&keys(&["radio", "songs", "queue"]));
        for mask in 0u8..128 {
            let hidden_views: Vec<NavView> = NavView::ALL
                .into_iter()
                .enumerate()
                .filter(|(bit, _)| mask & (1 << bit) != 0)
                .map(|(_, view)| view)
                .collect();
            let hidden = hiding_tabs(&hidden_views);
            let shown = order.shown(&hidden);
            for &view in shown.views() {
                for to in 0..shown.len() {
                    let moved = order.moved_shown(view, to, &hidden);
                    let after = moved.shown(&hidden);
                    let case = format!("{view:?} to {to}, hidden {hidden_views:?}");

                    assert_eq!(after.views()[to], view, "{case}");
                    let place = order.shown_places(&hidden)[to];
                    assert_eq!(moved.views()[place], view, "{case}");

                    let rest = |tabs: &ShownTabs| -> Vec<NavView> {
                        tabs.views()
                            .iter()
                            .copied()
                            .filter(|v| *v != view)
                            .collect()
                    };
                    assert_eq!(rest(&after), rest(&shown), "{case}");

                    for (place, tab) in order.views().iter().enumerate() {
                        if hidden.hides(NavItem::Tab(*tab)) {
                            assert_eq!(moved.views()[place], *tab, "{case}");
                        }
                    }
                    for tab in NavView::ALL {
                        assert_eq!(
                            moved.views().iter().filter(|v| **v == tab).count(),
                            1,
                            "{case}"
                        );
                    }
                }
            }
        }
    }

    /// With every tab on the strip a drop is what it always was: the tab
    /// taken out and put back at the index, and nothing for an index past
    /// the tabs.
    #[test]
    fn with_nothing_hidden_a_drop_is_the_plain_move() {
        let order = NavTabOrder::from_keys(&keys(&["genres", "queue"]));
        for view in NavView::ALL {
            for to in 0..9 {
                let mut plain = order.views().to_vec();
                if to < plain.len() {
                    plain.retain(|v| *v != view);
                    plain.insert(to, view);
                }
                assert_eq!(
                    order.moved_shown(view, to, &NavHidden::default()).views(),
                    plain.as_slice(),
                    "{view:?} to {to}"
                );
            }
        }
    }

    #[test]
    fn a_hidden_tab_or_an_index_past_the_strip_moves_nothing() {
        let order = NavTabOrder::default();
        let hidden = hidden_around();
        // Four tabs show: index 4 is past them, though the order holds seven.
        assert_eq!(order.moved_shown(Albums, 4, &hidden), order);
        assert_eq!(order.moved_shown(Albums, 6, &hidden), order);
        // A hidden tab is not on the strip.
        assert_eq!(order.moved_shown(Songs, 0, &hidden), order);
        // A drop where the tab already is.
        assert_eq!(order.moved_shown(Artists, 1, &hidden), order);
        let none = hiding_tabs(&NavView::ALL);
        assert_eq!(order.moved_shown(Albums, 0, &none), order);
    }

    #[test]
    fn showing_a_tab_again_puts_it_back_where_it_was() {
        let order = NavTabOrder::default();
        let hidden = hiding_tabs(&[Artists]);
        let moved = order
            .moved_shown(Radios, 0, &hidden)
            .moved_shown(Queue, 5, &hidden);
        // Artists is still third.
        assert_eq!(moved.views()[2], Artists);
        assert_eq!(
            moved.shown(&NavHidden::default()).views(),
            moved.views().as_slice()
        );
    }

    fn ring(order: &NavTabOrder, hidden: &NavHidden) -> Vec<NavFocus> {
        NavFocus::ring(&order.shown(hidden), hidden)
    }

    #[test]
    fn the_highlight_ring_is_the_shown_tabs_then_harbour() {
        let order = NavTabOrder::default().moved_shown(Radios, 0, &NavHidden::default());
        let all: Vec<NavFocus> = order
            .views()
            .iter()
            .copied()
            .map(NavFocus::Tab)
            .chain([NavFocus::Harbour])
            .collect();
        assert_eq!(ring(&order, &NavHidden::default()), all);
        // The library picker is no stop on the ring, shown or hidden.
        assert_eq!(ring(&order, &hiding(&[NavItem::Libraries])), all);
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
        let order = NavTabOrder::default().moved_shown(Songs, 0, &NavHidden::default());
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
        // No tab on screen: the Harbour button.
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

    #[test]
    fn the_strip_takes_one_share_of_the_lane_per_shown_tab() {
        use iced::Length;
        let order = NavTabOrder::default();
        assert_eq!(
            strip_portion(&order.shown(&NavHidden::default())),
            Some(Length::FillPortion(7))
        );
        assert_eq!(
            strip_portion(&order.shown(&hiding_tabs(&[Queue, Genres, Radios]))),
            Some(Length::FillPortion(4))
        );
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
        let all = order.shown(&NavHidden::default());
        let four = order.shown(&hiding_tabs(&[Queue, Genres, Radios]));
        let none = order.shown(&hiding_tabs(&NavView::ALL));
        for mode in [
            NavDisplayMode::TextOnly,
            NavDisplayMode::TextAndIcons,
            NavDisplayMode::IconsOnly,
        ] {
            for width in [500.0_f32, 760.0, 1000.0] {
                let size = tab_text_size(width);
                let at = |tabs: &ShownTabs| metadata_breakpoint_width(width, tabs, mode, size);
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
        LineButtons, LineForm, NavBarMessage, NavBarViewData, NavFocus, NavItem, NavView, TabState,
        ViewButtonFace, line_cells, line_names,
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
        assert_eq!(says(albums.view_button_face(true)), ("Albums", current));
        assert_eq!(
            says(on(View::Harbour).view_button_face(true)),
            ("Harbour", current)
        );
        let mut data = albums.clone();
        data.settings_open = true;
        assert_eq!(says(data.view_button_face(true)), ("Settings", current));
        let mut data = albums.clone();
        data.editor_active = true;
        assert_eq!(says(data.view_button_face(true)), ("Editing", current));
        // An open menu changes nothing: the bar keeps its one line.
        let mut data = albums;
        data.views_menu_at = Some(iced::Rectangle::default());
        assert_eq!(says(data.view_button_face(true)), ("Albums", current));
    }

    /// Panes up and none of them the current view's: the button names the view
    /// the keys are on, unmarked, and never the Queue it falls back to.
    #[test]
    fn with_no_view_shown_it_names_the_keyboards_unmarked() {
        let mut data = on(View::Harbour);
        data.harbour_active = false;
        data.no_view_shown = true;
        assert_eq!(
            says(data.view_button_face(true)),
            ("Harbour", TabState::Idle)
        );
        data.keys_on = Some(NavItem::Tab(NavView::Songs));
        assert_eq!(says(data.view_button_face(true)), ("Songs", TabState::Idle));
    }

    /// The highlight leafs through the names in place. Harbour has its own
    /// button to highlight, unless a narrow line dropped it.
    #[test]
    fn the_keyboard_highlight_shows_in_the_button() {
        let mut data = on(View::Albums);
        let chip = |current| TabState::Highlighted { current };
        data.nav_focus = Some(NavFocus::Tab(NavView::Songs));
        assert_eq!(says(data.view_button_face(true)), ("Songs", chip(false)));
        data.nav_focus = Some(NavFocus::Tab(NavView::Albums));
        assert_eq!(says(data.view_button_face(true)), ("Albums", chip(true)));
        data.nav_focus = Some(NavFocus::Harbour);
        assert_eq!(
            says(data.view_button_face(true)),
            ("Albums", TabState::Current)
        );
        assert_eq!(data.harbour_state(), chip(false));
        assert_eq!(says(data.view_button_face(false)), ("Harbour", chip(false)));
        // Escape: the line's own view is back.
        data.nav_focus = None;
        assert_eq!(
            says(data.view_button_face(true)),
            ("Albums", TabState::Current)
        );
    }

    /// Harbour current: the view button says so with the bar's one accent
    /// line. With tabs the longship has it.
    #[test]
    fn the_bar_shows_one_accent_line() {
        let mut data = on(View::Harbour);
        assert_eq!(data.harbour_state(), TabState::Idle);
        assert_eq!(data.view_button_face(true).state, TabState::Current);
        data.view_button = false;
        assert_eq!(data.harbour_state(), TabState::Current);
        // The keys in a pane showing Harbour, the line another list's.
        let mut data = on(View::Albums);
        data.keys_elsewhere = Some(NavItem::Harbour);
        assert_eq!(data.harbour_state(), TabState::KeysElsewhere);
        assert_eq!(data.view_button_face(true).state, TabState::Current);
    }

    /// Every name the button can show is one its fixed width is measured for.
    #[test]
    fn every_name_it_shows_is_in_its_width() {
        let names: Vec<_> = line_names().collect();
        for view in View::ALL {
            let mut data = on(*view);
            data.settings_open = *view == View::Settings;
            data.editor_active = *view == View::PlaylistEditor;
            let label = data.view_button_face(true).label;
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
            ]
        );
        assert!(matches!(
            data.view_rows()[0].message,
            NavBarMessage::SwitchView(NavView::Radios)
        ));
        // A hidden tab's view is named on the button and marks no row.
        app.current_view = View::Genres;
        let data = app.nav_bar_view_data_on(1200.0, NavLine::Shared(View::Genres));
        assert_eq!(
            says(data.view_button_face(true)),
            ("Genres", TabState::Current)
        );
        assert!(rows(&data).iter().all(|(_, state)| *state == idle));
    }

    /// Two panes: the row of the view the keys act on has its own mark, beside
    /// the line's list's.
    #[test]
    fn the_menu_marks_the_view_the_keys_act_on_apart() {
        let mut data = on(View::Albums);
        data.keys_elsewhere = Some(NavItem::Tab(NavView::Queue));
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
    /// with every tab hidden, when nothing else would open a menu.
    #[test]
    fn settings_and_an_edit_session_have_a_row_with_every_tab_hidden() {
        let mut app = home_app();
        app.settings.nav_view_button = true;
        app.settings.nav_hidden_items = NavView::ALL
            .iter()
            .map(|view| view.key().to_string())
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
                data.tabs.len = 0;
            }
            let cells = line_cells(LineForm::Labels, false);
            let buttons = LineButtons::of(&data.line_shape());
            let mut button = super::view_button(&data, cells, buttons);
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
        let expected: Vec<_> = (1..=7).map(|n: u32| Some(n.to_string())).collect();
        assert_eq!(keys(&app), expected);
    }
}

#[cfg(test)]
mod line_tips {
    use super::{LineForm, NavView, line_cells, tab_menu_open};
    use crate::widgets::menu_chrome::tip_shows;

    /// An icon cell on the line names its view under it: only the current
    /// view's name is in the name slot, and a first look could not tell Queue
    /// from Playlists by their glyphs. Labelled cells say it themselves.
    #[test]
    fn only_the_lines_icon_cells_name_themselves() {
        for (form, named) in [
            (LineForm::Labels, false),
            (LineForm::Icons, true),
            (LineForm::Bare, true),
        ] {
            assert_eq!(line_cells(form, false).named_below, named, "{form:?}");
        }
    }

    /// A tab's right-click menu hangs where its tooltip would: the tooltip
    /// showed under the menu. The other tabs keep theirs.
    #[test]
    fn a_tab_with_its_menu_open_names_nothing_under_it() {
        let below = iced::widget::tooltip::Position::Bottom;
        let open = Some((NavView::Playlists, iced::Point::new(135.0, 18.0)));
        assert!(line_cells(LineForm::Icons, false).named_below);
        assert!(tip_shows(below, tab_menu_open(NavView::Playlists, None)));
        assert!(!tip_shows(below, tab_menu_open(NavView::Playlists, open)));
        assert!(tip_shows(below, tab_menu_open(NavView::Songs, open)));
    }
}
