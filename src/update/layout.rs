//! The pane layout: where each panel sits, which views are on screen, and
//! the layout editor's handlers.
//!
//! The content area (under the top chrome, above the player bar, right of the
//! side nav) is either one view, as it always was, or a `pane_grid` of
//! panels: the main pane, which follows the nav tabs, and the views and
//! panels pinned around it. `current_view` stays "the view the keyboard
//! steers"; with panes up that is the focused pane's view, and
//! `layout.main_view` is what the main pane shows.

use std::time::Duration;

use iced::{
    Size, Task,
    widget::pane_grid::{self, Axis, Direction, Pane},
};
use nokkvi_data::types::pane_layout::{MAX_PANES, PaneLayout, PanelKind, SplitAxis};
use tracing::{debug, warn};

use crate::{
    Nokkvi, View,
    app_message::{LayoutMessage, Message},
    state::{
        EDIT_BANNER_HEIGHT, PANE_MIN_SIZE, PANE_TITLE_HEIGHT, PaneBox, STALE_LOAD_WINDOW,
        pane_view_of, view_of,
    },
    widgets::{player_bar::player_bar_height, slot_list::top_chrome_height},
};

/// What was on screen at one moment: the views drawn, and the panels that
/// show the playing song (Now Playing, Cover, Visualizer, Lyrics). Taken
/// before a change so the change can load what it brought on screen
/// ([`Nokkvi::came_on_screen_task`]).
#[derive(Debug, Clone)]
pub(crate) struct OnScreen {
    pub views: Vec<View>,
    pub playing_panels: Vec<PanelKind>,
}

/// The panels that show the playing song, whole or one layer of it.
const PLAYING_PANELS: [PanelKind; 4] = [
    PanelKind::NowPlaying,
    PanelKind::Cover,
    PanelKind::Visualizer,
    PanelKind::Lyrics,
];

/// A surface that draws the playing song outside a view's own artwork panel:
/// Theater Mode, and the pane layout's four panels. Now Playing stacks the
/// cover, the visualizer and the lyrics; Cover, Visualizer and Lyrics draw
/// one layer each ([`Nokkvi::playing_panel`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlayingSurface {
    Theater,
    NowPlaying,
    Cover,
    Visualizer,
    Lyrics,
}

impl PlayingSurface {
    /// The surface a pane-layout panel draws; `None` for a panel that does
    /// not show the playing song.
    pub(crate) const fn of_panel(kind: PanelKind) -> Option<Self> {
        match kind {
            PanelKind::NowPlaying => Some(Self::NowPlaying),
            PanelKind::Cover => Some(Self::Cover),
            PanelKind::Visualizer => Some(Self::Visualizer),
            PanelKind::Lyrics => Some(Self::Lyrics),
            PanelKind::Main | PanelKind::View(_) | PanelKind::Empty => None,
        }
    }

    /// The pane-layout panel this surface is; `None` for Theater Mode.
    pub(crate) const fn panel(self) -> Option<PanelKind> {
        match self {
            Self::Theater => None,
            Self::NowPlaying => Some(PanelKind::NowPlaying),
            Self::Cover => Some(PanelKind::Cover),
            Self::Visualizer => Some(PanelKind::Visualizer),
            Self::Lyrics => Some(PanelKind::Lyrics),
        }
    }

    /// Whether the surface ever shows the cover as a picture (the Lyrics
    /// panel's frosted backdrop aside).
    pub(crate) const fn shows_cover(self) -> bool {
        matches!(self, Self::Theater | Self::NowPlaying | Self::Cover)
    }
}

/// A panel that can draw the playing song's lyrics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LyricsHost {
    /// The Lyrics panel.
    Lyrics,
    NowPlaying,
    /// The queue's artwork panel.
    Queue,
}

/// A panel that can draw the over-cover visualizer (and MilkDrop).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OverCoverHost {
    /// The Visualizer panel, which draws nothing else.
    Visualizer,
    NowPlaying,
    Queue,
    Radios,
}

/// The narrowest pane the queue shares with the browsing panel. Below it the
/// two would get a few hundred pixels between them, so the split view opens
/// over the panes instead ([`Nokkvi::split_zoomed`]).
pub(crate) const SPLIT_IN_PANE_MIN_WIDTH: f32 = 900.0;

