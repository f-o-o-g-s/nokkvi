//! Navigation Bar Component
//!
//! Waybar-style flat navigation bar with three sections:
//! - Left: Hamburger menu, library-filter trigger, navigation tabs (Queue, Albums, etc.) - flat, no 3D effect
//! - Center: Track info text
//! - Right: Audio format info

use iced::{
    Alignment, Background, Border, Element, Length, Widget as _,
    font::Weight,
    widget::{Space, column, container, mouse_area, row, text, text::Wrapping},
};
use nokkvi_data::types::{hotkey_config::HotkeyAction, player_settings::NavDisplayMode};

use crate::{
    theme,
    widgets::hamburger_menu::{HamburgerMenu, MenuAction},
};

// ============================================================================
// Types & Responsive Breakpoints
// ============================================================================

// Responsive breakpoints — metadata fields collapse progressively (album → artist → title)
const BREAKPOINT_SHOW_ALBUM: f32 = 900.0;
const BREAKPOINT_SHOW_ARTIST: f32 = 750.0;
const BREAKPOINT_SHOW_TITLE: f32 = 600.0;

/// Navigation view options (mirrors app::View)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

/// The order the nav tabs show in, both bars: the user's, set by dragging a
/// tab (`nav_tab_order`), always a permutation of [`NavView::ALL`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NavTabOrder([NavView; NavView::ALL.len()]);

impl Default for NavTabOrder {
    fn default() -> Self {
        Self(NavView::ALL)
    }
}

impl NavTabOrder {
    /// Read a persisted order: known keys in their order (a repeat counts
    /// once), then any tab the list misses in the built-in order, so a hand
    /// edit or a tab added in a later version never hides a tab.
    pub(crate) fn from_keys(keys: &[String]) -> Self {
        let mut order = Self::default().0;
        let mut placed = 0;
        let listed = keys.iter().filter_map(|key| NavView::from_key(key));
        for view in listed.chain(NavView::ALL) {
            if !order[..placed].contains(&view) {
                order[placed] = view;
                placed += 1;
            }
        }
        Self(order)
    }

    /// The keys to persist.
    pub(crate) fn keys(&self) -> Vec<String> {
        self.0.iter().map(|view| view.key().to_string()).collect()
    }

    pub(crate) fn views(&self) -> &[NavView; 7] {
        &self.0
    }

    /// `view` moved to index `to` of the new order (a `DragStrip` drop). An
    /// out-of-range index changes nothing.
    pub(crate) fn moved(self, view: NavView, to: usize) -> Self {
        if to >= self.0.len() {
            return self;
        }
        let mut views = self.0.to_vec();
        views.retain(|v| *v != view);
        views.insert(to, view);
        let mut order = self.0;
        order.copy_from_slice(&views);
        Self(order)
    }
}

/// The nav item the keyboard highlights (`Nokkvi.nav_focus`): how a TV remote,
/// which has arrows and OK but no pointer or number keys, reaches the views.
/// Focus Navigation (a remote's Menu) puts it on the current view's item; the
/// arrows walk [`NavFocus::order`], the bar's on-screen order in both layouts
/// (the tabs in the user's [`NavTabOrder`], then the pinned Harbour longship).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NavFocus {
    Tab(NavView),
    Harbour,
}

impl NavFocus {
    /// The bar's items in on-screen order: the tabs as `tabs` orders them,
    /// then the pinned Harbour longship.
    pub(crate) fn order(tabs: &NavTabOrder) -> [Self; 8] {
        let mut order = [Self::Harbour; 8];
        for (slot, view) in order.iter_mut().zip(tabs.views()) {
            *slot = Self::Tab(*view);
        }
        order
    }

    /// The neighbouring item, stopping at either end (the bar doesn't wrap).
    pub(crate) fn step(self, forward: bool, tabs: &NavTabOrder) -> Self {
        let order = Self::order(tabs);
        let i = order.iter().position(|f| *f == self).unwrap_or(0);
        let next = if forward {
            (i + 1).min(order.len() - 1)
        } else {
            i.saturating_sub(1)
        };
        order[next]
    }
}

