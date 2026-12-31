//! View functions for Nokkvi
//!
//! Contains all rendering logic: view(), login_view(), home_view(), navigation_bar(), main_content()

use iced::{
    Element, Length, Widget as _,
    widget::{Stack, column, container},
};
use nokkvi_data::types::{
    library_lists::LibraryList,
    pane_layout::{Chrome, ChromeEdge, SideEdge},
    player_settings::PlayerStyle,
    song::SongCover,
};

use crate::{
    Nokkvi, Screen, View,
    app_message::{Message, NavigationMessage},
    theme::PlayerDock,
    update::{
        bar_over_cover::CardSite,
        layout::{ChromePlace, PlayingSurface, SideNavPlace},
        modals::ActiveModal,
        nav_line::NavLine,
    },
    views, widgets,
    widgets::{base_slot_list_layout::ArtworkBleed, context_menu::PanelMenuEntry},
};

/// Layers [`Nokkvi::bottom_band_layers`] always pushes: the bottom-band
/// visualizer and its surfing boat (or, over the cover, the Reflection's
/// spill), each real or a placeholder.
const BOTTOM_BAND_LAYERS: usize = 2;

/// The bars docked along the window's edges, each edge's in on-screen order:
/// on a shared edge the navigation is the outer one.
#[derive(Default)]
struct WindowBars<'a> {
    nav_top: Option<Element<'a, Message>>,
    player_top: Option<Element<'a, Message>>,
    player_bottom: Option<Element<'a, Message>>,
    nav_bottom: Option<Element<'a, Message>>,
}

impl<'a> WindowBars<'a> {
    /// Put `bar` on `edge` as `chrome`.
    fn dock(&mut self, chrome: Chrome, edge: ChromeEdge, bar: Element<'a, Message>) {
        let place = match (chrome, edge) {
            (Chrome::NavBar, ChromeEdge::Top) => &mut self.nav_top,
            (Chrome::PlayerBar, ChromeEdge::Top) => &mut self.player_top,
            (Chrome::PlayerBar, ChromeEdge::Bottom) => &mut self.player_bottom,
            (Chrome::NavBar, ChromeEdge::Bottom) => &mut self.nav_bottom,
        };
        *place = Some(bar);
    }
}

/// The window's x-range under the docked player bar, which the chrome riding
/// on the bar shares: the bottom-band visualizer and its boat, and the toast
/// strip. From [`Nokkvi::bottom_chrome_span`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BottomChromeSpan {
    /// Window x where the span starts: clear of the sidebar.
    pub(crate) left: f32,
    /// The span's width: the lowered bar's beside the artwork column, else
    /// the rest of the window.
    pub(crate) width: f32,
}

// ============================================================================
// View ⇄ NavView conversions
// ============================================================================
//
// `View` is the app's screen enum; `NavView` is the nav-bar widget's column
// enum. Settings and PlaylistEditor are contextual destinations with no
// nav-bar column, so the conversion is naturally lossy in one direction —
// `Option<NavView>` handles that without per-call-site `match` boilerplate.
// The variants that do have columns pair 1:1 by name, so each impl is just a
// small renaming table.

impl From<View> for Option<widgets::NavView> {
    fn from(v: View) -> Self {
        match v {
            View::Queue => Some(widgets::NavView::Queue),
            View::Albums => Some(widgets::NavView::Albums),
            View::Artists => Some(widgets::NavView::Artists),
            View::Genres => Some(widgets::NavView::Genres),
            View::Songs => Some(widgets::NavView::Songs),
            View::Playlists => Some(widgets::NavView::Playlists),
            View::Radios => Some(widgets::NavView::Radios),
            View::History => Some(widgets::NavView::History),
            View::Stats => Some(widgets::NavView::Stats),
            // Contextual destinations with no permanent nav tab.
            View::Settings
            | View::PlaylistEditor
            // Harbour has a place in the order, but is not a `NAV_TABS` tab —
            // so it has no `NavView`.
            | View::Harbour => None,
        }
    }
}

/// The navigation's item for `view`: its tab, or Harbour's. Settings and the
/// editor have none.
pub(crate) fn nav_item_of(view: View) -> Option<widgets::nav_bar::NavFocus> {
    use widgets::nav_bar::NavFocus;
    if view == View::Harbour {
        return Some(NavFocus::Harbour);
    }
    Option::<widgets::NavView>::from(view).map(NavFocus::Tab)
}

impl From<widgets::nav_bar::NavFocus> for View {
    fn from(item: widgets::nav_bar::NavFocus) -> Self {
        match item {
            widgets::nav_bar::NavFocus::Tab(tab) => tab.into(),
            widgets::nav_bar::NavFocus::Harbour => Self::Harbour,
        }
    }
}

impl From<widgets::NavView> for View {
    fn from(nav: widgets::NavView) -> Self {
        match nav {
            widgets::NavView::Queue => View::Queue,
            widgets::NavView::Albums => View::Albums,
            widgets::NavView::Artists => View::Artists,
            widgets::NavView::Genres => View::Genres,
            widgets::NavView::Songs => View::Songs,
            widgets::NavView::Playlists => View::Playlists,
            widgets::NavView::Radios => View::Radios,
            widgets::NavView::History => View::History,
            widgets::NavView::Stats => View::Stats,
        }
    }
}

/// The bounds of the Similar panel's columns button while its menu is open:
/// it has its own `OpenMenu` variant because it has no matching `View` value.
fn similar_columns_menu_at(
    open_menu: &Option<crate::app_message::OpenMenu>,
) -> Option<iced::Rectangle> {
    use crate::app_message::OpenMenu;
    match open_menu {
        Some(OpenMenu::CheckboxDropdownSimilar { trigger_bounds }) => Some(*trigger_bounds),
        _ => None,
    }
}

/// Sibling of [`similar_columns_menu_at`] for the smart-playlist rules
/// editor's preview/results pane, which uses its own `OpenMenu` variant
/// because that surface has no matching `View` enum value.
fn preview_column_dropdown_state(
    open_menu: &Option<crate::app_message::OpenMenu>,
) -> (bool, Option<iced::Rectangle>) {
    use crate::app_message::OpenMenu;
    match open_menu {
        Some(OpenMenu::CheckboxDropdownPreview { trigger_bounds }) => (true, Some(*trigger_bounds)),
        _ => (false, None),
    }
}

/// The library picker's trigger bounds while its popover is open, whichever
/// place draws it.
fn library_selector_bounds(
    open_menu: &Option<crate::app_message::OpenMenu>,
) -> Option<iced::Rectangle> {
    use crate::app_message::OpenMenu;
    match open_menu {
        Some(OpenMenu::LibrarySelector { trigger_bounds, .. }) => Some(*trigger_bounds),
        _ => None,
    }
}

/// Extract `(is_open, position)` for the now-playing strip context menu (only
/// one strip is on-screen at a time, so the `Strip` id is unambiguous).
fn strip_context_state(
    open_menu: &Option<crate::app_message::OpenMenu>,
) -> (bool, Option<iced::Point>) {
    use crate::app_message::{ContextMenuId, OpenMenu};
    match open_menu {
        Some(OpenMenu::Context {
            id: ContextMenuId::Strip,
            position,
        }) => (true, Some(*position)),
        _ => (false, None),
    }
}

/// The nav item whose right-click menu (hide it) is open, and where it
/// opened: both bars hand it to `nav_bar::tab_with_menu`.
fn nav_tab_menu_state(
    open_menu: &Option<crate::app_message::OpenMenu>,
) -> Option<(widgets::nav_bar::NavFocus, iced::Point)> {
    use crate::app_message::{ContextMenuId, OpenMenu};
    match open_menu {
        Some(OpenMenu::Context {
            id: ContextMenuId::NavTab(tab),
            position,
        }) => Some((*tab, *position)),
        _ => None,
    }
}

/// The library picker's state, from `Nokkvi::library_filter_view_data()`: the
/// trigger reads it on the top bar, the sidebar and the one toolbar that
/// carries it, and the popover at the root.
pub(crate) struct LibraryFilterViewData {
    pub count: usize,
    pub active_count: usize,
    /// `(id, name, song_count, checked)`, by name. `song_count` is `None`
    /// where the admin-only `/api/library` did not answer (the Subsonic
    /// `getMusicFolders` fallback): the popover leaves that column blank
    /// rather than ask for every library's count.
    pub rows: Vec<(i32, String, Option<u32>, bool)>,
    /// The trigger's bounds while the popover is open.
    pub open_at: Option<iced::Rectangle>,
}

/// Convert a `NavBarMessage` into the root `Message` type.
///
/// Shared between the horizontal nav bar (top mode), the vertical side nav
/// bar and the Navigation pane — avoids duplicating the `NavView → View`
/// mapping. It is the only way a `NavBarMessage` reaches the root: there is
/// no root variant that carries one (the Navigation pane's app menu once
/// sent its entries in one, which nothing handled).
pub(crate) fn map_nav_bar_message(msg: widgets::NavBarMessage) -> Message {
    match msg {
        widgets::NavBarMessage::Open(item) => {
            Message::Navigation(NavigationMessage::SwitchView(item.into()))
        }
        widgets::NavBarMessage::MoveItem { item, to } => {
            Message::Navigation(NavigationMessage::MoveNavItem { item, to })
        }
        widgets::NavBarMessage::TabDragCancelled => {
            Message::Navigation(NavigationMessage::TabDragCancelled)
        }
        widgets::NavBarMessage::HideItem(item) => {
            Message::Navigation(NavigationMessage::HideNavItem(item))
        }
        widgets::NavBarMessage::MoveMenuButton => {
            Message::Navigation(NavigationMessage::MoveMenuButton)
        }
        widgets::NavBarMessage::SwitchToEditor => {
            Message::Navigation(NavigationMessage::SwitchView(View::PlaylistEditor))
        }
        widgets::NavBarMessage::ToggleLightMode => Message::ToggleLightMode,
        widgets::NavBarMessage::OpenSettings => {
            Message::Navigation(NavigationMessage::SwitchView(View::Settings))
        }
        widgets::NavBarMessage::CloseSettings => Message::ToggleSettings,
        widgets::NavBarMessage::StripClicked => Message::StripClicked,
        widgets::NavBarMessage::StripContextAction(entry) => Message::StripContextAction(entry),
        widgets::NavBarMessage::SetOpenMenu(next) => Message::SetOpenMenu(next),
        widgets::NavBarMessage::LibraryOpenChange {
            open,
            trigger_bounds,
        } => Message::Library(crate::app_message::LibraryMessage::OpenChange {
            open,
            trigger_bounds,
        }),
        widgets::NavBarMessage::TogglePrivateMode => {
            Message::Playback(crate::app_message::PlaybackMessage::TogglePrivateMode)
        }
        widgets::NavBarMessage::SwitchAccount => {
            Message::AccountPicker(crate::widgets::account_picker::AccountPickerMessage::Open)
        }
        widgets::NavBarMessage::EditLayout => {
            Message::Layout(crate::app_message::LayoutMessage::ToggleEdit)
        }
        widgets::NavBarMessage::About => {
            Message::AboutModal(crate::widgets::about_modal::AboutModalMessage::Open)
        }
        widgets::NavBarMessage::CloseToTray => Message::CloseToTray,
        widgets::NavBarMessage::Quit => Message::QuitApp,
    }
}

// ============================================================================
// Split-view pane proportions (single source of truth)
// ============================================================================
//
// The browsing-panel split lays the two panes out with iced `FillPortion`
// (a relative integer weight), while each pane's slot-list math needs an
// absolute pixel width derived as a fraction of `content_pane_width()`.
// Both derive from the SAME two portion weights so a retune (e.g. 60/40)
// can never leave the fraction and the FillPortion out of step. The derived
// f32 fractions are bit-identical to the prior hardcoded 0.55 / 0.45.

/// iced `FillPortion` weight for the queue (left) pane in split view.
const QUEUE_PANE_PORTION: u16 = 55;
/// iced `FillPortion` weight for the browsing (right) pane in split view.
const BROWSER_PANE_PORTION: u16 = 45;

/// Fraction of `content_pane_width()` a pane occupies, derived from its
/// `FillPortion` weight relative to the total. `const fn` so both the
/// compile-time guard and the call sites share one definition.
const fn pane_width_fraction(portion: u16) -> f32 {
    portion as f32 / (QUEUE_PANE_PORTION + BROWSER_PANE_PORTION) as f32
}

/// Slot-math width fraction for the queue (left) pane. Also the editor's
/// render width fraction — `resync_slot_counts` reads it to size the editor's
/// stored `slot_count` to match its actual footprint.
pub(crate) const QUEUE_PANE_FRACTION: f32 = pane_width_fraction(QUEUE_PANE_PORTION);
/// Slot-math width fraction for the browsing (right) pane.
pub(crate) const BROWSER_PANE_FRACTION: f32 = pane_width_fraction(BROWSER_PANE_PORTION);

// Rendered-value parity guard: the derived fractions must equal the literals
// they replaced, so a portion retune cannot silently shift pixels off-ratio.
const _: () = assert!(QUEUE_PANE_FRACTION + BROWSER_PANE_FRACTION == 1.0);

/// The pooled slot-list pages other than the queue, whose chrome is a view
/// header plus an optional select-all bar ([`SlotListChrome`]). The queue
/// stacks more above its list and has its own inputs
/// ([`Nokkvi::queue_chrome_inputs`]). `resync_slot_counts` sizes each of
/// these from [`Nokkvi::library_page_chrome`], the same derivation the page's
/// view data carries.
///
/// [`SlotListChrome`]: crate::widgets::slot_list::SlotListChrome
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LibraryPage {
    Albums,
    Artists,
    Genres,
    Playlists,
    Songs,
    Radios,
    History,
    Stats,
    Similar,
    Harbour,
}

impl LibraryPage {
    /// The view whose page this is; `None` for Similar, which has no `View`
    /// and renders only in the browsing panel.
    pub(crate) const fn view(self) -> Option<View> {
        match self {
            Self::Albums => Some(View::Albums),
            Self::Artists => Some(View::Artists),
            Self::Genres => Some(View::Genres),
            Self::Playlists => Some(View::Playlists),
            Self::Songs => Some(View::Songs),
            Self::Radios => Some(View::Radios),
            Self::History => Some(View::History),
            Self::Stats => Some(View::Stats),
            Self::Harbour => Some(View::Harbour),
            Self::Similar => None,
        }
    }

    pub(crate) const ALL: [Self; 10] = [
        Self::Albums,
        Self::Artists,
        Self::Genres,
        Self::Playlists,
        Self::Songs,
        Self::Radios,
        Self::History,
        Self::Stats,
        Self::Similar,
        Self::Harbour,
    ];
}

/// The toast strip's text size, its padding above and below the line, and
/// its border: what rides above the bottom chrome reads them
/// (`bar_over_cover::TOAST_BAND`).
pub(crate) const TOAST_TEXT_SIZE: f32 = 14.0;
pub(crate) const TOAST_PAD_Y: f32 = 4.0;
pub(crate) const TOAST_BORDER: f32 = 1.0;

/// What [`Nokkvi::playing_cover`] resolves: the playing item and whichever of
/// its artwork handles the session caches hold.
pub(crate) struct PlayingCover<'a> {
    /// The playing song's cover key (its album id, or its own `mf-` cover
    /// under Track Artwork), or `radio:<station id>`.
    pub owner: String,
    /// The cover key to request a cover for; `None` during radio.
    pub album_id: Option<&'a str>,
    pub large: Option<&'a iced::widget::image::Handle>,
    pub mini: Option<&'a iced::widget::image::Handle>,
}

impl Nokkvi {
    // =========================================================================
    // SECTION: View Functions
    // =========================================================================

    /// Aggregate the library-filter chrome state that the nav-bar trigger +
    /// popover read every frame.
    ///
    /// `library_count == 0` (pre-login or before `refresh_libraries` lands)
    /// suppresses the trigger so the user never sees a chrome flicker
    /// before the count is known.
    ///
    /// `active.is_empty()` is the "all libraries" convention — every row
    /// renders as checked and the counter reads `{total} / {total}`. Rows
    /// are sorted by name so the popover order stays stable across reloads.
    ///
    pub(crate) fn library_filter_view_data(&self) -> LibraryFilterViewData {
        let (count, active_count) = self.library_filter_counts();
        let rows = match &self.app_service {
            Some(svc) => {
                let active = svc.active_library_ids();
                let all_checked = active.is_empty();
                let mut rows: Vec<(i32, String, Option<u32>, bool)> = svc
                    .all_libraries()
                    .into_iter()
                    .map(|lib| {
                        let checked = all_checked || active.contains(&lib.id);
                        (lib.id, lib.name, lib.song_count, checked)
                    })
                    .collect();
                rows.sort_by(|a, b| a.1.cmp(&b.1));
                rows
            }
            None => Vec::new(),
        };
        LibraryFilterViewData {
            count,
            active_count,
            rows,
            open_at: library_selector_bounds(&self.open_menu),
        }
    }

    /// How many libraries the server has, and how many of them are in force
    /// (all of them while none is picked): what the picker's trigger shows,
    /// read without its popover's rows.
    pub(crate) fn library_filter_counts(&self) -> (usize, usize) {
        match &self.app_service {
            Some(svc) => {
                let count = svc.library_count();
                let active = svc.active_library_ids().len();
                (count, if active == 0 { count } else { active })
            }
            None => (0, 0),
        }
    }

    /// The library picker as `view`'s toolbar draws it; `None` on every
    /// toolbar but the one that carries it, and on a server with one library.
    pub(crate) fn library_picker(
        &self,
        view: View,
    ) -> Option<crate::widgets::library_filter_trigger::LibraryPicker> {
        if self.library_toolbar_view() != Some(view) {
            return None;
        }
        let (count, active_count) = self.library_filter_counts();
        crate::widgets::library_filter_trigger::LibraryPicker::new(
            view,
            count,
            active_count,
            library_selector_bounds(&self.open_menu).is_some(),
        )
    }

    /// The library picker's popover, for whichever place draws its trigger:
    /// one layer of the home stack, there or not, that draws only the overlay
    /// under the trigger's captured bounds.
    fn library_popover<'a>(&self) -> Element<'a, Message> {
        use crate::app_message::LibraryMessage;

        let lib = self.library_filter_view_data();
        let items = lib
            .rows
            .into_iter()
            .map(|(id, name, song_count, checked)| {
                let count = song_count
                    .map(widgets::format_count_with_commas)
                    .unwrap_or_default();
                (id, name, count, checked)
            })
            .collect();
        widgets::checkbox_dropdown::library_selector_popover(
            items,
            lib.active_count,
            lib.count,
            |id| Message::Library(LibraryMessage::Toggle(id)),
            // It only ever asks to close.
            |_| Message::SetOpenMenu(None),
            lib.open_at.is_some(),
            lib.open_at,
        )
        .boxed()
    }

    /// The currently-playing queue track's cover key
    /// ([`SongCover::cover_key`] under the Track Artwork setting: its album
    /// id, or its own `mf-` cover), or `None` for radio playback / no current
    /// song / the song being absent from `library.queue_songs`.
    ///
    /// Shared resolution root for the now-playing artwork surfaces (mini
    /// player, warm, accent, MilkDrop, Theater, the lyrics frost) so they
    /// cannot drift on which cover "what is playing" means.
    pub(crate) fn current_queue_song_cover_key(&self) -> Option<&str> {
        self.queue_row(self.playing().song()?)?
            .cover_key(self.settings.track_artwork)
    }