/// How long a divider must rest before its drag is saved and the panes'
/// artwork is fetched for their new sizes.
const RESIZE_SETTLE: Duration = Duration::from_millis(350);

impl Nokkvi {
    // =========================================================================
    // Geometry and visibility
    // =========================================================================

    /// Whether the content area renders through the pane grid: the layout
    /// holds more than the main pane, or its editor is open. Settings and the
    /// playlist editor always take the whole content area instead, and so
    /// does the focused view in a window too small for the panes
    /// ([`Self::layout_fits`]).
    pub(crate) fn layout_active(&self) -> bool {
        (!self.layout.is_single() || self.layout.editing)
            && !matches!(self.current_view, View::Settings | View::PlaylistEditor)
            && self.layout_fits()
            && !self.split_zoomed()
    }

    /// Width of the pane the queue shows in under the layout: its own when it
    /// is pinned, else the main pane's. Read straight off the grid, so it
    /// holds whether or not the grid is what is drawn right now.
    fn queue_pane_region_width(&self) -> Option<f32> {
        let pane = self.layout.pane_of(self.view_panel_kind(View::Queue))?;
        self.layout
            .regions(self.layout_grid_size())
            .get(&pane)
            .map(|region| region.width)
    }

    /// Whether the queue's pane is wide enough to share with the browsing
    /// panel ([`SPLIT_IN_PANE_MIN_WIDTH`]).
    pub(crate) fn queue_pane_fits_split(&self) -> bool {
        self.queue_pane_region_width()
            .is_some_and(|width| width >= SPLIT_IN_PANE_MIN_WIDTH)
    }

    /// Whether the split view has taken the whole content area from the
    /// panes: the browsing panel is open, the keyboard is on the queue, and
    /// the queue's pane is too narrow to hold both. The library browser then
    /// opens full-size, as it does without panes, and the panes come back
    /// when it closes or the keyboard leaves the queue
    /// ([`Self::close_zoomed_split`]).
    pub(crate) fn split_zoomed(&self) -> bool {
        self.browsing_panel.is_some()
            && self.playlist_editor.is_none()
            && self.current_view == View::Queue
            && (!self.layout.is_single() || self.layout.editing)
            && !self.queue_pane_fits_split()
    }

    /// The keyboard left the queue while the split view was zoomed over the
    /// panes (`was_zoomed` is [`Self::split_zoomed`] from before the move):
    /// close the browsing panel, so coming back to the queue shows the panes
    /// and not the full-size split again.
    pub(crate) fn close_zoomed_split(&mut self, was_zoomed: bool) {
        if was_zoomed && !self.split_zoomed() && self.browsing_panel.is_some() {
            debug!(" [LAYOUT] the zoomed split view closes with the queue's focus");
            self.close_browsing_panel();
        }
    }

    /// Whether the content area gives every pane its minimum size. In a
    /// window too small for that (a narrow tile) the panes would overlap or
    /// collapse, so the focused view fills the content area until it grows.
    pub(crate) fn layout_fits(&self) -> bool {
        // Half a pixel of slack: the regions are rounded to whole pixels.
        let least = PANE_MIN_SIZE - 0.5;
        self.layout
            .regions(self.layout_grid_size())
            .values()
            .all(|region| region.width >= least && region.height >= least)
    }

    /// Height of the chrome docked above and below the content area, which
    /// the slot-list arithmetic subtracts from a page's height itself.
    fn docked_chrome_height() -> f32 {
        top_chrome_height() + player_bar_height()
    }

    /// The pane grid's size: the content area, less the editor's banner.
    pub(crate) fn layout_grid_size(&self) -> Size {
        let banner = if self.layout.editing {
            EDIT_BANNER_HEIGHT
        } else {
            0.0
        };
        Size::new(
            self.content_pane_width(),
            (self.window.height - Self::docked_chrome_height() - banner).max(0.0),
        )
    }

    /// The box a pane's body lays out against (see [`PaneBox`]): the pane's
    /// rectangle, less its title bar while the editor is open.
    fn pane_box(&self, pane: Pane) -> Option<PaneBox> {
        let regions = self.layout.regions(self.layout_grid_size());
        let region = regions.get(&pane)?;
        let title = if self.layout.editing {
            PANE_TITLE_HEIGHT
        } else {
            0.0
        };
        Some(PaneBox {
            width: region.width,
            height: (region.height - title).max(0.0) + Self::docked_chrome_height(),
        })
    }