/// A nav tab's fill and ink: the keyboard highlight, the current view, or
/// idle (`idle_fill` / `idle_ink` differ by bar and mode). The highlight
/// inverts the theme's text pair (`fg0` fill, `bg0_hard` ink), the chip a TV
/// app focuses: it has to read from across a room, and on the current tab,
/// already filled, a ring alone was missed (2026-10-20, Plasma Bigscreen).
/// `fg0` on `bg0_hard` is every theme's body-text pair, so the label stays
/// legible.
pub(crate) fn nav_tab_colors(
    is_active: bool,
    is_focused: bool,
    idle_fill: Option<iced::Color>,
    idle_ink: iced::Color,
) -> (Option<iced::Color>, iced::Color) {
    if is_focused {
        (Some(theme::fg0()), theme::bg0_hard())
    } else if is_active {
        (Some(theme::accent_fill()), theme::on_accent_fill())
    } else {
        (idle_fill, idle_ink)
    }
}

/// Pure view data passed from root for nav bar rendering
#[derive(Debug, Clone)]
pub(crate) struct NavBarViewData {
    pub current_view: NavView,
    /// The tabs' order (`nav_tab_order`); dragging a tab changes it.
    pub tab_order: NavTabOrder,
    /// The keyboard-highlighted item (Focus Navigation), drawn as an inverted
    /// chip (`nav_tab_colors`).
    pub nav_focus: Option<NavFocus>,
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
    /// Whether no nav item is the current one: the pane layout is up and no
    /// pane shows the view the keyboard is on (a layout without a main
    /// pane), so no tab is lit.
    pub no_view_shown: bool,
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
    /// Trigger bounds captured at open time — re-passed each render so
    /// the popover overlay can anchor below the trigger.
    pub library_selector_bounds: Option<iced::Rectangle>,
    /// Library-filter popover rows: `(id, name, song_count, checked)`.
    /// Sorted alphabetically by name. `song_count` is `Some(n)` when the
    /// admin-only `/api/library` endpoint succeeded; `None` when the
    /// Subsonic `getMusicFolders` fallback was used (non-admin session)
    /// — in that case the popover renders the right column blank rather
    /// than spamming N getSongs requests for per-library counts.
    pub library_rows: Vec<(i32, String, Option<u32>, bool)>,
}

