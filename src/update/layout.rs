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
    state::{EDIT_BANNER_HEIGHT, PANE_MIN_SIZE, PANE_TITLE_HEIGHT, PaneBox, pane_view_of, view_of},
    widgets::{player_bar::player_bar_height, slot_list::top_chrome_height},
};

/// What was on screen at one moment: the views drawn and whether the Now
/// Playing panel was. Taken before a change so the change can load what it
/// brought on screen ([`Nokkvi::came_on_screen_task`]).
#[derive(Debug, Clone)]
pub(crate) struct OnScreen {
    pub views: Vec<View>,
    pub now_playing: bool,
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
        let pinned = PanelKind::View(nokkvi_data::types::pane_layout::PaneView::Queue);
        let host = if self.layout.has(pinned) {
            pinned
        } else {
            PanelKind::Main
        };
        let pane = self.layout.pane_of(host)?;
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

    /// The pane `view`'s page renders in while the pane grid is up: its own
    /// pane when it is pinned, else the main pane (where it shows, or would
    /// after a switch to it). `None` while one view fills the content area.
    pub(crate) fn view_pane_box(&self, view: View) -> Option<PaneBox> {
        if !self.layout_active() {
            return None;
        }
        let pinned = pane_view_of(view)
            .map(PanelKind::View)
            .filter(|kind| self.layout.has(*kind));
        let pane = self.layout.pane_of(pinned.unwrap_or(PanelKind::Main))?;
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

    /// Whether the Now Playing panel is drawn right now.
    pub(crate) fn now_playing_panel_on_screen(&self) -> bool {
        self.layout_active() && self.layout.has(PanelKind::NowPlaying)
    }

    /// The window y of the bottom edge of the pane that draws the over-cover
    /// visualizer: the Now Playing panel's, else the queue's, else the
    /// Radios view's (the three places that slot renders). `None` while one
    /// view fills the content area.
    pub(crate) fn over_cover_pane_floor(&self) -> Option<f32> {
        if !self.layout_active() {
            return None;
        }
        let host = if self.layout.has(PanelKind::NowPlaying) {
            PanelKind::NowPlaying
        } else {
            let view = [View::Queue, View::Radios]
                .into_iter()
                .find(|view| self.view_on_screen(*view))?;
            pane_view_of(view)
                .map(PanelKind::View)
                .filter(|kind| self.layout.has(*kind))
                .unwrap_or(PanelKind::Main)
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
            PanelKind::NowPlaying | PanelKind::Empty => None,
        }
    }

    /// The pane the keyboard steers: the one showing `current_view`. `None`
    /// while the pane grid is down.
    pub(crate) fn focused_pane(&self) -> Option<Pane> {
        if !self.layout_active() {
            return None;
        }
        let kind = match pane_view_of(self.current_view) {
            Some(pane_view) if self.layout.has(PanelKind::View(pane_view)) => {
                PanelKind::View(pane_view)
            }
            _ => PanelKind::Main,
        };
        self.layout.pane_of(kind)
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
        if self.current_view == View::PlaylistEditor {
            self.toast_info("Finish editing the playlist to change the layout");
            return Task::none();
        }
        let leave_settings = if self.current_view == View::Settings {
            self.handle_close_settings()
        } else {
            Task::none()
        };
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
        self.sync_main_view();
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
            now_playing: self.now_playing_panel_on_screen(),
        }
    }

    /// Bring up to date whatever came on screen since `before`: each view
    /// runs what a switch to it runs ([`Self::view_entered_task`]), and a
    /// Now Playing panel asks for the playing cover at full size and the
    /// playing song's lyrics (which otherwise only the Queue view and Theater
    /// Mode ask for). Panes come on screen by more routes than an edit of the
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
        if self.now_playing_panel_on_screen() && !before.now_playing {
            tasks.extend(self.theater_large_art_task());
            tasks.push(self.lyrics_kick_if_unresolved());
        }
        Task::batch(tasks)
    }

    /// Save the panes as `settings.pane_layout`, unless that is what it holds.
    fn persist_pane_layout(&mut self) {
        let spec = self.layout.layout().to_setting();
        if self.settings.pane_layout == spec {
            return;
        }
        debug!(" [LAYOUT] saving {spec:?}");
        self.settings.pane_layout.clone_from(&spec);
        self.shell_spawn("persist_pane_layout", move |shell| async move {
            shell.settings().set_pane_layout(spec).await
        });
    }

    /// A settings load arrived carrying `spec` (a launch, a config.toml hot
    /// reload). Rebuild the panes only when the value is news: the same value
    /// as the last load's may be older than what the editor made since. A
    /// spec that can't be read keeps the panes as they are.
    ///
    /// `session_start` marks the load that follows a login: the library was
    /// just emptied, so every pane's view counts as coming on screen and
    /// loads, whether or not the layout itself is news.
    pub(crate) fn pane_layout_setting_loaded(
        &mut self,
        spec: &str,
        session_start: bool,
    ) -> Task<Message> {
        let before = if session_start {
            // Only the start view is loaded by its own path.
            OnScreen {
                views: vec![self.current_view],
                now_playing: false,
            }
        } else {
            self.on_screen()
        };
        let rebuilt = self.rebuild_panes_if_news(spec);
        // A session that starts on the default layout has no pane to load.
        if rebuilt || (session_start && !self.layout.is_single()) {
            self.pane_layout_changed(&before)
        } else {
            Task::none()
        }
    }

    /// Rebuild the panes from a loaded `pane_layout` value when it differs
    /// from the last load's and from the panes. Returns whether it did.
    fn rebuild_panes_if_news(&mut self, spec: &str) -> bool {
        if spec == self.layout.settings_spec {
            return false;
        }
        self.layout.settings_spec = spec.to_string();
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