    /// The panel `view`'s page renders in under the layout: its own when it
    /// is pinned, else the main pane (where it shows, or would after a
    /// switch to it).
    fn view_panel_kind(&self, view: View) -> PanelKind {
        pane_view_of(view)
            .map(PanelKind::View)
            .filter(|kind| self.layout.has(*kind))
            .unwrap_or(PanelKind::Main)
    }

    /// The pane `view`'s page renders in while the pane grid is up
    /// ([`Self::view_panel_kind`]). `None` while one view fills the content
    /// area.
    pub(crate) fn view_pane_box(&self, view: View) -> Option<PaneBox> {
        if !self.layout_active() {
            return None;
        }
        let pane = self.layout.pane_of(self.view_panel_kind(view))?;
        self.pane_box(pane)
    }

    /// The box a page that fills the content area lays out against.
    pub(crate) fn full_content_box(&self) -> PaneBox {
        PaneBox {
            width: self.content_pane_width(),
            height: self.window.height,
        }
    }

    /// The box `view`'s page lays out against, panes or not.
    pub(crate) fn view_box(&self, view: View) -> PaneBox {
        self.view_pane_box(view)
            .unwrap_or_else(|| self.full_content_box())
    }

    /// Whether `view`'s page is drawn right now: in a pane of the grid, or as
    /// the one view filling the content area. Theater Mode covers both and is
    /// the caller's to check, as it was with `current_view == view`.
    pub(crate) fn view_on_screen(&self, view: View) -> bool {
        if self.layout_active() {
            self.layout.main_view == view || self.layout.is_pinned(view)
        } else {
            self.current_view == view
        }
    }

    /// Every view drawn right now (see [`Self::view_on_screen`]).
    pub(crate) fn views_on_screen(&self) -> Vec<View> {
        if self.layout_active() {
            let mut views = vec![self.layout.main_view];
            views.extend(self.layout.pinned_views());
            views
        } else {
            vec![self.current_view]
        }
    }

    /// Whether a pane of the grid draws `kind` right now.
    pub(crate) fn panel_on_screen(&self, kind: PanelKind) -> bool {
        self.layout_active() && self.layout.has(kind)
    }

    /// Whether the Now Playing panel is drawn right now.
    pub(crate) fn now_playing_panel_on_screen(&self) -> bool {
        self.panel_on_screen(PanelKind::NowPlaying)
    }

    /// Whether a panel shows the playing cover in a pane of its own (Now
    /// Playing, or Cover). The queue's artwork panel is that cover beside the
    /// queue's list, so with one of them on screen the queue draws none.
    pub(crate) fn playing_cover_panel_on_screen(&self) -> bool {
        self.now_playing_panel_on_screen() || self.panel_on_screen(PanelKind::Cover)
    }

    /// Whether a panel on screen needs the playing cover at full size: the
    /// two that show it, and Lyrics, whose backdrop is that cover frosted.
    /// Without the Queue view's centred-row prefetch nothing else loads it.
    pub(crate) fn playing_art_panel_on_screen(&self) -> bool {
        self.playing_cover_panel_on_screen() || self.panel_on_screen(PanelKind::Lyrics)
    }

    /// The panels showing the playing song that are drawn right now.
    fn playing_panels_on_screen(&self) -> Vec<PanelKind> {
        if !self.layout_active() {
            return Vec::new();
        }
        PLAYING_PANELS
            .into_iter()
            .filter(|kind| self.layout.has(*kind))
            .collect()
    }

    /// Whether the queue's page draws its artwork panel under the layout:
    /// it is on screen and no panel shows the playing cover in its place.
    fn queue_artwork_on_screen(&self) -> bool {
        self.view_on_screen(View::Queue) && !self.playing_cover_panel_on_screen()
    }

    /// The one panel that draws the over-cover visualizer while the pane
    /// grid is up: the Visualizer panel, else Now Playing, else the queue's
    /// artwork panel, else the Radios view (every place that slot renders,
    /// in that order). `None` while one view fills the content area, or
    /// with none of them in a pane.
    fn over_cover_host(&self) -> Option<OverCoverHost> {
        // Theater Mode draws its own panel alone, over the panes.
        if self.theater.active || !self.layout_active() {
            return None;
        }
        if self.layout.has(PanelKind::Visualizer) {
            Some(OverCoverHost::Visualizer)
        } else if self.layout.has(PanelKind::NowPlaying) {
            Some(OverCoverHost::NowPlaying)
        } else if self.queue_artwork_on_screen() {
            Some(OverCoverHost::Queue)
        } else if self.view_on_screen(View::Radios) {
            Some(OverCoverHost::Radios)
        } else {
            None
        }
    }