/// Messages emitted by nav bar interactions
#[derive(Debug, Clone)]
pub enum NavBarMessage {
    SwitchView(NavView),
    /// A tab was dragged to index `to` of the new order (`DragStrip`); bubbled
    /// to root, which persists the order.
    MoveTab {
        tab: NavView,
        to: usize,
    },
    /// The Escape being pressed dropped a dragged tab back.
    TabDragCancelled,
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
    /// A row in the library-filter popover was clicked — bubbled to root
    /// as `Message::Library(LibraryMessage::Toggle(i32))`.
    LibraryToggle(i32),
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

/// The tab strip's share of a lane its tabs split with the Settings /
/// Editing cells (each `FillPortion(1)`): one share per tab.
pub(crate) const TAB_COUNT_PORTION: u16 = NavView::ALL.len() as u16;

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

/// Flat-mode tab button style (filled accent background when active, bg0_hard idle).
///
/// Hover feedback is handled by `HoverOverlay` at the call site — this style
/// only distinguishes active (accent) vs idle (bg0_hard). Flat tabs are
/// 1-px-`border()`-separated cells, so no border radius is applied (would
/// punch holes into the inter-tab rules); see also the top-level
/// `tab_separator` for the separating rule.
///
/// Shared between the horizontal nav bar and the vertical side nav bar.
pub(crate) fn flat_tab_container_style(
    is_active: bool,
    is_focused: bool,
) -> impl Fn(&iced::Theme) -> container::Style {
    move |_theme: &iced::Theme| {
        let (fill, ink) =
            nav_tab_colors(is_active, is_focused, Some(theme::bg0_hard()), theme::fg0());
        container::Style {
            background: fill.map(Background::Color),
            text_color: Some(ink),
            border: Border::default(),
            ..Default::default()
        }
    }
}

/// Rounded-mode pill-tab button style. Active = filled `accent_fill()`
/// with `on_accent_fill()` text; idle = transparent over the tray background.
/// The pill radius makes hover regions self-shaping inside the tray.
fn rounded_pill_tab_style(
    is_active: bool,
    is_focused: bool,
) -> impl Fn(&iced::Theme) -> container::Style {
    move |_theme: &iced::Theme| {
        let (fill, ink) = nav_tab_colors(is_active, is_focused, None, theme::fg2());
        container::Style {
            background: fill.map(Background::Color),
            text_color: Some(ink),
            border: Border {
                radius: theme::ui_radius_pill(),
                ..Default::default()
            },
            ..Default::default()
        }
    }
}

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
    let icon_size = 14.0;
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
            .spacing(4)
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
fn harbour_icon_handle() -> iced::widget::svg::Handle {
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

/// The pinned Harbour button (the themed longship) shared by both nav layouts.
/// `cell` is the square size; the icon is inset within it. Highlights with an
/// accent fill when Harbour is the current destination, mirroring the active
/// nav-tab treatment.
pub(crate) fn harbour_nav_button(
    active: bool,
    focused: bool,
    cell: f32,
) -> Element<'static, NavBarMessage> {
    let icon_px = cell * 0.62;
    // Highlighted, the boat is drawn as one silhouette in the chip's ink, as
    // the tabs' labels are: on the `fg0` chip its own `fg0` body would vanish
    // (the dark outline is a fraction of a pixel at this size).
    let icon = iced::widget::svg(harbour_icon_handle())
        .width(Length::Fixed(icon_px))
        .height(Length::Fixed(icon_px))
        .style(move |_, _| iced::widget::svg::Style {
            color: focused.then(theme::bg0_hard),
        });
    let radius = theme::ui_radius_pill();
    let inner = container(icon)
        .width(Length::Fixed(cell))
        .height(Length::Fixed(cell))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        // The highlight is the tabs' chip: a ring alone on this small cell was
        // missed from the couch (Harbour is the start view).
        .style(move |_: &iced::Theme| container::Style {
            background: nav_tab_colors(active, focused, None, theme::fg0())
                .0
                .map(Background::Color),
            border: Border {
                radius,
                ..Default::default()
            },
            ..Default::default()
        });
    mouse_area(
        super::hover_overlay::HoverOverlay::new(inner)
            .border_radius(radius)
            .on_accent_surface(active),
    )
    .on_press(NavBarMessage::SwitchToHarbour)
    .interaction(iced::mouse::Interaction::Pointer)
    .boxed()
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
    let settings_open = data.settings_open;
    let editor_active = data.editor_active;
    // Harbour has no `NavView` (its `current_view` falls back to Queue), so
    // without this the Queue tab would light up alongside the pinned longship
    // whenever Harbour is active — mirror the `editor_active` suppression.
    let harbour_active = data.harbour_active;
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
    // shrink together (no jagged staircase across the strip).
    let text_size = tab_text_size(window_width);

    // Shared tab builder — used for regular nav tabs, the settings indicator,
    // AND the contextual editor pill. `is_active` and `on_press` are supplied
    // by the caller so the builder stays message-agnostic (the editor pill
    // emits `SwitchToEditor`). The regular tabs pass `None`: their `DragStrip`
    // owns the click.
    let nav_focus = data.nav_focus;
    let nav_tab = |label: &'static str,
                   icon_path: &'static str,
                   is_active: bool,
                   is_focused: bool,
                   on_press: Option<NavBarMessage>| {
        let is_rounded = theme::is_rounded_mode();
        let display_mode = theme::nav_display_mode();

        let tab_padding: [u16; 2] = if matches!(display_mode, NavDisplayMode::IconsOnly) {
            [2, 6]
        } else {
            [2, 14]
        };
        let tab_width = if tabs_expand {
            Length::FillPortion(1)
        } else {
            Length::Shrink
        };

        if is_rounded {
            // Rounded mode: 32 px pill that lives inside the tray's
            // padding. Active = filled `accent_fill()` + `on_accent_fill()`
            // text; idle = transparent over the chrome bg. Hover comes
            // from `HoverOverlay`, scoped to the pill radius so the
            // tint follows the chip outline.
            let tab_style = rounded_pill_tab_style(is_active, is_focused);
            let (_, text_color) = nav_tab_colors(is_active, is_focused, None, theme::fg2());

            let tab = mouse_area(
                super::hover_overlay::HoverOverlay::new(
                    container(tab_content(
                        label,
                        icon_path,
                        display_mode,
                        text_color,
                        text_size,
                    ))
                    .padding(tab_padding)
                    .height(Length::Fixed(NAV_PILL_HEIGHT))
                    .center_y(Length::Fixed(NAV_PILL_HEIGHT))
                    .width(tab_width)
                    .align_x(Alignment::Center)
                    .style(tab_style),
                )
                .border_radius(theme::ui_radius_pill())
                .on_accent_surface(is_active),
            )
            .interaction(iced::mouse::Interaction::Pointer);
            match on_press {
                Some(message) => tab.on_press(message).boxed(),
                None => tab.boxed(),
            }
        } else {
            // Flat mode: full-height accent block when active, `bg0_hard()`
            // cell otherwise. Sided 1 px `theme::border()` rules between
            // cells handled by `tab_separator()` at the assembly level.
            let tab_style = flat_tab_container_style(is_active, is_focused);
            let (_, text_color) =
                nav_tab_colors(is_active, is_focused, Some(theme::bg0_hard()), theme::fg0());

            let tab = mouse_area(
                super::hover_overlay::HoverOverlay::new(
                    container(tab_content(
                        label,
                        icon_path,
                        display_mode,
                        text_color,
                        text_size,
                    ))
                    .padding(tab_padding)
                    .height(Length::Fill)
                    .width(tab_width)
                    .align_x(Alignment::Center)
                    .style(tab_style),
                )
                .border_radius(0.0.into())
                .on_accent_surface(is_active),
            )
            .interaction(iced::mouse::Interaction::Pointer);
            match on_press {
                Some(message) => tab.on_press(message).boxed(),
                None => tab.boxed(),
            }
        }
    };

    let current = data.current_view;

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
    let hamburger: Element<'static, NavBarMessage> = super::hover_overlay::HoverOverlay::new(
        HamburgerMenu::new(
            |action| match action {
                MenuAction::ToggleLightMode => NavBarMessage::ToggleLightMode,
                MenuAction::SwitchAccount => NavBarMessage::SwitchAccount,
                MenuAction::TogglePrivateMode => NavBarMessage::TogglePrivateMode,
                MenuAction::OpenSettings => NavBarMessage::OpenSettings,
                MenuAction::EditLayout => NavBarMessage::EditLayout,
                MenuAction::About => NavBarMessage::About,
                MenuAction::CloseToTray => NavBarMessage::CloseToTray,
                MenuAction::Quit => NavBarMessage::Quit,
            },
            |open| {
                NavBarMessage::SetOpenMenu(open.then_some(crate::app_message::OpenMenu::Hamburger))
            },
            data.hamburger_open,
            data.is_light_mode,
        )
        .close_to_tray(data.show_close_to_tray)
        .private_mode(data.private_mode)
        .chassis(NAV_PILL_HEIGHT, cluster_pill_h),
    )
    .border_radius(theme::ui_radius_pill())
    .boxed();