    /// The artwork of what is playing: the current queue song's cover, or the
    /// station during radio. `None` when nothing is current. Either handle may
    /// be missing from the session caches.
    pub(crate) fn playing_cover(&self) -> Option<PlayingCover<'_>> {
        let artwork = &self.artwork;
        if let Some(station) = self.active_playback.radio_station() {
            return Some(PlayingCover {
                owner: format!("radio:{}", station.id),
                album_id: None,
                large: artwork.radio_large_art.snapshot.get(&station.id),
                mini: artwork.radio_art.snapshot.get(&station.id),
            });
        }
        let key = self.current_queue_song_cover_key()?;
        Some(PlayingCover {
            owner: key.to_string(),
            album_id: Some(key),
            large: artwork.large_artwork.snapshot.get(key),
            mini: artwork.album_art.snapshot.get(key),
        })
    }

    /// Resolve the artwork handle for the player-bar mini-player section.
    ///
    /// Returns `None` whenever any of the following holds, in order:
    /// - `track_info_display() != TrackInfoDisplay::MiniPlayer` (every other
    ///   strip mode hides the mini-player section, so resolving artwork is
    ///   wasted work — short-circuit before walking the queue).
    /// - No queue song plays ([`Nokkvi::playing`]: a station, or nothing), or
    ///   the current song isn't in `library.queue_songs` (see
    ///   [`current_queue_song_cover_key`](Self::current_queue_song_cover_key)).
    /// - Neither the large nor the mini LRU has a cached handle for the song's
    ///   `album_id`.
    ///
    /// Otherwise returns the cached handle (large preferred, mini fallback so
    /// the thumbnail still appears while the full-size art is in flight).
    pub(crate) fn mini_player_artwork(&self) -> Option<iced::widget::image::Handle> {
        if !crate::theme::is_mini_player() {
            return None;
        }
        // Radio: the playing station's cached art (uploaded logo / remembered
        // now-playing thumbnail), mirroring the slot-list + large-panel
        // resolution; falls back to the radio-tower glyph in the player bar.
        if let Some(station) = self.active_playback.radio_station() {
            return self
                .artwork
                .radio_large_art
                .snapshot
                .get(&station.id)
                .or_else(|| self.artwork.radio_art.snapshot.get(&station.id))
                .cloned();
        }
        let album_id = self.current_queue_song_cover_key()?;
        self.artwork
            .large_artwork
            .snapshot
            .get(album_id)
            .or_else(|| self.artwork.album_art.snapshot.get(album_id))
            .cloned()
    }

    /// The now-playing queue track's `album_id` when its artwork is cached in
    /// **neither** the large nor the mini LRU — i.e. the album that a
    /// song-change-driven warm must fetch so the now-playing surfaces have art
    /// independent of the slot-list viewport. `None` otherwise (radio, no
    /// current song, song absent from the queue, or the album already warm in
    /// either LRU).
    ///
    /// This is the inverse of [`mini_player_artwork`](Self::mini_player_artwork)'s
    /// cache lookup. Crucially it treats the album as warm when **either** LRU
    /// holds it: the mini-player paints the 80 px `album_art` fallback, so an
    /// album with only the mini cached is not a gray box and re-fetching it
    /// would be wasted work.
    ///
    /// Deliberately **not** gated on `track_info_display() == MiniPlayer`:
    /// warming the now-playing album on song change is cheap (one deduped 80 px
    /// fetch) and also benefits the queue view's now-playing artwork tier, and
    /// leaving the strip-mode gate out keeps the warm path off the process-wide
    /// `UI_MODE` atomic.
    pub(crate) fn now_playing_artwork_to_warm(&self) -> Option<String> {
        let album_id = self.current_queue_song_cover_key()?;
        if self.artwork.large_artwork.snapshot.contains_key(album_id)
            || self.artwork.album_art.snapshot.contains_key(album_id)
            || self.artwork.album_art_pending.contains(album_id)
        {
            None
        } else {
            Some(album_id.to_string())
        }
    }

    /// Horizontal extent of the content pane — everything inside the outer
    /// chrome that the per-view widgets render into.
    ///
    /// In `NavLayout::Side` the vertical sidebar consumes the live width
    /// reported by `side_nav_total_width()` (icons + border, mode-sensitive:
    /// 33 px flat / 41 px rounded). The views must
    /// size their artwork-resolver math, drag handles, and slot-list rects
    /// against the REMAINING width. Top / None nav layouts subtract nothing
    /// and this returns the raw window width.
    ///
    /// Use this in place of `self.window.width` whenever a value flows
    /// into `BaseSlotListLayoutConfig.window_width` or a view-data
    /// `window_width` field — otherwise the Auto-mode portrait fallback
    /// shows top/bottom letterbox bars and the horizontal candidate
    /// over-counts the leftover slot-list width by the side-nav footprint.
    ///
    /// A sidebar the pane layout docked on a pane takes its width from that
    /// pane instead, while the panes are drawn (`side_nav_on_window`).
    pub(crate) fn content_pane_width(&self) -> f32 {
        let nav_chrome = if self.side_nav_on_window() {
            crate::widgets::side_nav_bar::side_nav_total_width()
        } else {
            0.0
        };
        (self.window.width - nav_chrome).max(0.0)
    }

    /// Horizontal footprint of the sidebar on screen right now:
    /// `side_nav_total_width()` while the side nav is drawn (the Home screen
    /// outside Theater Mode), else 0. The sidebar runs the full window
    /// height, so the chrome riding on the player bar (`bottom_chrome_span`:
    /// the bottom-band visualizer, the toast strip) starts at this x instead
    /// of painting over its tabs.
    ///
    /// This is the LEFT inset: a sidebar the pane layout docked along the
    /// window's right edge, or on a pane, leaves the content column starting
    /// at 0 (`content_pane_width` still gives its width).
    pub(crate) fn side_nav_inset(&self) -> f32 {
        match self.side_nav_place() {
            Some(SideNavPlace::Window(SideEdge::Left)) => {
                crate::widgets::side_nav_bar::side_nav_total_width()
            }
            Some(SideNavPlace::Window(SideEdge::Right) | SideNavPlace::Pane(..)) | None => 0.0,
        }
    }

    /// The x-range of the docked player bar (see [`BottomChromeSpan`]),
    /// resolved the way `home_view` docks it: it starts clear of the sidebar
    /// (`side_nav_inset`) and, while the bar is lowered beside the artwork
    /// column, ends where the bar does, so the chrome riding on it sits over
    /// the slot list instead of across the artwork. Theater Mode and the
    /// login screen draw no lowered bar.
    ///
    /// With the layout's player bar on a pane's bottom edge the span is that
    /// pane's; with the bar on a top edge, or in a pane along the page's top,
    /// it is the content column's, along the window's bottom edge
    /// (`bottom_chrome_reserve`).
    pub(crate) fn bottom_chrome_span(&self) -> BottomChromeSpan {
        if let ChromePlace::Pane(_, ChromeEdge::Bottom) | ChromePlace::Panel(_) =
            self.chrome_place(Chrome::PlayerBar)
            && !self.player_pane_along_the_top()
        {
            let bar = self.chrome_rect(Chrome::PlayerBar);
            return BottomChromeSpan {
                left: bar.x,
                width: bar.width,
            };
        }
        self.window_bar_span()
    }

    /// The x-range of a bar docked along a window edge: the content column's,
    /// or the slot list's while the bars are lowered beside the artwork
    /// column. `chrome_rect` places such a bar by it.
    pub(crate) fn window_bar_span(&self) -> BottomChromeSpan {
        let left = self.side_nav_inset();
        let lowered = if self.screen == Screen::Home && !self.theater.active {
            self.lowered_player_bar_width()
        } else {
            None
        };
        BottomChromeSpan {
            left,
            // The column ends at a sidebar docked along the right edge.
            width: lowered.unwrap_or_else(|| {
                (self.window.width - left - self.side_nav_right_inset()).max(0.0)
            }),
        }
    }

    /// Width a sidebar docked along the window's right edge takes there
    /// right now (the twin of `side_nav_inset`).
    pub(crate) fn side_nav_right_inset(&self) -> f32 {
        match self.side_nav_place() {
            Some(SideNavPlace::Window(SideEdge::Right)) => {
                crate::widgets::side_nav_bar::side_nav_total_width()
            }
            Some(SideNavPlace::Window(SideEdge::Left) | SideNavPlace::Pane(..)) | None => 0.0,
        }
    }

    /// Left and right insets of the toast strip, which rides just above the
    /// player bar across its span (`bottom_chrome_span`). Under Theater Mode's
    /// card it is as wide as the card, clear of the exit icon in the corner.
    pub(crate) fn toast_insets(&self) -> (f32, f32) {
        if let Some(card) = self.theater_card() {
            let card = card.rest();
            return (card.x, (self.window.width - card.x - card.width).max(0.0));
        }
        let span = self.bottom_chrome_span();
        (
            span.left,
            (self.window.width - span.left - span.width).max(0.0),
        )
    }

    /// Width of the lowered player bar, or `None` when the bar spans the
    /// whole content column as usual.
    ///
    /// Lowered, the current view's Horizontal artwork column runs the
    /// window's full height, and the chrome above and below the view (the top
    /// nav bar, the top metadata strip row, the player bar unless Over the
    /// Cover lifts it) docks beside it, over the slot list only. The returned width is the slot list's:
    /// `home_view` sizes that chrome to it and the view pins its slot-list
    /// column to it (`ArtworkBleed::bottom`), so the edges meet.
    ///
    /// A list too narrow for a docked Now Playing card leaves it the whole
    /// content column.
    pub(crate) fn lowered_player_bar_width(&self) -> Option<f32> {
        let least = match crate::theme::player_dock() {
            PlayerDock::Card | PlayerDock::ShortCard => {
                crate::update::bar_over_cover::CARD_BAND_MIN_WIDTH
            }
            PlayerDock::Bar | PlayerDock::Lifted => 0.0,
        };
        // A bar the layout moved off its edge leaves no band beside the
        // artwork column for the other to dock in.
        if !self.chrome_is_home(Chrome::PlayerBar) {
            return None;
        }
        self.lowered_list_width().filter(|list| *list >= least)
    }

    /// The slot list's width beside a lowered artwork column with the player
    /// at home or lifted off its dock. It never asks which: what lifts the
    /// player asks it (`bar_over_cover::queue_artwork_rect`).
    ///
    /// Applies when the view renders a Horizontal artwork column, resolved
    /// from the same config the view builds (raw `window.height`); never in
    /// split-view. `ViewPage::uses_horizontal_artwork_column` names the views
    /// that build one.
    pub(crate) fn lowered_list_width(&self) -> Option<f32> {
        use crate::widgets::base_slot_list_layout::{
            ArtworkOrientation, BaseSlotListLayoutConfig, horizontal_artwork_side_width,
            resolve_artwork_layout,
        };
        if self.layout_active()
            || !self.chrome_is_home(Chrome::NavBar)
            || self.split_view_active()
            || !self
                .view_page(self.current_view)
                .is_some_and(|p| p.uses_horizontal_artwork_column())
        {
            return None;
        }
        let pane_width = self.content_pane_width();
        let layout = resolve_artwork_layout(&BaseSlotListLayoutConfig {
            window_width: pane_width,
            window_height: self.window.height,
            show_artwork_column: true,
            slot_list_chrome: 0.0,
            bleed: ArtworkBleed::NONE,
            // One view fills the content area here: the panes returned above.
            in_pane: false,
        })?;
        match layout.orientation {
            ArtworkOrientation::Horizontal => {}
            ArtworkOrientation::Vertical => return None,
        }
        // The column runs from the window's top edge to its bottom edge; the
        // top chrome and the player bar dock over the list beside it.
        let side = horizontal_artwork_side_width(&layout, pane_width, self.window.height);
        Some((pane_width - side).max(0.0))
    }

    /// This frame's [`ArtworkBleed`], which `home_view` threads into the
    /// current view. Beside the lowered artwork column the slot list keeps a
    /// top band as tall as the chrome docked over it (the top nav bar and the
    /// strip row, `slot_list::top_chrome_height`) and ends at the bar's width.
    pub(crate) fn artwork_bleed(&self) -> ArtworkBleed {
        let lowered_bar_width = self.lowered_player_bar_width();
        ArtworkBleed {
            top: lowered_bar_width.map(|_| widgets::slot_list::top_chrome_height()),
            bottom: lowered_bar_width,
        }
    }

    /// Dock the `bars` along the window's edges around `content`: the top
    /// chrome (the top nav bar and the metadata strip row, whichever the nav
    /// layout shows) above it and the player below, unless the pane layout
    /// moved either to the other edge, or onto a pane. Every place is there
    /// whether or not a bar is in it, so one that comes or goes never moves
    /// the other in the tree. Normally each spans the content column and
    /// `content` is padded
    /// clear of them (`pads`: the heights docked on each edge). With the bar
    /// lowered (`lowered_width`), both sit at the slot list's width over the
    /// bands the view keeps empty for them (`ArtworkBleed`), and `content`
    /// runs the full height. One shape either way (the top chrome and the
    /// bar keep their tree positions, so their slider and marquee state
    /// survive a flip, and `content` keeps its own).
    fn dock_chrome<'a>(
        content: Element<'a, Message>,
        bars: WindowBars<'a>,
        lowered_width: Option<f32>,
        pads: (f32, f32),
    ) -> Element<'a, Message> {
        let (top_pad, bottom_pad) = match lowered_width {
            Some(_) => (0.0, 0.0),
            None => pads,
        };
        let base = container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(iced::Padding {
                top: top_pad,
                bottom: bottom_pad,
                ..iced::Padding::ZERO
            });
        let chrome_width = lowered_width.map_or(Length::Fill, Length::Fixed);
        let dock = |bar: Option<Element<'a, Message>>| {
            container(bar.unwrap_or_else(|| iced::widget::Space::new().boxed())).width(chrome_width)
        };
        // On a shared edge the navigation is the outer one.
        let chrome_layer = iced::widget::column![
            dock(bars.nav_top),
            dock(bars.player_top),
            iced::widget::Space::new()
                .width(Length::Fill)
                .height(Length::Fill),
            dock(bars.player_bottom),
            dock(bars.nav_bottom),
        ]
        .width(Length::Fill)
        .height(Length::Fill);
        iced::widget::stack![base, chrome_layer].boxed()
    }

    /// Root view dispatcher.
    ///
    /// Daemon-mode signature: `_window` is unused (single window only).
    pub fn view(&self, _window: iced::window::Id) -> Element<'_, Message> {
        // Marquees scroll on their own only while the music plays; paused,
        // they rest unless hovered, so an idle window asks for no frames.
        widgets::marquee_text::set_marquee_motion(self.transport_running());
        widgets::slot_list::set_glow_motion(self.transport_running());
        let screen_view = match self.screen {
            Screen::Login => self.login_view(),
            Screen::Home => self.home_view(),
        };

        self.wrap_with_global_overlays(screen_view)
    }

    // -------------------------------------------------------------------------
    // Login View: Delegate to LoginPage
    // -------------------------------------------------------------------------

    /// Login screen view - delegates to LoginPage component
    fn login_view(&self) -> Element<'_, Message> {
        self.login_page
            .view(self.login_view_data())
            .map(Message::Login)
            .boxed()
    }

    /// What the login screen draws from root: the saved accounts.
    pub(crate) fn login_view_data(&self) -> views::LoginViewData<'_> {
        views::LoginViewData {
            accounts: self.accounts.rows().collect(),
        }
    }

    /// What the metadata strip shows: the playing song, or the station and
    /// what it announces. Borrowed from the playback state; the strip in the
    /// bars and the pane layout's Metadata Strip panel both draw from it.
    pub(crate) fn strip_data(&self) -> widgets::track_info_strip::TrackInfoStripData<'_> {
        let (radio_name, radio_url, icy_artist, icy_title) = match &self.active_playback {
            crate::state::ActivePlayback::Radio(state) => (
                Some(state.station.name.as_str()),
                Some(state.station.stream_url.as_str()),
                state.icy_artist.as_deref(),
                state.icy_title.as_deref(),
            ),
            crate::state::ActivePlayback::Queue => (None, None, None, None),
        };
        widgets::track_info_strip::TrackInfoStripData {
            title: &self.playback.title,
            artist: &self.playback.artist,
            album: &self.playback.album,
            format_suffix: &self.playback.format_suffix,
            sample_rate: self.playback.sample_rate,
            bit_perfect_status: self.playback.bit_perfect_status,
            bit_perfect_holder: self.playback.bit_perfect_holder.as_deref(),
            bitrate: self.playback.bitrate,
            radio_name,
            radio_url,
            icy_artist,
            icy_title,
        }
    }

    /// What the player bar draws from, `width` px wide (`None`: across the
    /// window), and the Now Playing card in its place.
    pub(crate) fn player_bar_data(&self, width: Option<f32>) -> widgets::PlayerBarViewData {
        // Optional radio metadata mapping
        let (radio_name, icy_artist, icy_title) = match &self.active_playback {
            crate::state::ActivePlayback::Radio(state) => (
                Some(state.station.name.as_str()),
                state.icy_artist.as_deref(),
                state.icy_title.as_deref(),
            ),
            crate::state::ActivePlayback::Queue => (None, None, None),
        };

        let has_queue = !self.library.queue_songs.is_empty();

        // Mode-gated mini-player artwork handle — see
        // `Nokkvi::mini_player_artwork()` for the resolution rules. Gated on
        // `TrackInfoDisplay::MiniPlayer` inside the method so other strip
        // modes short-circuit before walking the queue.
        let mini_player_artwork: Option<iced::widget::image::Handle> = self.mini_player_artwork();

        let mut player_bar_data = widgets::PlayerBarViewData {
            playback_position: self.playback.position,
            playhead: self.playhead(),
            playback_duration: self.playback.duration,
            playback_playing: self.playback.playing,
            playback_paused: self.playback.paused,
            volume: self.settings.volume,
            has_queue,
            is_radio: self.active_playback.is_radio(),
            seekable: self.seek_available(),
            is_random_mode: self.modes.random,
            is_repeat_mode: self.modes.repeat,
            is_repeat_queue_mode: self.modes.repeat_queue,
            is_consume_mode: self.modes.consume,
            autoplay_enabled: self.settings.autoplay_enabled,
            eq_enabled: self.playback.eq_state.is_enabled(),
            sound_effects_enabled: self.settings.sound_effects_enabled,
            sfx_volume: self.settings.sfx_volume,
            crossfade_enabled: self.settings.crossfade_enabled,
            lyrics_mode: self.settings.lyrics_mode,
            lyrics_shown: self.lyrics_layer_wanted(),
            bit_perfect_mode: self.settings.bit_perfect,
            visualization_mode: self.settings.visualization_mode,
            // The lowered bar lays out against its own width: its modes cull
            // into the kebab from the window-width layout, and the width gates
            // (SFX slider, MiniPlayer sections) read the bar's width too.
            window_width: width.unwrap_or(self.window.width),
            top_separator: !matches!(self.chrome_place(Chrome::PlayerBar), ChromePlace::Panel(_)),
            // MiniPlayer remaps per the width-driven regime: the wide
            // three-section layout passes the mode-cull count through (modes
            // expand + cull individually like the normal bar), while the compact
            // layout folds every mode into one permanent kebab. Every other mode
            // uses the raw width-driven layout. `compute_layout` still owns
            // `self.player_bar_layout` — `effective_player_bar_layout` is a
            // render-only override.
            layout: crate::widgets::player_bar::effective_player_bar_layout(width.map_or(
                self.player_bar_layout,
                |width| {
                    crate::widgets::player_bar::compute_layout(
                        self.bar_fold_width(width),
                        self.player_bar_layout,
                    )
                },
            )),
            is_light_mode: crate::theme::is_light_mode(),
            show_close_to_tray: self.settings.show_tray_icon,
            private_mode: self.private_mode.is_on(),
            // For radio playback the station name lives on `radio_name` and
            // ICY values fill the title/artist slots — empty when no ICY has
            // arrived yet (vs. echoing the station name into slot 2). For
            // queue playback the fields carry the song metadata directly.
            track_title: if self.active_playback.is_radio() {
                icy_title.unwrap_or_default().to_string()
            } else {
                self.playback.title.clone()
            },
            track_artist: if self.active_playback.is_radio() {
                icy_artist.unwrap_or_default().to_string()
            } else {
                self.playback.artist.clone()
            },
            track_album: if self.active_playback.is_radio() {
                String::new()
            } else {
                self.playback.album.clone()
            },
            radio_name: radio_name.map(|s| s.to_string()),
            // Codec / sample-rate / bitrate for the MiniPlayer capsule end-caps
            // (same playback source the track info strip reads).
            format_suffix: self.playback.format_suffix.clone(),
            sample_rate: self.playback.sample_rate,
            bitrate: self.playback.bitrate,
            bit_perfect_status: self.playback.bit_perfect_status,
            bit_perfect_holder: self.playback.bit_perfect_holder.clone(),
            artwork_handle: mini_player_artwork,
            waveform: self.waveform_for_bar(),
            hamburger_open: matches!(
                self.open_menu,
                Some(crate::app_message::OpenMenu::Hamburger)
            ),
            player_modes_open: matches!(
                self.open_menu,
                Some(crate::app_message::OpenMenu::PlayerModes)
            ),
        };
        // The modes the user keeps in the kebab whatever the width, less,
        // with Show Active Mode Buttons on, the ones that are on right now
        // (read off the finished view data, so it is the button's own "on").
        player_bar_data.layout = player_bar_data.layout.with_menu_modes(
            crate::widgets::player_bar::menu_modes_in_force(
                &player_bar_data,
                self.bar_menu_modes(),
                self.settings.player_bar_show_active_modes,
            ),
        );
        // The app menu's button, where no navigation draws it.
        player_bar_data.layout = player_bar_data
            .layout
            .with_app_menu(self.bar_has_app_menu());
        player_bar_data
    }

    /// The width a player on its dock lays out in, `None` for the window's
    /// (Theater Mode's crosses the window, whatever is behind it): the slot
    /// list's while the bars are lowered beside the artwork column, or its
    /// pane's, less the scale it is drawn at there.
    pub(crate) fn docked_player_width(&self) -> Option<f32> {
        if self.theater.active {
            return None;
        }
        self.lowered_player_bar_width().or_else(|| {
            self.chrome_pane_width(Chrome::PlayerBar)
                .map(|width| width / self.player_bar_scale())
        })
    }

    /// Home screen layout (nav bar + content + player bar)
    fn home_view(&self) -> Element<'_, Message> {
        // Resolve the lowered player bar once per frame; the result threads
        // through `main_content` into each view's `*ViewData.bleed`, which
        // `BaseSlotListLayoutConfig.bleed` then carries into
        // `horizontal_layout`. Every nav layout below docks its chrome around
        // `main_content` with `dock_chrome`, whose shape is the same lowered
        // or not.
        let bleed = self.artwork_bleed();
        let lowered_bar_width = bleed.bottom;
        // A bar the pane layout docked on a pane lays out against that
        // pane's width, as the lowered bar does against the slot list's.
        // A bar that is a pane's own panel is drawn scaled up to the pane
        // (`player_bar_scale`), so it lays out in that much less width.
        let player_bar_scale = self.player_bar_scale();
        // Over the Cover: a bar lifted off its dock is drawn in a layer of
        // its own, at its host's width (`lifted_bar_layer`).
        let lifted_box = self.lifted_bar_box();
        let player_bar_width = match lifted_box {
            Some((host, _)) => Some(host.width),
            None => self.docked_player_width(),
        };

        let player_bar_data = self.player_bar_data(player_bar_width);

        // Shared strip data — borrows playback state, no clones needed.
        let strip_data = self.strip_data();

        // The player bar's info strip in the PlayerBar / PlayerBarAbove modes,
        // wrapped in the context menu for right-click actions (if not radio).
        // The bar docks it on its edge and draws the separator between it
        // and the controls.
        let player_strip: Option<widgets::PlayerBarStrip<'_>> =
            crate::theme::player_bar_strip_edge().map(|edge| widgets::PlayerBarStrip {
                edge,
                strip: widgets::context_menu::wrap_strip_context_menu(
                    widgets::track_info_strip::track_info_strip(
                        &strip_data,
                        Some(widgets::PlayerBarMessage::StripClicked),
                    ),
                    player_bar_data.is_radio,
                    self.strip_offers(),
                    self.is_current_track_starred(),
                    strip_context_state(&self.open_menu),
                    widgets::PlayerBarMessage::StripContextAction,
                    widgets::PlayerBarMessage::SetOpenMenu,
                ),
            });

        // Base layout (each docks its chrome around `main_content` with
        // `dock_chrome`):
        //   Top mode:  [nav_bar + strip?] + content + player_bar
        //   Side mode: row[sidebar, [strip?] + content + player_bar]
        //              (sidebar runs the full window height — strip + player
        //              are pushed RIGHT of the sidebar to match the flat
        //              redesign mockups)
        //   None mode: [strip?] + content + player_bar  (no sidebar)
        //   Lowered (any mode): the top chrome and player_bar sit over the
        //              slot list only and the artwork runs the window's full
        //              height beside them

        // Helper: build the optional top-area metadata strip as a single
        // Element. Returns `None` when the strip is hidden.
        //
        // `with_separator_above = false` → `TopBar` styling: bare strip with a
        // 1 px separator BELOW (visually divides strip from the content under
        // it). Used by side-nav (inside the right column) and none-nav (top of
        // the outer column).
        //
        // `with_separator_above = true` → `TopBarUnder` styling: 1 px separator
        // ABOVE the strip (matches the player-bar variant). Used by top-nav,
        // where the separator divides the nav row from the strip beneath it.
        let build_top_strip = |with_separator_above: bool| -> Option<Element<'_, Message>> {
            let visible = if with_separator_above {
                crate::theme::show_top_bar_under_strip()
            } else {
                crate::theme::show_top_bar_strip()
            };
            if !visible {
                return None;
            }
            let strip = if with_separator_above {
                widgets::track_info_strip::track_info_strip_with_separator(
                    &strip_data,
                    Some(Message::StripClicked),
                )
            } else {
                widgets::track_info_strip::track_info_strip(
                    &strip_data,
                    Some(Message::StripClicked),
                )
            };
            let wrapped: Element<'_, Message> = widgets::context_menu::wrap_strip_context_menu(
                strip,
                player_bar_data.is_radio,
                self.strip_offers(),
                self.is_current_track_starred(),
                strip_context_state(&self.open_menu),
                Message::StripContextAction,
                Message::SetOpenMenu,
            );
            if with_separator_above {
                Some(wrapped)
            } else {
                Some(column![wrapped, crate::theme::horizontal_separator::<Message>(1.0),].boxed())
            }
        };

        // Theater Mode: the now-playing panel fills the window and the player
        // (the bar, or the Now Playing card) rides above it. The nav, the strips, the elevated artwork and
        // `main_content` are all left out (nothing is torn down by omitting
        // them: the split view, the editor and the search come back as they
        // were).
        if self.theater.active {
            let chrome = match self.card_site() {
                Some(site @ CardSite::Theater(at)) => self.theater_card_chrome(
                    self.card_pane_with_menu(
                        self.card_at(&player_bar_data, site)
                            .map(Message::PlayerBar)
                            .boxed(),
                    ),
                    at,
                ),
                Some(CardSite::Cover(_) | CardSite::Pane(_) | CardSite::Dock(_)) | None => self
                    .theater_bar_chrome(
                        self.player_bar_with_menu(
                            widgets::player_bar(&player_bar_data, player_strip)
                                .map(Message::PlayerBar)
                                .boxed(),
                        ),
                    ),
            };
            return self.theater_view(chrome);
        }

        // The chrome docked above `main_content`: the nav bar with the
        // `TopBarUnder` strip row beneath it (top nav), or the strip row alone
        // (side / none nav). Lowered, the nav bar spans the slot list like the
        // player bar and lays out against that width (its tab and metadata
        // breakpoints), so the artwork column beside them runs the window's
        // full height.
        let top_chrome: Option<Element<'_, Message>> = if crate::theme::is_top_nav() {
            let nav_width = self.nav_bar_width();
            let line = self.nav_line();
            Some(
                iced::widget::Column::new()
                    .push(match line {
                        NavLine::TwoStrips => self.navigation_bar(nav_width, line),
                        NavLine::Held | NavLine::Shared(_) => self.one_strip(line, nav_width),
                    })
                    .extend(build_top_strip(true))
                    .boxed(),
            )
        } else {
            build_top_strip(false)
        };
        // Over the Cover's Card style: the Now Playing card in the bar's
        // place (on its cover), under its own right-click menu.
        let card_site = self.card_site();
        let player_bar = match card_site {
            Some(site @ CardSite::Cover(_)) => self.cover_card_with_menu(
                self.card_at(&player_bar_data, site)
                    .map(Message::PlayerBar)
                    .boxed(),
            ),
            // ... or in a pane of its own, scaled up to it below as the bar
            // is in its pane, or docked where the bar would be.
            Some(site @ (CardSite::Pane(_) | CardSite::Dock(_))) => self.card_pane_with_menu(
                self.card_at(&player_bar_data, site)
                    .map(Message::PlayerBar)
                    .boxed(),
            ),
            // Theater Mode's is drawn above, with the rest of it.
            Some(CardSite::Theater(_)) | None => self.player_bar_with_menu(
                widgets::player_bar(&player_bar_data, player_strip)
                    .map(Message::PlayerBar)
                    .boxed(),
            ),
        };
        // The card in its pane or at a dock stands in one layer over the
        // page (`standing_card_layer`); its place there is only kept free.
        let (player_bar, standing_card) = match self.standing_card() {
            Some(at) => (
                iced::widget::Space::new()
                    .width(Length::Fill)
                    .height(Length::Fixed(at.card.height))
                    .boxed(),
                Some((player_bar, at)),
            ),
            None => (player_bar, None),
        };
        // Each bar goes where the pane layout docks it (`chrome_place`): a
        // window edge, around the content, or an edge of one pane, inside
        // the grid. On a shared edge the navigation is the outer one. While
        // the layout editor is open a bar it can move carries its handle.
        let mut window_bars = WindowBars::default();
        let mut pane_chrome: Vec<crate::layout_view::PaneChrome<'_>> = Vec::new();
        let mut panel_bar: Option<Element<'_, Message>> = None;
        let (docked_bar, lifted_bar) = match lifted_box {
            Some(_) => (None, Some(player_bar)),
            // Lifted but withheld in the editor: drawn in neither place (its
            // dock keeps no room for it).
            None if self.bar_withheld() => (None, None),
            None => (Some(player_bar), None),
        };
        let bars = [
            (Chrome::NavBar, top_chrome),
            (Chrome::PlayerBar, docked_bar),
        ];
        for (chrome, bar) in bars {
            let Some(bar) = bar else {
                continue;
            };
            let place = self.chrome_place(chrome);
            // A docked card stands in its band: the gap to the page and the
            // margin to the edge are drawn with it.
            let bar = match (chrome, card_site) {
                (Chrome::PlayerBar, Some(CardSite::Dock(_))) => {
                    crate::widgets::cover_card::dock_frame(bar, place.edge())
                }
                (
                    Chrome::PlayerBar,
                    Some(CardSite::Cover(_) | CardSite::Pane(_) | CardSite::Theater(_)) | None,
                )
                | (Chrome::NavBar, _) => bar,
            };
            let bar = self.chrome_with_handle(chrome, bar);
            match place {
                ChromePlace::Window(edge) => window_bars.dock(chrome, edge, bar),
                ChromePlace::Pane(pane, edge) => {
                    pane_chrome.push(crate::layout_view::PaneChrome { pane, edge, bar });
                }
                // The bar is a pane's own panel: the grid draws it there.
                // The player bar there is drawn as large as the pane has
                // room for.
                // The card's layer draws it over its empty pane.
                ChromePlace::Panel(_) if standing_card.is_some() => panel_bar = Some(bar),
                ChromePlace::Panel(_) => {
                    let scaled = crate::widgets::scaled::Scaled::new(bar, player_bar_scale);
                    // The card keeps its pane's margin around it
                    // (`card_pane_rect` is what it is fitted to).
                    panel_bar = Some(match card_site {
                        Some(CardSite::Pane(_)) => crate::widgets::cover_card::pane_frame(
                            scaled,
                            self.card_margin_now().unwrap_or_default(),
                        ),
                        Some(CardSite::Cover(_) | CardSite::Dock(_) | CardSite::Theater(_))
                        | None => scaled.boxed(),
                    });
                }
            }
        }
        // The sidebar, built once and drawn where the pane layout docked it:
        // a side of the window (below), or a side of one pane (the grid).
        let side_nav_place = self.side_nav_place();
        let mut window_side_nav: Option<Element<'_, Message>> = side_nav_place.map(|place| {
            let side_data = self.side_nav_view_data(match place {
                SideNavPlace::Window(edge) | SideNavPlace::Pane(_, edge) => edge == SideEdge::Right,
            });
            self.side_nav_with_handle(
                widgets::side_nav_bar(side_data)
                    .map(map_nav_bar_message)
                    .boxed(),
            )
        });
        let pane_side_nav = match side_nav_place {
            Some(SideNavPlace::Pane(pane, edge)) => window_side_nav
                .take()
                .map(|nav| crate::layout_view::PaneSideNav { pane, edge, nav }),
            Some(SideNavPlace::Window(_)) | None => None,
        };
        let docked = Self::dock_chrome(
            self.main_content(
                bleed,
                crate::layout_view::PaneDocked {
                    bars: pane_chrome,
                    side_nav: pane_side_nav,
                    panel_bar,
                },
            ),
            window_bars,
            lowered_bar_width,
            (
                self.window_chrome_height(ChromeEdge::Top),
                self.window_chrome_height(ChromeEdge::Bottom),
            ),
        );

        // Side-nav mode: the sidebar runs the FULL window height beside the
        // column of strip, content and player bar, on the window's left edge
        // or wherever the pane layout docked it (`side_nav_place`). On a
        // pane it was handed to the grid above. Top and None mode: no
        // sidebar, so the docked chrome and content span the window.
        let base_layer: Element<'_, Message> = match (window_side_nav, side_nav_place) {
            (Some(side_nav), Some(SideNavPlace::Window(SideEdge::Left))) => {
                iced::widget::row![side_nav, docked]
                    .height(Length::Fill)
                    .boxed()
            }
            (Some(side_nav), Some(SideNavPlace::Window(SideEdge::Right))) => {
                iced::widget::row![docked, side_nav]
                    .height(Length::Fill)
                    .boxed()
            }
            (Some(_), Some(SideNavPlace::Pane(..)) | None) | (None, _) => docked,
        };

        // The visualizer (and boat) overlay rides on the player bar across
        // its span: right of the side nav's full-height sidebar, or the
        // bars/lines bleed under the icons, and beside a lowered bar over the
        // list only, clear of the artwork column.
        // Under it the card, which a cover's Reflection spills over where it
        // stands below that cover.
        let stack = self.bottom_band_layers(
            Stack::new()
                .push(base_layer)
                .push(self.standing_card_layer(standing_card, player_bar_scale)),
        );
        // The lifted player bar: one layer at a fixed index, there or not.
        let stack = stack.push(match card_site {
            Some(CardSite::Cover(place)) => Self::cover_card_layer(
                lifted_bar,
                place.clip,
                |out| place.slid(out),
                &self.lifted_bar,
            ),
            Some(CardSite::Pane(_) | CardSite::Dock(_) | CardSite::Theater(_)) | None => {
                self.lifted_bar_layer(lifted_bar, lifted_box)
            }
        });
        let stack = stack.push(self.gap_dots_layer());
        let stack = stack.push(self.library_popover());
        // Where a bar carried in the layout editor would land.
        let stack = match self.chrome_drop_highlight() {
            Some(highlight) => stack.push(highlight),
            None => stack,
        };
        // A pane carried by its title bar: its place and a tag at the cursor.
        self.pane_drag_layers()
            .into_iter()
            .fold(stack, Stack::push)
            .boxed()
    }

    /// The Now Playing card in its pane or at a dock, at the place it has
    /// there (`standing_card`), or a placeholder, so the home stack keeps one
    /// layer count. One layer for both, whatever the page: iced keeps a
    /// widget's state by its place in the tree, so a card drawn inside the
    /// pane grid here and beside the page there was built anew as Settings
    /// opened (its title scrolled from the start, a held seek was lost).
    ///
    /// It is opaque to the pointer, so a press on the card reaches nothing
    /// under it, the grid included: the card in its pane says itself that the
    /// pane was pressed (`PaneClicked`), as `PressFirst` does for the other
    /// panes.
    fn standing_card_layer<'a>(
        &self,
        card: Option<(
            Element<'a, Message>,
            crate::update::bar_over_cover::StandingCard,
        )>,
        scale: f32,
    ) -> Element<'a, Message> {
        use nokkvi_data::types::pane_layout::PanelKind;

        use crate::widgets::{
            overflow_pin::OverflowPin, pointer_gate::PointerGate, press_first::PressFirst,
            scaled::Scaled,
        };
        let Some((card, at)) = card else {
            return iced::widget::Space::new()
                .width(Length::Fill)
                .height(Length::Fill)
                .boxed();
        };
        let pane = matches!(self.card_site(), Some(CardSite::Pane(_)))
            .then(|| self.layout.pane_of(PanelKind::NowPlayingCard))
            .flatten();
        let card = PressFirst::maybe(
            iced::widget::opaque(Scaled::new(card, scale)),
            pane.map(|pane| Message::Layout(crate::app_message::LayoutMessage::PaneClicked(pane))),
        );
        let crate::update::bar_over_cover::StandingCard { card: at, clip } = at;
        // The inner pin's bounds are the clip, and its layer the scissor.
        let in_clip = container(
            OverflowPin::new(
                // The divider over the card is pulled down onto it: the gate
                // leaves the grid the pointer of a drag begun beside the card.
                container(PointerGate::new(card, true))
                    .width(Length::Fixed(at.width))
                    .height(Length::Fixed(at.height)),
            )
            .position(iced::Point::new(at.x - clip.x, at.y - clip.y)),
        )
        .width(Length::Fixed(clip.width))
        .height(Length::Fixed(clip.height));
        OverflowPin::new(in_clip).position(clip.position()).boxed()
    }

    /// The player bar lifted over a cover (Over the Cover), or a placeholder
    /// while it is docked, so the home stack keeps one layer count. The bar
    /// is placed on its host's edge (`lifted_bar_box`) inside a box the size
    /// of the host, whose `OverflowPin` scissors it to the host for real
    /// (a container's `clip` is no scissor), and slides off that edge as it
    /// hides (`TransientChrome`, translated, never resized). It is opaque to
    /// the pointer over its own rectangle while it shows: a press, a wheel
    /// or a right-click on it never reaches the cover underneath, while the
    /// cover keeps everything outside it (its own right-click menu
    /// included). Hidden or sliding away it takes no new press, hover or
    /// wheel (`PointerGate`), and the gate's bounds are the host, so the part
    /// of a sliding bar past the host's edge takes none either; a drag it
    /// took while shown keeps the pointer to its release.
    fn lifted_bar_layer<'a>(
        &self,
        bar: Option<Element<'a, Message>>,
        place: Option<(iced::Rectangle, crate::update::bar_over_cover::LiftEdge)>,
    ) -> Element<'a, Message> {
        use crate::{
            state::TransientChrome,
            widgets::{overflow_pin::OverflowPin, pointer_gate::PointerGate},
        };
        let (Some(bar), Some((host, edge))) = (bar, place) else {
            return iced::widget::Space::new()
                .width(Length::Fill)
                .height(Length::Fill)
                .boxed();
        };
        let bar_at = crate::update::bar_over_cover::bar_slid_rect(
            host,
            edge,
            self.lifted_bar.offset(std::time::Instant::now()),
        );
        let in_host = container(PointerGate::new(
            OverflowPin::new(iced::widget::opaque(bar))
                .position(iced::Point::new(0.0, bar_at.y - host.y)),
            self.lifted_bar.chrome.is_shown(),
        ))
        .width(Length::Fixed(host.width))
        .height(Length::Fixed(host.height));
        OverflowPin::new(in_host)
            .position(iced::Point::new(host.x, host.y))
            .boxed()
    }

    /// The Now Playing card at `slid(offset)` as `chrome` slides (the lifted
    /// bar's, or Theater Mode's), or the docked placeholder: the lifted bar's
    /// layer for the Card style. The box is the card's `clip`
    /// (`CardPlace::clip`: the cover, or the card's own slot in the middle), so
    /// its `OverflowPin` scissors the card to it and its `PointerGate` takes
    /// the pointer only inside it, and the card rises into place from past
    /// the cover's edge or from under its slot
    /// ([`crate::widgets::cover_card::card_slid_rect`]).
    fn cover_card_layer<'a>(
        card: Option<Element<'a, Message>>,
        clip: iced::Rectangle,
        slid: impl Fn(f32) -> iced::Rectangle,
        chrome: &impl crate::state::TransientChrome,
    ) -> Element<'a, Message> {
        use crate::widgets::{overflow_pin::OverflowPin, pointer_gate::PointerGate};
        let Some(card) = card else {
            return iced::widget::Space::new()
                .width(Length::Fill)
                .height(Length::Fill)
                .boxed();
        };
        let card_at = slid(chrome.offset(std::time::Instant::now()));
        let in_clip = container(PointerGate::new(
            OverflowPin::new(iced::widget::opaque(card))
                .position(iced::Point::new(card_at.x - clip.x, card_at.y - clip.y)),
            chrome.motion().is_shown(),
        ))
        .width(Length::Fixed(clip.width))
        .height(Length::Fixed(clip.height));
        OverflowPin::new(in_clip)
            .position(iced::Point::new(clip.x, clip.y))
            .boxed()
    }

    /// The card's heart and stars: the playing song, its star and its
    /// rating, read off its queue row; `None` with no song playing (a
    /// station, nothing queued), where the card draws neither. A song whose
    /// row is not loaded yet has no rating (`None`): its stars draw empty
    /// and take no press.
    pub(crate) fn cover_card_song(&self) -> Option<crate::widgets::cover_card::CardSong> {
        let song = self.playing().song()?;
        let row = self.queue_row(song);
        Some(crate::widgets::cover_card::CardSong {
            id: song.song_id.to_owned(),
            starred: row.is_some_and(|row| row.starred),
            rating: row.map(|row| u8::try_from(row.rating.unwrap_or(0).min(5)).unwrap_or(5)),
        })
    }

    /// The mode keys standing on the card now, the ones held under the
    /// pointer included.
    pub(crate) fn standing_card_keys(
        &self,
        bar: &widgets::PlayerBarViewData,
    ) -> widgets::player_bar::CardKeys {
        widgets::player_bar::card_mode_keys(
            bar,
            self.settings.player_bar_card_keys,
            self.card_hold.keys.as_ref(),
        )
    }

    /// The Now Playing card at `site`, fitted to its room
    /// ([`CardSite::room`]), on the ground the Card Surface setting picks
    /// over its cover (none in a pane or docked). In a pane of its own
    /// (`PanelKind::NowPlayingCard`) the caller draws it at its scale there
    /// (`player_bar_scale`), and its ⋯ opens below it in the window's top
    /// half.
    fn card_at(
        &self,
        bar: &widgets::PlayerBarViewData,
        site: CardSite,
    ) -> Element<'static, widgets::PlayerBarMessage> {
        use crate::widgets::cover_card::{self, CoverCardData};
        let (host, at_top) = match site {
            CardSite::Cover(place) => (Some(place.host), place.at_top()),
            CardSite::Pane(card) | CardSite::Dock(card) => {
                (None, card.center_y() < self.window.height / 2.0)
            }
            CardSite::Theater(_) => (None, false),
        };
        cover_card::cover_card(CoverCardData {
            bar,
            song: self.cover_card_song(),
            rating_stars: self.settings.player_bar_card_rating,
            mode_keys: self.settings.player_bar_card_keys,
            keys: self.standing_card_keys(bar),
            format_info: match site {
                CardSite::Theater(_) => widgets::track_info_strip::FormatPlace::in_theater(),
                CardSite::Cover(_) | CardSite::Pane(_) | CardSite::Dock(_) => {
                    widgets::track_info_strip::FormatPlace::now()
                }
            },
            song_menu: crate::widgets::context_menu::open_state_for(
                self.open_menu.as_ref(),
                &crate::app_message::ContextMenuId::CoverCardSong,
            ),
            menu_open: self.open_menu.is_some(),
            song_offers: self.strip_offers(),
            ground: self.cover_card_ground(host),
            cover: self.cover_card_cover(std::time::Instant::now()),
            room: site.room(),
            surface: self.settings.player_bar_card_surface,
            corners: self.settings.player_bar_card_corners,
            visualizer: self.card_visualizer(site),
            at_top,
        })
    }

    /// What the card at `site` draws of the visualizer, while the mode that
    /// is on is placed in the card.
    pub(crate) fn card_visualizer(
        &self,
        site: CardSite,
    ) -> Option<crate::widgets::cover_card::CardVisualizer> {
        use crate::state::TransientChrome;
        let viz = self.visualizer.as_ref()?;
        let cfg = self.visualizer_config.read();
        let mode = self.visualizer_slots(&cfg).card?;
        let theme: crate::visualizer_config::ThemeBarColors =
            crate::theme::get_visualizer_colors().into();
        let (scale, shown) = match site {
            CardSite::Cover(_) => (1.0, 1.0 - self.lifted_bar.offset(std::time::Instant::now())),
            CardSite::Pane(_) | CardSite::Dock(_) => (self.player_bar_scale(), 1.0),
            // No mode is placed on it (`visualizer_slots_for`).
            CardSite::Theater(_) => return None,
        };
        Some(crate::widgets::cover_card::CardVisualizer {
            viz: viz.clone(),
            mode,
            height_percent: cfg.card_height_percent,
            over_cover: cfg.card_over_cover,
            colors: crate::widgets::visualizer::drawn_shades(mode, &cfg, &theme),
            scale,
            shown,
        })
    }

    /// The card's ground: the Card Surface setting, read against what the
    /// cover's job has read. Frosted draws wherever the card sits: its ground
    /// is a picture, plainly of the playing cover. A Tinted card over a cover
    /// that is not the playing one (Browsing Art following a view) is Theme:
    /// a colour alone there reads as that cover's, and it would be another
    /// album's. In a pane or docked (`host` `None`) it keeps the setting:
    /// the colour is the playing song's, which the card names, and no other
    /// picture sits under it to contradict it. Tinted is Theme until the
    /// cover's colour is read, then fades it in.
    pub(crate) fn cover_card_ground(
        &self,
        host: Option<crate::update::bar_over_cover::BarHost>,
    ) -> crate::widgets::cover_card::CardGround {
        use nokkvi_data::types::player_settings::CoverCardSurface;

        use crate::widgets::cover_card::CardGround;
        match self.settings.player_bar_card_surface {
            CoverCardSurface::Tinted
                if host.is_none_or(|host| self.host_shows_playing_cover(host)) =>
            {
                self.cover_card_tint()
                    .and_then(|t| t.tint)
                    .map_or(CardGround::Theme, |tones| CardGround::Tinted {
                        color: crate::update::cover_card::tone_under(crate::theme::fg0(), tones),
                        shown: self.cover_card_ground_shown(std::time::Instant::now()),
                    })
            }
            CoverCardSurface::Tinted | CoverCardSurface::Theme => CardGround::Theme,
            CoverCardSurface::Frosted => CardGround::Frosted,
        }
    }

    /// The player bar under its right-click menu: the settings that shape
    /// the bar (`pane_setting_menu(PanelKind::PlayerBar)`: the Player Style,
    /// the seek bar's style, the mode buttons it shows, Reset to Defaults), a second door
    /// to its Settings section like a pane's menu. A menu inside the bar
    /// keeps its own right press (the metadata strip's song menu).
    fn player_bar_with_menu<'a>(&'a self, bar: Element<'a, Message>) -> Element<'a, Message> {
        use nokkvi_data::types::pane_layout::PanelKind;
        self.chrome_with_settings_menu(
            bar,
            crate::app_message::ContextMenuId::PlayerBar,
            self.pane_setting_menu(PanelKind::PlayerBar),
        )
        .boxed()
    }

    /// The Now Playing card under its own right-click menu
    /// (`cover_card_menu`: the settings that shape the card, none of the
    /// docked bar's). Its song row keeps its own right press (the song's
    /// menu, `widgets::cover_card`).
    fn cover_card_with_menu<'a>(&'a self, card: Element<'a, Message>) -> Element<'a, Message> {
        self.chrome_with_settings_menu(
            card,
            crate::app_message::ContextMenuId::CoverCard,
            self.cover_card_menu(),
        )
        .tightening(PanelMenuEntry::view_with_air)
        .boxed()
    }

    /// The Now Playing card in a pane of its own, or docked in the bar's
    /// place, under that pane's menu (the Player Style, the card's surface and
    /// its seek bar's style). It is the player there, so it opens under the
    /// bar's id.
    fn card_pane_with_menu<'a>(&'a self, card: Element<'a, Message>) -> Element<'a, Message> {
        use nokkvi_data::types::pane_layout::PanelKind;
        self.chrome_with_settings_menu(
            card,
            crate::app_message::ContextMenuId::PlayerBar,
            self.pane_setting_menu(PanelKind::NowPlayingCard),
        )
        .tightening(PanelMenuEntry::view_with_air)
        .boxed()
    }

    /// `settings`, one of the card's menus, under the preset controls while
    /// MilkDrop plays on the card's cover: they act on what the card shows,
    /// and its settings are a long list to reach past.
    pub(crate) fn with_card_presets(
        &self,
        mut settings: Vec<Vec<PanelMenuEntry<Message>>>,
    ) -> Vec<Vec<PanelMenuEntry<Message>>> {
        let on_card = self.visualizer_slots(&self.visualizer_config.read()).card
            == Some(widgets::visualizer::VisualizationMode::Milkdrop);
        if on_card {
            settings.insert(0, self.milkdrop_preset_rows());
        }
        settings
    }

    /// The MilkDrop preset controls of a panel's menu (Next, Previous,
    /// Choose, Lock, Favorite, Hide).
    fn milkdrop_preset_rows(&self) -> Vec<PanelMenuEntry<Message>> {
        widgets::context_menu::milkdrop_panel_entries(
            self.milkdrop.locked,
            self.milkdrop
                .on_screen
                .as_deref()
                .is_some_and(|name| self.milkdrop.library.is_favorite(name)),
            |c| Message::Milkdrop(crate::app_message::MilkdropMessage::Control(c)),
        )
    }

    /// `base` under a right-click menu of settings `groups`, as `id`. A menu
    /// inside `base` keeps its own right press.
    fn chrome_with_settings_menu<'a>(
        &'a self,
        base: Element<'a, Message>,
        id: crate::app_message::ContextMenuId,
        groups: Vec<Vec<PanelMenuEntry<Message>>>,
    ) -> widgets::context_menu::ContextMenu<'a, PanelMenuEntry<Message>, Message> {
        use crate::widgets::context_menu;
        let entries = context_menu::join_panel_groups(groups);
        let (is_open, position, on_change) =
            context_menu::panel_menu_open_state(id, self.open_menu.as_ref(), Message::SetOpenMenu);
        context_menu::context_menu(
            base,
            entries,
            |entry, _length| entry.view(),
            is_open,
            position,
            on_change,
        )
        .inner_menus_first()
    }

    /// Theater Mode's layout (see `update/theater.rs`). A fixed five-layer
    /// `Stack`, because `Stack` matches child state by position: the panel,
    /// the split ([`Self::theater_stage`], real or empty), the two bottom-band layers (real or placeholder), and the `chrome`, which
    /// stays mounted at the same index and only moves.
    fn theater_view<'a>(&'a self, chrome: Element<'a, Message>) -> Element<'a, Message> {
        let now = std::time::Instant::now();
        let menu_open = self.open_menu.is_some();
        // The cursor hides on idle, as in a video player. `mouse_area` applies
        // this only where the content reports no interaction of its own, and
        // any other interaction (leaving theater included) restores it.
        let panel = iced::widget::mouse_area(self.theater_panel()).interaction(
            if crate::update::theater::cursor_hidden(&self.theater, now, menu_open) {
                iced::mouse::Interaction::Hidden
            } else {
                iced::mouse::Interaction::None
            },
        );

        self.bottom_band_layers(Stack::new().push(panel.boxed()).push(self.theater_layer()))
            .push(chrome)
            .boxed()
    }

    /// Whether the split draws a visualizer, on its cover or behind it. The
    /// panel under it draws none then, but its menu is the whole window's.
    pub(crate) fn split_plays_visualizer(&self) -> bool {
        self.theater_split_drawn()
            && self
                .over_cover_overlays_for(crate::update::layout::OverCoverHost::NowPlaying)
                .0
                .is_some()
    }

    /// [`Self::theater_stage`] as a layer of [`Self::theater_view`].
    pub(crate) fn theater_layer(&self) -> Element<'_, Message> {
        crate::widgets::overflow_pin::OverflowPin::new(self.theater_stage()).boxed()
    }

    /// Theater Mode's split over its panel (ui-theater-split.md): the
    /// moving light over the whole window, the cover on its way to the left
    /// and the words on the right. An empty layer while the window is not
    /// split. No part of it takes the pointer but a plain sheet's wheel, so
    /// the panel under it keeps its menu and the hiding cursor.
    ///
    /// The panel under it draws neither the lyrics nor the visualizer then
    /// ([`Self::playing_panel`]).
    fn theater_stage(&self) -> Element<'_, Message> {
        use nokkvi_data::types::player_settings::CoverPaneFit;

        use crate::{
            theme,
            update::theater_split::between,
            widgets::{
                base_slot_list_layout::{ArtworkPlaceholder, split_cover, visualizer_layer},
                lyrics_viewport::{SheetFit, lyrics_text_layer, words_clearing},
                overflow_pin::OverflowPin,
                theater_light::{TheaterLight, theater_light},
                visualizer::VisualizationMode,
            },
        };
        let split = &self.theater.split;
        let now = split.drawn_at();
        let (Some(places), true) = (self.theater_split_places(), split.shows(now)) else {
            return iced::widget::Space::new().boxed();
        };
        let (width, height) = (self.window.width, self.window.height);
        let whole = iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(width, height));
        let progress = split.progress(now);
        let over_cover =
            self.over_cover_overlays_for(crate::update::layout::OverCoverHost::NowPlaying);
        let (milkdrop, on_cover, boat) = match over_cover {
            (Some((viz, VisualizationMode::Milkdrop, share)), _) => {
                (Some((viz, VisualizationMode::Milkdrop, share)), None, None)
            }
            // The visualizer's targets are built for one size: it steps out
            // while the cover moves.
            (on_cover, boat) if !split.moving(now) => (None, on_cover, boat),
            _ => (None, None, None),
        };
        let behind_milkdrop = milkdrop.is_some();
        let ink = self.split_ink(behind_milkdrop);

        // The background.
        let mut stage = Stack::new().width(Length::Fill).height(Length::Fill);
        let ground = match (split.colors_at(now), milkdrop) {
            (_, Some(milkdrop)) => iced::widget::stack![
                OverflowPin::new(
                    container(iced::widget::Space::new())
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .style(move |_theme| container::Style {
                            background: Some(ink.halo.into()),
                            ..Default::default()
                        })
                ),
                OverflowPin::new(visualizer_layer(&milkdrop, width, height)),
                OverflowPin::new(words_clearing(places.words, width, ink.halo)),
            ]
            .boxed(),
            (Some(colors), None) => theater_light(TheaterLight {
                colors,
                clock: split.light_clock,
                words: (
                    places.words.x / width,
                    (places.words.x + places.words.width) / width,
                ),
                // A cover that fills the window hides what comes up behind it;
                // round a square one the light fades in over its gaps, ahead of
                // the cover, which would else leave a copy of itself behind.
                opacity: match theme::theater_cover_fit() {
                    CoverPaneFit::Crop | CoverPaneFit::Stretch => 1.0,
                    CoverPaneFit::Native => (progress * 12.0).min(1.0),
                },
                day: Self::light_is_day(),
            }),
            (None, None) => iced::widget::Space::new().boxed(),
        };
        // Pinned like the two above it: a `Stack` places none of its layers.
        stage = stage.push(OverflowPin::new(ground).boxed());

        // The words, under the cover: it crosses them clean on its way.
        let sheet = crate::widgets::lyrics_viewport::LyricsPanelData {
            ink: Some(ink),
            fit: SheetFit::Column,
            opacity: split.words(now),
            arrival: split.sheet_arrival(self.split_sheet_song(), now),
            empty_message: None,
            ..self.lyrics_sheet_data()
        };
        stage = stage.push(
            OverflowPin::new(lyrics_text_layer(
                sheet,
                Some(|delta| Message::Queue(views::QueueMessage::LyricsWheel(delta))),
                places.words.width,
                places.words.height,
            ))
            .position(places.words.position())
            .boxed(),
        );

        // The cover, from where the panel has it. MilkDrop hides the panel's,
        // so there it fades in where it goes.
        let fit = theme::theater_cover_fit();
        let from = match fit {
            CoverPaneFit::Crop | CoverPaneFit::Stretch => whole,
            CoverPaneFit::Native => {
                let side = width.min(height);
                iced::Rectangle::new(
                    iced::Point::new((width - side) / 2.0, (height - side) / 2.0),
                    iced::Size::new(side, side),
                )
            }
        };
        let (at, opacity) = if behind_milkdrop {
            (places.cover, progress)
        } else {
            (between(from, places.cover, progress), 1.0)
        };
        let content_fit = match fit {
            CoverPaneFit::Stretch => iced::ContentFit::Fill,
            CoverPaneFit::Crop | CoverPaneFit::Native => iced::ContentFit::Cover,
        };
        stage = stage.push(
            OverflowPin::new(split_cover(
                self.sharp_playing_cover(),
                ArtworkPlaceholder::Ship,
                content_fit,
                at.size(),
                opacity,
                progress,
                Self::light_is_day() && !behind_milkdrop,
                on_cover.as_ref(),
                boat,
            ))
            .position(at.position())
            .boxed(),
        );
        stage.boxed()
    }

    /// Theater Mode's exit icon. Its own hover flag holds the chrome like the
    /// player's does.
    fn theater_exit_icon<'a>() -> Element<'a, Message> {
        use crate::app_message::TheaterMessage;
        iced::widget::mouse_area(crate::widgets::theater_corner::corner_button(
            "assets/icons/minimize-2.svg",
            Message::Theater(TheaterMessage::Exit),
        ))
        .on_enter(Message::Theater(TheaterMessage::CornerHover(true)))
        .on_exit(Message::Theater(TheaterMessage::CornerHover(false)))
        .boxed()
    }

    /// Theater Mode's chrome where the player is the Now Playing card: the
    /// `card` bottom centre, drawn at `at.scale`, and the exit icon in the
    /// window's corner at its own size ([`TheaterCard::corner`]), under the
    /// card. Both only move, as the bar does; the card's layer is the lifted
    /// one's (`cover_card_layer`), so a hidden or leaving card takes no press.
    /// Always scaled, at 1 too: a window dragged past that size keeps the card
    /// it has.
    ///
    /// [`TheaterCard::corner`]: crate::update::theater_card::TheaterCard::corner
    fn theater_card_chrome<'a>(
        &self,
        card: Element<'a, Message>,
        at: crate::update::theater_card::TheaterCard,
    ) -> Element<'a, Message> {
        use crate::{
            state::TransientChrome,
            widgets::{overflow_pin::OverflowPin, scaled::Scaled},
        };
        let icon = match at.corner(self.theater.offset(std::time::Instant::now())) {
            Some(icon) => OverflowPin::new(Self::theater_exit_icon())
                .position(icon.position())
                .boxed(),
            None => iced::widget::Space::new().boxed(),
        };
        let card = Scaled::new(
            Self::cover_card_layer(Some(card), at.area, |out| at.slid(out), &self.theater),
            at.scale,
        );
        Stack::new()
            .push(icon)
            .push(card.boxed())
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed()
    }

    /// Theater Mode's chrome where the player is a bar: the bar along the
    /// bottom edge, the exit icon above its right end.
    fn theater_bar_chrome<'a>(&self, player_bar: Element<'a, Message>) -> Element<'a, Message> {
        use crate::widgets::{
            overflow_pin::OverflowPin,
            theater_corner::{CORNER_BUTTON_SIZE, CORNER_INSET},
        };
        let now = std::time::Instant::now();
        // The chrome is translated, never resized: a `Column` spacer would
        // squash a `Fixed`-height bar instead of moving it (and `pin` has the
        // same squash), so `OverflowPin` lays the bar out at full size and
        // moves it.
        //
        // No `on_move`: `mouse_area` publishes it whenever its BOUNDS change
        // under a parked cursor, so a sliding bar would publish every frame,
        // each message would move the bar again, and iced would loop its
        // redraw ("More than 3 consecutive RedrawRequested events produced
        // layout invalidation"). Enter / exit suffice because the bar really
        // leaves the window while unfocused: its exit and re-entry fire as it
        // slides out and back in under a parked cursor. `Idle` makes the bar
        // opaque to the pointer, so a right-click on it never reaches the
        // panel's menu beneath.
        // The exit icon rides above the bar's right end and slides with it.
        let corner_row = container(Self::theater_exit_icon())
            .width(Length::Fill)
            .align_x(iced::alignment::Horizontal::Right)
            .padding(iced::Padding {
                top: 0.0,
                right: CORNER_INSET,
                bottom: CORNER_INSET,
                left: 0.0,
            });
        let chrome_h = widgets::player_bar::player_bar_height() + CORNER_BUTTON_SIZE + CORNER_INSET;
        let bar = iced::widget::mouse_area(player_bar)
            .on_enter(Message::Theater(
                crate::app_message::TheaterMessage::BarHover(true),
            ))
            .on_exit(Message::Theater(
                crate::app_message::TheaterMessage::BarHover(false),
            ))
            .interaction(iced::mouse::Interaction::Idle);
        let chrome = column![corner_row, bar].width(Length::Fill);
        let offset = crate::update::theater::slide_offset(self.theater.chrome, now);
        OverflowPin::new(chrome)
            .position(iced::Point::new(
                0.0,
                self.window.height - chrome_h + offset * chrome_h,
            ))
            .boxed()
    }

    /// Theater Mode's now-playing panel, as large as the window (see
    /// [`Self::playing_panel`]).
    fn theater_panel(&self) -> Element<'_, Message> {
        self.playing_panel(PlayingSurface::Theater)
    }

    /// A panel showing the PLAYING subject (never the centred row), built by
    /// the shared artwork panel helper from up to three layers: the cover,
    /// the over-cover visualizer and the lyrics.
    ///
    /// Theater Mode fills the window with all three, and the pane layout's
    /// Now Playing panel stacks them in a pane. Cover, Visualizer and Lyrics
    /// are the same panel with one layer each, so the three can sit in panes
    /// of their own. A layer draws in one place at a time: with a Visualizer
    /// or Lyrics panel on screen, Now Playing leaves that layer to it
    /// (`over_cover_host`, `lyrics_host`).
    ///
    /// The panel stands in the middle of its field, which fills the pane or
    /// the window: a cover at Native Shape is a square and they rarely are.
    /// The right-click menu is the whole field's. Theater Mode's expand icon,
    /// on the panes that show the cover, is the cover's: it sits in its
    /// corner.
    ///
    /// Radio shows the station's art or the tower glyph, and no lyrics.
    pub(crate) fn playing_panel(&self, surface: PlayingSurface) -> Element<'_, Message> {
        use crate::{
            app_message::ContextMenuId,
            update::layout::OverCoverHost,
            widgets::{
                base_slot_list_layout::{
                    ArtworkPlaceholder, artwork_outer_bg, centred_on_field, cover_backdrop,
                    single_artwork_panel_with_visualizer, wrap_with_panel_menu,
                },
                context_menu::panel_menu_open_state,
            },
        };

        let is_radio = self.active_playback.is_radio();
        let cover_hidden = self.playing_cover_hidden(surface);
        let placeholder = if cover_hidden {
            ArtworkPlaceholder::Backdrop
        } else if is_radio {
            ArtworkPlaceholder::RadioTower
        } else {
            ArtworkPlaceholder::Blank
        };
        let shape = self.playing_panel_shape(surface);
        let split = self.theater_split_drawn();
        let (over_art, boat) = match surface {
            // The split draws them ([`Self::theater_stage`]): their one
            // renderer draws in one place a frame.
            PlayingSurface::Theater if split => (None, None),
            PlayingSurface::Theater | PlayingSurface::NowPlaying => {
                self.over_cover_overlays_for(OverCoverHost::NowPlaying)
            }
            PlayingSurface::Artwork => self.over_cover_overlays_for(OverCoverHost::Artwork),
            PlayingSurface::Visualizer => {
                let (over_art, boat) = self.over_cover_overlays_for(OverCoverHost::Visualizer);
                // The pane is the visualizer's own: Bars and Lines take its
                // whole height, not the share the Visualizer Height setting
                // gives them over a cover.
                (over_art.map(|(viz, mode, _)| (viz, mode, 1.0)), boat)
            }
            PlayingSurface::Lyrics => (None, None),
        };
        let entries = self.playing_panel_menu(surface, over_art.is_some());
        // Theater Mode's panel is alone on screen; the pane layout's can all
        // be up at once, so each has its own menu.
        let menu_id = surface
            .panel()
            .map_or(ContextMenuId::TheaterPanel, ContextMenuId::LayoutPanel);
        let (menu_open, menu_position, on_menu_change) =
            panel_menu_open_state(menu_id, self.open_menu.as_ref(), Message::SetOpenMenu);

        let panel = single_artwork_panel_with_visualizer(
            self.surface_cover(surface),
            over_art,
            boat,
            self.playing_lyrics(surface),
            Some(|delta| Message::Queue(views::QueueMessage::LyricsWheel(delta))),
            placeholder,
            shape,
        );
        let panel = if surface.reveals_theater_corner() {
            // Around the panel, inside its field: `hover` sizes the icon's
            // layer to what it wraps.
            iced::widget::hover(
                panel,
                crate::widgets::theater_corner::enter_layer(
                    Message::Theater(crate::app_message::TheaterMessage::Toggle),
                    surface
                        .panel()
                        .map_or(Some(0.0), |kind| self.theater_corner_rise_on(kind)),
                ),
            )
            .boxed()
        } else {
            panel
        };
        let field = if cover_hidden {
            cover_backdrop()
        } else {
            artwork_outer_bg()
        };
        wrap_with_panel_menu(
            centred_on_field(panel, field),
            entries,
            menu_open,
            menu_position,
            on_menu_change,
        )
    }

    /// The rows of `surface`'s right-click menu. It reads as groups, like
    /// the row menus: what the panel does, the settings a pane of the pane
    /// layout lists with their Reset to Defaults ([`Self::pane_setting_menu`];
    /// Theater Mode lists none), and the MilkDrop preset where the preset is
    /// drawn (`draws_visualizer`). Browsing Art's menu opens on the name of
    /// what it follows, the playing song here.
    pub(crate) fn playing_panel_menu(
        &self,
        surface: PlayingSurface,
        draws_visualizer: bool,
    ) -> Vec<PanelMenuEntry<Message>> {
        use crate::widgets::context_menu::PanelMenuEntry;
        // Theater Mode's menu is the whole window's: what the split over its
        // panel draws counts too.
        let draws_visualizer = draws_visualizer
            || (surface == PlayingSurface::Theater && self.split_plays_visualizer());
        let mut panel_group = vec![match surface {
            PlayingSurface::Theater => PanelMenuEntry::exit_theater(Message::Theater(
                crate::app_message::TheaterMessage::Exit,
            )),
            PlayingSurface::NowPlaying
            | PlayingSurface::Visualizer
            | PlayingSurface::Lyrics
            | PlayingSurface::Artwork => PanelMenuEntry::enter_theater(Message::Theater(
                crate::app_message::TheaterMessage::Toggle,
            )),
        }];
        if surface.shows_cover()
            && let Some(album_id) = self.current_queue_song_cover_key()
        {
            panel_group.push(PanelMenuEntry::refresh_artwork(Message::Artwork(
                crate::app_message::ArtworkMessage::RefreshAlbumArtwork(album_id.to_string()),
            )));
        }
        let preset_group = if self.milkdrop_mode_active() && draws_visualizer {
            self.milkdrop_preset_rows()
        } else {
            Vec::new()
        };
        let mut groups = vec![panel_group];
        if let Some(panel) = surface.panel() {
            groups.extend(self.pane_setting_menu(panel));
        } else if !self.playing_cover_hidden(surface) {
            // Theater Mode is no pane: its menu lists its own settings by
            // hand. Where the lyrics go, then, while the cover has the whole
            // window (beside the words it is always square), its fit there and
            // at Native Shape whether its edges fill the screen beside it.
            groups.push(self.theater_lyrics_rows());
            if !self.theater_split_open() {
                groups.push(Self::cover_fit_rows(
                    crate::update::pane_settings::PaneSetting::TheaterCoverFit,
                    crate::theme::theater_cover_fit(),
                ));
                groups.push(self.theater_extend_edges_rows());
            }
        }
        groups.push(preset_group);
        let entries = crate::widgets::context_menu::join_panel_groups(groups);
        // Browsing Art follows a view or the playing song: its menu names
        // which (`artwork_pane_view_menu` under a view).
        match surface {
            PlayingSurface::Artwork => crate::widgets::context_menu::with_menu_title(
                self.browsing_art_title(crate::state::ArtSubject::Playing),
                entries,
            ),
            PlayingSurface::Theater
            | PlayingSurface::NowPlaying
            | PlayingSurface::Visualizer
            | PlayingSurface::Lyrics => entries,
        }
    }

    /// How `surface`'s panel sizes itself. With the cover hidden there is
    /// no picture to keep square, so the panel fills its rect: Bars and
    /// Lines span its width undistorted and Scope stays a centred circle
    /// sized by the shorter side. Theater Mode follows the Theater Cover Fit
    /// setting and a pane of the pane layout the Cover Pane Fit setting,
    /// each its own choice and neither the artwork column's mode, which
    /// only the views' column and the queue's cover follow (Theater Mode
    /// followed it until 2026-12-09, so stretching the theater cover took
    /// a Stretched column mode plus its fit).
    pub(crate) fn playing_panel_shape(
        &self,
        surface: PlayingSurface,
    ) -> crate::widgets::base_slot_list_layout::PanelShape {
        use crate::widgets::base_slot_list_layout::PanelShape;
        if self.playing_cover_hidden(surface) {
            return PanelShape::Fill;
        }
        match surface {
            PlayingSurface::Theater => PanelShape::CoverPane(crate::theme::theater_cover_fit()),
            PlayingSurface::NowPlaying | PlayingSurface::Artwork => self.cover_pane_shape(),
            // Never reached: these two always hide the cover.
            PlayingSurface::Visualizer | PlayingSurface::Lyrics => PanelShape::Fill,
        }
    }

    /// The shape of a pane that shows a cover at Cover Pane Fit: Now
    /// Playing, Browsing Art on the playing song or following a view. While
    /// a pane is held in the layout editor a Native cover leaves the
    /// backdrop beside it plain ([`PanelShape::PlainNative`]), so the drop
    /// region `pane_grid` paints under the panes shows in the bands, as it
    /// did before Extend Cover Edges. Theater Mode never has the editor open.
    ///
    /// [`PanelShape::PlainNative`]: crate::widgets::base_slot_list_layout::PanelShape::PlainNative
    pub(crate) fn cover_pane_shape(&self) -> crate::widgets::base_slot_list_layout::PanelShape {
        use nokkvi_data::types::player_settings::CoverPaneFit;

        use crate::widgets::base_slot_list_layout::PanelShape;
        match crate::theme::cover_pane_fit() {
            CoverPaneFit::Native if self.lifted_pane().is_some() => PanelShape::PlainNative,
            fit => PanelShape::CoverPane(fit),
        }
    }

    /// The fit choices for the right-click menu of a surface that shows the
    /// cover as a picture, the one in force (`current`) checked, each under
    /// the menu's own words for what it does to the picture, each sending
    /// `setting`: Cover Pane Fit on the panes (Now Playing, Browsing Art;
    /// which panes list them is `pane_setting_menu`'s to say), Theater
    /// Cover Fit on Theater Mode's.
    pub(crate) fn cover_fit_rows(
        setting: crate::update::pane_settings::PaneSetting,
        current: nokkvi_data::types::player_settings::CoverPaneFit,
    ) -> Vec<PanelMenuEntry<Message>> {
        use nokkvi_data::types::player_settings::CoverPaneFit;

        use crate::{
            app_message::LayoutMessage, update::pane_settings::PaneSettingValue,
            widgets::context_menu::PanelMenuEntry,
        };
        let mut entries: Vec<PanelMenuEntry<Message>> = CoverPaneFit::ALL
            .into_iter()
            .map(|fit| {
                PanelMenuEntry::cover_fit(
                    fit,
                    fit == current,
                    Message::Layout(LayoutMessage::SetPaneSetting(
                        setting,
                        PaneSettingValue::Choice(fit.as_label()),
                    )),
                )
            })
            .collect();
        // The group says what its choices are about.
        if !entries.is_empty() {
            let first = entries.remove(0).starts_titled_group("Cover Fit");
            entries.insert(0, first);
        }
        entries
    }

    /// What a Visualizer or Lyrics panel says in place of a layer it has
    /// nothing to draw for, so an empty pane is not a mystery. `None` while
    /// the layer draws, and for the other surfaces.
    pub(crate) fn playing_panel_hint(&self, surface: PlayingSurface) -> Option<&'static str> {
        use nokkvi_data::types::player_settings::{LyricsMode, VisualizationMode};
        match surface {
            PlayingSurface::Visualizer => (self.settings.visualization_mode
                == VisualizationMode::Off)
                .then_some("The visualizer is off"),
            PlayingSurface::Lyrics => {
                if self.playing_lyrics(surface).is_some() {
                    None
                } else if self.active_playback.is_radio() {
                    Some("Stations have no lyrics")
                } else if self.settings.lyrics_mode == LyricsMode::Off {
                    Some("Lyrics are off")
                } else if !(self.playback.playing || self.playback.paused) {
                    Some("Lyrics show while a song plays")
                } else {
                    // Auto, and this song has none (or Toggle Lyrics hid them).
                    Some("No lyrics showing for this song")
                }
            }
            PlayingSurface::Theater | PlayingSurface::NowPlaying | PlayingSurface::Artwork => None,
        }
    }

    /// The two visualizer slots for the active mode
    /// (`visualizer::resolve_placement`), with the Visualizer panel's claim
    /// on top: while that panel has the visualizer, a Bars or Lines placed
    /// in the bottom band draws in the panel instead. One source for the
    /// bottom-band and the over-cover render sites, so they never disagree.
    ///
    /// A mode placed in the Now Playing card is over the cover instead while
    /// no card is on screen, and in the Visualizer panel like a bottom band
    /// while that has the visualizer. So `card` is `Some` only where a card
    /// draws it.
    pub(crate) fn visualizer_slots(
        &self,
        cfg: &crate::visualizer_config::VisualizerConfig,
    ) -> widgets::visualizer::VisualizerSlots {
        self.visualizer_slots_for(self.settings.visualization_mode, cfg)
    }

    /// [`Self::visualizer_slots`] were `mode` the one on.
    pub(crate) fn visualizer_slots_for(
        &self,
        mode: nokkvi_data::types::player_settings::VisualizationMode,
        cfg: &crate::visualizer_config::VisualizerConfig,
    ) -> widgets::visualizer::VisualizerSlots {
        let mut slots = widgets::visualizer::resolve_placement(mode, cfg);
        if self.visualizer_panel_hosts()
            && let Some(mode) = slots.bottom_band.take().or_else(|| slots.card.take())
        {
            slots.over_art = Some(mode);
        }
        // Across a split window's bottom it would cross the words: it plays on
        // the cover.
        if self.theater_split_drawn()
            && let Some(mode) = slots.bottom_band.take()
        {
            slots.over_art = Some(mode);
        }
        // Scope and MilkDrop go on the card's small cover, so a card without
        // the room for one is no place for them.
        let card_takes = |mode: widgets::visualizer::VisualizationMode| {
            self.card_site().is_some_and(|site| {
                // Theater Mode's window is the picture: it plays there.
                if matches!(site, CardSite::Theater(_)) {
                    return false;
                }
                !mode.fills_panel() || widgets::cover_card::draws_small_cover(site.room())
            })
        };
        if slots.card.is_some_and(|mode| !card_takes(mode)) {
            slots.over_art = slots.card.take();
        }
        slots
    }

    /// The height kept free below the bottom band: up to the player bar's top
    /// ([`Nokkvi::bottom_chrome_reserve`]), nothing in Theater Mode, where the
    /// bar floats over the band.
    pub(crate) fn bottom_band_reserve(&self) -> f32 {
        if self.theater.active {
            0.0
        } else {
            self.bottom_chrome_reserve()
        }
    }

    /// The bottom band's own height: the Visualizer Height setting's, scaled
    /// with the window (`widgets::visualizer::visualizer_area_height`), and
    /// never past the room above what it stands on: over a tall card pane's
    /// rows it would hang down over the title and the seek bar.
    pub(crate) fn bottom_band_height(&self, height_percent: f32) -> f32 {
        widgets::visualizer::visualizer_area_height(
            self.bottom_chrome_span().width,
            self.window.height,
            height_percent,
        )
        .min((self.window.height - self.bottom_band_reserve()).max(0.0))
    }

    /// Push the bottom-band visualizer and its surfing boat onto `stack`:
    /// always exactly [`BOTTOM_BAND_LAYERS`] layers, real or placeholder. It
    /// stands on [`Nokkvi::bottom_band_reserve`]. The band
    /// spans the bar's x-range ([`Nokkvi::bottom_chrome_span`]): clear of the
    /// side nav, and beside the artwork column only as wide as the lowered bar.
    ///
    /// Over the cover, a Bars / Lines Reflection takes the first layer for
    /// its spill (`widgets::visualizer::reflection_spill`): the water it
    /// hangs below the cover draws here, above the content around the cover
    /// and under the modals, toasts and menus, which a layer inside the
    /// cover panel could not be.
    fn bottom_band_layers<'a>(
        &'a self,
        mut stack: Stack<Element<'a, Message>>,
    ) -> Stack<Element<'a, Message>> {
        let mut pushed = 0;

        // Add the bottom-band visualizer overlay. `resolve_placement` decides
        // whether the active mode draws here (a band above the player bar) or
        // over the now-playing cover art: Bars/Lines follow their per-mode
        // placement setting, Scope and MilkDrop never draw here, Off shows
        // nothing. It is the single source of truth shared with the over-cover
        // render site below, so the two can never disagree.
        let (bottom_band_mode, spills) = {
            let cfg = self.visualizer_config.read();
            let slots = self.visualizer_slots(&cfg);
            let spills = slots
                .over_art
                .is_some_and(|mode| widgets::visualizer::reflection_spills(&cfg, mode));
            (slots.bottom_band, spills)
        };
        if spills {
            stack = stack.push(widgets::visualizer::reflection_spill());
            pushed += 1;
        }
        if let (Some(widget_mode), Some(viz)) = (bottom_band_mode, self.visualizer.as_ref()) {
            let span = self.bottom_chrome_span();
            // The bar layout (count, width, edge spacing) fills the band's
            // own width.
            let viz_with_mode = viz
                .clone()
                .mode(widget_mode)
                .window_height(self.window.height)
                .width(span.width);

            // Visualizer height scales with window (configurable via config.toml, min 80px)
            // Read height_percent from shared config (hot-reloadable). Sizing logic lives
            // in `bottom_band_height`, which `update::boat::step_boat` reads too.
            let cfg = self.visualizer_config.read();
            let height_percent = cfg.height_percent;
            let viz_opacity = cfg.opacity;
            let lines_geometry =
                crate::widgets::boat::LineGeometry::in_band(cfg.lines.mirror, cfg.lines.reflection);
            drop(cfg);

            let visualizer_height = self.bottom_band_height(height_percent);
            let spacer_height =
                (self.window.height - self.bottom_band_reserve() - visualizer_height).max(0.0);
            // The Horizon's far rows crest above the band, over the view; the
            // bars / line (and the boat below, which keeps this spacer) stay put.
            let headroom = viz_with_mode
                .horizon_headroom(visualizer_height)
                .min(spacer_height);
            let visualizer_inner = column![
                container(iced::widget::Space::new())
                    .height(Length::Fixed(spacer_height - headroom)),
                container(viz_with_mode.headroom(headroom).view())
                    .width(Length::Fill)
                    .height(Length::Fixed(visualizer_height + headroom))
            ]
            .width(Length::Fixed(span.width))
            .height(Length::Fill);
            let visualizer_overlay = iced::widget::row![
                iced::widget::Space::new().width(Length::Fixed(span.left)),
                visualizer_inner,
            ]
            .width(Length::Fill)
            .height(Length::Fill);

            stack = stack.push(visualizer_overlay.boxed());
            pushed += 1;

            // Surfing-boat overlay (lines mode only). Mirrors the spacer
            // shape above so the boat overlay's pixel coordinate space lines
            // up with the visualizer area. `boat_overlay()` returns a
            // fixed-size, self-clipping container, so we don't need an
            // outer wrapper here. Spans the same `span` so the boat sails
            // over the visualizer, not the sidebar or the artwork column.
            if self.boat.visible && widget_mode == widgets::visualizer::VisualizationMode::Lines {
                let boat_inner = column![
                    container(iced::widget::Space::new()).height(Length::Fixed(spacer_height)),
                    crate::widgets::boat::boat_overlay::<Message>(
                        &self.boat,
                        span.width,
                        visualizer_height,
                        // Bottom band is wide-short, so it sizes the boat off
                        // the band height (the constraining dimension).
                        visualizer_height,
                        viz_opacity,
                        lines_geometry,
                        // No trawl trail — the Lines boat keeps its
                        // drop-anchor-and-rest doodad.
                        None,
                    ),
                ]
                .width(Length::Fixed(span.width))
                .height(Length::Fill);
                let boat_overlay_col = iced::widget::row![
                    iced::widget::Space::new().width(Length::Fixed(span.left)),
                    boat_inner,
                ]
                .width(Length::Fill)
                .height(Length::Fill);

                stack = stack.push(boat_overlay_col.boxed());
                pushed += 1;
            }
        }

        // Pad to a fixed layer count: `Stack` diffs children by position, so a
        // layer that comes and goes (pressing `v`) would otherwise reset the
        // state of any layer above it (Theater Mode's player bar sits there).
        // `Stack::push` drops only `void()` / `None` children, so a
        // `Space::new()` is kept as a placeholder.
        for _ in pushed..BOTTOM_BAND_LAYERS {
            stack = stack.push(iced::widget::Space::new().boxed());
        }
        stack
    }

    /// Wrap a base view with global overlays (modals, toasts, dialogs)
    fn wrap_with_global_overlays<'a>(&'a self, base: Element<'a, Message>) -> Element<'a, Message> {
        // Over all of the page and under the modals, holding nothing back most
        // of the time. Always there, for the modals' sake (see below).
        let shield = widgets::press_shield::PressShield::new(self.settings_page.presses_held_until);
        let mut stack = Stack::new().push(base).push(shield.boxed());

        // Modals bottom-up, so the top of `ActiveModal::STACK` draws last, on
        // top: what the user sees on top is what Escape and the keys reach
        // first. Every modal sits below the toasts, so a toast raised from
        // inside one (Trawl's "Added N songs to queue", a failed MilkDrop
        // preview) stays visible over it.
        //
        // Each modal keeps a fixed layer, a placeholder while it is closed:
        // `Stack` diffs children by position, so a modal opening UNDER an
        // open one (a server reply opening Info under a dialog) would
        // otherwise shift the open one's layer and rebuild its widget state,
        // dropping the text field's focus mid-typing. `Stack::push` drops
        // only `void()` / `None` children, so a `Space::new()` is kept as the
        // placeholder.
        for modal in ActiveModal::STACK.into_iter().rev() {
            stack = stack.push(
                self.modal_overlay(modal)
                    .unwrap_or_else(|| iced::widget::Space::new().boxed()),
            );
        }

        // Add toast status bar overlay (if any active toast)
        if let Some(toast) = self.toast.current() {
            use iced::widget::text::{Ellipsis, Wrapping};
            // Toast icon prefix based on level
            let h_align = if toast.right_aligned {
                iced::alignment::Horizontal::Right
            } else {
                iced::alignment::Horizontal::Left
            };
            let under_theaters_card = self
                .theater_card()
                .is_some_and(|card| card.toast_goes_under());
            let (wrapping, ellipsis) = if under_theaters_card {
                (Wrapping::None, Ellipsis::End)
            } else {
                (Wrapping::default(), Ellipsis::default())
            };
            let toast_text = iced::widget::text(&toast.message)
                .wrapping(wrapping)
                .ellipsis(ellipsis)
                .color(crate::theme::toast_level_color(toast.level))
                .font(crate::theme::ui_font())
                .size(TOAST_TEXT_SIZE)
                .width(Length::Fill)
                .align_x(h_align);

            // Status bar at bottom of content area.
            // On Home screen, leave room for player bar (~56px).
            // On Login screen, player bar is not visible.
            let bottom_padding = if self.screen == Screen::Home && self.theater.active {
                // Follow the sliding bar so the toast never floats above an
                // empty edge.
                let offset = crate::update::theater::slide_offset(
                    self.theater.chrome,
                    std::time::Instant::now(),
                );
                match self.theater_card() {
                    Some(card) => card.toast_reserve(offset),
                    None => (1.0 - offset) * widgets::player_bar::player_bar_height() + 12.0,
                }
            } else if self.screen == Screen::Home {
                self.bottom_chrome_reserve()
                    .max(self.lifted_bar_on_window_bottom())
            } else {
                12.0 // Just a bit of margin from bottom
            };

            let (left_inset, right_inset) = self.toast_insets();
            let toast_bar = container(
                container(toast_text)
                    .padding([TOAST_PAD_Y, 12.0])
                    .style(|_theme: &iced::Theme| container::Style {
                        background: Some(crate::theme::bg0_hard().into()),
                        border: iced::Border {
                            color: crate::theme::bg3(),
                            width: TOAST_BORDER,
                            radius: crate::theme::ui_border_radius(),
                        },
                        ..Default::default()
                    })
                    .width(Length::Fill),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(iced::alignment::Vertical::Bottom)
            .padding(iced::Padding {
                top: 0.0,
                right: right_inset,
                bottom: bottom_padding,
                left: left_inset,
            });

            stack = stack.push(toast_bar.boxed());
        }

        // Add floating drag indicator during cross-pane drag — renders a copy
        // of the centered browsing slot at the cursor position.
        if let Some(ref drag) = self.cross_pane_drag.active {
            let slot_element = self.render_drag_slot();

            // Position the slot near the cursor. Use a width that matches
            // the browser pane slot width, and a fixed row height.
            let slot_width = (self.window.width * 0.42).min(600.0);
            let slot_height = 64.0_f32;

            let offset_x = 12.0_f32;
            let offset_y = -(slot_height / 2.0); // Center vertically on cursor
            // `.max(0.0)` on the upper bound: f32::clamp panics when min > max,
            // which happens if the window is narrower/shorter than the ghost.
            let pad_left = (drag.cursor.x + offset_x)
                .clamp(0.0, (self.window.width - slot_width - 20.0).max(0.0));
            let pad_top =
                (drag.cursor.y + offset_y).clamp(0.0, (self.window.height - slot_height).max(0.0));

            let drag_overlay = container(
                container(slot_element)
                    .width(Length::Fixed(slot_width))
                    .height(Length::Fixed(slot_height)),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(iced::Padding {
                top: pad_top,
                left: pad_left,
                right: 0.0,
                bottom: 0.0,
            });

            stack = stack.push(drag_overlay.boxed());
            // The drop indicator is rendered inside the queue's own slot
            // list area (see `slot_list_view_with_drag`) using the slot
            // index recorded by per-slot `mouse_area::on_enter`, so its
            // y-position is in the slot list's coordinate space — no
            // chrome reconstruction needed at the window level.
        }

        // Floating identity ghost for a within-list reorder drag (queue or
        // playlist editor). Mutually exclusive with the cross-pane ghost above;
        // pinned to the grabbed row's identity so it never cycles on scroll.
        if let Some(ghost) = self.render_within_list_drag_slot() {
            stack = stack.push(ghost);
        }

        stack.boxed()
    }

    /// `modal`'s overlay, or `None` while it is closed.
    pub(crate) fn modal_overlay(&self, modal: ActiveModal) -> Option<Element<'_, Message>> {
        match modal {
            ActiveModal::TextInputDialog => {
                crate::widgets::text_input_dialog::text_input_dialog_overlay(
                    &self.text_input_dialog,
                )
                .map(|overlay| overlay.map(Message::TextInputDialog).boxed())
            }
            ActiveModal::Eq => {
                let eq = &self.playback.eq_state;
                let enabled = eq.is_enabled();
                // When EQ is disabled, show flat gains in the UI so sliders read 0 —
                // avoids the misleading appearance of active boosts. Real gains are
                // preserved in EqState and restore visually when re-enabled. The
                // Parametric view shows its real bands while off, dimmed.
                let gains = if enabled {
                    eq.graphic_gains()
                } else {
                    [0.0; nokkvi_data::audio::eq::EQ_BAND_COUNT]
                };
                crate::widgets::eq_modal_overlay(crate::widgets::EqModalViewData {
                    state: &self.eq_modal,
                    enabled,
                    mode: eq.mode(),
                    gains,
                    bands: eq.parametric_bands(),
                })
                .map(|overlay| overlay.map(Message::EqModal).boxed())
            }
            ActiveModal::About => crate::widgets::about_modal::about_modal_overlay(
                &self.about_modal,
                crate::widgets::about_modal::AboutViewData {
                    server_url: &self.login_page.server_url,
                    username: &self.login_page.username,
                    server_version: self.server_version.as_deref(),
                },
            )
            .map(|overlay| overlay.map(Message::AboutModal).boxed()),
            ActiveModal::Info => crate::widgets::info_modal::info_modal_overlay(&self.info_modal)
                .map(|overlay| overlay.map(Message::InfoModal).boxed()),
            ActiveModal::SimilarArtists => self.similar_artists_modal.as_ref().map(|state| {
                crate::widgets::similar_artists_modal::similar_artists_modal_overlay(
                    state,
                    self.window.height,
                )
                .map(Message::SimilarArtistsModal)
                .boxed()
            }),
            ActiveModal::AccountPicker => self.accounts.picker.as_ref().map(|picker_state| {
                crate::widgets::account_picker::account_picker_overlay(
                    picker_state,
                    &self.accounts,
                    self.window.height,
                )
                .map(Message::AccountPicker)
                .boxed()
            }),
            ActiveModal::DefaultPlaylistPicker => {
                self.default_playlist_picker.as_ref().map(|picker_state| {
                    crate::widgets::default_playlist_picker::default_playlist_picker_overlay(
                        picker_state,
                        self.window.height,
                        &self.artwork.playlist.mini.snapshot,
                    )
                    .map(Message::DefaultPlaylistPicker)
                    .boxed()
                })
            }
            // Over the visualizer it previews into.
            ActiveModal::MilkdropPicker => self.milkdrop.picker.as_ref().map(|picker_state| {
                crate::widgets::milkdrop_picker::milkdrop_picker_overlay(
                    picker_state,
                    crate::widgets::milkdrop_picker::MilkdropPickerViewData {
                        library: &self.milkdrop.library,
                        on_screen: self.milkdrop.on_screen.as_deref(),
                        window_height: self.window.height,
                    },
                )
                .map(Message::MilkdropPicker)
                .boxed()
            }),
            ActiveModal::Recap => self.recap.open.as_ref().map(|open| {
                let window = iced::Size::new(self.window.width, self.window.height);
                let saving = self.recap.saving.as_ref();
                crate::views::recap::recap_overlay(open, saving, window, self.list_scale())
                    .map(Message::Recap)
                    .boxed()
            }),
            ActiveModal::Trawl => self.trawl.modal.as_ref().map(|trawl_state| {
                crate::widgets::trawl_modal::trawl_modal_overlay(
                    trawl_state,
                    &self.trawl.mix,
                    iced::Size::new(self.window.width, self.window.height),
                    &self.artwork.album_art.snapshot,
                )
                .map(Message::TrawlModal)
                .boxed()
            }),
        }
    }

    /// Visual slot index for the active drag's drop indicator, or `None`.
    ///
    /// A cross-pane drag (browser → queue/editor) reads the hovered slot in the
    /// target pane. A within-list reorder drag reads its live `target_slot`
    /// (from `DragEvent::Dragged`). The two drag systems are mutually exclusive.
    /// Read by [`crate::views::QueueViewData::drop_indicator_slot`] and the
    /// playlist editor's equivalent.
    fn drop_indicator_slot(&self) -> Option<usize> {
        if self.cross_pane_drag.active.is_some() {
            // While editing, the LEFT pane is the playlist editor, so the drop
            // indicator tracks the editor's own hovered slot (its slot-list
            // state is independent of the live queue's). Otherwise the queue.
            let slot_list = match self.playlist_editor.as_ref() {
                Some(editor) => &editor.common.slot_list,
                None => &self.queue_page.common.slot_list,
            };
            return slot_list.hovered_slot.map(|h| h.slot_index());
        }
        // Within-list reorder drag: the live drop-target slot from DragColumn.
        self.active_within_list_drag().and_then(|d| d.target_slot)
    }

    /// Resolve the active playlist's strip cover handle: the collage's first
    /// tile, falling back to the mini cover. `None` when no playlist is active
    /// or its artwork hasn't been cached yet — the strip omits the cover then.
    /// Reuses the Playlists view's `CollageArtworkCache`, so a playlist the
    /// user has browsed already has its cover warm.
    pub(crate) fn active_playlist_strip_cover(&self) -> Option<&iced::widget::image::Handle> {
        let ctx = self.active_playlist_info.as_ref()?;
        self.artwork
            .playlist
            .collage
            .snapshot
            .get(&ctx.id)
            .and_then(|tiles| tiles.first())
            .or_else(|| self.artwork.playlist.mini.snapshot.get(&ctx.id))
    }

    /// Resolve the active playlist's strip cover as a 2×2 quad from the
    /// FROZEN `strip_quad_album_ids` snapshot (taken when the playlist
    /// context was entered, so the tiles are the playlist's first ≤4 distinct
    /// album covers regardless of later queue mutations), each tile served by
    /// the album-id-keyed 80px `album_art` cache. `None` when no playlist is
    /// active, the snapshot spans fewer than 2 distinct albums, or any tile
    /// is still cold — the strip then falls back to the single
    /// [`Self::active_playlist_strip_cover`] exactly as before.
    pub(crate) fn active_playlist_strip_quad(&self) -> Option<Vec<&iced::widget::image::Handle>> {
        use crate::services::collage_artwork::resolve_quad_handles;

        self.active_playlist_info.as_ref()?;
        resolve_quad_handles(&self.strip_quad_album_ids, &self.artwork.album_art.snapshot)
    }

    /// The active playlist's uploaded (custom) cover for the "Playing From"
    /// strip. It beats the quad and the collage, as it does on every other
    /// playlist surface. `None` while no playlist is active, the playlist has
    /// no upload, or the 80px cover isn't cached yet.
    pub(crate) fn active_playlist_custom_cover(&self) -> Option<&iced::widget::image::Handle> {
        let ctx = self.active_playlist_info.as_ref()?;
        if !self.active_playlist_has_custom_cover() {
            return None;
        }
        self.artwork.playlist_custom_art.snapshot.get(&ctx.id)
    }

    /// Whether the active playlist has an uploaded cover: the live library
    /// row's `uploaded_image` when the list is loaded, else the play-time
    /// context flag, unknown reading as `false`. Same precedence as
    /// [`Self::active_playlist_is_smart`], so a reset made elsewhere wins over
    /// a stale flag and a leftover cache entry.
    pub(crate) fn active_playlist_has_custom_cover(&self) -> bool {
        let Some(ctx) = self.active_playlist_info.as_ref() else {
            return false;
        };
        let lib_row = self.library.playlists.iter().find(|p| p.id == ctx.id);
        matches!(
            lib_row
                .map(|p| p.uploaded_image.is_some())
                .or(ctx.custom_cover),
            Some(true)
        )
    }

    /// Whether the playlist currently loaded for playback is a smart playlist.
    /// Resolves via the freshest available signal — the live library row's
    /// `is_smart` first, falling back to the play-time
    /// `ActivePlaylistContext.smart` — the same precedence the Edit-from-queue
    /// path uses in `update/queue.rs`, so the strip's save and edit buttons
    /// agree on smartness. Drives the queue strip's action cluster: a smart
    /// playlist's tracks are derived from its rules, so saving the queue over
    /// it is meaningless — the strip replaces the quick-save button with a
    /// non-interactive smart-playlist indicator. Unknown smartness (restored /
    /// minimal context whose playlists list has not reloaded yet) resolves to
    /// `false`, keeping the save button until a definite signal arrives.
    pub(crate) fn active_playlist_is_smart(&self) -> bool {
        let Some(ctx) = self.active_playlist_info.as_ref() else {
            return false;
        };
        let lib_row = self.library.playlists.iter().find(|p| p.id == ctx.id);
        matches!(lib_row.map(|p| p.is_smart).or(ctx.smart), Some(true))
    }

    // -------------------------------------------------------------------------
    // Per-view ViewData builders
    //
    // Each library view (Albums, Artists, Songs, Genres) renders twice — once
    // as the main pane and once inside the browsing panel — and the only
    // differences between the two construction sites are the chrome, which
    // `library_page_chrome` works out, and `stable_viewport`. What the toolbar
    // shows is `toolbar_view.rs`'s.
    //
    // Queue is built the same way (`build_queue_view_data`); it derives its
    // pane width itself (`queue_chrome_inputs`), so only `elevated` differs
    // between the split-pane and single-view branches. Playlists and Similar
    // render in only one branch and stay inline at the call site.
    // -------------------------------------------------------------------------

    /// Build `AlbumsViewData` from current app state. Shared by the main pane
    /// and the browsing-panel split-view branch.
    pub(crate) fn build_albums_view_data(
        &self,
        stable_viewport: bool,
        bleed: ArtworkBleed,
    ) -> views::AlbumsViewData<'_> {
        let chrome = self.library_page_chrome(LibraryPage::Albums);
        views::AlbumsViewData {
            columns: self.list_ticks(LibraryList::Albums),
            song_columns: self.child_song_ticks(),
            albums: &self.library.albums,
            album_art: &self.artwork.album_art.snapshot,
            placeholders: &self.artwork.placeholders.snapshot,
            large_artwork: &self.artwork.large_artwork.snapshot,
            album_info: &self.album_info.cache.snapshot,
            window_width: chrome.pane_width,
            window_height: chrome.pane_height,
            chrome,
            modifiers: self.window.keyboard_modifiers,
            loading: self.library.albums.shows_loading(),
            stable_viewport,
            bleed,
            menus: self.row_menus(),
        }
    }

    /// Build `ArtistsViewData` from current app state. Shared by the main pane
    /// and the browsing-panel split-view branch.
    pub(crate) fn build_artists_view_data(
        &self,
        stable_viewport: bool,
        bleed: ArtworkBleed,
    ) -> views::ArtistsViewData<'_> {
        let chrome = self.library_page_chrome(LibraryPage::Artists);
        views::ArtistsViewData {
            columns: self.list_ticks(LibraryList::Artists),
            album_columns: self.child_album_ticks(),
            artists: &self.library.artists,
            // Reuse album art cache for artist images.
            artist_art: &self.artwork.album_art.snapshot,
            album_art: &self.artwork.album_art.snapshot,
            placeholders: &self.artwork.placeholders.snapshot,
            large_artwork: &self.artwork.large_artwork.snapshot,
            artist_info: &self.artist_info.cache.snapshot,
            artist_recs: self.shown_artist_recs(),
            window_width: chrome.pane_width,
            window_height: chrome.pane_height,
            chrome,
            modifiers: self.window.keyboard_modifiers,
            loading: self.library.artists.shows_loading(),
            stable_viewport,
            bleed,
            menus: self.row_menus(),
        }
    }

    /// Build `SongsViewData` from current app state. Shared by the main pane
    /// and the browsing-panel split-view branch.
    pub(crate) fn build_songs_view_data(
        &self,
        stable_viewport: bool,
        bleed: ArtworkBleed,
    ) -> views::SongsViewData<'_> {
        let chrome = self.library_page_chrome(LibraryPage::Songs);
        views::SongsViewData {
            columns: self.list_ticks(LibraryList::Songs),
            songs: &self.library.songs,
            album_art: &self.artwork.album_art.snapshot,
            placeholders: &self.artwork.placeholders.snapshot,
            large_artwork: &self.artwork.large_artwork.snapshot,
            window_width: chrome.pane_width,
            window_height: chrome.pane_height,
            chrome,
            modifiers: self.window.keyboard_modifiers,
            loading: self.library.songs.shows_loading(),
            stable_viewport,
            bleed,
            menus: self.row_menus(),
        }
    }

    pub(crate) fn build_history_view_data(
        &self,
        stable_viewport: bool,
        bleed: ArtworkBleed,
    ) -> views::HistoryViewData<'_> {
        views::HistoryViewData {
            columns: self.list_ticks(LibraryList::History),
            history: &self.history,
            album_art: &self.artwork.album_art.snapshot,
            placeholders: &self.artwork.placeholders.snapshot,
            large_artwork: &self.artwork.large_artwork.snapshot,
            chrome: self.library_page_chrome(LibraryPage::History),
            modifiers: self.window.keyboard_modifiers,
            stable_viewport,
            bleed,
            menus: self.row_menus(),
            listens_picked: self.history.listens_token.is_some()
                && self.settings.history_source
                    == nokkvi_data::types::history::HistorySource::ListenBrainz,
        }
    }

    pub(crate) fn build_stats_view_data(
        &self,
        stable_viewport: bool,
        bleed: ArtworkBleed,
    ) -> views::StatsViewData<'_> {
        views::StatsViewData {
            stats: &self.stats,
            history: &self.history,
            album_art: &self.artwork.album_art.snapshot,
            placeholders: &self.artwork.placeholders.snapshot,
            large_artwork: &self.artwork.large_artwork.snapshot,
            chrome: self.library_page_chrome(LibraryPage::Stats),
            modifiers: self.window.keyboard_modifiers,
            stable_viewport,
            bleed,
            menus: self.row_menus(),
            keeps_record: self.settings.keep_listening_time,
        }
    }

    /// Build `SimilarViewData` from current app state, for the browsing
    /// panel's tab.
    pub(crate) fn build_similar_view_data(&self) -> views::SimilarViewData<'_> {
        let (songs, source, loading) = match self.similar_songs.as_ref() {
            Some(s) => (s.songs.as_slice(), Some(&s.source), s.loading),
            None => (&[][..], None, false),
        };
        let chrome = self.library_page_chrome(LibraryPage::Similar);
        views::SimilarViewData {
            columns: self.list_ticks(LibraryList::Similar),
            songs,
            album_art: &self.artwork.album_art.snapshot,
            placeholders: &self.artwork.placeholders.snapshot,
            large_artwork: &self.artwork.large_artwork.snapshot,
            window_width: chrome.pane_width,
            window_height: chrome.pane_height,
            chrome,
            modifiers: self.window.keyboard_modifiers,
            source,
            loading,
            bleed: ArtworkBleed::NONE,
            columns_at: similar_columns_menu_at(&self.open_menu),
            list: self.list_toolbar(LibraryList::Similar),
            menus: self.row_menus(),
        }
    }

    /// Build `GenresViewData` from current app state. Shared by the main pane
    /// and the browsing-panel split-view branch.
    pub(crate) fn build_genres_view_data(
        &self,
        stable_viewport: bool,
        bleed: ArtworkBleed,
    ) -> views::GenresViewData<'_> {
        let chrome = self.library_page_chrome(LibraryPage::Genres);
        views::GenresViewData {
            columns: self.list_ticks(LibraryList::Genres),
            album_columns: self.child_album_ticks(),
            genres: &self.library.genres,
            genre_artwork: &self.artwork.genre.mini.snapshot,
            genre_collage_artwork: &self.artwork.genre.collage.snapshot,
            album_art: &self.artwork.album_art.snapshot,
            placeholders: &self.artwork.placeholders.snapshot,
            window_width: chrome.pane_width,
            window_height: chrome.pane_height,
            chrome,
            modifiers: self.window.keyboard_modifiers,
            loading: self.library.genres.shows_loading(),
            stable_viewport,
            bleed,
            menus: self.row_menus(),
        }
    }

    /// Build `PlaylistsViewData` from current app state. Shared by the view
    /// and the pane layout's Browsing Art pane.
    pub(crate) fn build_playlists_view_data(
        &self,
        bleed: ArtworkBleed,
    ) -> views::PlaylistsViewData<'_> {
        let chrome = self.library_page_chrome(LibraryPage::Playlists);
        views::PlaylistsViewData {
            columns: self.list_ticks(LibraryList::Playlists),
            song_columns: self.child_song_ticks(),
            playlists: &self.library.playlists,
            playlist_artwork: &self.artwork.playlist.mini.snapshot,
            playlist_collage_artwork: &self.artwork.playlist.collage.snapshot,
            album_art: &self.artwork.album_art.snapshot,
            playlist_custom_art: &self.artwork.playlist_custom_art.snapshot,
            playlist_custom_large_art: &self.artwork.playlist_custom_large_art.snapshot,
            window_width: chrome.pane_width,
            window_height: chrome.pane_height,
            chrome,
            modifiers: self.window.keyboard_modifiers,
            loading: self.library.playlists.shows_loading(),
            stable_viewport: self.settings.stable_viewport,
            bleed,
            session_user_id: &self.session_user_id,
            menus: self.row_menus(),
        }
    }

    /// Build `HarbourViewData` from current app state. Shared by the view
    /// and the pane layout's Browsing Art pane.
    pub(crate) fn build_harbour_view_data(
        &self,
        bleed: ArtworkBleed,
    ) -> views::HarbourViewData<'_> {
        let chrome = self.library_page_chrome(LibraryPage::Harbour);
        views::HarbourViewData {
            harbour: &self.harbour,
            shelf_style: self.harbour_shelf_style(),
            trawl_crate: &self.trawl.mix,
            instant_mix_playing: self.instant_mix_playing(),
            album_art: &self.artwork.album_art.snapshot,
            placeholders: &self.artwork.placeholders.snapshot,
            large_artwork: &self.artwork.large_artwork.snapshot,
            playlist_custom_art: &self.artwork.playlist_custom_art.snapshot,
            playlist_custom_large_art: &self.artwork.playlist_custom_large_art.snapshot,
            playlist_collage: &self.artwork.playlist.collage.snapshot,
            genre_collage: &self.artwork.genre.collage.snapshot,
            window_width: chrome.pane_width,
            window_height: chrome.pane_height,
            chrome,
            modifiers: self.window.keyboard_modifiers,
            bleed,
            stable_viewport: self.settings.stable_viewport,
            harbour_boat: &self.harbour_scene.boat,
            harbour_sea_bars: &self.harbour_scene.sea_bars,
            harbour_sea_phase: self.harbour_scene.sea_phase,
            harbour_sea_cycle: self.harbour_scene.sea_cycle,
            harbour_music: &self.harbour_scene.music,
        }
    }

    /// Build `RadiosViewData` from current app state. Shared by the view
    /// and the pane layout's Browsing Art pane: the station's panel is drawn by
    /// one of the two, and the over-cover visualizer with it.
    pub(crate) fn build_radios_view_data(&self, bleed: ArtworkBleed) -> views::RadiosViewData<'_> {
        let filtered_stations = self.filter_radio_stations();
        // Over-cover visualizer + boat over the station artwork — the
        // same shared overlays as the Queue now-playing cover.
        let (over_art_visualizer, over_art_boat) =
            self.over_cover_overlays_for(crate::update::layout::OverCoverHost::Radios);
        let chrome = self.library_page_chrome(LibraryPage::Radios);
        views::RadiosViewData {
            columns: self.list_ticks(LibraryList::Radios),
            stations: filtered_stations,
            window_width: chrome.pane_width,
            window_height: chrome.pane_height,
            chrome,
            loading: false, // TODO: add loading state for radio stations
            stable_viewport: self.settings.stable_viewport,
            bleed,
            modifiers: self.window.keyboard_modifiers,
            open_menu: self.open_menu.as_ref(),
            // Prefer the LIBRARY copy of the playing station (fresh
            // coverArt token after an upload/reset reload) over the
            // active_playback snapshot taken at play time; fall back
            // to the snapshot when the library list lacks it. The
            // view derives the now-playing row id from this too.
            playing_station: self.active_playback.radio_station().map(|s| {
                self.library
                    .radio_stations
                    .iter()
                    .find(|ls| ls.id == s.id)
                    .unwrap_or(s)
            }),
            radio_art: &self.artwork.radio_art.snapshot,
            radio_large_art: &self.artwork.radio_large_art.snapshot,
            over_art_visualizer,
            over_art_boat,
        }
    }

    /// Whether MilkDrop is the picture over a cover (or in the Visualizer
    /// pane), not on the Now Playing card's own. What a cover changes for
    /// MilkDrop asks this; `milkdrop_mode_active` is only the mode.
    fn milkdrop_over_cover(&self) -> bool {
        self.visualizer_slots(&self.visualizer_config.read())
            .over_art
            == Some(widgets::visualizer::VisualizationMode::Milkdrop)
    }

    /// The frosted cover for the lyrics backdrop, when it should replace the
    /// sharp playing-track art: lyrics showing, a non-`Off` blur level, and a
    /// cached blur matching the live `(album, source handle, level)` — the
    /// source-id check keeps a stale blur of a refreshed cover from
    /// displaying (sharp fallback until the fresh blur lands) — that the
    /// renderer has answered for (`frosted_ready`), so the swap draws on the
    /// next frame instead of leaving the cover empty for one. The view
    /// applies it only while the panel locks to the playing track (the blur is
    /// keyed to the PLAYING track's cover; a centered-row panel stays sharp).
    pub(crate) fn lyrics_blurred_cover_for_view(&self) -> Option<&iced::widget::image::Handle> {
        if !self.lyrics_layer_wanted() || !self.active_playback.is_queue() {
            return None;
        }
        // MilkDrop replaces the cover it draws over, so there is no cover
        // to frost: unless the lyrics have a surface MilkDrop is not on.
        if self.milkdrop_over_cover() && self.lyrics_share_the_visualizer() {
            return None;
        }
        let level = self.settings.lyrics_backdrop_blur;
        level.sigma()?;
        let album_id = self.current_queue_song_cover_key()?;
        let source = self.artwork.large_artwork.snapshot.get(album_id)?;
        let cached = self.artwork.lyrics_blurred.as_ref()?;
        (cached.album_id == album_id
            && cached.source_id == source.id()
            && cached.level == level
            && cached.frosted_ready)
            .then_some(cached.handle.as_ref())
            .flatten()
    }

    /// The over-cover visualizer + surfing-boat overlays for an artwork panel —
    /// the single source of truth for the Queue now-playing cover and the Radios
    /// station-art panel (the two call sites were previously byte-identical).
    /// `over_art` is `Some` when the active visualizer mode is placed over the
    /// cover (`visualizer_slots`); the
    /// boat rides only the Lines over-cover mode while visible. Both render
    /// regardless of play state — when audio pauses no fresh FFT chunk arrives so
    /// they freeze in place rather than vanish — matching the bottom-band path.
    /// [`Self::over_cover_overlays`] for one of the panels that can draw
    /// them, or nothing when another panel on screen draws them instead
    /// (`over_cover_yields`): the visualizer pipeline and the MilkDrop
    /// renderer each hold one state, so two panels drawing them in one frame
    /// would overwrite each other's targets.
    pub(crate) fn over_cover_overlays_for(
        &self,
        host: crate::update::layout::OverCoverHost,
    ) -> (
        Option<(
            widgets::visualizer::Visualizer,
            widgets::visualizer::VisualizationMode,
            f32,
        )>,
        Option<crate::widgets::base_slot_list_layout::OverCoverBoat<'_>>,
    ) {
        if self.over_cover_yields(host) {
            (None, None)
        } else {
            self.over_cover_overlays()
        }
    }

    pub(crate) fn over_cover_overlays(
        &self,
    ) -> (
        Option<(
            widgets::visualizer::Visualizer,
            widgets::visualizer::VisualizationMode,
            f32,
        )>,
        Option<crate::widgets::base_slot_list_layout::OverCoverBoat<'_>>,
    ) {
        // The visualizer (and boat) render WITH the lyrics layer: the panel
        // stacks cover → lyrics scrim → visualizer → boat → haloed lyric
        // text, so both hero surfaces stay visible at once (owner-directed;
        // the per-glyph halo is what keeps text readable over the motion).
        let (over_art_mode, height_percent, opacity, mirror, reflection, spills) = {
            let cfg = self.visualizer_config.read();
            let mode = self.visualizer_slots(&cfg).over_art;
            (
                mode,
                cfg.height_percent,
                cfg.opacity,
                cfg.lines.mirror,
                cfg.lines.reflection,
                mode.is_some_and(|m| widgets::visualizer::reflection_spills(&cfg, m)),
            )
        };
        // With Reflection Below Cover on, the water may hang below the cover
        // over the UI under it (the `bottom_band_layers` spill draws it),
        // down to this floor; off, it stays on the cover.
        let spill_floor = spills.then(|| self.reflection_spill_floor());
        let visualizer = over_art_mode.and_then(|mode| {
            self.visualizer.clone().map(|viz| {
                let viz = match spill_floor {
                    Some(floor) => viz.spill_floor(floor),
                    None => viz,
                };
                (viz, mode, height_percent)
            })
        });
        let boat = if over_art_mode == Some(widgets::visualizer::VisualizationMode::Lines)
            && self.boat.visible
        {
            // The line stands where the last frame put the waterline: in the
            // band, or as far down as the water hangs below the cover.
            let water = if reflection {
                1.0 - self.visualizer.as_ref().map_or(
                    widgets::visualizer::WATER_LINE,
                    widgets::visualizer::Visualizer::scene_share,
                )
            } else {
                0.0
            };
            Some(crate::widgets::base_slot_list_layout::OverCoverBoat {
                state: &self.boat,
                opacity,
                line: crate::widgets::boat::LineGeometry { mirror, water },
            })
        } else {
            None
        };
        (visualizer, boat)
    }

    /// The lowest window y a spilling over-cover Reflection may hang its
    /// water down to: the top of the player bar where the bar runs under
    /// the artwork, else the window's bottom edge (Theater Mode, whose bar
    /// slides in over it, and the lowered bar, which docks beside the
    /// artwork column instead).
    pub(crate) fn reflection_spill_floor(&self) -> f32 {
        // In a pane the water stops at the pane's own bottom edge: under it
        // is another pane, not the cover's own surroundings.
        if !self.theater.active
            && let Some(floor) = self.over_cover_pane_floor()
        {
            return floor;
        }
        let bar_under_artwork = !self.theater.active && self.lowered_player_bar_width().is_none();
        let bar = if bar_under_artwork {
            self.window_chrome_height(ChromeEdge::Bottom)
        } else {
            0.0
        };
        (self.window.height - bar).max(0.0)
    }

    /// Whether the queue renders in the split view's left pane: the browsing
    /// panel is open and no playlist-editor session is active (a session
    /// suppresses the queue split, so the Queue tab renders full width). The
    /// split-view gate in `main_content` and [`Self::queue_pane_width`] both
    /// read this.
    pub(crate) fn queue_in_split_pane(&self) -> bool {
        self.browsing_panel.is_some() && self.playlist_editor.is_none()
    }

    /// Width the queue renders at: the split view's queue pane, or the full
    /// content pane. The render and `resync_slot_counts` both read this.
    pub(crate) fn queue_pane_width(&self) -> f32 {
        let host = self.view_box(View::Queue).width;
        // In a pane of the layout the queue shares its width only where the
        // split view is drawn there (`split_view_active`): a pane too narrow
        // for both draws the queue alone.
        let shares =
            self.queue_in_split_pane() && (!self.layout_active() || self.queue_pane_fits_split());
        if shares {
            host * QUEUE_PANE_FRACTION
        } else {
            host
        }
    }

    /// Height the queue lays out against: the window, or its pane's virtual
    /// height (`PaneBox`). The render and `resync_slot_counts` both read this.
    pub(crate) fn queue_pane_height(&self) -> f32 {
        self.view_box(View::Queue).height
    }

    /// Whether one of the queue header's dropdowns (the columns cog or the
    /// server-sync action menu) is open. An open one holds the auto-hide
    /// toolbar expanded, so it can't collapse out from under the overlay.
    fn queue_header_menu_open(&self) -> bool {
        self.header_menu_open(crate::app_message::MenuHeader::View(View::Queue))
    }

    /// Whether the open menu hangs from `header`'s toolbar (see
    /// [`crate::app_message::OpenMenu::anchor`]), which holds an auto-hide
    /// header expanded under its overlay.
    pub(crate) fn header_menu_open(&self, header: crate::app_message::MenuHeader) -> bool {
        self.open_menu
            .as_ref()
            .is_some_and(|menu| menu.is_on_header(header))
    }

    /// The inputs of the queue's slot-list chrome, derived once here for
    /// BOTH the render ([`Self::build_queue_view_data`]) and
    /// `resync_slot_counts`, so the stored `slot_count` the drag mapper reads
    /// equals the count the queue renders. See
    /// [`queue_effective_chrome`](crate::views::queue::view::queue_effective_chrome).
    pub(crate) fn queue_chrome_inputs(&self) -> crate::views::queue::view::QueueChromeInputs<'_> {
        self.queue_chrome_inputs_on(self.nav_line())
    }

    /// [`Self::queue_chrome_inputs`] with the top navigation drawn as `line`.
    pub(crate) fn queue_chrome_inputs_on(
        &self,
        line: NavLine,
    ) -> crate::views::queue::view::QueueChromeInputs<'_> {
        // The Compact toolbar is always the slim strip, so the queue builds
        // its playlist identity at the strip's size and never opens the
        // detail block (which would change the header's height).
        let toolbar_collapsed = crate::theme::is_toolbar_compact()
            || self.queue_page.common.toolbar_collapsed(
                crate::theme::is_autohide_toolbar(),
                self.queue_header_menu_open(),
            );
        crate::views::queue::view::QueueChromeInputs {
            pane_width: self.queue_pane_width(),
            window_height: self.queue_pane_height(),
            toolbar_collapsed,
            playlist_comment: self
                .active_playlist_info
                .as_ref()
                .map(|ctx| ctx.comment.as_str()),
            // The detail block renders only under the revealed toolbar.
            strip_expanded: self.queue_page.playlist_strip_expanded && !toolbar_collapsed,
            // As `library_page_chrome`'s.
            header_on_line: self.toolbar_on_line_on(View::Queue, line),
            select_visible: self
                .queue_page
                .columns_in(self.settings.queue_layout)
                .columns
                .select,
            // Only where the queue fills the content area: in a pane
            // beside other panes it is the list alone.
            show_artwork: self.queue_has_artwork_panel(),
            // The box the width and height above come from.
            in_pane: self.view_box(View::Queue).in_pane,
        }
    }

    /// Whether this frame renders the split view: the queue, or a Tracks
    /// playlist-editor session, beside the browsing panel. A Rules session
    /// renders its own two-pane layout instead. `main_content` gates its split
    /// branch on this, and the browsing pane's page sizes derive from it.
    pub(crate) fn split_view_active(&self) -> bool {
        let in_editor = self.current_view == View::PlaylistEditor;
        let rules_session = in_editor
            && self
                .playlist_editor
                .as_ref()
                .is_some_and(|editor| editor.rules_session().is_some());
        // Beside the queue in a pane of the layout only where that pane has
        // room for both; in a narrower one the split view takes the content
        // area while the queue has the keyboard (`split_zoomed`).
        !rules_session
            && ((in_editor && self.browsing_panel.is_some())
                || (self.view_on_screen(View::Queue)
                    && self.queue_in_split_pane()
                    && (!self.layout_active() || self.queue_pane_fits_split())))
    }

    /// Whether `page` renders in the browsing pane rather than the main view.
    /// A page renders in one place or the other, never both: Similar lives
    /// only in the pane, and the Albums / Artists / Genres / Songs tabs render
    /// there while the split view shows their tab. A page shown nowhere is
    /// sized for the main view, where navigating to it will show it.
    fn library_page_in_browsing_pane(&self, page: LibraryPage) -> bool {
        use views::BrowsingView;
        let tab = match page {
            LibraryPage::Albums => BrowsingView::Albums,
            LibraryPage::Artists => BrowsingView::Artists,
            LibraryPage::Genres => BrowsingView::Genres,
            LibraryPage::Songs => BrowsingView::Songs,
            LibraryPage::Similar => return true,
            LibraryPage::Playlists
            | LibraryPage::Radios
            | LibraryPage::History
            | LibraryPage::Stats
            | LibraryPage::Harbour => return false,
        };
        self.split_view_active()
            && self
                .browsing_panel
                .as_ref()
                .is_some_and(|panel| panel.active_view == tab)
    }

    /// The shared slot-list state of a library page.
    pub(crate) fn library_page_common(
        &self,
        page: LibraryPage,
    ) -> &crate::widgets::SlotListPageState {
        match page {
            LibraryPage::Albums => &self.albums_page.common,
            LibraryPage::Artists => &self.artists_page.common,
            LibraryPage::Genres => &self.genres_page.common,
            LibraryPage::Playlists => &self.playlists_page.common,
            LibraryPage::Songs => &self.songs_page.common,
            LibraryPage::Radios => &self.radios_page.common,
            LibraryPage::History => &self.history_page.common,
            LibraryPage::Stats => &self.stats_page.common,
            LibraryPage::Similar => &self.similar_page.common,
            LibraryPage::Harbour => &self.harbour_page.common,
        }
    }

    /// Mutable twin of [`Self::library_page_common`].
    pub(crate) fn library_page_common_mut(
        &mut self,
        page: LibraryPage,
    ) -> &mut crate::widgets::SlotListPageState {
        match page {
            LibraryPage::Albums => &mut self.albums_page.common,
            LibraryPage::Artists => &mut self.artists_page.common,
            LibraryPage::Genres => &mut self.genres_page.common,
            LibraryPage::Playlists => &mut self.playlists_page.common,
            LibraryPage::Songs => &mut self.songs_page.common,
            LibraryPage::Radios => &mut self.radios_page.common,
            LibraryPage::History => &mut self.history_page.common,
            LibraryPage::Stats => &mut self.stats_page.common,
            LibraryPage::Similar => &mut self.similar_page.common,
            LibraryPage::Harbour => &mut self.harbour_page.common,
        }
    }

    /// The inputs of a library page's slot-list chrome, derived once here for
    /// BOTH the page's view data and `resync_slot_counts`, so the stored
    /// `slot_count` equals the count the page renders.
    pub(crate) fn library_page_chrome(
        &self,
        page: LibraryPage,
    ) -> crate::widgets::slot_list::SlotListChrome {
        self.library_page_chrome_on(page, self.nav_line())
    }

    /// [`Self::library_page_chrome`] with the top navigation drawn as `line`,
    /// which a caller asking for every page reads once.
    pub(crate) fn library_page_chrome_on(
        &self,
        page: LibraryPage,
        line: NavLine,
    ) -> crate::widgets::slot_list::SlotListChrome {
        let ticked_in = |list: LibraryList, in_slots: bool| {
            (self.list_ticks(list)).map_or(in_slots, |columns| columns.select)
        };
        let select_visible = match page {
            LibraryPage::Albums => ticked_in(
                LibraryList::Albums,
                self.albums_page.column_visibility.select,
            ),
            LibraryPage::Artists => ticked_in(
                LibraryList::Artists,
                self.artists_page.column_visibility.select,
            ),
            LibraryPage::Genres => ticked_in(
                LibraryList::Genres,
                self.genres_page.column_visibility.select,
            ),
            LibraryPage::Playlists => ticked_in(
                LibraryList::Playlists,
                self.playlists_page.column_visibility.select,
            ),
            LibraryPage::Songs => {
                ticked_in(LibraryList::Songs, self.songs_page.column_visibility.select)
            }
            LibraryPage::Similar => ticked_in(
                LibraryList::Similar,
                self.similar_page.column_visibility.select,
            ),
            LibraryPage::History => ticked_in(
                LibraryList::History,
                self.history_page.column_visibility.select,
            ),
            // None of them has a select column.
            LibraryPage::Radios | LibraryPage::Stats | LibraryPage::Harbour => false,
        };
        let in_browsing_pane = self.library_page_in_browsing_pane(page);
        let (pane_width, pane_height, in_pane) = if in_browsing_pane {
            // The browsing panel splits whatever the queue (or the editor,
            // which fills the content area) renders in, so its page is in a
            // pane of a custom layout exactly where the queue is: never in
            // the classic split view, nor in the zoomed one.
            let host = self.view_box(View::Queue);
            (
                host.width * BROWSER_PANE_FRACTION,
                host.height - crate::widgets::slot_list::TAB_BAR_HEIGHT,
                host.in_pane,
            )
        } else {
            let host = page
                .view()
                .map_or_else(|| self.full_content_box(), |view| self.view_box(view));
            (host.width, host.height, host.in_pane)
        };
        crate::widgets::slot_list::SlotListChrome {
            pane_width,
            pane_height,
            in_pane,
            // The Browsing Art pane stands in for the column of every view in a
            // pane. A page in the browsing panel is no pane's view (the
            // pane follows the keyboard, which the queue beside it has).
            show_artwork: in_browsing_pane || !self.artwork_pane_on_screen(),
            toolbar_collapsed: self.library_toolbar_collapsed(page),
            // One Strip: its toolbar is on the navigation's line.
            header_on_line: !in_browsing_pane
                && page
                    .view()
                    .is_some_and(|view| self.toolbar_on_line_on(view, line)),
            select_visible,
            filter_bar: page == LibraryPage::History && self.history.one_song().is_some(),
        }
    }

    /// Rows the queue holds, before a search: the count on its way while a
    /// progressive load fills it.
    pub(crate) fn queue_total(&self) -> usize {
        self.library
            .queue_loading_total()
            .unwrap_or(self.library.queue_songs.len())
    }

    /// Build `QueueViewData` from current app state. Shared by the
    /// browsing-panel split-view branch and the normal single-view branch.
    /// The pane width comes from [`Self::queue_chrome_inputs`]; `bleed`
    /// differs between the two call sites, so it is the parameter.
    pub(crate) fn build_queue_view_data(&self, bleed: ArtworkBleed) -> views::QueueViewData<'_> {
        // With a Lyrics or Now Playing panel on screen the sheet draws
        // there, and the queue's cover stays a cover.
        let hosts_lyrics = !self.lyrics_yields(crate::update::layout::LyricsHost::Queue);
        let lyrics = hosts_lyrics
            .then(|| self.queue_lyrics_panel_data())
            .flatten();
        let lyrics_blurred_cover = hosts_lyrics
            .then(|| self.lyrics_blurred_cover_for_view())
            .flatten();
        let (over_art_visualizer, over_art_boat) =
            self.over_cover_overlays_for(crate::update::layout::OverCoverHost::Queue);
        let chrome = self.queue_chrome_inputs();
        views::QueueViewData {
            layout: self.settings.queue_layout,
            theater_corner_rise: self
                .theater_corner_rise(crate::update::bar_over_cover::BarHost::QueueArtwork),
            bar_over_cover_row: self
                .queue_column_lists_bar_over_cover()
                .then_some(self.settings.player_bar_over_cover),
            // A player that is the card comes up as one, whatever is stored.
            bar_over_cover_style: (self.queue_column_lists_bar_over_cover()
                && self.settings.player_bar_over_cover
                && self.player_style() != PlayerStyle::Card)
                .then(|| self.settings.player_bar_over_cover_style.as_label()),
            bar_over_cover_auto_hide: (self.queue_column_lists_bar_over_cover()
                && self.settings.player_bar_over_cover)
                .then_some(self.settings.player_bar_over_cover_auto_hide),
            queue_songs: self.filter_queue_songs(),
            album_art: &self.artwork.album_art.snapshot,
            placeholders: &self.artwork.placeholders.snapshot,
            large_artwork: &self.artwork.large_artwork.snapshot,
            window_width: chrome.pane_width,
            window_height: chrome.window_height,
            chrome,
            modifiers: self.window.keyboard_modifiers,
            // The queue's own song, also while a station plays: the Queue
            // view shows the queue (its playing row, its big cover), and the
            // Radios view the station (the owner's call, 2026-12-12).
            current_playing_song_id: self.queue_song_id().map(str::to_owned),
            current_playing_entry_id: self.queue_current.entry_id,
            // Playing locks the panel to the playing track's cover; so does a
            // pause under the lyrics layer (`lyrics` is `Some` only while the
            // transport is live), or pausing would swap the sheet's cover for
            // the centered row's and the view would drop the lyrics.
            cover_locks_to_playing: (self.playback.playing && !self.playback.paused)
                || lyrics.is_some(),
            milkdrop_on: self.milkdrop_over_cover()
                && !self.over_cover_yields(crate::update::layout::OverCoverHost::Queue),
            milkdrop_locked: self.milkdrop.locked,
            milkdrop_favorite: self
                .milkdrop
                .on_screen
                .as_deref()
                .is_some_and(|name| self.milkdrop.library.is_favorite(name)),
            total_queue_count: self.queue_total(),
            stable_viewport: self.settings.stable_viewport,
            bleed,
            menus: self.row_menus(),
            drop_indicator_slot: self.drop_indicator_slot(),
            // Over-cover visualizer + surfing boat (when the mode on is
            // placed there), shared with the Radios station-art panel via
            // `over_cover_overlays`. Rendered regardless of play state, so it
            // freezes in place when paused.
            over_art_visualizer,
            over_art_boat,
            lyrics,
            lyrics_blurred_cover,
        }
    }

    /// Lyrics layer data for the Queue now-playing cover: `Some` whenever the
    /// layer is wanted for the playing song (`lyrics_layer_wanted`: always in
    /// On, in Auto only once the song has lyrics or Toggle Lyrics showed it)
    /// and queue playback is active (including the empty no-match state — the
    /// scrim + message still render, with the visualizer co-rendering beneath
    /// the text), `None` otherwise. Borrows the resolved
    /// doc; an unmatched track shows the faded no-match message. `synced`
    /// carries whether the sheet is timed, which picks the falloff and decides
    /// whether any line is accented.
    pub(crate) fn queue_lyrics_panel_data(
        &self,
    ) -> Option<crate::widgets::lyrics_viewport::LyricsPanelData<'_>> {
        // A queue song is BOTH seeded from the restored queue at login and
        // retained after a CLI/MPRIS stop (the queue cursor survives
        // `stop()`), so `playing()` naming one does not mean audio is live.
        // The real gate is the transport: playing or paused. Stopped /
        // never-played leaves the cover art bare.
        (self.lyrics_layer_wanted()
            && (self.playback.playing || self.playback.paused)
            && self.playing().song().is_some())
        .then(|| self.lyrics_sheet_data())
    }

    /// The sheet held right now, whether or not the layer is wanted: what
    /// Theater Mode's split draws while it goes, or waits for the next song's
    /// ([`Self::theater_stage`]).
    pub(crate) fn lyrics_sheet_data(&self) -> crate::widgets::lyrics_viewport::LyricsPanelData<'_> {
        // The outgoing sheet's dissolve progress is read continuously here
        // (the per-frame tick redraws); the 100 ms playback tick
        // drops the record once it completes.
        let dissolve = self.lyrics.outgoing.as_ref().and_then(|outgoing| {
            let progress = outgoing.progress(std::time::Instant::now());
            (progress < 1.0).then(|| crate::widgets::lyrics_viewport::DissolveView {
                lines: &outgoing.doc.lines,
                synced: outgoing.synced,
                center: outgoing.center,
                progress,
            })
        });
        // The "no lyrics" message is a RESOLVED verdict, shown only
        // once this track's resolve has landed (matched_song_id == current).
        // While a resolve is still in flight matched_song_id is None, so the
        // panel stays blank rather than flashing a false negative on every
        // skip. Also suppressed while the previous sheet is still dissolving.
        let resolved_no_match = self.lyrics.doc.lines.is_empty()
            && dissolve.is_none()
            && self.lyrics.matched_song_id.is_some()
            && self.lyrics.matched_song_id.as_deref() == self.queue_song_id();
        crate::widgets::lyrics_viewport::LyricsPanelData {
            lines: &self.lyrics.doc.lines,
            synced: self.lyrics.doc.synced,
            active_index: self.lyrics.active_index,
            empty_message: resolved_no_match.then_some("No lyrics for this track"),
            dissolve,
            clock_ms: self.lyrics.clock_ms,
            word_highlight: self.settings.lyrics_word_highlight,
            align: self.settings.lyrics_alignment,
            text_size: self.settings.lyrics_text_size,
            other_lines: self.settings.lyrics_other_lines,
            ink: None,
            fit: crate::widgets::lyrics_viewport::SheetFit::Panel,
            opacity: 1.0,
            arrival: 1.0,
        }
    }

    // -------------------------------------------------------------------------
    // Navigation Bar: Delegate to nav_bar component
    // -------------------------------------------------------------------------

    /// The sidebar's view data. `content_on_left` is whether the content it
    /// leads to is on its left (the pane layout docked it on a right edge).
    pub(crate) fn side_nav_view_data(&self, content_on_left: bool) -> widgets::SideNavBarData {
        let (library_count, active_library_count) = self.library_filter_counts();
        let nav_hidden = self.nav_hidden();
        widgets::SideNavBarData {
            content_on_left,
            lit: self.lit_nav_item(None),
            items: self.nav_items(),
            show_library_picker: !nav_hidden.hides(widgets::nav_bar::NavItem::Libraries),
            menu_at_end: self.settings.nav_menu_at_end,
            tab_menu: nav_tab_menu_state(&self.open_menu),
            menu_open: self.open_menu.is_some(),
            app_menu: self.app_menu_state(),
            nav_focus: self.nav_focus,
            settings_open: self.current_view == View::Settings,
            editor_session_active: self.playlist_editor.is_some(),
            editor_active: matches!(self.current_view, View::PlaylistEditor),
            library_count,
            active_library_count,
            library_selector_open: library_selector_bounds(&self.open_menu).is_some(),
        }
    }

    /// The item the navigation lights as the current one: the keyboard's
    /// view's while it is drawn, or on a line that belongs to a list (One
    /// Strip) that list's (`line`). Every bar and the Navigation pane read
    /// this one rule.
    pub(crate) fn lit_nav_item(&self, line: Option<View>) -> Option<widgets::nav_bar::NavFocus> {
        line.or_else(|| self.keyboard_has_list().then_some(self.current_view))
            .and_then(nav_item_of)
    }

    /// What the app menu's button on a bar is drawn from.
    fn app_menu_state(&self) -> widgets::nav_bar::AppMenuState {
        use crate::app_message::{ContextMenuId, OpenMenu};
        widgets::nav_bar::AppMenuState {
            open: matches!(self.open_menu, Some(OpenMenu::Hamburger)),
            right_click: match &self.open_menu {
                Some(OpenMenu::Context {
                    id: ContextMenuId::NavMenuButton,
                    position,
                }) => Some(*position),
                _ => None,
            },
            light_mode: crate::theme::is_light_mode(),
            close_to_tray: self.settings.show_tray_icon,
            private_mode: self.private_mode.is_on(),
        }
    }

    /// Navigation bar - delegates to nav_bar component with playback data.
    ///
    /// `effective_width` is the horizontal extent the nav-bar actually
    /// occupies: the window width, or beside the lowered artwork column the
    /// slot list's (`lowered_player_bar_width`). The nav bar uses this width
    /// to drive its responsive collapse breakpoints.
    fn navigation_bar(&self, effective_width: f32, line: NavLine) -> Element<'_, Message> {
        // Use the nav_bar component, mapping NavBarMessage to app Message
        widgets::nav_bar(self.nav_bar_view_data_on(effective_width, line))
            .map(map_nav_bar_message)
            .boxed()
    }

    /// One Strip: the navigation and the toolbar of the list under it on one
    /// line `width` wide, in the bar's place (`Nokkvi::nav_line`).
    pub(crate) fn one_strip(&self, line: NavLine, width: f32) -> Element<'_, Message> {
        use widgets::nav_bar::{LinePlan, NavLineParts, nav_line};

        let data = self.nav_bar_view_data_on(width, line);
        let plan = LinePlan::new(&data, self.line_form_at(&data.line_shape(), width), width);
        let room = plan.room();
        let parts = NavLineParts::new(&data, plan);
        let tools = match line {
            NavLine::Shared(view) => self.page_toolbar(view, room).map(|tools| {
                // Keyed by the view: another tab's toolbar is another toolbar,
                // whose search field and sort menu start at rest.
                let tools = iced::widget::keyed_column([(view, tools)])
                    .width(Length::Fill)
                    .height(Length::Fill);
                // A press on the tools is a press in the list's pane, which
                // the row or button under it finds the keyboard in. The
                // wrapper stays while the panes give way to the one view, or
                // the search in the tools would be built anew.
                let pane = self
                    .grid_line_pane(self.layout.editing)
                    .filter(|_| self.layout_active());
                widgets::press_first::PressFirst::maybe(
                    tools,
                    pane.map(|pane| {
                        Message::Layout(crate::app_message::LayoutMessage::PaneClicked(pane))
                    }),
                )
                .boxed()
            }),
            NavLine::Held | NavLine::TwoStrips => None,
        };
        nav_line(
            parts,
            tools.unwrap_or_else(|| {
                iced::widget::Space::new()
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .boxed()
            }),
            map_nav_bar_message,
        )
    }

    /// What of the top navigation a line's form is planned by
    /// (`nav_bar::line_needs`): its shown cells, read off the state for little.
    pub(crate) fn line_shape(&self) -> widgets::nav_bar::LineShape {
        let hidden = self.nav_hidden();
        widgets::nav_bar::LineShape {
            items: self.nav_items(),
            at_bottom: self.chrome_place(Chrome::NavBar).edge() == ChromeEdge::Bottom,
            menu_at_end: self.settings.nav_menu_at_end,
            show_library_picker: !hidden.hides(widgets::nav_bar::NavItem::Libraries),
            library_count: self.library_filter_counts().0,
            view_button: self.settings.nav_view_button,
        }
    }

    /// The key that opens each shown item's view, for the view button's menu.
    fn view_menu_keys(&self) -> Vec<(widgets::nav_bar::NavFocus, String)> {
        let numbers = self.tab_numbers();
        self.nav_items()
            .iter()
            .filter_map(|&item| {
                let key =
                    crate::hotkeys::key_that_opens(&self.hotkey_config, item, numbers.as_ref())?;
                Some((item, key.display()))
            })
            .collect()
    }

    /// The top nav bar's view data, for a bar `effective_width` wide drawn
    /// as it is now. The app asks with the line it has in hand
    /// ([`Self::nav_bar_view_data_on`]).
    #[cfg(test)]
    pub(crate) fn nav_bar_view_data(&self, effective_width: f32) -> widgets::NavBarViewData {
        self.nav_bar_view_data_on(effective_width, self.nav_line())
    }

    /// [`Self::nav_bar_view_data`] for the bar drawn as `line`. The line
    /// draws no song (song info in the top bar keeps two strips), so its data
    /// leaves the song's strings out.
    pub(crate) fn nav_bar_view_data_on(
        &self,
        effective_width: f32,
        line: NavLine,
    ) -> widgets::NavBarViewData {
        // On a line shared with a list's toolbar the lit tab is that list's,
        // so it names the tools beside it; the view the keys act on in
        // another pane is marked apart.
        let shared = match line {
            NavLine::Shared(view) => Some(view),
            NavLine::Held | NavLine::TwoStrips => None,
        };
        let keys_on = nav_item_of(self.current_view);
        let keys_elsewhere = keys_on.filter(|_| {
            shared.is_some_and(|view| view != self.current_view) && self.keyboard_has_list()
        });

        // Create NavBarViewData with current playback state or radio overrides
        let song = !line.is_line();
        let (track_title, track_artist, track_album) = if song {
            self.active_playback.nav_metadata(&self.playback)
        } else {
            Default::default()
        };

        let (radio_name, radio_url, icy_artist, icy_title) = match &self.active_playback {
            crate::state::ActivePlayback::Radio(state) if song => (
                Some(state.station.name.clone()),
                Some(state.station.stream_url.clone()),
                state.icy_artist.clone(),
                state.icy_title.clone(),
            ),
            crate::state::ActivePlayback::Radio(_) | crate::state::ActivePlayback::Queue => {
                (None, None, None, None)
            }
        };

        let shape = self.line_shape();
        let (_, active_library_count) = self.library_filter_counts();

        let view_button = shape.view_button && line.is_line();
        let views_menu_at = match &self.open_menu {
            Some(crate::app_message::OpenMenu::NavViews { trigger_bounds }) if view_button => {
                Some(*trigger_bounds)
            }
            _ => None,
        };

        // One lookup feeds both the open flag and the menu position.
        let (strip_context_open, strip_context_position) = strip_context_state(&self.open_menu);

        widgets::NavBarViewData {
            lit: self.lit_nav_item(shared),
            items: shape.items,
            show_library_picker: shape.show_library_picker,
            menu_at_end: shape.menu_at_end,
            tab_menu: nav_tab_menu_state(&self.open_menu),
            menu_open: self.open_menu.is_some(),
            app_menu: self.app_menu_state(),
            nav_focus: self.nav_focus,
            at_bottom: shape.at_bottom,
            editor_session_active: self.playlist_editor.is_some(),
            editor_active: matches!(self.current_view, View::PlaylistEditor),
            keys_elsewhere,
            view_button,
            views_menu_at,
            // The strings are built for an open menu only.
            view_keys: views_menu_at.map_or_else(Vec::new, |_| self.view_menu_keys()),
            keys_on,
            search_in_use: shared.is_some_and(|view| self.search_in_use(view)),
            track_title,
            track_artist,
            track_album,
            is_playing: self.playback.has_track() || self.active_playback.is_radio(),
            format_suffix: if song {
                self.playback.format_suffix.clone()
            } else {
                String::new()
            },
            sample_rate_khz: self.playback.sample_rate as f32 / 1000.0,
            bit_perfect_status: self.playback.bit_perfect_status,
            bit_perfect_holder: self.playback.bit_perfect_holder.clone().filter(|_| song),
            bit_perfect_mode: self.settings.bit_perfect,
            bitrate_kbps: self.playback.bitrate,
            window_width: effective_width,
            settings_open: self.current_view == View::Settings,
            song_offers: if song {
                self.strip_offers()
            } else {
                Default::default()
            },
            is_current_starred: song && self.is_current_track_starred(),
            radio_name,
            radio_url,
            icy_artist,
            icy_title,
            strip_context_open,
            strip_context_position,
            library_count: shape.library_count,
            active_library_count,
            library_selector_open: library_selector_bounds(&self.open_menu).is_some(),
        }
    }

    /// Main content area - dispatches to current view's page
    fn main_content<'a>(
        &'a self,
        bleed: ArtworkBleed,
        pane_docked: crate::layout_view::PaneDocked<'a>,
    ) -> Element<'a, Message> {
        // =====================================================================
        // Split-view layout for playlist edit mode or browsing panel toggle
        // =====================================================================
        // The editor renders its own split (its own buffer + an add-songs
        // browser); the non-edit queue split powers similar-songs / the
        // browse-toggle. They are mutually exclusive on `current_view`, and the
        // queue split is suppressed while a session is active so the editor's
        // browser never leaks into the Queue tab when the user peeks at it.
        let in_editor = self.current_view == View::PlaylistEditor;

        // RULES session: its own two-pane layout (results | rule form) with
        // NO browsing panel — rendered before the split-view branch, which
        // requires a browsing panel the rules session deliberately lacks.
        if in_editor
            && let Some(editor) = self.playlist_editor.as_ref()
            && let Some(session) = editor.rules_session()
        {
            use nokkvi_data::types::rules_session::RulesTarget;
            // Cover: an edit session shows the playlist's custom cover (else
            // its frozen quad); a create session shows a LIVE quad built from
            // the current preview's distinct album covers.
            let (custom_cover, cover_album_ids, cover_editable) = match &session.target {
                RulesTarget::Edit { playlist_id, .. } => {
                    let row = self.library.playlists.iter().find(|p| &p.id == playlist_id);
                    let ids = row.map(|r| r.artwork_album_ids.clone()).unwrap_or_default();
                    let custom = row
                        .filter(|r| r.uploaded_image.is_some())
                        .and_then(|_| self.artwork.playlist_custom_art.snapshot.get(playlist_id));
                    (custom, ids, true)
                }
                RulesTarget::Create => {
                    let mut ids: Vec<String> = Vec::new();
                    for song in &session.preview.rows {
                        if !song.album_id.is_empty() && !ids.contains(&song.album_id) {
                            ids.push(song.album_id.clone());
                            if ids.len() >= 4 {
                                break;
                            }
                        }
                    }
                    (None, ids, false)
                }
            };
            let (column_dropdown_open, column_dropdown_trigger_bounds) =
                preview_column_dropdown_state(&self.open_menu);
            let rules_data = crate::views::playlist_editor::rules_view::RulesViewData {
                session,
                album_art: &self.artwork.album_art.snapshot,
                window_height: self.window.height,
                custom_cover,
                cover_album_ids,
                cover_editable,
                column_visibility: self.rules_editor.preview_column_visibility,
                column_dropdown_open,
                column_dropdown_trigger_bounds,
            };
            return editor.rules_view(rules_data);
        }

        // `pane_docked` holds bars only while the grid is drawn
        // (`chrome_place`, `side_nav_place`), so no other branch leaves one
        // undrawn.
        if self.layout_active() {
            return self.layout_content(pane_docked);
        }
        if self.split_view_active() {
            return self.split_view_content();
        }
        self.page_content(self.current_view, bleed)
    }

    /// The split view: the queue (or a Tracks playlist-editor session) beside
    /// the browsing panel, inside whatever the queue renders in (the content
    /// area, or its pane).
    pub(crate) fn split_view_content(&self) -> Element<'_, Message> {
        let large_artwork = &self.artwork.large_artwork.snapshot;
        let in_editor = self.current_view == View::PlaylistEditor;
        {
            use iced::widget::{column as col, row as r};

            // LEFT pane: the editor's own buffer on the editor view, else the
            // live queue. Each branch builds only its own view data.
            let queue_pane: Element<'_, Message> = match self.playlist_editor.as_ref() {
                Some(editor) if in_editor => {
                    let dirty = editor.edit.is_dirty(&self.editor_song_ids())
                        || editor.edit.has_metadata_changes();
                    // Cover: a saved session shows the playlist's custom cover
                    // (else its frozen quad); an unsaved create session shows a
                    // LIVE quad built from the working buffer's album covers and
                    // can't upload yet.
                    let cover_editable = !editor.edit.playlist_id.is_empty();
                    let (custom_cover, cover_album_ids) = if cover_editable {
                        let pid = &editor.edit.playlist_id;
                        let row = self.library.playlists.iter().find(|p| &p.id == pid);
                        let ids = row.map(|r| r.artwork_album_ids.clone()).unwrap_or_default();
                        let custom = row
                            .filter(|r| r.uploaded_image.is_some())
                            .and_then(|_| self.artwork.playlist_custom_art.snapshot.get(pid));
                        (custom, ids)
                    } else {
                        let mut ids: Vec<String> = Vec::new();
                        for song in &editor.songs {
                            if !song.album_id.is_empty() && !ids.contains(&song.album_id) {
                                ids.push(song.album_id.clone());
                                if ids.len() >= 4 {
                                    break;
                                }
                            }
                        }
                        (None, ids)
                    };
                    let editor_data = views::EditorViewData {
                        songs: std::borrow::Cow::Borrowed(&editor.songs),
                        album_art: &self.artwork.album_art.snapshot,
                        placeholders: &self.artwork.placeholders.snapshot,
                        large_artwork,
                        window_width: self.content_pane_width() * QUEUE_PANE_FRACTION,
                        window_height: self.window.height,
                        modifiers: self.window.keyboard_modifiers,
                        total_count: editor.songs.len(),
                        name: editor.edit.playlist_name.clone(),
                        comment: editor.edit.playlist_comment.clone(),
                        public: editor.edit.playlist_public,
                        dirty,
                        custom_cover,
                        cover_album_ids,
                        cover_editable,
                        drop_indicator_slot: self.drop_indicator_slot(),
                        open_menu: self.open_menu.as_ref(),
                    };
                    editor.view(editor_data).map(Message::Editor).boxed()
                }
                _ => {
                    let queue_view_data = self.build_queue_view_data(ArtworkBleed::NONE);
                    let toolbar = queue_view_data.chrome.header_room().map(|room| {
                        self.queue_toolbar_data(
                            room,
                            &queue_view_data.queue_songs,
                            &queue_view_data.chrome,
                        )
                    });
                    self.queue_page
                        .view(queue_view_data, toolbar)
                        .map(Message::Queue)
                        .boxed()
                }
            };
            let queue_focused = self.pane_focus == crate::state::PaneFocus::Queue;

            // Shared pane border style: accent + thick when focused, bg3 + thin otherwise
            let pane_border_style =
                |focused: bool| -> Box<dyn Fn(&iced::Theme) -> container::Style> {
                    let border_color = if focused {
                        crate::theme::accent()
                    } else {
                        crate::theme::bg3()
                    };
                    let border_width = if focused { 2.0 } else { 1.0 };
                    Box::new(move |_theme| container::Style {
                        border: iced::Border {
                            color: border_color,
                            width: border_width,
                            radius: crate::theme::ui_border_radius(),
                        },
                        ..Default::default()
                    })
                };

            let queue_container = container(queue_pane)
                .width(Length::FillPortion(QUEUE_PANE_PORTION))
                .height(Length::Fill)
                .style(if self.cross_pane_drag.active.is_some() {
                    // Drop target highlight during active drag
                    let accent = crate::theme::accent_bright();
                    Box::new(move |_theme: &iced::Theme| container::Style {
                        border: iced::Border {
                            color: accent,
                            width: 3.0,
                            radius: crate::theme::ui_border_radius(),
                        },
                        background: Some(iced::Color { a: 0.05, ..accent }.into()),
                        ..Default::default()
                    }) as Box<dyn Fn(&iced::Theme) -> container::Style>
                } else {
                    pane_border_style(queue_focused)
                });
            // A press gives its half the keyboard, as in a pane of the layout.
            let pressed =
                |pane| Message::SplitView(crate::app_message::SplitViewMessage::PanePressed(pane));
            let queue_container = widgets::press_first::PressFirst::new(
                queue_container,
                pressed(crate::state::PaneFocus::Queue),
            );

            // --- RIGHT PANE: Browsing panel ---
            let browser_focused = self.pane_focus == crate::state::PaneFocus::Browser;

            let browser_content: Element<'_, Message> = if let Some(ref panel) = self.browsing_panel
            {
                let similar_source = self.similar_songs.as_ref().map(|s| &s.source);
                let is_editing = self.playlist_editor.is_some();
                let tab_bar = panel
                    .tab_bar(similar_source, is_editing, |tab| {
                        self.browsing_tab_allowed(tab)
                    })
                    .map(Message::BrowsingPanel);

                // Delegate to the active view's existing page. Each page's
                // pane size (the `BROWSER_PANE_FRACTION` width, the height less
                // the tab bar) comes from `library_page_chrome`, which the
                // slot-count resync reads too.
                let view_content: Element<'_, Message> = match panel.active_view {
                    views::BrowsingView::Albums => {
                        // Browser pane: stable_viewport hardcoded `true`
                        // (click to highlight, not play); `in_browsing_panel =
                        // true` suppresses the "Center on Playing" header button.
                        let view_data = self.build_albums_view_data(true, ArtworkBleed::NONE);
                        let toolbar =
                            view_data
                                .chrome
                                .header_room()
                                .map(|room| views::ToolbarData {
                                    in_browsing_panel: true,
                                    ..self.albums_toolbar_data(room)
                                });
                        self.albums_page
                            .view(view_data, toolbar)
                            .map(Message::Albums)
                            .boxed()
                    }
                    views::BrowsingView::Songs => {
                        let view_data = self.build_songs_view_data(true, ArtworkBleed::NONE);
                        let toolbar =
                            view_data
                                .chrome
                                .header_room()
                                .map(|room| views::ToolbarData {
                                    in_browsing_panel: true,
                                    ..self.songs_toolbar_data(room)
                                });
                        self.songs_page
                            .view(view_data, toolbar)
                            .map(Message::Songs)
                            .boxed()
                    }
                    views::BrowsingView::Artists => {
                        let view_data = self.build_artists_view_data(true, ArtworkBleed::NONE);
                        let toolbar =
                            view_data
                                .chrome
                                .header_room()
                                .map(|room| views::ToolbarData {
                                    in_browsing_panel: true,
                                    ..self.artists_toolbar_data(room)
                                });
                        self.artists_page
                            .view(view_data, toolbar)
                            .map(Message::Artists)
                            .boxed()
                    }
                    views::BrowsingView::Genres => {
                        let view_data = self.build_genres_view_data(true, ArtworkBleed::NONE);
                        let toolbar =
                            view_data
                                .chrome
                                .header_room()
                                .map(|room| views::ToolbarData {
                                    in_browsing_panel: true,
                                    ..self.genres_toolbar_data(room)
                                });
                        self.genres_page
                            .view(view_data, toolbar)
                            .map(Message::Genres)
                            .boxed()
                    }
                    views::BrowsingView::Similar => self
                        .similar_page
                        .view(self.build_similar_view_data())
                        .map(Message::Similar)
                        .boxed(),
                };

                col![tab_bar, view_content].boxed()
            } else {
                container(iced::widget::text("No library browser").font(crate::theme::ui_font()))
                    .center(Length::Fill)
                    .boxed()
            };

            let browser_container = container(browser_content)
                .width(Length::FillPortion(BROWSER_PANE_PORTION))
                .height(Length::Fill)
                .style(pane_border_style(browser_focused));
            let browser_container = widgets::press_first::PressFirst::new(
                browser_container,
                pressed(crate::state::PaneFocus::Browser),
            );

            r![queue_container, browser_container]
                .height(Length::Fill)
                .boxed()
        }
    }

    /// One view's page, sized for where it renders (`view_box`): the whole
    /// content area, or its pane.
    pub(crate) fn page_content(&self, view: View, bleed: ArtworkBleed) -> Element<'_, Message> {
        match view {
            // The editor renders through its own split block above this match
            // (see the `current_view == View::PlaylistEditor` branch). This arm
            // is a defensive fallback for the unreachable case where a session
            // was cleared mid-render.
            View::PlaylistEditor => container(
                iced::widget::Space::new()
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .boxed(),
            View::Albums => {
                let view_data = self.build_albums_view_data(self.settings.stable_viewport, bleed);
                let toolbar = view_data
                    .chrome
                    .header_room()
                    .map(|room| self.albums_toolbar_data(room));
                self.albums_page
                    .view(view_data, toolbar)
                    .map(Message::Albums)
                    .boxed()
            }
            View::Queue => {
                let view_data = self.build_queue_view_data(bleed);
                let toolbar = view_data.chrome.header_room().map(|room| {
                    self.queue_toolbar_data(room, &view_data.queue_songs, &view_data.chrome)
                });
                self.queue_page
                    .view(view_data, toolbar)
                    .map(Message::Queue)
                    .boxed()
            }
            View::Artists => {
                let view_data = self.build_artists_view_data(self.settings.stable_viewport, bleed);
                let toolbar = view_data
                    .chrome
                    .header_room()
                    .map(|room| self.artists_toolbar_data(room));
                self.artists_page
                    .view(view_data, toolbar)
                    .map(Message::Artists)
                    .boxed()
            }
            View::Songs => {
                let view_data = self.build_songs_view_data(self.settings.stable_viewport, bleed);
                let toolbar = view_data
                    .chrome
                    .header_room()
                    .map(|room| self.songs_toolbar_data(room));
                self.songs_page
                    .view(view_data, toolbar)
                    .map(Message::Songs)
                    .boxed()
            }
            View::Genres => {
                let view_data = self.build_genres_view_data(self.settings.stable_viewport, bleed);
                let toolbar = view_data
                    .chrome
                    .header_room()
                    .map(|room| self.genres_toolbar_data(room));
                self.genres_page
                    .view(view_data, toolbar)
                    .map(Message::Genres)
                    .boxed()
            }
            View::History => {
                let view_data = self.build_history_view_data(self.settings.stable_viewport, bleed);
                let toolbar = view_data
                    .chrome
                    .header_room()
                    .map(|room| self.history_toolbar_data(room));
                self.history_page
                    .view(view_data, toolbar)
                    .map(Message::History)
                    .boxed()
            }
            View::Stats => {
                let view_data = self.build_stats_view_data(self.settings.stable_viewport, bleed);
                let toolbar = view_data
                    .chrome
                    .header_room()
                    .map(|room| self.stats_toolbar_data(room));
                self.stats_page
                    .view(&view_data, toolbar)
                    .map(Message::Stats)
                    .boxed()
            }
            View::Playlists => {
                let view_data = self.build_playlists_view_data(bleed);
                let toolbar = view_data
                    .chrome
                    .header_room()
                    .map(|room| self.playlists_toolbar_data(room));
                self.playlists_page
                    .view(view_data, toolbar)
                    .map(Message::Playlists)
                    .boxed()
            }
            View::Settings => self
                .settings_page
                .view(
                    self.window.width,
                    self.content_pane_width(),
                    self.window.height,
                )
                .map(Message::Settings)
                .boxed(),
            View::Harbour => {
                let view_data = self.build_harbour_view_data(bleed);
                let toolbar = view_data
                    .chrome
                    .header_room()
                    .map(|room| self.harbour_toolbar_data(room));
                self.harbour_page
                    .view(view_data, toolbar)
                    .map(Message::Harbour)
                    .boxed()
            }
            View::Radios => {
                let view_data = self.build_radios_view_data(bleed);
                let toolbar = view_data
                    .chrome
                    .header_room()
                    .map(|room| self.radios_toolbar_data(room, view_data.stations.len()));
                self.radios_page
                    .view(view_data, toolbar)
                    .map(Message::Radios)
                    .boxed()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A view draws "Loading..." in place of its rows and its artwork panel
    /// while its view data says `loading`. That is for a load the user is
    /// waiting on. While a background reload is out (a server event) the
    /// rows are still the ones to show: saying `loading` then made the whole
    /// view blink at every event.
    #[test]
    fn a_view_does_not_say_loading_during_a_background_reload() {
        use crate::{services::navidrome_sse::LibraryChange, test_helpers::*};

        let mut app = test_app();
        app.screen = crate::Screen::Home;
        seed_albums(&mut app, albums_indexed(50));
        seed_artists(&mut app, artists_indexed(50));
        seed_songs(&mut app, songs_indexed(50));
        let _ = app.handle_library_changed(LibraryChange {
            album_ids: vec!["a1".to_string()],
            artist_ids: vec!["ar1".to_string()],
            song_ids: vec!["s1".to_string()],
            ..Default::default()
        });
        assert!(app.library.albums.is_loading(), "the reload is out");

        let bleed = ArtworkBleed::NONE;
        assert!(!app.build_albums_view_data(true, bleed).loading);
        assert!(!app.build_artists_view_data(true, bleed).loading);
        assert!(!app.build_songs_view_data(true, bleed).loading);

        // A load the user asked for still says so.
        let _ = app.handle_load_albums(None);
        assert!(app.build_albums_view_data(true, bleed).loading);
    }

    /// Every `View` variant must convert to either `Some(NavView)` or `None`.
    /// The `None` set is the views with no permanent nav tab: the contextual
    /// Settings and PlaylistEditor, plus Harbour (an item among the
    /// tabs, not a `NAV_TABS` tab). The table doubles as a
    /// length-anchor: adding a `View` variant without updating the conversion
    /// fails this test, not just at compile time.
    #[test]
    fn view_to_nav_view_covers_every_variant() {
        for &v in View::ALL {
            let nav: Option<widgets::NavView> = v.into();
            match v {
                View::Settings | View::PlaylistEditor | View::Harbour => {
                    assert!(nav.is_none(), "{v:?} has no NavView tab");
                }
                _ => assert!(nav.is_some(), "{v:?} must map to a NavView"),
            }
        }
    }

    /// Round-trip: every `NavView` variant → `View` → `Option<NavView>`
    /// returns the original. Pins that the two maps are inverses for the
    /// overlapping variants.
    #[test]
    fn nav_view_to_view_round_trips() {
        for nav in widgets::NavView::ALL {
            let v: View = nav.into();
            let back: Option<widgets::NavView> = v.into();
            assert_eq!(back, Some(nav), "round-trip failed for {nav:?}");
        }
    }

    /// Harbour's item (no `NavView`) maps to a Harbour
    /// view switch, mirroring the contextual editor pill's `SwitchToEditor`.
    #[test]
    fn nav_bar_switch_to_harbour_maps_to_harbour_view() {
        let msg = map_nav_bar_message(widgets::NavBarMessage::Open(
            widgets::nav_bar::NavFocus::Harbour,
        ));
        assert!(matches!(
            msg,
            Message::Navigation(NavigationMessage::SwitchView(View::Harbour))
        ));
    }

    /// Spot-check each name-paired conversion direction to keep the renaming
    /// table honest (catch e.g. a stray Albums → Artists transposition).
    #[test]
    fn nav_view_to_view_pairs_by_name() {
        assert_eq!(View::from(widgets::NavView::Queue), View::Queue);
        assert_eq!(View::from(widgets::NavView::Albums), View::Albums);
        assert_eq!(View::from(widgets::NavView::Artists), View::Artists);
        assert_eq!(View::from(widgets::NavView::Genres), View::Genres);
        assert_eq!(View::from(widgets::NavView::Songs), View::Songs);
        assert_eq!(View::from(widgets::NavView::Playlists), View::Playlists);
        assert_eq!(View::from(widgets::NavView::Radios), View::Radios);
        assert_eq!(View::from(widgets::NavView::History), View::History);
        assert_eq!(View::from(widgets::NavView::Stats), View::Stats);
    }

    #[test]
    fn view_to_nav_view_pairs_by_name() {
        assert_eq!(
            Option::<widgets::NavView>::from(View::Queue),
            Some(widgets::NavView::Queue)
        );
        assert_eq!(
            Option::<widgets::NavView>::from(View::Albums),
            Some(widgets::NavView::Albums)
        );
        assert_eq!(
            Option::<widgets::NavView>::from(View::Artists),
            Some(widgets::NavView::Artists)
        );
        assert_eq!(
            Option::<widgets::NavView>::from(View::Genres),
            Some(widgets::NavView::Genres)
        );
        assert_eq!(
            Option::<widgets::NavView>::from(View::Songs),
            Some(widgets::NavView::Songs)
        );
        assert_eq!(
            Option::<widgets::NavView>::from(View::Playlists),
            Some(widgets::NavView::Playlists)
        );
        assert_eq!(
            Option::<widgets::NavView>::from(View::Radios),
            Some(widgets::NavView::Radios)
        );
        assert_eq!(Option::<widgets::NavView>::from(View::Settings), None);
    }

    /// The split-pane slot-math fractions are derived from the `FillPortion`
    /// weights, and must stay bit-identical to the `0.55` / `0.45` literals
    /// they replaced — otherwise a portion retune that forgets to keep the
    /// fraction in step would silently shift pixels off-ratio. This is a
    /// permanent drift guard, not a runtime behavior test.
    #[test]
    fn split_pane_fractions_match_fill_portions() {
        assert_eq!(QUEUE_PANE_FRACTION.to_bits(), 0.55f32.to_bits());
        assert_eq!(BROWSER_PANE_FRACTION.to_bits(), 0.45f32.to_bits());
        assert_eq!(QUEUE_PANE_PORTION + BROWSER_PANE_PORTION, 100);
    }
}