    /// Whether the Visualizer panel has the visualizer: it is on screen and
    /// Theater Mode is not covering it. The panel takes whatever mode is
    /// active, a Bars or Lines placed in the bottom band included (a pane
    /// made for the visualizer is where it goes), at the pane's full height.
    pub(crate) fn visualizer_panel_hosts(&self) -> bool {
        self.over_cover_host() == Some(OverCoverHost::Visualizer)
    }

    /// The one panel that draws the lyrics while the pane grid is up: the
    /// Lyrics panel, else Now Playing, else the queue's artwork panel. The
    /// sheet's scroll and sweep are one state, so it draws in one place.
    /// `None` while one view fills the content area or in Theater Mode.
    fn lyrics_host(&self) -> Option<LyricsHost> {
        if self.theater.active || !self.layout_active() {
            return None;
        }
        if self.layout.has(PanelKind::Lyrics) {
            Some(LyricsHost::Lyrics)
        } else if self.layout.has(PanelKind::NowPlaying) {
            Some(LyricsHost::NowPlaying)
        } else if self.queue_artwork_on_screen() {
            Some(LyricsHost::Queue)
        } else {
            None
        }
    }

    /// Whether the lyrics draw on the surface the over-cover visualizer
    /// draws on. Always in Theater Mode and without panes (one panel draws
    /// both); with panes up only where one panel hosts both. MilkDrop
    /// replaces the cover it draws over, which costs the lyrics their
    /// frosted backdrop only where the two share a surface.
    pub(crate) fn lyrics_share_the_visualizer(&self) -> bool {
        if self.theater.active || !self.layout_active() {
            return true;
        }
        matches!(
            (self.lyrics_host(), self.over_cover_host()),
            (
                Some(LyricsHost::NowPlaying),
                Some(OverCoverHost::NowPlaying)
            ) | (Some(LyricsHost::Queue), Some(OverCoverHost::Queue))
        )
    }

    /// Whether `panel` leaves the lyrics to another panel on screen
    /// ([`Self::lyrics_host`]). Never without panes.
    pub(crate) fn lyrics_yields(&self, panel: LyricsHost) -> bool {
        self.lyrics_host().is_some_and(|host| host != panel)
    }

    /// Whether `panel` leaves the over-cover visualizer to another panel on
    /// screen ([`Self::over_cover_host`]). Never without panes, where only
    /// one of them is drawn at a time.
    pub(crate) fn over_cover_yields(&self, panel: OverCoverHost) -> bool {
        self.over_cover_host().is_some_and(|host| host != panel)
    }

    /// The window y of the bottom edge of the pane that draws the over-cover
    /// visualizer ([`Self::over_cover_host`]). `None` while one view fills
    /// the content area.
    pub(crate) fn over_cover_pane_floor(&self) -> Option<f32> {
        let host = match self.over_cover_host()? {
            OverCoverHost::Visualizer => PanelKind::Visualizer,
            OverCoverHost::NowPlaying => PanelKind::NowPlaying,
            OverCoverHost::Queue => self.view_panel_kind(View::Queue),
            OverCoverHost::Radios => self.view_panel_kind(View::Radios),
        };
        let pane = self.layout.pane_of(host)?;
        let regions = self.layout.regions(self.layout_grid_size());
        let region = regions.get(&pane)?;
        let banner = if self.layout.editing {
            EDIT_BANNER_HEIGHT
        } else {
            0.0
        };
        Some(top_chrome_height() + banner + region.y + region.height)
    }

    /// Bring `layout.main_view` in step after `current_view` or the panes
    /// changed: a view that is not pinned (and renders in a pane at all)
    /// shows in the main pane, and the main pane never keeps a pinned one.
    pub(crate) fn sync_main_view(&mut self) {
        let wanted = if pane_view_of(self.current_view).is_some()
            && !self.layout.is_pinned(self.current_view)
        {
            self.current_view
        } else {
            self.layout.main_view
        };
        self.layout.main_view = self.layout.main_view_for(wanted);
    }