    // -------------------------------------------------------------------------
    // Library-filter trigger + popover (icon button + dropdown panel)
    // -------------------------------------------------------------------------
    //
    // Sits at the LEFT edge of the top nav, BEFORE the Queue tab —
    // ensures it's always visible regardless of nav-bar contents on
    // narrow windows and matches the side-nav placement above the
    // Queue tab. Side-nav mode renders `Space::new()` here because the
    // sidebar's own footer handles the trigger.
    //
    // Slot is a Row of two widgets:
    //  1. The visible trigger (`library_filter_trigger`) — icon + N/M
    //     label + filtered-state pip. Emits `LibraryOpenChange` on
    //     left-click with the captured screen-space bounds.
    //  2. A zero-size `library_selector_popover` whose only render
    //     output is an iced overlay when `library_selector_open == true`.
    //     Anchors to `library_selector_bounds` (the trigger bounds
    //     captured at click time, stashed in
    //     `OpenMenu::LibrarySelector { trigger_bounds }`).
    //
    // Slot type stays `Element` in every branch so the surrounding row's
    // widget-tree shape never churns across renders (the iced re-render
    // trap that destroys `text_input` focus — see
    // `.claude/rules/gotchas/view-tree.md`).
    let library_trigger_slot: Element<'static, NavBarMessage> = {
        let library_count = data.library_count;
        let active_library_count = data.active_library_count;
        let library_selector_open = data.library_selector_open;
        let library_selector_bounds = data.library_selector_bounds;
        // Match the adjacent nav-tab pill height; widen the filtered
        // chassis so the `N/M` count fits beside the icon. Height tracks
        // `cluster_pill_h` so the open-state accent fill stays inside
        // the bar in flat mode (see hamburger comment above).
        let trigger = super::hover_overlay::HoverOverlay::new(
            super::library_filter_trigger::library_filter_trigger(
                library_count,
                active_library_count,
                library_selector_open,
                iced::Size::new(NAV_PILL_HEIGHT, cluster_pill_h),
                iced::Size::new(
                    super::library_filter_trigger::FILTERED_CHASSIS_WIDTH,
                    cluster_pill_h,
                ),
                |open, trigger_bounds| NavBarMessage::LibraryOpenChange {
                    open,
                    trigger_bounds,
                },
            ),
        )
        .border_radius(theme::ui_radius_pill());