    // =========================================================================
    // Focus
    // =========================================================================

    /// The view a pane shows; `None` for a pane that shows no view.
    fn pane_view(&self, pane: Pane) -> Option<View> {
        match self.layout.grid.get(pane)? {
            PanelKind::Main => Some(self.layout.main_view),
            PanelKind::View(pane_view) => Some(view_of(*pane_view)),
            PanelKind::NowPlaying
            | PanelKind::Cover
            | PanelKind::Visualizer
            | PanelKind::Lyrics
            | PanelKind::Empty => None,
        }
    }

    /// The pane the keyboard steers: the one showing `current_view`. `None`
    /// while the pane grid is down.
    pub(crate) fn focused_pane(&self) -> Option<Pane> {
        if !self.layout_active() {
            return None;
        }
        self.layout.pane_of(self.view_panel_kind(self.current_view))
    }

    /// Hand the keyboard to `view`, which is on screen in a pane. Nothing
    /// leaves the screen, so none of a view switch's unmount work runs.
    fn focus_view(&mut self, view: View) {
        if self.current_view != view {
            debug!(" [LAYOUT] focus {:?} -> {view:?}", self.current_view);
            self.current_view = view;
            self.nav_focus = None;
        }
    }

    fn handle_pane_clicked(&mut self, pane: Pane) -> Task<Message> {
        if let Some(view) = self.pane_view(pane) {
            self.focus_view(view);
        }
        Task::none()
    }

    /// Move the keyboard to the nearest pane showing a view in `direction`,
    /// stepping over panes that show none (Now Playing, an empty pane).
    fn handle_focus_neighbour(&mut self, direction: Direction) -> Task<Message> {
        // Theater Mode hides the panes: the keyboard does not move unseen.
        if self.theater.active {
            return Task::none();
        }
        let Some(mut pane) = self.focused_pane() else {
            return Task::none();
        };
        // A layout holds at most `MAX_PANES`, so the walk ends.
        for _ in 0..MAX_PANES {
            let Some(next) = self.layout.grid.adjacent(pane, direction) else {
                return Task::none();
            };
            if let Some(view) = self.pane_view(next) {
                self.focus_view(view);
                return Task::none();
            }
            pane = next;
        }
        Task::none()
    }

    // =========================================================================
    // Editing
    // =========================================================================

    pub(crate) fn handle_layout(&mut self, msg: LayoutMessage) -> Task<Message> {
        match msg {
            LayoutMessage::PaneClicked(pane) => self.handle_pane_clicked(pane),
            LayoutMessage::FocusNeighbour(direction) => self.handle_focus_neighbour(direction),
            LayoutMessage::Resized(event) => {
                self.layout.grid.resize(event.split, event.ratio);
                self.layout.resize_generation = self.layout.resize_generation.wrapping_add(1);
                let generation = self.layout.resize_generation;
                Task::perform(
                    async move {
                        tokio::time::sleep(RESIZE_SETTLE).await;
                        generation
                    },
                    |generation| Message::Layout(LayoutMessage::ResizeSettled(generation)),
                )
            }
            LayoutMessage::ResizeSettled(generation) => {
                if generation != self.layout.resize_generation {
                    return Task::none();
                }
                self.persist_pane_layout();
                self.prefetch_on_screen_artwork()
            }
            LayoutMessage::Dragged(event) => match event {
                pane_grid::DragEvent::Picked { pane } => {
                    self.layout.dragging = Some(pane);
                    Task::none()
                }
                pane_grid::DragEvent::Dropped { pane, target } => {
                    self.layout.dragging = None;
                    let before = self.on_screen();
                    self.layout.grid.drop(pane, target);
                    self.pane_layout_changed(&before)
                }
                pane_grid::DragEvent::Canceled { .. } => {
                    self.layout.dragging = None;
                    Task::none()
                }
            },
            LayoutMessage::Split(pane, axis) => {
                if self.layout.grid.len() >= MAX_PANES {
                    self.toast_warn(format!("A layout holds at most {MAX_PANES} panes"));
                    return Task::none();
                }
                let before = self.on_screen();
                let axis = match axis {
                    SplitAxis::Row => Axis::Vertical,
                    SplitAxis::Column => Axis::Horizontal,
                };
                if self
                    .layout
                    .grid
                    .split(axis, pane, PanelKind::Empty)
                    .is_none()
                {
                    return Task::none();
                }
                self.pane_layout_changed(&before)
            }
            LayoutMessage::Close(pane) => {
                let Some(kind) = self.layout.grid.get(pane).copied() else {
                    return Task::none();
                };
                if kind == PanelKind::Main {
                    self.toast_warn("The main view stays in every layout");
                    return Task::none();
                }
                let before = self.on_screen();
                self.release_focus_from(kind);
                if self.layout.grid.close(pane).is_none() {
                    return Task::none();
                }
                self.pane_layout_changed(&before)
            }
            LayoutMessage::SetPanel(pane, kind) => {
                let Some(current) = self.layout.grid.get(pane).copied() else {
                    return Task::none();
                };
                if current == kind {
                    return Task::none();
                }
                if let Err(reason) = self.layout.layout().can_place(kind, current) {
                    self.toast_warn(reason.to_string());
                    return Task::none();
                }
                let before = self.on_screen();
                self.release_focus_from(current);
                if let Some(slot) = self.layout.grid.get_mut(pane) {
                    *slot = kind;
                }
                self.pane_layout_changed(&before)
            }
            LayoutMessage::ApplyPreset(key) => match PaneLayout::from_preset_or_spec(key) {
                Ok(layout) => self.apply_pane_layout(&layout),
                Err(error) => {
                    warn!(" [LAYOUT] preset {key:?} did not parse: {error}");
                    Task::none()
                }
            },
            LayoutMessage::ToggleEdit => self.handle_toggle_layout_editor(),
        }
    }

    /// The keyboard leaves a panel that is about to go: focus on a pinned
    /// view falls back to the main pane's view.
    fn release_focus_from(&mut self, kind: PanelKind) {
        if let PanelKind::View(pane_view) = kind
            && self.current_view == view_of(pane_view)
        {
            self.current_view = self.layout.main_view;
        }
    }

    /// Open the layout editor (the Settings row). Already open behind
    /// Settings, it only needs Settings out of the way.
    pub(crate) fn open_layout_editor(&mut self) -> Task<Message> {
        if self.layout.editing && self.current_view == View::Settings {
            return self.handle_close_settings();
        }
        if self.layout.editing {
            return Task::none();
        }
        self.handle_toggle_layout_editor()
    }

    /// Open or close the layout editor. Settings closes first (the panes are
    /// behind it); the playlist editor keeps the content area to itself.
    pub(crate) fn handle_toggle_layout_editor(&mut self) -> Task<Message> {
        if self.layout.editing {
            self.layout.editing = false;
            self.layout.dragging = None;
            self.open_menu = None;
            self.persist_pane_layout();
            return self.prefetch_on_screen_artwork();
        }
        if self.screen != crate::Screen::Home {
            return Task::none();
        }
        let leave_settings = if self.current_view == View::Settings {
            self.handle_close_settings()
        } else {
            Task::none()
        };
        // Checked after Settings closed: Settings opened over the playlist
        // editor goes back to it, and the layout editor would open unseen
        // behind it.
        if self.current_view == View::PlaylistEditor {
            self.toast_info("Finish editing the playlist to change the layout");
            return leave_settings;
        }
        // A split view zoomed over the panes would hide the editor.
        if self.split_zoomed() {
            self.close_browsing_panel();
        }
        self.layout.editing = true;
        self.open_menu = None;
        if !self.layout_fits() {
            // The banner would leave the panes under their minimum size.
            self.layout.editing = false;
            self.toast_warn("The window is too small to edit the layout");
        }
        leave_settings
    }

    /// Replace the panes with `layout`, save it, and bring the views it put
    /// on screen up to date.
    pub(crate) fn apply_pane_layout(&mut self, layout: &PaneLayout) -> Task<Message> {
        let before = self.on_screen();
        self.layout.set_layout(layout);
        self.pane_layout_changed(&before)
    }