        // Popover rows: format song_count into a comma-grouped string
        // for the dim right column; `None` → empty string (Subsonic
        // fallback case for non-admin sessions).
        let popover_items: Vec<(i32, String, String, bool)> = data
            .library_rows
            .clone()
            .into_iter()
            .map(|(id, name, song_count, checked)| {
                let right_label = song_count
                    .map(super::format_count_with_commas)
                    .unwrap_or_default();
                (id, name, right_label, checked)
            })
            .collect();

        let total_count = data.library_count;
        let active_count = data.active_library_count;
        let popover = super::checkbox_dropdown::library_selector_popover(
            popover_items,
            active_count,
            total_count,
            NavBarMessage::LibraryToggle,
            |bounds| NavBarMessage::LibraryOpenChange {
                open: bounds.is_some(),
                trigger_bounds: bounds,
            },
            library_selector_open,
            library_selector_bounds,
        );

        iced::widget::row![trigger, popover]
            .align_y(Alignment::Center)
            .boxed()
    };

    // Layout: `[hamburger] [library] [divider] [cell] [cell] ... [cell]`.
    // Every tab sits in a cell holding its own gaps, so the cells pack with no
    // spacing between them, and the strip's seven and the Settings / Editing
    // cells beside it split the lane evenly.
    // Flat mode → the cell is the tab and its trailing 1 px `border()` rule
    //   (the design's `border-right`), which travels with a dragged tab.
    // Rounded mode → the cell is the pill with `NAV_TRAY_GAP` either side, and
    //   1 px more between cells; only the dividers at the cluster and the end
    //   of the strip are visible.
    let is_rounded = theme::is_rounded_mode();
    let tab_spacing: f32 = if is_rounded { NAV_TRAY_GAP } else { 0.0 };
    // When `tabs_expand`, the row claims the entire outer lane so its
    // `FillPortion(1)` cells have remaining-width to split. Otherwise the row
    // stays Shrink and the center_section absorbs the leftover lane (the
    // original behavior, preserved for every non-expanding combination).
    let (left_row_width, cell_width, strip_width) = if tabs_expand {
        (
            Length::Fill,
            Length::FillPortion(1),
            Length::FillPortion(TAB_COUNT_PORTION),
        )
    } else {
        (Length::Shrink, Length::Shrink, Length::Shrink)
    };
    let tab_cell = |tab: Element<'static, NavBarMessage>| -> Element<'static, NavBarMessage> {
        if is_rounded {
            container(tab)
                .padding([0.0, NAV_TRAY_GAP])
                .width(cell_width)
                .boxed()
        } else {
            row![tab, tab_separator(false)]
                .width(cell_width)
                .height(Length::Fill)
                .align_y(Alignment::Center)
                .boxed()
        }
    };

    // The tabs ride in a `DragStrip`: press and drag one along the bar to
    // move it (`MoveTab`), a click (press and release) switches the view.
    let mut strip = tab_strip(super::drag_strip::StripAxis::Horizontal)
        .spacing(if is_rounded { 1.0 } else { 0.0 })
        .height(Length::Fill)
        .width(strip_width)
        .align(Alignment::Center);
    if is_rounded {
        // An idle pill has no fill of its own.
        strip = strip.backing(
            theme::bg0_hard(),
            theme::ui_radius_pill(),
            [0.0, NAV_TRAY_GAP],
        );
    }
    for &view in data.tab_order.views() {
        let (label, icon_path) = view.tab();
        // No regular tab is active while editing (current_view falls back
        // to Queue for the tab-less editor view) — the editor pill carries
        // the active state instead.
        let is_active = !settings_open
            && !editor_active
            && !harbour_active
            && !data.no_view_shown
            && current == view;
        let tab = nav_tab(
            label,
            icon_path,
            is_active,
            nav_focus == Some(NavFocus::Tab(view)),
            None,
        );
        strip = strip.push(view, tab_cell(tab));
    }

    let cluster = row![hamburger, library_trigger_slot, tab_separator(true)]
        .spacing(tab_spacing)
        .height(Length::Fill)
        .align_y(Alignment::Center);
    let mut left_section: iced::widget::Row<Element<'static, NavBarMessage>> =
        row![cluster.boxed(), strip.boxed()]
            .height(Length::Fill)
            .width(left_row_width)
            .align_y(Alignment::Center);
    // The divider closing a run of pills before what follows it; a flat cell
    // brings its own rule.
    let closing_divider = || is_rounded.then(|| tab_separator(true));
    if !settings_open {
        left_section = left_section.extend(closing_divider());
    }

    // Settings indicator: reuses the same nav_tab builder, always active;
    // clicking it closes Settings.
    if settings_open {
        left_section = left_section
            .push(tab_cell(nav_tab(
                "Settings",
                "assets/icons/settings.svg",
                true,
                false,
                Some(NavBarMessage::CloseSettings),
            )))
            .extend(closing_divider());
    }

    // Contextual editor pill: present only while an edit session is active.
    // Clicking it returns to the editor view; it highlights when the editor is
    // the current destination. The Queue tab is never replaced, so the user can
    // always switch back to their live queue.
    if data.editor_session_active {
        left_section = left_section
            .push(tab_cell(nav_tab(
                "Editing",
                "assets/icons/pencil.svg",
                editor_active,
                false,
                Some(NavBarMessage::SwitchToEditor),
            )))
            .extend(closing_divider());
    }

    // `show_nav_metadata` is computed up front (alongside `tabs_expand`) so
    // both the closure and the layout assembly see the same flag.
    //
    // In merged mode the marquee scrolls any-length text, so breakpoints are
    // irrelevant — all user-enabled fields stay visible regardless of window
    // width.  In non-merged mode fields are separate labeled elements that each
    // need their own lane, so the responsive breakpoints still apply.
    let merged_mode_active = theme::strip_merged_mode();

    let show_title = show_nav_metadata
        && (merged_mode_active || data.window_width >= BREAKPOINT_SHOW_TITLE)
        && theme::strip_show_title();
    let show_artist = show_nav_metadata
        && (merged_mode_active || data.window_width >= BREAKPOINT_SHOW_ARTIST)
        && theme::strip_show_artist();
    let show_album = show_nav_metadata
        && (merged_mode_active || data.window_width >= BREAKPOINT_SHOW_ALBUM)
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

    // Pinned Harbour longship — the LAST child of the outer row, so the Fill in
    // `left_section` (or the center track-info) pushes it to the right edge,
    // mirroring the hamburger cluster on the left.
    let harbour_button = harbour_nav_button(
        data.harbour_active,
        nav_focus == Some(NavFocus::Harbour),
        cluster_pill_h,
    );

    let nav_content = container(
        row![
            // Left: Hamburger + Library filter trigger + navigation tabs
            left_section,
            // Center: Track info (collapses at narrow widths)
            center_section,
            // Format info (stays visible independently)
            format_section,
            // Right edge: pinned Harbour longship button
            harbour_button,
        ]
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