    /// The panes changed shape or content: settle everything that depended
    /// on the old ones, load what the change put on screen, and save.
    /// `before` is [`Self::on_screen`] from before the change.
    fn pane_layout_changed(&mut self, before: &OnScreen) -> Task<Message> {
        // Anchored menus point at the old geometry, and a pane that moved in
        // the tree is rebuilt, so its header's hover and dropdown flags can't
        // be cleared by the widgets that set them (as on a view switch).
        self.open_menu = None;
        self.clear_all_toolbar_reveal_locks();
        self.clear_stranded_within_list_drag();
        // A drag between panes was aimed at the old ones.
        self.cancel_cross_pane_drag();
        self.sync_main_view();
        // A pane that closed takes its list off screen like a view switch.
        self.stop_work_on_hidden_lists();
        self.resync_slot_counts();
        self.persist_pane_layout();

        let mut tasks = vec![self.reconcile_browsing_tab()];
        // The views that stayed changed size: their rows need artwork.
        for view in self.views_on_screen() {
            if before.views.contains(&view) {
                tasks.push(self.prefetch_view_artwork(view));
            }
        }
        tasks.push(self.came_on_screen_task(before, None));
        Task::batch(tasks)
    }

    /// What is on screen now, to compare against after a change
    /// ([`Self::came_on_screen_task`]).
    pub(crate) fn on_screen(&self) -> OnScreen {
        OnScreen {
            views: self.views_on_screen(),
            playing_panels: self.playing_panels_on_screen(),
        }
    }

    /// Bring up to date whatever came on screen since `before`: each view
    /// runs what a switch to it runs ([`Self::view_entered_task`]), and a
    /// panel showing the playing song (Now Playing, Cover, Visualizer,
    /// Lyrics) asks for the playing cover at full size and the playing
    /// song's lyrics (which otherwise only the Queue view and Theater Mode
    /// ask for). Panes come on screen by more routes than an edit of the
    /// layout: Settings closing over them, the window growing back to their
    /// size, a session starting with a saved layout. `skip` names a view the
    /// caller enters itself.
    pub(crate) fn came_on_screen_task(
        &mut self,
        before: &OnScreen,
        skip: Option<View>,
    ) -> Task<Message> {
        let mut tasks = Vec::new();
        for view in self.views_on_screen() {
            if !before.views.contains(&view) && Some(view) != skip {
                tasks.push(self.view_entered_task(view));
            }
        }
        let appeared = self
            .playing_panels_on_screen()
            .into_iter()
            .any(|kind| !before.playing_panels.contains(&kind));
        if appeared {
            if self.playing_art_panel_on_screen() {
                tasks.extend(self.theater_large_art_task());
            }
            tasks.push(self.lyrics_kick_if_unresolved());
        }
        Task::batch(tasks)
    }

    /// Save the panes as `settings.pane_layout`, unless that is what the
    /// store holds (`LayoutState::saved_spec`; `settings.pane_layout` itself
    /// is replaced by every settings load, a stale one included).
    fn persist_pane_layout(&mut self) {
        let spec = self.layout.layout().to_setting();
        if self.layout.saved_spec == spec {
            return;
        }
        debug!(" [LAYOUT] saving {spec:?}");
        let replaced = std::mem::replace(&mut self.layout.saved_spec, spec.clone());
        self.layout.superseded = Some((replaced, std::time::Instant::now()));
        self.settings.pane_layout.clone_from(&spec);
        self.shell_spawn("persist_pane_layout", move |shell| async move {
            shell.settings().set_pane_layout(spec).await
        });
    }

    /// A settings load arrived carrying `spec` (a launch, a config.toml hot
    /// reload). Rebuild the panes only when the value is news
    /// ([`Self::rebuild_panes_if_news`]). A spec that can't be read keeps the
    /// panes as they are.
    ///
    /// `before` is [`Self::on_screen`] from the top of the settings load,
    /// ahead of everything else it applied: the same load can change the
    /// size of the content area under the panes (the nav layout, the strip,
    /// rounded corners), which can uncover them (`layout_fits`).
    ///
    /// `session_start` marks the load that follows a login: the library was
    /// just emptied, so every pane's view counts as coming on screen and
    /// loads, whether or not the layout itself is news.
    pub(crate) fn pane_layout_setting_loaded(
        &mut self,
        spec: &str,
        session_start: bool,
        before: OnScreen,
    ) -> Task<Message> {
        let before = if session_start {
            // Only the start view is loaded by its own path.
            OnScreen {
                views: vec![self.current_view],
                playing_panels: Vec::new(),
            }
        } else {
            before
        };
        let rebuilt = self.rebuild_panes_if_news(spec);
        // A session that starts on the default layout has no pane to load.
        if rebuilt || (session_start && !self.layout.is_single()) {
            return self.pane_layout_changed(&before);
        }
        // The panes are the panes they were. What the rest of the load
        // uncovered still loads, and panes it resized fetch their artwork.
        let uncovered = self.came_on_screen_task(&before, None);
        if self.layout_active() {
            Task::batch([uncovered, self.prefetch_on_screen_artwork()])
        } else {
            uncovered
        }
    }

    /// Whether the browsing panel is on a tab it may not show
    /// ([`Self::browsing_tab_allowed`]).
    fn browsing_tab_out_of_place(&self) -> bool {
        self.browsing_panel
            .as_ref()
            .is_some_and(|panel| !self.browsing_tab_allowed(panel.active_view))
    }

    /// Hold what must be true of the panes after every message, whatever
    /// route changed what is on screen (the root `update` calls this, like
    /// `resync_slot_counts`):
    /// - the browsing panel shows no view that has a pane of its own. The
    ///   panes can come back under a tab picked while they were off screen
    ///   (a window grown back to their size, a zoomed split view closing),
    ///   and a page drawn twice shares one state and one search-input id;
    /// - no pane stays "carried" once the grid that would see its drop is no
    ///   longer drawn (Settings, Theater Mode, a small window, a logout).
    pub(crate) fn settle_pane_layout(&mut self) -> Option<Task<Message>> {
        if self.layout.dragging.is_some()
            && !(self.layout.editing
                && self.screen == crate::Screen::Home
                && !self.theater.active
                && self.layout_active())
        {
            self.layout.dragging = None;
        }
        self.browsing_tab_out_of_place()
            .then(|| self.reconcile_browsing_tab())
    }

    /// Rebuild the panes from a loaded `pane_layout` value when it is news
    /// (not what the store was known to hold, and not the value a save from
    /// here replaced moments ago) and differs from the panes. Returns
    /// whether it did.
    fn rebuild_panes_if_news(&mut self, spec: &str) -> bool {
        if spec == self.layout.saved_spec {
            return false;
        }
        if let Some((replaced, at)) = &self.layout.superseded
            && spec == replaced
            && at.elapsed() < STALE_LOAD_WINDOW
        {
            debug!(" [LAYOUT] a load older than the last save carried {spec:?}; ignored");
            return false;
        }
        self.layout.saved_spec = spec.to_string();
        self.layout.superseded = None;
        if spec == self.layout.layout().to_setting() {
            return false;
        }
        match PaneLayout::parse(spec) {
            Ok(layout) => {
                debug!(" [LAYOUT] loaded {spec:?}");
                self.layout.set_layout(&layout);
                // Loaded, not made here: the setting already holds it.
                self.settings.pane_layout = self.layout.layout().to_setting();
                true
            }
            Err(error) => {
                warn!(" [LAYOUT] pane_layout {spec:?} can't be read: {error}");
                self.toast_warn(format!("The saved layout can't be read: {error}"));
                false
            }
        }
    }

    /// The layout as the `layout` CLI verb reports it: the spec, the editor's
    /// state, the focused and main views, and every pane's panel and
    /// rectangle in window coordinates (empty while one view fills the
    /// content area).
    pub(crate) fn pane_layout_json(&self) -> serde_json::Value {
        let active = self.layout_active();
        let panes: Vec<serde_json::Value> = if active {
            let banner = if self.layout.editing {
                EDIT_BANNER_HEIGHT
            } else {
                0.0
            };
            let origin_x = self.side_nav_inset();
            let origin_y = top_chrome_height() + banner;
            let focused = self.focused_pane();
            self.layout
                .regions(self.layout_grid_size())
                .into_iter()
                .map(|(pane, region)| {
                    let kind = self
                        .layout
                        .grid
                        .get(pane)
                        .copied()
                        .unwrap_or(PanelKind::Empty);
                    serde_json::json!({
                        "panel": kind.key(),
                        "view": self.pane_view(pane).map(|view| format!("{view:?}")),
                        "focused": focused == Some(pane),
                        "x": origin_x + region.x,
                        "y": origin_y + region.y,
                        "width": region.width,
                        "height": region.height,
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        serde_json::json!({
            "layout": self.layout.layout().to_spec(),
            "editing": self.layout.editing,
            "active": active,
            "focus": format!("{:?}", self.current_view),
            "main": format!("{:?}", self.layout.main_view),
            "panes": panes,
        })
    }
}
