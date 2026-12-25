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
    Point, Rectangle, Size, Task,
    widget::pane_grid::{self, Axis, Direction, Pane},
};
use nokkvi_data::types::{
    hotkey_config::HotkeyAction,
    pane_layout::{
        Chrome, ChromeDock, ChromeEdge, FixedSide, LayoutRules, MAX_PANES, PaneLayout, PaneView,
        PanelKind, PanelLayers, PlayingLayer, SIDE_NAV_KEY, SavedLayout, SavedLayouts, SideDock,
        SideEdge, SplitAxis,
    },
    player_settings::{NavLayout, PlayerKeys, VisualizationMode},
};
use tracing::{debug, warn};

use crate::{
    Nokkvi, View,
    app_message::{LayoutMessage, Message},
    state::{
        AUTO_LAYOUT_SETTLE, ArtSubject, Carried, EDIT_BANNER_HEIGHT, FOCUS_RING_LINGER, OnScreen,
        PANE_BODY_MIN, PANE_GRID_MIN, PANE_MIN_SIZE, PANE_SPACING, PANE_TITLE_HEIGHT, PaneBox,
        STALE_LOAD_WINDOW, ScreenChange, TAB_STRIP_HEIGHT, WINDOW_EDGE_DROP_ZONE, pane_view_of,
        view_of,
    },
    theme,
    views::BrowsingView,
    widgets::{
        pane_lines::{PANE_LINE, PANE_LINE_INSET},
        side_nav_bar::side_nav_total_width,
        slot_list::top_chrome_height,
        track_info_strip::{STRIP_HEIGHT, STRIP_HEIGHT_WITH_SEPARATOR},
    },
};

/// The panels that show the playing song, whole or one layer of it.
const PLAYING_PANELS: [PanelKind; 3] = [
    PanelKind::NowPlaying,
    PanelKind::Visualizer,
    PanelKind::Lyrics,
];

/// Whether a hotkey acts on the focused list: its rows, its search box, its
/// sort. With the panes up and no pane showing the focused view
/// ([`Nokkvi::keyboard_has_list`]) such a key does nothing, as it only leaves
/// in Theater Mode, whose table this reads so a new action is sorted once.
/// Transport, modes, the view switches and whatever opens a modal or the
/// layout editor still work.
pub(crate) fn needs_a_drawn_list(action: HotkeyAction) -> bool {
    use crate::update::theater::{TheaterKeyPolicy, theater_key_policy};
    match theater_key_policy(action) {
        TheaterKeyPolicy::ExitOnly => true,
        // These leave Theater Mode and then run against the view it hid;
        // here there is no view to run against.
        TheaterKeyPolicy::ExitThenPerform => matches!(
            action,
            HotkeyAction::FocusSearch
                | HotkeyAction::CenterOnPlaying
                | HotkeyAction::Roulette
                | HotkeyAction::RefreshView
        ),
        TheaterKeyPolicy::Passthrough => false,
    }
}

/// A surface that draws the playing song outside a view's own artwork panel:
/// Theater Mode, and the pane layout's panels. Now Playing stacks the
/// cover, the visualizer and the lyrics (each layer that has a panel of
/// its own draws there instead); Visualizer and Lyrics draw one layer each
/// ([`Nokkvi::playing_panel`]). The Browsing Art pane is one
/// while it shows the playing song ([`ArtSubject::Playing`]): it then
/// stacks the three like Now Playing, after it in every host's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlayingSurface {
    Theater,
    NowPlaying,
    Visualizer,
    Lyrics,
    Artwork,
}

impl PlayingSurface {
    /// The surface a pane-layout panel draws; `None` for a panel that does
    /// not show the playing song.
    pub(crate) const fn of_panel(kind: PanelKind) -> Option<Self> {
        match kind {
            PanelKind::NowPlaying => Some(Self::NowPlaying),
            PanelKind::Visualizer => Some(Self::Visualizer),
            PanelKind::Lyrics => Some(Self::Lyrics),
            PanelKind::Artwork => Some(Self::Artwork),
            PanelKind::Main
            | PanelKind::View(_)
            | PanelKind::TrackInfo
            | PanelKind::MetadataStrip
            | PanelKind::SeekBar
            | PanelKind::PlayerBar
            | PanelKind::NowPlayingCard
            | PanelKind::Navigation
            | PanelKind::Empty => None,
        }
    }

    /// The pane-layout panel this surface is; `None` for Theater Mode.
    pub(crate) const fn panel(self) -> Option<PanelKind> {
        match self {
            Self::Theater => None,
            Self::NowPlaying => Some(PanelKind::NowPlaying),
            Self::Visualizer => Some(PanelKind::Visualizer),
            Self::Lyrics => Some(PanelKind::Lyrics),
            Self::Artwork => Some(PanelKind::Artwork),
        }
    }

    /// Whether the surface ever shows the cover as a picture (the Lyrics
    /// panel's frosted backdrop aside).
    pub(crate) const fn shows_cover(self) -> bool {
        matches!(self, Self::Theater | Self::NowPlaying | Self::Artwork)
    }

    /// Whether the pane reveals Theater Mode's expand icon under the
    /// cursor, as the Queue's own cover does: the panes that stand for that
    /// cover (Now Playing, Browsing Art on the playing song). Theater Mode
    /// has its exit icon on the bar; the Visualizer and Lyrics panes keep
    /// the menu row alone.
    pub(crate) const fn reveals_theater_corner(self) -> bool {
        matches!(self, Self::NowPlaying | Self::Artwork)
    }
}

/// What the Track Info panel shows: the playing song as three lines (for a
/// station: its name, then the title and artist it announces), and the
/// stream's format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TrackInfoLines {
    pub first: String,
    pub second: String,
    pub third: String,
    /// "FLAC 44.1kHz · 1411kbps"; `None` when the format is not known.
    pub format: Option<String>,
    pub is_radio: bool,
}

/// A panel that can draw the playing song's lyrics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LyricsHost {
    /// The Lyrics panel.
    Lyrics,
    NowPlaying,
    /// The Browsing Art pane, while it shows the playing song.
    Artwork,
    /// The queue's artwork panel.
    Queue,
}

/// A panel that can draw the over-cover visualizer (and MilkDrop).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OverCoverHost {
    /// The Visualizer panel, which draws nothing else.
    Visualizer,
    NowPlaying,
    /// The Browsing Art pane, while it shows the playing song.
    Artwork,
    Queue,
    /// The Radios view's artwork panel, in its own column or in the Browsing Art
    /// pane while that follows Radios.
    Radios,
}

/// Where a bar is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChromePlace {
    /// Along the window's top or bottom edge, across the content column.
    Window(ChromeEdge),
    /// On the top or bottom edge of a pane of the grid, across that pane.
    Pane(Pane, ChromeEdge),
    /// As a pane's own panel (`PanelKind::is_player_bar`): the bar fills the
    /// pane's width, centred in its height.
    Panel(Pane),
}

const fn side_name(edge: SideEdge) -> &'static str {
    match edge {
        SideEdge::Left => "left",
        SideEdge::Right => "right",
    }
}

impl ChromePlace {
    /// The edge the bar sits on. A bar that is a pane's panel counts as on
    /// a bottom edge: what rides on the player bar rides over it there.
    pub(crate) const fn edge(self) -> ChromeEdge {
        match self {
            Self::Window(edge) | Self::Pane(_, edge) => edge,
            Self::Panel(_) => ChromeEdge::Bottom,
        }
    }
}

/// Where the sidebar is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SideNavPlace {
    /// Along the window's left or right edge, the window's full height.
    Window(SideEdge),
    /// On the left or right edge of a pane of the grid, that pane's height.
    Pane(Pane, SideEdge),
}

/// The least height of a Track Info pane: its three lines and the format
/// at their smallest.
pub(crate) const TRACK_INFO_MIN_HEIGHT: f32 = 72.0;

/// The least a Seek Bar pane is tall: one row of the Metadata Strip, so the
/// two can be the same thin band. The bar is then as tall as the mini
/// player's scrub, which every Seekbar Style draws at.
pub(crate) const SEEK_PANE_MIN_HEIGHT: f32 = STRIP_HEIGHT;
/// The width a list keeps beside a pane kept square, and the height one
/// keeps above or below it: with less left for it the square pane steps
/// aside (`Nokkvi::square_side_hides`). Lower than the views' own artwork
/// column asks of a whole window: a pane layout's lists are narrower.
pub(crate) const SQUARE_LIST_MIN_WIDTH: f32 = 400.0;
pub(crate) const SQUARE_LIST_MIN_HEIGHT: f32 = 240.0;

/// What the pane grid is measured with, besides its tree.
#[derive(Debug, Clone, Copy)]
struct Measure {
    /// With the layout editor's chrome (its banner, the title bar on every
    /// pane, the handle on each bar).
    editor: bool,
    /// The height a docked player takes (`Nokkvi::grid_player_height`),
    /// handed in and never asked for: what the player is drawn as can depend
    /// on whether the panes have room beside it.
    player: f32,
    /// The least width a docked player is drawn in, which the pane it is
    /// docked on keeps.
    player_width: f32,
    /// The least height of the card in a Now Playing Card pane
    /// (`Nokkvi::card_least_height`), handed in like `player`.
    card: f32,
}

/// The least height of a side that is as high as its Now Playing Card pane,
/// with the tall card in it (`Nokkvi::least_with_a_tall_card`).
#[derive(Debug, Clone, Copy)]
struct TallCardLeast {
    /// As the side was asked for: the layout editor's title bar is no part
    /// of the height a user gave it.
    asked: f32,
    /// As it is drawn now, that title bar counted while the editor is open.
    drawn: f32,
}

/// What a fit of the panes comes to: each split's ratio, and the panes a
/// square lock leaves no room for.
#[derive(Default)]
struct Fit {
    ratios: Vec<(pane_grid::Split, f32)>,
    collapsed: Vec<Pane>,
}

/// The least height of a Track Info pane that lists the song's details
/// under its name: the heading and a handful of rows. A shorter pane shows
/// the heading alone, scaled to it.
const TRACK_INFO_TABLE_MIN_HEIGHT: f32 = 230.0;

/// Thickness of the band the drop highlight draws along an edge.
const DROP_BAND: f32 = 44.0;

/// The edge of the window a bar sits on unless the layout moves it.
const fn chrome_home(chrome: Chrome) -> ChromePlace {
    match chrome {
        Chrome::NavBar => ChromePlace::Window(ChromeEdge::Top),
        Chrome::PlayerBar => ChromePlace::Window(ChromeEdge::Bottom),
    }
}

/// What a change of the panes leaves to save
/// ([`Nokkvi::pane_layout_to_save`]); `None` is unchanged.
struct LayoutSave {
    /// The saved layouts' entries (an edit under a size rule).
    saved: Option<Vec<String>>,
    /// The `pane_layout` value.
    spec: Option<String>,
}

/// The panes before an editor action, to take the action back to when it
/// leaves a pane without room ([`Nokkvi::panes_keep_room`]).
pub(super) struct PaneGuard {
    pub(super) saved: crate::state::LayoutState,
    /// Whether the panes had their room before the action. Where they did
    /// not (a window already too small), nothing is taken back.
    pub(super) fitted: bool,
}

/// The narrowest pane the queue shares with the browsing panel. Below it the
/// two would get a few hundred pixels between them, so the split view opens
/// over the panes instead ([`Nokkvi::split_zoomed`]).
pub(crate) const SPLIT_IN_PANE_MIN_WIDTH: f32 = 900.0;

/// How long a divider must rest before its drag is saved and the panes'
/// artwork is fetched for their new sizes.
const RESIZE_SETTLE: Duration = Duration::from_millis(350);

/// The most height the panes under `node` can ask for with the tall Now
/// Playing card, whatever each holds, without the bars docked on them.
fn most_panes_ask(node: &pane_grid::Node) -> f32 {
    use crate::widgets::cover_card::{DOCK_BAND, PANE_MARGIN, PANE_MIN_CARD};
    match node {
        pane_grid::Node::Pane(_) => {
            let panel = PANE_MIN_SIZE
                .max(TRACK_INFO_MIN_HEIGHT)
                .max(DOCK_BAND)
                .max(PANE_MIN_CARD.height + 2.0 * PANE_MARGIN);
            panel.max(theme::nav_strip_height()) + TAB_STRIP_HEIGHT
        }
        pane_grid::Node::Split { axis, a, b, .. } => {
            let (a, b) = (most_panes_ask(a), most_panes_ask(b));
            match axis {
                Axis::Vertical => a.max(b),
                Axis::Horizontal => a + b + PANE_SPACING,
            }
        }
    }
}

impl Nokkvi {
    // =========================================================================
    // Geometry and visibility
    // =========================================================================

    /// Whether the content area renders through the pane grid: the layout
    /// holds more than the main pane, or its editor is open. Settings and the
    /// playlist editor always take the whole content area instead, and so
    /// does the focused view in a window too small for the panes
    /// ([`Self::layout_fits`]).
    ///
    /// The open editor always draws the grid, fit or not: it is where a
    /// layout that does not fit gets fixed, so it can never be the thing
    /// that hides the panes.
    pub(crate) fn layout_active(&self) -> bool {
        (!self.layout.is_classic() || self.layout.editing)
            && !matches!(self.current_view, View::Settings | View::PlaylistEditor)
            && (self.layout.editing || self.layout_fits())
            && !self.split_zoomed()
            && !self.main_view_zoomed()
    }

    /// Whether a view fills the content area over the panes of a layout
    /// that has no main pane: a nav tab (or a view key) opened a view with
    /// no pane of its own, and there is no main pane for it to open in.
    /// The panes come back when that tab is pressed again, on Escape with
    /// nothing else to back out of, when the keyboard goes to a pinned
    /// view, and under the layout editor ([`Self::unzoom_main_view`]).
    pub(crate) fn main_view_zoomed(&self) -> bool {
        self.layout.main_zoomed
            && !self.layout.has_main()
            && !self.layout.editing
            && pane_view_of(self.current_view).is_some()
            && !self.layout.is_pinned(self.current_view)
    }

    /// Whether `action` acts on the focused list ([`needs_a_drawn_list`]) with
    /// none on screen for it. Theater Mode, which hides every list, has sorted
    /// its keys already (`theater_key_policy_here`): the arrows it lets through
    /// are its card's volume, whatever the layout behind it shows.
    pub(crate) fn lacks_its_list(&self, action: HotkeyAction) -> bool {
        !self.theater.active && needs_a_drawn_list(action) && !self.keyboard_has_list()
    }

    /// Whether the keys that act on a list have one to act on: the focused
    /// view is drawn. False only while the panes are up and none of them
    /// shows the focused view, which a layout without a main pane allows
    /// (a cover and the lyrics alone, the blank canvas). The list keys then
    /// do nothing, as in Theater Mode ([`needs_a_drawn_list`]).
    pub(crate) fn keyboard_has_list(&self) -> bool {
        !self.layout_active() || self.view_on_screen(self.current_view)
    }

    /// Bring the panes back from under a view opened over them
    /// ([`Self::main_view_zoomed`]). The keyboard goes to a pinned view on
    /// screen when there is one. Nothing when no view is zoomed.
    pub(crate) fn unzoom_main_view(&mut self) -> Task<Message> {
        if !self.main_view_zoomed() {
            return Task::none();
        }
        debug!(
            " [LAYOUT] {:?} leaves the content area: the panes are back",
            self.current_view
        );
        // The view's header and its menus unmount, as on a view switch.
        self.open_menu = None;
        self.nav_focus = None;
        self.clear_all_toolbar_reveal_locks();
        self.clear_stranded_within_list_drag();
        // A split view open on the zoomed queue would keep the content area.
        if self.browsing_panel.is_some() && self.playlist_editor.is_none() {
            self.close_browsing_panel();
        }
        self.layout.main_zoomed = false;
        // The panes that come back load, and a list that left stops, in
        // the settle after this message (`settle_pane_layout`).
        self.sync_main_view();
        let reconcile = self.reconcile_browsing_tab();
        let ring = self.show_focus_ring();
        Task::batch([reconcile, ring])
    }

    /// Width of the pane the queue shows in under the layout: its own when it
    /// is pinned, else the main pane's. Read straight off the grid, so it
    /// holds whether or not the grid is what is drawn right now.
    fn queue_pane_region_width(&self) -> Option<f32> {
        let pane = self.layout.pane_of(self.view_panel_kind(View::Queue))?;
        self.layout
            .regions(self.layout_grid_size())
            .get(&pane)
            .map(|region| self.pane_body_width(pane, region))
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
            && (!self.layout.is_classic() || self.layout.editing)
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

    /// Whether the content area has room for every pane's minimum size
    /// ([`Self::pane_min_size`]). In a window too small for that (a narrow
    /// tile) the focused view fills the content area until it grows.
    ///
    /// A question about the layout's SHAPE, not its ratios: where the
    /// minimums fit, `fit_panes` gives every pane its own whatever the
    /// splits were set to.
    ///
    /// Measured WITHOUT the layout editor's own chrome (its banner, the
    /// title bar on every pane, the handle on each bar), open or not. The
    /// editor's chrome used to count, so a layout that fit with a few
    /// pixels to spare did not fit "with the editor open", and the editor
    /// refused to open on the one layout that needed it (the owner's,
    /// 2026-12-02: a small pane under the player bar, and no way back).
    /// While it is open the panes are simply that much shorter.
    pub(crate) fn layout_fits(&self) -> bool {
        let m = self.measure(false);
        let have = self.closed_grid_size(m);
        let need = self.node_min_size(self.layout.grid.layout(), m);
        // Half a pixel of slack: the regions are rounded to whole pixels.
        need.width <= have.width + 0.5 && need.height <= have.height + 0.5
    }

    /// Whether the panes have their least height with the tall Now Playing
    /// card, docked or in its pane. Never their width, which no card's height
    /// changes.
    pub(super) fn panes_fit_a_tall_card(&self) -> bool {
        let m = Measure {
            editor: false,
            player: crate::widgets::cover_card::DOCK_BAND,
            player_width: 0.0,
            card: crate::widgets::cover_card::PANE_MIN_CARD.height,
        };
        let have = self.closed_grid_size(m).height + 0.5;
        let grid = self.layout.grid.layout();
        // Most windows have the room whatever the panes hold. That answers
        // without their least sizes, which cost as much as the whole fit and
        // are asked for several times a message.
        let docked = m.player + self.grid_nav_height(false);
        let roomy = most_panes_ask(grid) + docked <= have;
        let fits = || self.node_min_size(grid, m).height <= have;
        debug_assert!(!roomy || fits(), "the panes ask more than their most");
        roomy || fits()
    }

    /// What the grid is measured with: the player's face at its dock, and the
    /// layout editor's chrome with `editor`.
    fn measure(&self, editor: bool) -> Measure {
        let form = self.card_form();
        let face = self.docked_face_of(form);
        Measure {
            editor,
            player: self.grid_player_height(face),
            player_width: match face {
                theme::PlayerFace::Bar => 0.0,
                theme::PlayerFace::Card | theme::PlayerFace::ShortCard => {
                    super::bar_over_cover::CARD_BAND_MIN_WIDTH
                }
            },
            card: Self::card_least_height(form),
        }
    }

    /// The grid's size with the layout editor closed, whether it is open or
    /// not (`m.editor` is not read): the content area less the bars docked on
    /// the window's edges, without the editor's banner and the bars' handles.
    fn closed_grid_size(&self, m: Measure) -> Size {
        let closed = Measure { editor: false, ..m };
        let window_bars: f32 = Chrome::ALL
            .into_iter()
            .filter(|chrome| matches!(self.grid_chrome_place(*chrome), ChromePlace::Window(_)))
            .map(|chrome| self.grid_chrome_height_under(chrome, closed))
            .sum();
        Size::new(
            self.grid_content_width(),
            (self.window.height - window_bars).max(0.0),
        )
    }

    /// The least a panel's pane may be tall, and the least it keeps for the
    /// panel itself under bars docked on the pane. A view (and a cover,
    /// lyrics, a visualizer) needs room to be of use; Track Info is a few
    /// lines of text, the player bar and the metadata strip are exactly
    /// their own height, and the seek bar is one slim row.
    fn panel_min_heights(&self, kind: PanelKind, m: Measure) -> (f32, f32) {
        match kind {
            // Lifted over a cover, the bar's pane steps aside
            // (`bar_pane_steps_aside`); under the open editor it is a strip
            // with a hint. A Now Playing Card pane never steps aside: the
            // layout lifts nothing while it holds one.
            PanelKind::PlayerBar if self.grid_bar_lifted() => (STRIP_HEIGHT, STRIP_HEIGHT),
            PanelKind::PlayerBar => (m.player, m.player),
            PanelKind::NowPlayingCard => (m.card, m.card),
            PanelKind::TrackInfo => (TRACK_INFO_MIN_HEIGHT, TRACK_INFO_MIN_HEIGHT),
            PanelKind::MetadataStrip => (STRIP_HEIGHT, STRIP_HEIGHT),
            PanelKind::SeekBar => (SEEK_PANE_MIN_HEIGHT, SEEK_PANE_MIN_HEIGHT),
            // As short as the top bar it stands in for: a row of tabs.
            PanelKind::Navigation => {
                let bar = theme::nav_strip_height();
                (bar, bar)
            }
            PanelKind::Main
            | PanelKind::View(_)
            | PanelKind::NowPlaying
            | PanelKind::Visualizer
            | PanelKind::Lyrics
            | PanelKind::Artwork
            | PanelKind::Empty => (PANE_MIN_SIZE, PANE_BODY_MIN),
        }
    }

    /// The least size `pane` may have: its panel's own minimum (the largest
    /// among its tabs), plus its strip of tabs, the bars docked on it and
    /// the sidebar docked on it. `m.editor` adds the layout editor's chrome
    /// (the pane's title bar, the bars' handles).
    fn pane_min_size(&self, pane: Pane, m: Measure) -> Size {
        let editor = m.editor;
        let shown = self.layout.grid.get(pane).copied();
        let held = self
            .layout
            .tabs(pane)
            .map(<[PanelKind]>::to_vec)
            .or_else(|| shown.map(|kind| vec![kind]))
            .unwrap_or_default();
        // The card is wider than any other panel's least: counted behind a
        // tab too, as the heights are, or bringing its tab up could push the
        // panes past the window.
        let card = held.contains(&PanelKind::NowPlayingCard);
        let margin = self.card_pane_margin(pane, editor);
        let (region, body) = held
            .into_iter()
            .map(|kind| {
                let (region, body) = self.panel_min_heights(kind, m);
                if kind == PanelKind::NowPlayingCard {
                    (region + margin.y(), body + margin.y())
                } else {
                    (region, body)
                }
            })
            .fold((0.0_f32, 0.0_f32), |most, each| {
                (most.0.max(each.0), most.1.max(each.1))
            });
        let handle = |chrome: Chrome| {
            if editor && self.chrome_movable(chrome) {
                PANE_TITLE_HEIGHT
            } else {
                0.0
            }
        };
        let docked: f32 = Chrome::ALL
            .into_iter()
            .filter(|chrome| {
                matches!(self.grid_chrome_place(*chrome), ChromePlace::Pane(on, _) if on == pane)
            })
            .map(|chrome| self.grid_chrome_height_under(chrome, m) + handle(chrome))
            .sum();
        let title = if editor { PANE_TITLE_HEIGHT } else { 0.0 };
        let sidebar = if self.pane_side_nav(pane).is_some() {
            side_nav_total_width()
        } else {
            0.0
        };
        let width = if card {
            crate::widgets::cover_card::PANE_MIN_CARD.width + margin.x()
        } else {
            PANE_MIN_SIZE
        };
        let docks_player = matches!(
            self.grid_chrome_place(Chrome::PlayerBar),
            ChromePlace::Pane(on, _) if on == pane
        );
        let width = if docks_player {
            width.max(m.player_width)
        } else {
            width
        };
        Size::new(
            width + sidebar,
            region.max(body + self.pane_tabs_height(pane) + docked + title),
        )
    }

    /// The least height of the pane that holds the player in `panes`, whether
    /// they are on screen or not, with the player the stored `keys` make it:
    /// the tall card's in a low window too, which docks the short one, and a
    /// docked bar's under Over the Cover, whose pane is where it docks once the
    /// cover is gone. `None` where no pane holds the player.
    pub(super) fn player_pane_least(
        &mut self,
        panes: &PaneLayout,
        keys: PlayerKeys,
    ) -> Option<f32> {
        // Only tried: the panes, the keys and what the bars were told are put
        // back, so nothing on screen hears of it. The strip's and the seek
        // bar's panes count as not drawn, which `grid_player_height` makes up
        // for by the panes it is asked of.
        let told = (
            theme::strip_in_pane(),
            theme::seek_in_pane(),
            theme::player_bar_style(),
        );
        let saved = (self.layout.clone(), self.settings.player_keys());
        self.layout.set_layout(panes);
        self.layout.cover_has_room = false;
        self.settings.set_player_keys(keys);
        if told.0 {
            theme::set_strip_in_pane(false);
        }
        if told.1 {
            theme::set_seek_in_pane(false);
        }
        theme::set_player_bar_style(self.player_style().bar().unwrap_or_default());
        let least = self.layout.bar_panel().map(|(pane, _)| {
            let tall = Measure {
                card: crate::widgets::cover_card::PANE_MIN_CARD.height,
                ..self.measure(false)
            };
            self.pane_min_size(pane, tall).height
        });
        self.layout = saved.0;
        self.settings.set_player_keys(saved.1);
        if told.0 {
            theme::set_strip_in_pane(true);
        }
        if told.1 {
            theme::set_seek_in_pane(true);
        }
        theme::set_player_bar_style(told.2);
        least
    }

    /// The least size the panes under `node` need together.
    fn node_min_size(&self, node: &pane_grid::Node, m: Measure) -> Size {
        let editor = m.editor;
        match node {
            pane_grid::Node::Pane(pane) => self.pane_min_size(*pane, m),
            pane_grid::Node::Split { id, axis, a, b, .. } => {
                // A Player Bar pane that steps aside for the lifted bar
                // asks for nothing, but the split still lays its gap out
                // (`fit_node` gives the other side the length less the gap),
                // so the split asks for that: a short pane beside it (the
                // owner's Metadata Strip) keeps its whole minimum.
                if !editor {
                    let aside = |side: &pane_grid::Node| matches!(side, pane_grid::Node::Pane(pane) if self.bar_pane_steps_aside(*pane));
                    let kept = if aside(a) {
                        Some(b)
                    } else if aside(b) {
                        Some(a)
                    } else {
                        None
                    };
                    if let Some(kept) = kept {
                        let kept = self.node_min_size(kept, m);
                        return match axis {
                            Axis::Vertical => Size::new(kept.width + PANE_SPACING, kept.height),
                            Axis::Horizontal => Size::new(kept.width, kept.height + PANE_SPACING),
                        };
                    }
                }
                // A side that steps aside when it has no room asks for
                // none: the split needs what its other side needs.
                if !editor
                    && let Some(side) = self.layout.fixed.get(id)
                    && side.is_square()
                {
                    let (kept, other) = if side.first { (a, b) } else { (b, a) };
                    if self.square_side_may_hide(kept, m) {
                        return self.node_min_size(other, m);
                    }
                }
                let (a, b) = (self.node_min_size(a, m), self.node_min_size(b, m));
                match axis {
                    // A vertical divider: the two sit side by side.
                    Axis::Vertical => {
                        Size::new(a.width + b.width + PANE_SPACING, a.height.max(b.height))
                    }
                    Axis::Horizontal => {
                        Size::new(a.width.max(b.width), a.height + b.height + PANE_SPACING)
                    }
                }
            }
        }
    }

    /// Fit the splits to the panes' minimum sizes for the grid as it is now:
    /// each split sits where the user put it (`LayoutState::intent`) unless
    /// that leaves a side under its minimum, and then as near as the
    /// minimums allow. `pane_grid` does this itself, but with one minimum
    /// for every pane and both axes; here a player bar's pane may be as
    /// short as the bar while a list keeps its 160 px.
    ///
    /// Runs after every message (`settle_pane_layout`) and wherever the
    /// grid's size or shape just changed and is read again in the same
    /// handler. It never touches what is saved: the saved ratios are the
    /// intent.
    ///
    /// The fit also says whether a cover on screen has room for the player Over
    /// the Cover lifts (`LayoutState::cover_has_room`): the panes are fitted
    /// with the player lifted first, and again with it docked where no cover
    /// takes it. Asked of the lifted panes alone, so docking the player, which
    /// makes the covers smaller, never changes the answer.
    ///
    /// Returns whether a square pane stepped aside or came back, or the player
    /// left its dock or went back to it.
    pub(crate) fn fit_panes(&mut self) -> bool {
        let was = (self.layout.cover_has_room, self.layout.collapsed.clone());
        self.layout.cover_has_room = true;
        // The fit reads what the panes were: the player's own pane, which only
        // steps aside while a cover has the player, is where it docks.
        let player = self.layout.bar_panel().map(|(pane, _)| pane);
        if !self.grid_bar_lifted() {
            self.layout.collapsed.retain(|pane| Some(*pane) != player);
        }
        self.fit_panes_once();
        if self.grid_bar_lifted() && !self.a_pane_hosts_bar() {
            self.layout.cover_has_room = false;
            self.layout.collapsed.clone_from(&was.1);
            self.layout.collapsed.retain(|pane| Some(*pane) != player);
            self.fit_panes_once();
        }
        let now = (self.layout.cover_has_room, &self.layout.collapsed);
        let moved = (was.0, &was.1) != now;
        if moved {
            debug!(
                " [LAYOUT] {} pane(s) stepped aside, a cover with room for the player: {}",
                now.1.len(),
                now.0
            );
        }
        moved
    }

    /// [`Self::fit_panes`] for the player where it is held to be.
    fn fit_panes_once(&mut self) {
        let mut fit = Fit::default();
        self.fit_node(
            self.layout.grid.layout(),
            self.layout_grid_size(),
            self.measure(self.layout.editing),
            &mut fit,
        );
        for (split, ratio) in fit.ratios {
            self.layout.grid.resize(split, ratio);
        }
        self.layout.collapsed = fit.collapsed;
    }

    /// How low a side of a horizontal split goes with the tall card in it,
    /// where the split sets the height of a Now Playing Card pane: the pane is
    /// that side, or stands beside others in it. `None` on every other side
    /// (over or under a list, the card has a divider of its own in there), and
    /// in a window whose least card is the tall one.
    fn least_with_a_tall_card(
        &self,
        node: &pane_grid::Node,
        axis: Axis,
        m: Measure,
    ) -> Option<TallCardLeast> {
        fn as_high_as(node: &pane_grid::Node, pane: Pane) -> bool {
            match node {
                pane_grid::Node::Pane(this) => *this == pane,
                pane_grid::Node::Split { axis, a, b, .. } => {
                    *axis == Axis::Vertical && (as_high_as(a, pane) || as_high_as(b, pane))
                }
            }
        }
        let card = crate::widgets::cover_card::PANE_MIN_CARD.height;
        let pane = self.layout.pane_of(PanelKind::NowPlayingCard)?;
        if axis != Axis::Horizontal || m.card >= card || !as_high_as(node, pane) {
            return None;
        }
        let least = |editor| {
            self.node_min_size(node, Measure { editor, card, ..m })
                .height
        };
        Some(TallCardLeast {
            // Half a pixel of slack: the sides are rounded to whole pixels.
            asked: least(false) + 0.5,
            drawn: least(m.editor),
        })
    }

    fn fit_node(&self, node: &pane_grid::Node, size: Size, m: Measure, out: &mut Fit) {
        let editor = m.editor;
        let pane_grid::Node::Split {
            id,
            axis,
            ratio,
            a,
            b,
        } = node
        else {
            return;
        };
        let (min_a, min_b) = (self.node_min_size(a, m), self.node_min_size(b, m));
        let (length, across, need_a, need_b) = match axis {
            Axis::Vertical => (size.width, size.height, min_a.width, min_b.width),
            Axis::Horizontal => (size.height, size.width, min_a.height, min_b.height),
        };
        let wanted = self.layout.intent.get(id).copied().unwrap_or(*ratio);
        let most = length - need_b - PANE_SPACING;
        let lock = self.layout.fixed.get(id).copied();
        // A side kept square is as long as the split is across.
        let square = lock.filter(|side| side.is_square()).map(|side| {
            let kept = if side.first { a } else { b };
            (side.first, self.square_length(kept, *axis, across, editor))
        });
        let hidden = square.filter(|(first, kept)| {
            let (kept_node, other) = if *first { (a, b) } else { (b, a) };
            !editor
                && self.square_side_may_hide(kept_node, m)
                && length - PANE_SPACING - kept < self.square_neighbour_room(other, *axis, m)
        });
        // A Player Bar pane steps aside for the lifted bar (Over the Cover)
        // the way a square without room does.
        let bar_aside = (!editor)
            .then(|| {
                let aside = |side: &pane_grid::Node| match side {
                    pane_grid::Node::Pane(pane) if self.bar_pane_steps_aside(*pane) => Some(*pane),
                    pane_grid::Node::Pane(_) | pane_grid::Node::Split { .. } => None,
                };
                aside(a)
                    .map(|pane| (true, pane))
                    .or_else(|| aside(b).map(|pane| (false, pane)))
            })
            .flatten();
        let first = if let Some((first_aside, pane)) = bar_aside {
            out.collapsed.push(pane);
            if first_aside {
                0.0
            } else {
                length - PANE_SPACING
            }
        } else if let Some((first_hidden, _)) = hidden {
            // No room for the square beside its neighbour: it steps aside
            // and the neighbour has the split.
            if let pane_grid::Node::Pane(pane) = if first_hidden { a } else { b }.as_ref() {
                out.collapsed.push(*pane);
            }
            if first_hidden {
                0.0
            } else {
                length - PANE_SPACING
            }
        } else if most >= need_a {
            // A side kept at a size of its own takes it (its pixels, or its
            // square); the share is for a split without one. All give way to
            // the minimums.
            let asked = match (lock, square) {
                (_, Some((true, kept))) => kept,
                (_, Some((false, kept))) => length - PANE_SPACING - kept,
                (Some(side), None) => match side.pixels() {
                    Some(px) if side.first => px,
                    Some(px) => length - PANE_SPACING - px,
                    None => length * wanted - PANE_SPACING / 2.0,
                },
                (None, None) => length * wanted - PANE_SPACING / 2.0,
            };
            // A side no higher than the tall card's least, as it was asked for,
            // is as low as it goes, however it came there: it has the least
            // of the card this window has. Between the two it would be a
            // short card in a taller pane. One asked for higher keeps the
            // tall card, under the editor's title bar too.
            let asked_b = length - PANE_SPACING - asked;
            match (
                self.least_with_a_tall_card(a, *axis, m),
                self.least_with_a_tall_card(b, *axis, m),
            ) {
                (Some(least), _) if asked <= least.asked => need_a,
                (Some(least), _) => asked.max(least.drawn).clamp(need_a, most),
                (None, Some(least)) if asked_b <= least.asked => most,
                (None, Some(least)) => {
                    (length - PANE_SPACING - asked_b.max(least.drawn)).clamp(need_a, most)
                }
                (None, None) => asked.clamp(need_a, most),
            }
        } else {
            // No room for both minimums (a cramped editor, a window being
            // dragged small): share what there is by need.
            (length - PANE_SPACING).max(0.0) * need_a / (need_a + need_b).max(1.0)
        }
        .round()
        .max(0.0);
        // The ratio the widget turns back into exactly `first`.
        let fitted = if length > 0.0 {
            ((first + PANE_SPACING / 2.0) / length).clamp(0.0, 1.0)
        } else {
            wanted
        };
        out.ratios.push((*id, fitted));
        let second = (length - first - PANE_SPACING).max(0.0);
        let (size_a, size_b) = match axis {
            Axis::Vertical => (
                Size::new(first, size.height),
                Size::new(second, size.height),
            ),
            Axis::Horizontal => (Size::new(size.width, first), Size::new(size.width, second)),
        };
        self.fit_node(a, size_a, m, out);
        self.fit_node(b, size_b, m, out);
    }

    /// How long a side kept square is along a split of `axis` that is
    /// `across` across: `across`, so its box is a square. For a single pane
    /// it is the pane's BODY that is square (what the cover fills), so the
    /// strip of tabs, the bars and the sidebar docked on it and the
    /// editor's title bar are counted on their own axis.
    fn square_length(&self, kept: &pane_grid::Node, axis: Axis, across: f32, editor: bool) -> f32 {
        let pane_grid::Node::Pane(pane) = kept else {
            return across;
        };
        // What the pane's own chrome takes of each axis. The title bar is
        // counted for the fit asked for, which need not be the open one.
        let probe = Rectangle::new(iced::Point::ORIGIN, Size::new(10_000.0, 10_000.0));
        let beside = probe.width - self.pane_body_width(*pane, &probe);
        let title = if editor { PANE_TITLE_HEIGHT } else { 0.0 };
        let above =
            probe.height - self.pane_body_height(*pane, &probe) - self.pane_title_height() + title;
        match axis {
            // Side by side: the height is given, the width follows.
            Axis::Vertical => (across - above).max(0.0) + beside,
            // Stacked: the width is given, the height follows.
            Axis::Horizontal => (across - beside).max(0.0) + above,
        }
    }

    /// Whether the side `kept` of a square lock may step aside: a single
    /// pane showing the cover (Now Playing, Artwork; the lock is theirs),
    /// with nothing docked on it that would go with it and no strip of
    /// tabs to leave unreachable. Anything else kept square gives way to
    /// the minimums like a pixel size.
    fn square_side_may_hide(&self, kept: &pane_grid::Node, m: Measure) -> bool {
        let pane_grid::Node::Pane(pane) = kept else {
            return false;
        };
        let shows_cover = matches!(
            self.layout.grid.get(*pane),
            Some(PanelKind::NowPlaying | PanelKind::Artwork)
        );
        shows_cover
            && self.layout.tabs(*pane).is_none()
            && self.pane_side_nav(*pane).is_none()
            && self.grid_pane_chrome_under(*pane, ChromeEdge::Top, m) <= 0.0
            && self.grid_pane_chrome_under(*pane, ChromeEdge::Bottom, m) <= 0.0
    }

    /// The room the side beside a square one keeps along `axis` before the
    /// square steps aside: each pane's own minimum, and a list's usable
    /// size for a pane showing a view, added up along `axis` and the most
    /// of them across it. So a square beside two columns of lists leaves
    /// each of them a list's width, and one beside a list over a strip
    /// leaves the list's.
    fn square_neighbour_room(&self, other: &pane_grid::Node, axis: Axis, m: Measure) -> f32 {
        let editor = m.editor;
        match other {
            pane_grid::Node::Pane(pane) => {
                let least = self.pane_min_size(*pane, m);
                let (least, list) = match axis {
                    Axis::Vertical => (least.width, SQUARE_LIST_MIN_WIDTH),
                    Axis::Horizontal => (least.height, SQUARE_LIST_MIN_HEIGHT),
                };
                let shows_view = matches!(
                    self.layout.grid.get(*pane),
                    Some(PanelKind::Main | PanelKind::View(_))
                );
                if shows_view { least.max(list) } else { least }
            }
            pane_grid::Node::Split {
                id,
                axis: split_axis,
                a,
                b,
                ..
            } => {
                let lock = self.layout.fixed.get(id).copied();
                // A Player Bar pane stepping aside for the lifted bar asks
                // for nothing but its split's gap, which is still laid out
                // (`node_min_size`).
                if !editor {
                    let aside = |side: &pane_grid::Node| matches!(side, pane_grid::Node::Pane(pane) if self.bar_pane_steps_aside(*pane));
                    let rest = if aside(a) {
                        Some(b)
                    } else if aside(b) {
                        Some(a)
                    } else {
                        None
                    };
                    if let Some(rest) = rest {
                        let room = self.square_neighbour_room(rest, axis, m);
                        return if *split_axis == axis {
                            room + PANE_SPACING
                        } else {
                            room
                        };
                    }
                }
                // A square side of its own that may step aside asks for
                // nothing here either (`node_min_size`).
                if !editor
                    && let Some(side) = lock
                    && side.is_square()
                {
                    let (kept, rest) = if side.first { (a, b) } else { (b, a) };
                    if self.square_side_may_hide(kept, m) {
                        return self.square_neighbour_room(rest, axis, m);
                    }
                }
                let (mut room_a, mut room_b) = (
                    self.square_neighbour_room(a, axis, m),
                    self.square_neighbour_room(b, axis, m),
                );
                if *split_axis != axis {
                    return room_a.max(room_b);
                }
                // A side kept at a pixel size keeps it.
                if let Some(side) = lock
                    && let Some(px) = side.pixels()
                {
                    if side.first {
                        room_a = room_a.max(px);
                    } else {
                        room_b = room_b.max(px);
                    }
                }
                room_a + room_b + PANE_SPACING
            }
        }
    }

    /// Whether `pane`, kept square, has no room in this window once the
    /// editor is closed: what its toggle warns of.
    fn square_pane_would_hide(&self, pane: Pane) -> bool {
        let mut fit = Fit::default();
        let m = self.measure(false);
        self.fit_node(
            self.layout.grid.layout(),
            self.closed_grid_size(m),
            m,
            &mut fit,
        );
        fit.collapsed.contains(&pane)
    }

    // -------------------------------------------------------------------------
    // The sidebar (the navigation in the side-nav layout)
    // -------------------------------------------------------------------------

    /// Where the sidebar goes while the pane grid is drawn; `None` when the
    /// navigation is not a sidebar. Like [`Self::grid_chrome_place`], the
    /// grid's own geometry is built on this.
    fn grid_side_nav_place(&self) -> Option<SideNavPlace> {
        (self.grid_nav_layout() == NavLayout::Side).then(|| self.side_dock_place())
    }

    /// Where the layout docks the sidebar, whether or not there is one.
    fn side_dock_place(&self) -> SideNavPlace {
        match self.layout.chrome.side_nav {
            SideDock::Window(edge) => SideNavPlace::Window(edge),
            // A dock on a panel the panes do not hold is settled by
            // `pane_layout_changed`; until then the sidebar is at home.
            SideDock::Pane(kind, edge) => self
                .layout
                .pane_of(kind)
                .map_or(SideNavPlace::Window(SideEdge::Left), |pane| {
                    SideNavPlace::Pane(pane, edge)
                }),
        }
    }

    /// The navigation the pane grid is measured with: the Nav Layout
    /// setting, or none while a pane shows the Navigation panel, which then
    /// IS the navigation (a tab of it that is not up is not). Whether or not
    /// the grid is what is drawn right now: [`Self::layout_fits`] decides
    /// that from this, so it reads the setting and the panes, never
    /// `theme::is_top_nav()` and its kin, which follow what is drawn
    /// ([`Self::sync_nav_host`]).
    pub(crate) fn grid_nav_layout(&self) -> NavLayout {
        if self.layout.has(PanelKind::Navigation) {
            NavLayout::None
        } else {
            theme::nav_layout()
        }
    }

    /// Whether the sidebar takes its width from the window: it is the
    /// navigation, and it is docked along a window edge or its pane is not
    /// drawn (it is then at home, along the left edge). Whatever the screen,
    /// as `content_pane_width` always was.
    pub(crate) fn side_nav_on_window(&self) -> bool {
        if theme::nav_layout() != NavLayout::Side {
            return false;
        }
        match self.grid_side_nav_place() {
            Some(SideNavPlace::Window(_)) => true,
            // A sidebar on a pane, or one a Navigation pane replaces, is
            // along the window's edge wherever the panes are not drawn.
            Some(SideNavPlace::Pane(..)) | None => !self.layout_active(),
        }
    }

    /// Where the sidebar is drawn right now; `None` when none is (another
    /// nav layout, Theater Mode, the login screen).
    pub(crate) fn side_nav_place(&self) -> Option<SideNavPlace> {
        if self.screen != crate::Screen::Home
            || self.theater.active
            || theme::nav_layout() != NavLayout::Side
        {
            return None;
        }
        if self.layout_active() {
            // None where a Navigation pane is the navigation.
            return self.grid_side_nav_place();
        }
        // The panes are not drawn: a sidebar on one of them is at home, and
        // one a Navigation pane replaces is back where it is docked.
        Some(match self.side_dock_place() {
            SideNavPlace::Pane(..) => SideNavPlace::Window(SideEdge::Left),
            place @ SideNavPlace::Window(_) => place,
        })
    }

    /// Whether the navigation is docked on the far edge of what it sits on:
    /// the top bar on a bottom edge, the sidebar on a right edge. The list
    /// it leads to is then the other way (`nav_focus_key`).
    pub(crate) fn nav_on_far_edge(&self) -> bool {
        match self.side_nav_place() {
            Some(SideNavPlace::Window(edge) | SideNavPlace::Pane(_, edge)) => {
                edge == SideEdge::Right
            }
            None => self.chrome_place(Chrome::NavBar).edge() == ChromeEdge::Bottom,
        }
    }

    /// Width of the content column while the pane grid is drawn: the window
    /// less a sidebar docked along one of its edges.
    fn grid_content_width(&self) -> f32 {
        let sidebar = match self.grid_side_nav_place() {
            Some(SideNavPlace::Window(_)) => side_nav_total_width(),
            Some(SideNavPlace::Pane(..)) | None => 0.0,
        };
        (self.window.width - sidebar).max(0.0)
    }

    /// What one view filling the content area lays out against while the pane
    /// grid is drawn: the content column's width, and the window's height
    /// (`PaneBox::height` is a virtual one).
    pub(super) fn grid_window_size(&self) -> Size {
        Size::new(self.grid_content_width(), self.window.height)
    }

    /// The side of `pane` the sidebar is docked on, if it is docked there.
    fn pane_side_nav(&self, pane: Pane) -> Option<SideEdge> {
        match self.grid_side_nav_place()? {
            SideNavPlace::Pane(on, edge) if on == pane => Some(edge),
            SideNavPlace::Pane(..) | SideNavPlace::Window(_) => None,
        }
    }

    /// Width a pane has left for its panel and bars: its region less the
    /// sidebar docked on it.
    pub(crate) fn pane_body_width(&self, pane: Pane, region: &Rectangle) -> f32 {
        let sidebar = if self.pane_side_nav(pane).is_some() {
            side_nav_total_width()
        } else {
            0.0
        };
        (region.width - sidebar).max(0.0)
    }

    /// The dock the sidebar carried to `cursor` (a window position) would
    /// take: the window's side within [`WINDOW_EDGE_DROP_ZONE`] of the
    /// grid's left or right edge (and anywhere beyond), else the nearer side
    /// of the pane under the cursor. `None` over a gap or an empty pane.
    pub(crate) fn side_nav_drop_target(&self, cursor: Point) -> Option<SideDock> {
        let origin = self.layout_grid_origin();
        let size = self.layout_grid_size();
        if cursor.x < origin.x + WINDOW_EDGE_DROP_ZONE {
            return Some(SideDock::Window(SideEdge::Left));
        }
        if cursor.x > origin.x + size.width - WINDOW_EDGE_DROP_ZONE {
            return Some(SideDock::Window(SideEdge::Right));
        }
        let local = Point::new(cursor.x - origin.x, cursor.y - origin.y);
        let regions = self.layout.regions(size);
        let (pane, region) = regions.iter().find(|(_, region)| region.contains(local))?;
        let kind = self.layout.grid.get(*pane).copied()?;
        if kind.repeats() {
            return None;
        }
        let edge = if local.x < region.center_x() {
            SideEdge::Left
        } else {
            SideEdge::Right
        };
        Some(SideDock::Pane(kind, edge))
    }

    /// The window rectangle the drop highlight draws for the sidebar carried
    /// to `dock`: a band down the side it would take.
    pub(crate) fn side_nav_drop_band(&self, dock: SideDock) -> Option<Rectangle> {
        let origin = self.layout_grid_origin();
        let size = self.layout_grid_size();
        let (area, edge) = match dock {
            // The window's side, not the grid's: the sidebar runs the
            // window's full height beside the bars.
            SideDock::Window(edge) => (
                Rectangle {
                    x: origin.x,
                    y: 0.0,
                    width: size.width,
                    height: self.window.height,
                },
                edge,
            ),
            SideDock::Pane(kind, edge) => {
                let pane = self.layout.pane_of(kind)?;
                let region = *self.layout.regions(size).get(&pane)?;
                (
                    Rectangle {
                        x: origin.x + region.x,
                        y: origin.y + region.y,
                        ..region
                    },
                    edge,
                )
            }
        };
        let width = DROP_BAND.min(area.width);
        Some(Rectangle {
            x: match edge {
                SideEdge::Left => area.x,
                SideEdge::Right => area.x + area.width - width,
            },
            width,
            ..area
        })
    }

    // -------------------------------------------------------------------------
    // The bars (the player bar, the top navigation)
    // -------------------------------------------------------------------------

    /// Whether the layout can move `chrome`. The navigation moves only as
    /// the top bar: the sidebar and the no-nav layout stay what Settings
    /// says (their strip row stays along the window's top edge).
    pub(crate) fn chrome_movable(&self, chrome: Chrome) -> bool {
        match chrome {
            // Kept and ignored while the bar is lifted over a cover (Over
            // the Cover): it has no dock to move, like the top bar a
            // Navigation pane replaces. Nor has one whose place is a pane's,
            // behind a tab too: a saved layout has a dock or a pane.
            Chrome::PlayerBar => !self.grid_bar_lifted() && self.layout.bar_panel().is_none(),
            // The grid's own answer: a top bar a Navigation pane replaces is
            // no bar to move, drawn right now or not.
            Chrome::NavBar => self.grid_nav_layout() == NavLayout::Top,
        }
    }

    /// Height of a bar: the player bar with the strip it carries, or the
    /// chrome above the page (the top nav bar and the strip row under it).
    /// The room it takes: a player bar lifted over a cover takes none
    /// (`player_bar_reserve`).
    pub(crate) fn chrome_height(chrome: Chrome) -> f32 {
        match chrome {
            Chrome::PlayerBar => crate::widgets::player_bar::player_bar_reserve(),
            Chrome::NavBar => top_chrome_height(),
        }
    }

    /// Height of `chrome` while the pane grid is drawn, with the layout editor
    /// as it is now ([`Self::grid_chrome_height_under`]).
    pub(super) fn grid_chrome_height(&self, chrome: Chrome) -> f32 {
        match chrome {
            Chrome::NavBar => self.grid_nav_height(self.layout.editing),
            Chrome::PlayerBar if self.grid_bar_lifted() => 0.0,
            Chrome::PlayerBar => self.grid_player_height(self.docked_face()),
        }
    }

    /// Height of `chrome` while the pane grid is drawn. That is its height
    /// right now, except where a pane shows the Metadata Strip panel and
    /// the panes are not what is drawn: the strip is then back on its bar
    /// ([`Self::sync_strip_host`]), and comes off it again with the grid.
    /// The grid's fit is measured with this one, so whether the panes fit
    /// never depends on whether they are drawn. `m.player` is what a docked
    /// player takes.
    fn grid_chrome_height_under(&self, chrome: Chrome, m: Measure) -> f32 {
        match chrome {
            Chrome::NavBar => self.grid_nav_height(m.editor),
            // A bar lifted over a cover takes no room from the grid. Measured
            // from the layout's structure (`grid_bar_lifted`), never from where
            // the bar is drawn right now.
            Chrome::PlayerBar if self.grid_bar_lifted() => 0.0,
            Chrome::PlayerBar => m.player,
        }
    }

    /// Height of the top chrome while the pane grid is drawn, measured whole
    /// from the grid's own navigation and strip host: a Navigation pane
    /// replaces the top bar, and what is drawn right now (`chrome_height`) has
    /// the bar back wherever the panes are not. `editor` is the layout editor
    /// open, which parts the one line the navigation may share with a list's
    /// toolbar ([`Self::grid_line_pane`]).
    fn grid_nav_height(&self, editor: bool) -> f32 {
        let top_nav = self.grid_nav_layout() == NavLayout::Top;
        let nav = if !top_nav {
            0.0
        } else if self.grid_line_pane(editor).is_some() {
            theme::nav_line_height()
        } else {
            theme::nav_strip_height()
        };
        let strip =
            if theme::top_strip_row_mode(top_nav) && !self.layout.has(PanelKind::MetadataStrip) {
                STRIP_HEIGHT_WITH_SEPARATOR
            } else {
                0.0
            };
        nav + strip
    }

    /// Height the player docked as `face` takes while the pane grid is
    /// drawn, handed to the measuring functions as [`Measure::player`].
    fn grid_player_height(&self, face: theme::PlayerFace) -> f32 {
        use crate::widgets::player_bar::{
            MINI_SCRUB_EXTENT, PLAYER_BAR_STRIP_EXTENT, docked_player_bar_height,
        };
        match face {
            // The card names the song and has a seek bar of its own, whatever
            // the panes draw.
            theme::PlayerFace::Card => return crate::widgets::cover_card::DOCK_BAND,
            theme::PlayerFace::ShortCard => return crate::widgets::cover_card::SHORT_DOCK_BAND,
            theme::PlayerFace::Bar => {}
        }
        let strip = if self.layout.has(PanelKind::MetadataStrip)
            && !theme::strip_in_pane()
            && theme::player_bar_strip_mode_edge().is_some()
        {
            PLAYER_BAR_STRIP_EXTENT
        } else {
            0.0
        };
        // The same for a Seek Bar panel and the mini player's scrub row,
        // the one place the seek bar adds to a bar's height.
        let scrub = if self.layout.has(PanelKind::SeekBar)
            && !theme::seek_in_pane()
            && theme::is_mini_player()
        {
            MINI_SCRUB_EXTENT
        } else {
            0.0
        };
        (docked_player_bar_height() - strip - scrub).max(0.0)
    }

    /// Whether the Metadata Strip panel's pane is what draws the strip
    /// right now: a pane shows it and the panes are drawn.
    fn strip_pane_drawn(&self) -> bool {
        self.screen == crate::Screen::Home
            && !self.theater.active
            && self.panel_on_screen(PanelKind::MetadataStrip)
    }

    /// Tell the bars whether a pane draws the metadata strip
    /// (`theme::strip_in_pane`): the strip is drawn in one place, so while
    /// its pane is on screen no bar carries it, and it is back on its bar
    /// wherever the panes are not drawn (Settings, the playlist editor, a
    /// window too small for them, Theater Mode, the login screen), like a
    /// bar docked on a pane. Returns whether that changed, which resizes
    /// the bars and with them every page.
    ///
    /// The flag is a global the widgets read; `LayoutState::strip_drawn` is
    /// this app's own record of what it last said, so an app that never
    /// hosts the strip never writes it (the test binary runs many apps).
    pub(crate) fn sync_strip_host(&mut self) -> bool {
        let drawn = self.strip_pane_drawn();
        if drawn == self.layout.strip_drawn {
            return false;
        }
        debug!(" [LAYOUT] the metadata strip is drawn by its pane: {drawn}");
        self.layout.strip_drawn = drawn;
        theme::set_strip_in_pane(drawn);
        true
    }

    /// Whether the Seek Bar panel's pane is what draws the seek bar right
    /// now: a pane shows it and the panes are drawn.
    fn seek_pane_drawn(&self) -> bool {
        self.screen == crate::Screen::Home
            && !self.theater.active
            && self.panel_on_screen(PanelKind::SeekBar)
    }

    /// Tell the player bar whether a pane draws the seek bar
    /// (`theme::seek_in_pane`), by the Metadata Strip's rule
    /// ([`Self::sync_strip_host`]): the seek bar is drawn in one place, on
    /// its pane while that is on screen and on the player bar everywhere
    /// else. Returns whether that changed. The bar's modes are folded again
    /// for the room the seek bar left or took back ([`Self::bar_fold_width`]);
    /// the mini player changes height with its scrub row, which resizes
    /// every page.
    pub(crate) fn sync_seek_host(&mut self) -> bool {
        let drawn = self.seek_pane_drawn();
        if drawn == self.layout.seek_drawn {
            return false;
        }
        debug!(" [LAYOUT] the seek bar is drawn by its pane: {drawn}");
        self.layout.seek_drawn = drawn;
        theme::set_seek_in_pane(drawn);
        self.player_bar_layout = crate::widgets::player_bar::compute_layout(
            self.bar_fold_width(self.window.width),
            self.player_bar_layout,
        );
        true
    }

    /// Whether the Navigation panel's pane is what draws the navigation
    /// right now: a pane shows it and the panes are drawn.
    fn nav_pane_drawn(&self) -> bool {
        self.screen == crate::Screen::Home
            && !self.theater.active
            && self.panel_on_screen(PanelKind::Navigation)
    }

    /// Whether the player bar draws the app menu's button: only where no
    /// navigation does (`PlayerBarLayout::app_menu`). The top bar and the
    /// sidebar each carry it and a Navigation pane always has it among its
    /// items, so the bar has it under the None nav layout while no such
    /// pane is drawn, and has it back wherever the panes are not (Settings,
    /// Theater Mode, a window too small for them): the owner's None layout
    /// with a Navigation pane beside a player bar pane drew the menu twice
    /// (2026-12-05). The setting, not `is_none_nav()`: that one is true
    /// under a Navigation pane too, which has the button.
    pub(crate) fn bar_has_app_menu(&self) -> bool {
        theme::nav_layout() == NavLayout::None && !self.nav_pane_drawn()
    }

    /// Tell the bars whether a pane draws the navigation
    /// (`theme::nav_in_pane`), by the Metadata Strip's rule
    /// ([`Self::sync_strip_host`]): the navigation is drawn in one place,
    /// so while a Navigation pane is on screen the top bar and the sidebar
    /// are gone, whatever Nav Layout says, and the one the setting names is
    /// back wherever the panes are not drawn (Settings, the playlist
    /// editor, a window too small for them, Theater Mode, the login
    /// screen, the panel behind another tab). The owner's ask, 2026-12-05:
    /// a layout with a Navigation pane drew two navigations until Nav
    /// Layout was set to None by hand. A docked bar's open menu closes with
    /// its button, and the player bar's modes are folded again for the
    /// room its own menu button takes or leaves. Returns whether the pane
    /// came or went, which resizes the content area and with it every
    /// page.
    ///
    /// The flag is a global the widgets read; `LayoutState::nav_drawn` is
    /// this app's own record of what it last said, so an app that never
    /// shows the panel never writes it (the test binary runs many apps).
    pub(crate) fn sync_nav_host(&mut self) -> bool {
        let drawn = self.nav_pane_drawn();
        if drawn == self.layout.nav_drawn {
            return false;
        }
        debug!(" [LAYOUT] the navigation is drawn by its pane: {drawn}");
        self.layout.nav_drawn = drawn;
        theme::set_nav_in_pane(drawn);
        if drawn && self.open_menu == Some(crate::app_message::OpenMenu::Hamburger) {
            self.open_menu = None;
        }
        self.player_bar_layout = crate::widgets::player_bar::compute_layout(
            self.bar_fold_width(self.window.width),
            self.player_bar_layout,
        );
        true
    }

    /// The width a player bar `width` wide folds its modes by: `width`,
    /// plus the room its seek bar would have had while a pane draws the
    /// seek bar (`player_bar::seekless_fold_credit`). Every caller of
    /// `player_bar::compute_layout` passes its width through here.
    pub(crate) fn bar_fold_width(&self, width: f32) -> f32 {
        if theme::seek_in_pane() {
            width + crate::widgets::player_bar::seekless_fold_credit(self.bar_has_app_menu())
        } else {
            width
        }
    }

    /// All of the above: what the panes draw in place of the bars, and the
    /// line the navigation shares with a toolbar. Whether any of them changed,
    /// which resizes the bars or takes one off screen.
    pub(crate) fn sync_pane_hosts(&mut self) -> bool {
        // First: every bar's height is read off the style.
        let style = self.sync_player_style();
        // The seek bar's fold credit counts the bar's menu button.
        let nav = self.sync_nav_host();
        let strip = self.sync_strip_host();
        let seek = self.sync_seek_host();
        // Last: whether the panes fit reads the strip's and seek bar's hosts.
        let bar = self.sync_bar_host();
        let line = self.sync_nav_line();
        style || nav || strip || seek || bar || line
    }

    /// Put the panes back as `saved` held them (an edit taken back, a fit
    /// only tried), with the strip's, the seek bar's and the navigation's
    /// hosts as they are now told to the bars.
    pub(super) fn restore_layout(&mut self, saved: crate::state::LayoutState) {
        // The app's own records of what it drew are not the layout's.
        let told = (self.layout.player_style, self.layout.player_in_pane);
        let (strip, seek, nav, bar, line) = (
            self.layout.strip_drawn,
            self.layout.seek_drawn,
            self.layout.nav_drawn,
            self.layout.player_dock,
            self.layout.nav_on_line,
        );
        let spot = self.layout.toolbar_spot;
        let shown = self.layout.shown.take();
        self.layout = saved;
        (self.layout.player_style, self.layout.player_in_pane) = told;
        self.layout.strip_drawn = strip;
        self.layout.seek_drawn = seek;
        self.layout.nav_drawn = nav;
        self.layout.player_dock = bar;
        self.layout.nav_on_line = line;
        self.layout.toolbar_spot = spot;
        self.layout.shown = shown;
        self.sync_pane_hosts();
    }

    /// Where `chrome` goes while the pane grid is drawn. The grid's own
    /// geometry is worked out from this, whether or not the grid is what is
    /// drawn right now (it decides that: [`Self::layout_fits`]).
    pub(super) fn grid_chrome_place(&self, chrome: Chrome) -> ChromePlace {
        let home = chrome_home(chrome);
        // A pane showing the Player Bar panel, or the Now Playing card, IS
        // the player bar (a tab of it that is not up is not: the bar is then
        // docked as usual).
        if chrome == Chrome::PlayerBar
            && !self.grid_bar_lifted()
            && let Some((pane, kind)) = self.layout.bar_panel()
            && self.layout.has(kind)
        {
            return ChromePlace::Panel(pane);
        }
        if !self.chrome_movable(chrome) {
            return home;
        }
        match self.layout.chrome.of(chrome) {
            ChromeDock::Default => home,
            ChromeDock::Window(edge) => ChromePlace::Window(edge),
            // A dock on a panel the panes do not hold is settled by
            // `pane_layout_changed`; until then the bar is at home.
            ChromeDock::Pane(kind, edge) => self
                .layout
                .pane_of(kind)
                .map_or(home, |pane| ChromePlace::Pane(pane, edge)),
        }
    }

    /// Whether a bar or the sidebar is docked on `pane` while the grid is
    /// drawn.
    pub(crate) fn pane_carries_chrome(&self, pane: Pane) -> bool {
        Chrome::ALL.into_iter().any(|chrome| {
            matches!(self.grid_chrome_place(chrome), ChromePlace::Pane(on, _) if on == pane)
        }) || self.pane_side_nav(pane).is_some()
    }

    /// Height of the handle `chrome` carries above it while the pane grid is
    /// drawn with the editor open.
    fn grid_chrome_handle(&self, chrome: Chrome) -> f32 {
        if self.layout.editing && self.chrome_movable(chrome) {
            PANE_TITLE_HEIGHT
        } else {
            0.0
        }
    }

    /// Height `chrome` takes from where it is docked while the pane grid is
    /// drawn: the bar and its handle.
    fn grid_chrome_extent(&self, chrome: Chrome) -> f32 {
        self.grid_chrome_height(chrome) + self.grid_chrome_handle(chrome)
    }

    /// Height of the bars docked along a window edge while the pane grid is
    /// drawn.
    fn grid_window_chrome(&self, edge: ChromeEdge) -> f32 {
        Chrome::ALL
            .into_iter()
            .filter(|chrome| self.grid_chrome_place(*chrome) == ChromePlace::Window(edge))
            .map(|chrome| self.grid_chrome_extent(chrome))
            .sum()
    }

    /// Height of the bars docked on one edge of `pane`.
    fn grid_pane_chrome(&self, pane: Pane, edge: ChromeEdge) -> f32 {
        self.docked_on(pane, edge)
            .map(|chrome| self.grid_chrome_extent(chrome))
            .sum()
    }

    /// The bars docked on one edge of `pane`.
    fn docked_on(&self, pane: Pane, edge: ChromeEdge) -> impl Iterator<Item = Chrome> {
        Chrome::ALL
            .into_iter()
            .filter(move |chrome| self.grid_chrome_place(*chrome) == ChromePlace::Pane(pane, edge))
    }

    /// [`Self::grid_pane_chrome`] beside a player as tall as `m` says, with
    /// the layout editor as it is now (`m.editor` is not read).
    fn grid_pane_chrome_under(&self, pane: Pane, edge: ChromeEdge, m: Measure) -> f32 {
        let now = Measure {
            editor: self.layout.editing,
            ..m
        };
        self.docked_on(pane, edge)
            .map(|chrome| {
                self.grid_chrome_height_under(chrome, now) + self.grid_chrome_handle(chrome)
            })
            .sum()
    }

    /// Height of the editor's title bar on every pane.
    fn pane_title_height(&self) -> f32 {
        if self.layout.editing {
            PANE_TITLE_HEIGHT
        } else {
            0.0
        }
    }

    /// Height of the editor's banner over the grid.
    fn edit_banner_height(&self) -> f32 {
        if self.layout.editing {
            EDIT_BANNER_HEIGHT
        } else {
            0.0
        }
    }

    /// Height of the strip of tabs over `pane`'s panel: a pane holding
    /// several panels has one.
    fn pane_tabs_height(&self, pane: Pane) -> f32 {
        if self.layout.tabs(pane).is_some() {
            TAB_STRIP_HEIGHT
        } else {
            0.0
        }
    }

    /// Height a pane has left for its panel: its region less the editor's
    /// title bar, its strip of tabs and the bars docked on it.
    fn pane_body_height(&self, pane: Pane, region: &Rectangle) -> f32 {
        (region.height
            - self.pane_title_height()
            - self.pane_tabs_height(pane)
            - self.grid_pane_chrome(pane, ChromeEdge::Top)
            - self.grid_pane_chrome(pane, ChromeEdge::Bottom))
        .max(0.0)
    }

    /// The window position of the pane grid's top-left corner: right of the
    /// sidebar, under the bars docked along the window's top edge and the
    /// editor's banner.
    pub(crate) fn layout_grid_origin(&self) -> Point {
        Point::new(
            self.side_nav_inset(),
            self.grid_window_chrome(ChromeEdge::Top) + self.edit_banner_height(),
        )
    }

    /// Where `chrome` is drawn right now. A bar docked on a pane is at home
    /// whenever the panes are not what is drawn (Settings, the playlist
    /// editor, a window too small for them, Theater Mode, the login screen).
    pub(crate) fn chrome_place(&self, chrome: Chrome) -> ChromePlace {
        let home = chrome_home(chrome);
        if self.screen != crate::Screen::Home || self.theater.active {
            return home;
        }
        if chrome == Chrome::PlayerBar {
            // Lifted over a cover: at home with no height
            // (`player_bar_reserve`), drawn in its own layer.
            if self.bar_is_lifted() {
                return home;
            }
            // Its dock is kept and ignored while the grid would lift it;
            // where the panes are not drawn a window-edge dock holds again.
            if self.grid_bar_lifted() {
                return match self.layout.chrome.of(chrome) {
                    ChromeDock::Window(edge) if !self.layout_active() => ChromePlace::Window(edge),
                    ChromeDock::Window(_) | ChromeDock::Default | ChromeDock::Pane(..) => home,
                };
            }
        }
        match self.grid_chrome_place(chrome) {
            ChromePlace::Pane(..) | ChromePlace::Panel(_) if !self.layout_active() => home,
            place @ (ChromePlace::Window(_) | ChromePlace::Pane(..) | ChromePlace::Panel(_)) => {
                place
            }
        }
    }

    /// Whether `chrome` is drawn where it always was.
    pub(crate) fn chrome_is_home(&self, chrome: Chrome) -> bool {
        self.chrome_place(chrome) == chrome_home(chrome)
    }

    /// Whether a drag on the gap between two panes resizes them: always,
    /// or, with Lock Pane Sizes on, only while the layout editor is open.
    /// The grid's `on_resize` and the `Resized` handler both read it.
    pub(crate) fn pane_gaps_resize(&self) -> bool {
        self.layout.editing || !self.settings.lock_pane_sizes
    }

    /// Whether the bars carry their drag handles: the editor is open and the
    /// pane grid is what is drawn.
    pub(crate) fn chrome_handles_shown(&self) -> bool {
        self.layout.editing
            && self.screen == crate::Screen::Home
            && !self.theater.active
            && self.layout_active()
    }

    /// Height of the handle drawn above `chrome` right now.
    pub(crate) fn chrome_handle_height(&self, chrome: Chrome) -> f32 {
        // A bar that is a pane's panel has the pane's title bar, no handle.
        if self.chrome_handles_shown() && self.chrome_movable(chrome) {
            PANE_TITLE_HEIGHT
        } else {
            0.0
        }
    }

    /// Height `chrome` takes right now: the bar and its handle.
    fn chrome_extent(&self, chrome: Chrome) -> f32 {
        Self::chrome_height(chrome) + self.chrome_handle_height(chrome)
    }

    /// Height of the bars drawn along a window edge right now.
    pub(crate) fn window_chrome_height(&self, edge: ChromeEdge) -> f32 {
        Chrome::ALL
            .into_iter()
            .filter(|chrome| self.chrome_place(*chrome) == ChromePlace::Window(edge))
            .map(|chrome| self.chrome_extent(chrome))
            .sum()
    }

    /// The window rectangle `chrome` is drawn in right now (the bar itself;
    /// its handle sits above it). Two bars on one edge stack with the
    /// navigation the outer one: over the player bar on a top edge, under it
    /// on a bottom edge. The Now Playing card docked there has the whole of
    /// its band, the gap to the page included, and in a pane of its own the
    /// same band around its rows.
    pub(crate) fn chrome_rect(&self, chrome: Chrome) -> Rectangle {
        let place = self.chrome_place(chrome);
        let outside = match chrome {
            Chrome::NavBar => 0.0,
            Chrome::PlayerBar => {
                if self.chrome_place(Chrome::NavBar) == place {
                    self.chrome_extent(Chrome::NavBar)
                } else {
                    0.0
                }
            }
        };
        if let ChromePlace::Panel(pane) = place {
            // The pane's own panel: across its body, centred in its height.
            let body = self.pane_body_rect(pane);
            // The Now Playing card fills it, its rows centred. What rides on
            // the bar stands clear of the least card, whose rows fill it, on
            // the gap to the page above, as on a docked card's band; over a
            // taller one it comes down with the rows, and goes back up once,
            // where the pane has room for the card's full rows.
            if chrome == Chrome::PlayerBar
                && let Some(card) = self.card_pane_rect()
            {
                use crate::widgets::cover_card::{DOCK_GAP, rows_in_pane};
                let rows = rows_in_pane(card.size());
                let margin = self.card_margin_now().unwrap_or_default();
                // A side on a gap keeps no margin of its own.
                let beyond = |margin: f32| if margin > 0.0 { margin } else { DOCK_GAP };
                let (above, below) = (beyond(margin.top), beyond(margin.bottom));
                return Rectangle {
                    y: card.y + rows.spare.max(0.0) - above,
                    height: above + 2.0 * rows.padding + rows.height + below,
                    ..body
                };
            }
            // Drawn as large as the pane has room for (`pane_scale`).
            let height =
                Self::chrome_height(chrome) * Self::panel_scale(chrome, body.width, body.height);
            let spare = (body.height - height).max(0.0);
            return Rectangle {
                y: body.y + spare / 2.0,
                height,
                ..body
            };
        }
        let (x, width, top, bottom) = match place {
            ChromePlace::Window(_) => {
                let span = self.window_bar_span();
                (span.left, span.width, 0.0, self.window.height)
            }
            // Handled above.
            ChromePlace::Panel(_) => (0.0, 0.0, 0.0, 0.0),
            ChromePlace::Pane(pane, _) => {
                let origin = self.layout_grid_origin();
                let region = self
                    .layout
                    .regions(self.layout_grid_size())
                    .get(&pane)
                    .copied()
                    .unwrap_or_default();
                // Beside a sidebar docked on the same pane, which runs the
                // pane's height.
                let width = self.pane_body_width(pane, &region);
                let left = match self.pane_side_nav(pane) {
                    Some(SideEdge::Left) => region.width - width,
                    Some(SideEdge::Right) | None => 0.0,
                };
                (
                    origin.x + region.x + left,
                    width,
                    origin.y + region.y + self.pane_title_height(),
                    origin.y + region.y + region.height,
                )
            }
        };
        let height = Self::chrome_height(chrome);
        let y = match place.edge() {
            ChromeEdge::Top => top + outside + self.chrome_handle_height(chrome),
            ChromeEdge::Bottom => bottom - outside - height,
        };
        Rectangle {
            x,
            y,
            width,
            height,
        }
    }

    /// The window rectangle of `pane`'s body, where its panel is drawn: its
    /// region less the editor's title bar, its strip of tabs and the bars
    /// and sidebar docked on it.
    pub(crate) fn pane_body_rect(&self, pane: Pane) -> Rectangle {
        let origin = self.layout_grid_origin();
        let region = self
            .layout
            .regions(self.layout_grid_size())
            .get(&pane)
            .copied()
            .unwrap_or_default();
        let width = self.pane_body_width(pane, &region);
        let left = match self.pane_side_nav(pane) {
            Some(SideEdge::Left) => region.width - width,
            Some(SideEdge::Right) | None => 0.0,
        };
        let body_top = origin.y
            + region.y
            + self.pane_title_height()
            + self.pane_tabs_height(pane)
            + self.grid_pane_chrome(pane, ChromeEdge::Top);
        Rectangle {
            x: origin.x + region.x + left,
            y: body_top,
            width,
            height: self.pane_body_height(pane, &region),
        }
    }

    /// How many times its own size a bar is drawn as the panel of a pane
    /// whose body is `width` by `height`: the player bar grows with its pane
    /// (`player_bar::pane_scale`), the navigation keeps its size.
    fn panel_scale(chrome: Chrome, width: f32, height: f32) -> f32 {
        match chrome {
            Chrome::PlayerBar => crate::widgets::player_bar::pane_scale(width, height),
            Chrome::NavBar => 1.0,
        }
    }

    /// The space `pane` leaves around the Now Playing card as its panel:
    /// `PANE_MARGIN` on each side but one with another pane beyond it, where
    /// the gap between the two is the space (the two together read as a
    /// lopsided card). A side with the pane's own tabs, a docked bar, the
    /// sidebar or the editor's title bar (`editor`) keeps it. Read off the
    /// splits alone, not the fitted sizes, since the pane's minimum counts it.
    fn card_pane_margin(&self, pane: Pane, editor: bool) -> iced::Padding {
        /// Whether `pane` is under `node`, clearing `margin` on each of its
        /// sides that is on a gap: a split's gap is on its first side's
        /// right or bottom, whatever is split inside that side.
        fn clear_gaps(node: &pane_grid::Node, pane: Pane, margin: &mut iced::Padding) -> bool {
            match node {
                pane_grid::Node::Pane(this) => *this == pane,
                pane_grid::Node::Split { axis, a, b, .. } => {
                    let first = clear_gaps(a, pane, margin);
                    if !first && !clear_gaps(b, pane, margin) {
                        return false;
                    }
                    let side = match (axis, first) {
                        (Axis::Vertical, true) => &mut margin.right,
                        (Axis::Vertical, false) => &mut margin.left,
                        (Axis::Horizontal, true) => &mut margin.bottom,
                        (Axis::Horizontal, false) => &mut margin.top,
                    };
                    *side = 0.0;
                    true
                }
            }
        }
        let full = crate::widgets::cover_card::PANE_MARGIN;
        let mut margin = iced::Padding::new(full);
        clear_gaps(self.layout.grid.layout(), pane, &mut margin);
        let docked = |edge: ChromeEdge| {
            Chrome::ALL
                .into_iter()
                .any(|chrome| self.grid_chrome_place(chrome) == ChromePlace::Pane(pane, edge))
        };
        if editor || self.layout.tabs(pane).is_some() || docked(ChromeEdge::Top) {
            margin.top = full;
        }
        if docked(ChromeEdge::Bottom) {
            margin.bottom = full;
        }
        match self.pane_side_nav(pane) {
            Some(SideEdge::Left) => margin.left = full,
            Some(SideEdge::Right) => margin.right = full,
            None => {}
        }
        margin
    }

    /// Where the Now Playing card is drawn right now as a panel of its own,
    /// in window coordinates: its pane's body inside [`Self::card_pane_margin`].
    pub(crate) fn card_pane_rect(&self) -> Option<Rectangle> {
        let body = self.card_pane_body()?;
        let margin = self.card_margin_now()?;
        Some(Rectangle {
            x: body.x + margin.left,
            y: body.y + margin.top,
            width: (body.width - margin.x()).max(0.0),
            height: (body.height - margin.y()).max(0.0),
        })
    }

    /// The margin the Now Playing card's pane draws around it right now.
    pub(crate) fn card_margin_now(&self) -> Option<iced::Padding> {
        let pane = self.layout.pane_of(PanelKind::NowPlayingCard)?;
        Some(self.card_pane_margin(pane, self.layout.editing))
    }

    /// The pane body the Now Playing card's panel has right now; `None` while
    /// no pane draws it (none shows it, or the panes are not drawn).
    pub(crate) fn card_pane_body(&self) -> Option<Rectangle> {
        let ChromePlace::Panel(pane) = self.chrome_place(Chrome::PlayerBar) else {
            return None;
        };
        self.layout
            .has(PanelKind::NowPlayingCard)
            .then(|| self.pane_body_rect(pane))
    }

    /// Whether the player's pane, the card's or a bar's, stands along the
    /// page's top with something under it. By the pane, never by the room over
    /// the card's rows: that grows with the pane, and with the tabs or the bar
    /// on top of it.
    pub(crate) fn player_pane_along_the_top(&self) -> bool {
        let ChromePlace::Panel(pane) = self.chrome_place(Chrome::PlayerBar) else {
            return false;
        };
        let grid = self.layout_grid_size();
        self.layout
            .regions(grid)
            .get(&pane)
            .is_some_and(|region| region.y < 1.0 && region.y + region.height < grid.height - 1.0)
    }

    /// How many times its own size the player bar is drawn: 1 on an edge,
    /// and what its pane has room for where it is a pane's own panel.
    pub(crate) fn player_bar_scale(&self) -> f32 {
        let ChromePlace::Panel(pane) = self.chrome_place(Chrome::PlayerBar) else {
            return 1.0;
        };
        let regions = self.layout.regions(self.layout_grid_size());
        let Some(region) = regions.get(&pane) else {
            return 1.0;
        };
        if let Some(card) = self.card_pane_rect() {
            let (_, scale) = crate::widgets::cover_card::in_pane(card.size());
            return scale;
        }
        Self::panel_scale(
            Chrome::PlayerBar,
            self.pane_body_width(pane, region),
            self.pane_body_height(pane, region),
        )
    }

    /// Width `chrome` lays out against when it is docked on a pane; `None`
    /// along a window edge, where it has the content column's.
    pub(crate) fn chrome_pane_width(&self, chrome: Chrome) -> Option<f32> {
        match self.chrome_place(chrome) {
            ChromePlace::Window(_) => None,
            ChromePlace::Pane(..) | ChromePlace::Panel(_) => Some(self.chrome_rect(chrome).width),
        }
    }

    /// Height kept free at the window's bottom under what rides on the
    /// player bar (the bottom-band visualizer and its boat, the toast
    /// strip): up to the top of the player bar where it sits on a bottom
    /// edge, the window's or a pane's. With the bar on a top edge they ride
    /// on the window's bottom edge, over whatever is docked there.
    pub(crate) fn bottom_chrome_reserve(&self) -> f32 {
        let place = self.chrome_place(Chrome::PlayerBar);
        match place.edge() {
            ChromeEdge::Bottom => {
                let bar_top = self.chrome_rect(Chrome::PlayerBar).y
                    - self.chrome_handle_height(Chrome::PlayerBar);
                // Over a pane of the player's along the page's top there is no
                // place for them: the window's bottom, as under a player
                // docked along the top.
                let over_it = bar_top - self.layout_grid_origin().y;
                if self.player_pane_along_the_top()
                    || matches!(place, ChromePlace::Panel(_))
                        && over_it < super::bar_over_cover::TOAST_BAND
                {
                    return self.window_chrome_height(ChromeEdge::Bottom);
                }
                (self.window.height - bar_top).max(0.0)
            }
            ChromeEdge::Top => self.window_chrome_height(ChromeEdge::Bottom),
        }
    }

    /// The dock a bar carried to `cursor` (a window position) would take:
    /// the window's edge within [`WINDOW_EDGE_DROP_ZONE`] of the grid's top
    /// or bottom (and anywhere above or below the grid), else the nearer
    /// edge of the pane under the cursor. `None` over a gap, the sidebar or
    /// an empty pane, which no saved layout can name.
    pub(crate) fn chrome_drop_target(&self, cursor: Point) -> Option<ChromeDock> {
        let origin = self.layout_grid_origin();
        let size = self.layout_grid_size();
        if cursor.x < origin.x || cursor.x > origin.x + size.width {
            return None;
        }
        if cursor.y < origin.y + WINDOW_EDGE_DROP_ZONE {
            return Some(ChromeDock::Window(ChromeEdge::Top));
        }
        if cursor.y > origin.y + size.height - WINDOW_EDGE_DROP_ZONE {
            return Some(ChromeDock::Window(ChromeEdge::Bottom));
        }
        let local = Point::new(cursor.x - origin.x, cursor.y - origin.y);
        let regions = self.layout.regions(size);
        let (pane, region) = regions.iter().find(|(_, region)| region.contains(local))?;
        let kind = self.layout.grid.get(*pane).copied()?;
        if kind.repeats() {
            return None;
        }
        let edge = if local.y < region.center_y() {
            ChromeEdge::Top
        } else {
            ChromeEdge::Bottom
        };
        Some(ChromeDock::Pane(kind, edge))
    }

    /// The window rectangle the drop highlight draws for a bar carried to
    /// `dock`: a band along the edge it would take.
    pub(crate) fn chrome_drop_band(&self, dock: ChromeDock) -> Option<Rectangle> {
        let origin = self.layout_grid_origin();
        let size = self.layout_grid_size();
        let (area, edge) = match dock {
            ChromeDock::Default => return None,
            ChromeDock::Window(edge) => (Rectangle::new(origin, size), edge),
            ChromeDock::Pane(kind, edge) => {
                let pane = self.layout.pane_of(kind)?;
                let region = *self.layout.regions(size).get(&pane)?;
                (
                    Rectangle {
                        x: origin.x + region.x,
                        y: origin.y + region.y,
                        ..region
                    },
                    edge,
                )
            }
        };
        let height = DROP_BAND.min(area.height);
        Some(Rectangle {
            y: match edge {
                ChromeEdge::Top => area.y,
                ChromeEdge::Bottom => area.y + area.height - height,
            },
            height,
            ..area
        })
    }

    /// Height of the two bars together, which the slot-list arithmetic
    /// subtracts from a page's height itself, wherever they are docked.
    fn docked_chrome_height() -> f32 {
        top_chrome_height() + crate::widgets::player_bar::player_bar_reserve()
    }

    /// The pane grid's size: the content area between the bars docked along
    /// the window's edges, less the editor's banner.
    pub(crate) fn layout_grid_size(&self) -> Size {
        Size::new(
            self.grid_content_width(),
            (self.window.height
                - self.grid_window_chrome(ChromeEdge::Top)
                - self.grid_window_chrome(ChromeEdge::Bottom)
                - self.edit_banner_height())
            .max(0.0),
        )
    }

    /// The box a pane's body lays out against (see [`PaneBox`]): the pane's
    /// rectangle, less its title bar while the editor is open and the bars
    /// docked on it. The virtual height adds both bars back wherever they
    /// are docked, because the slot-list arithmetic subtracts both.
    fn pane_box(&self, pane: Pane) -> Option<PaneBox> {
        let regions = self.layout.regions(self.layout_grid_size());
        let region = regions.get(&pane)?;
        Some(PaneBox {
            width: self.pane_body_width(pane, region),
            height: self.pane_body_height(pane, region) + Self::docked_chrome_height(),
            // The default layout's one pane, drawn only under its open
            // editor, is still the whole content area's view.
            in_pane: !self.layout.is_single(),
        })
    }

    /// The panel `view`'s page renders in under the layout: its own when it
    /// is pinned, else the main pane (where it shows, or would after a
    /// switch to it).
    pub(super) fn view_panel_kind(&self, view: View) -> PanelKind {
        // A view behind another tab of its pane is sized for that pane,
        // where its tab would bring it up.
        pane_view_of(view)
            .map(PanelKind::View)
            .filter(|kind| self.layout.pane_of(*kind).is_some())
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
            in_pane: false,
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
            // A pinned view behind another tab of its pane is not drawn.
            // The main view is drawn only where a pane shows it.
            (self.layout.has_main() && self.layout.main_view == view)
                || self.layout.shows_pinned(view)
        } else {
            self.current_view == view
        }
    }

    /// Every view drawn right now (see [`Self::view_on_screen`]).
    pub(crate) fn views_on_screen(&self) -> Vec<View> {
        if self.layout_active() {
            let mut views = Vec::new();
            if self.layout.has_main() {
                views.push(self.layout.main_view);
            }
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
    /// Playing, or the Browsing Art pane while it shows the playing song): the
    /// Lyrics panel then keeps its frosted copy of that cover off the
    /// screen (`surface_cover`).
    pub(crate) fn playing_cover_panel_on_screen(&self) -> bool {
        self.now_playing_panel_on_screen() || self.artwork_pane_shows_playing()
    }

    /// Whether the Browsing Art pane is drawn right now.
    pub(crate) fn artwork_pane_on_screen(&self) -> bool {
        self.panel_on_screen(PanelKind::Artwork)
    }

    /// What the Browsing Art pane shows; `None` while it is not drawn.
    ///
    /// It is the artwork column of the view the keyboard is in
    /// (`current_view`, which a click on a pane that shows no view leaves
    /// alone, so the pane keeps its subject while the pointer works the
    /// navigation or the player bar). The Queue's own artwork panel is the
    /// playing song, so under the Queue the pane is Now Playing; and so it
    /// is wherever the focused view is not drawn in a pane (a layout whose
    /// panes show no view).
    pub(crate) fn artwork_pane_subject(&self) -> Option<ArtSubject> {
        if !self.artwork_pane_on_screen() {
            return None;
        }
        let view = self.current_view;
        let has_panel = match view {
            View::Albums
            | View::Artists
            | View::Songs
            | View::Genres
            | View::Playlists
            | View::Radios
            | View::Harbour => true,
            // The queue's panel is the playing song; Settings and the
            // playlist editor cover the panes.
            View::Queue | View::Settings | View::PlaylistEditor => false,
        };
        Some(if has_panel && self.view_on_screen(view) {
            ArtSubject::View(view)
        } else {
            ArtSubject::Playing
        })
    }

    /// Whether the Browsing Art pane is drawn and shows the playing song: it is
    /// then a now-playing surface like the Now Playing panel (the lyrics,
    /// the over-cover visualizer, the playing cover at full size).
    pub(crate) fn artwork_pane_shows_playing(&self) -> bool {
        self.artwork_pane_subject() == Some(ArtSubject::Playing)
    }

    /// Whether `view`'s artwork panel has a place to draw: its own column
    /// (whether that has room is the column's question), or, with the
    /// Browsing Art pane on screen, that pane while it follows `view`. The pane
    /// stands in for the column of every view in a pane, so a view it does
    /// not follow draws no panel at all, and what only that panel shows
    /// (Harbour's scene, the visualizer over a station's logo, an album's
    /// notes, the centred row's full-size cover) has nobody to show it to.
    /// The browsing panel's tab is no pane's view and keeps its own column
    /// (`library_page_chrome`), whatever the pane follows.
    pub(crate) fn view_artwork_shown(&self, view: View) -> bool {
        self.artwork_pane_subject()
            .is_none_or(|subject| subject == ArtSubject::View(view))
            || self.browsing_tab_shows(Some(view))
    }

    /// The tab the browsing panel draws right now. The panel can wait behind
    /// another view, with its tab's page drawn there instead.
    pub(crate) fn browsing_tab_drawn(&self) -> Option<BrowsingView> {
        (self.browsing_panel.as_ref())
            .filter(|_| self.split_view_active())
            .map(|panel| panel.active_view)
    }

    /// Whether the browsing panel is up (the split view) on the tab of
    /// `view` (`None`: the Similar tab, which is no `View`).
    pub(crate) fn browsing_tab_shows(&self, view: Option<View>) -> bool {
        self.browsing_tab_drawn()
            .is_some_and(|tab| tab.view() == view)
    }

    /// Whether a panel on screen needs the playing cover at full size: the
    /// two that show it, and Lyrics, whose backdrop is that cover frosted.
    /// Without the Queue view's centred-row prefetch nothing else loads it.
    pub(crate) fn playing_art_panel_on_screen(&self) -> bool {
        self.playing_cover_panel_on_screen() || self.panel_on_screen(PanelKind::Lyrics)
    }

    /// Whether anything on screen draws the playing cover at full size:
    /// Theater Mode, a pane that shows it or frosts it
    /// ([`Self::playing_art_panel_on_screen`]), or the queue's own artwork
    /// panel, which locks to the playing cover while it plays, or the Now
    /// Playing card, whose small cover is made from it. The one test
    /// for loading that cover when the song or its cover key changes.
    pub(crate) fn playing_cover_drawn_full_size(&self) -> bool {
        self.theater.active
            || self.playing_art_panel_on_screen()
            || self.queue_artwork_on_screen()
            || self.card_small_cover_on_screen()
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

    /// Whether the queue's page has its artwork panel (the playing cover
    /// with the lyrics and the visualizer over it) beside its list, where it
    /// is drawn or would be.
    ///
    /// Only where the queue fills the content area: the default layout, the
    /// only pane of a layout, the focused view of a window too small for
    /// the panes, the zoomed split view. In a pane beside other panes
    /// (`PaneBox::in_pane`), pinned or as the main view, it is the list
    /// alone: the cover, the lyrics and the visualizer are panels to put
    /// beside it, at the size the user gives them, and a pane added for the
    /// queue once grew a second column whenever the window made it wide
    /// enough. The main pane follows the same rule so that a pane looks the
    /// same before and after it takes the main role
    /// ([`Self::adopt_main_pane`]). A Now Playing panel needs
    /// another pane, so the queue never draws its panel beside one.
    pub(crate) fn queue_has_artwork_panel(&self) -> bool {
        !self.view_box(View::Queue).in_pane
    }

    /// Whether the queue's artwork panel is drawn right now
    /// ([`Self::queue_has_artwork_panel`]). Whether it has room there is the
    /// artwork column's own question.
    pub(crate) fn queue_artwork_on_screen(&self) -> bool {
        self.view_on_screen(View::Queue) && self.queue_has_artwork_panel()
    }

    /// The one panel that draws the over-cover visualizer while the pane
    /// grid is up: the Visualizer panel, else Now Playing, else the Browsing Art
    /// pane while it shows the playing song, else the queue's artwork
    /// panel, else the Radios view's panel where that is drawn (every place
    /// that slot renders, in that order). `None` while one view fills the
    /// content area, or with none of them in a pane.
    pub(crate) fn over_cover_host(&self) -> Option<OverCoverHost> {
        self.over_cover_host_with(self.layout.layers)
    }

    /// [`Self::over_cover_host`] as it would be with the cover panels
    /// drawing the layers `layers` says: a cover panel that leaves the
    /// visualizer off is passed over for the next in the order.
    fn over_cover_host_with(&self, layers: PanelLayers) -> Option<OverCoverHost> {
        // Theater Mode draws its own panel alone, over the panes.
        if self.theater.active || !self.layout_active() {
            return None;
        }
        let takes = |panel| layers.shows(panel, PlayingLayer::Visualizer);
        // The station's panel the Browsing Art pane draws while it follows
        // Radios is that pane's.
        let radios_in_art = self.artwork_pane_subject() == Some(ArtSubject::View(View::Radios));
        if self.layout.has(PanelKind::Visualizer) {
            Some(OverCoverHost::Visualizer)
        } else if self.layout.has(PanelKind::NowPlaying) && takes(PanelKind::NowPlaying) {
            Some(OverCoverHost::NowPlaying)
        } else if self.artwork_pane_shows_playing() && takes(PanelKind::Artwork) {
            Some(OverCoverHost::Artwork)
        } else if self.queue_artwork_on_screen() {
            Some(OverCoverHost::Queue)
        } else if self.view_on_screen(View::Radios)
            && self.view_artwork_shown(View::Radios)
            && (!radios_in_art || takes(PanelKind::Artwork))
        {
            Some(OverCoverHost::Radios)
        } else {
            None
        }
    }

    /// Whether `panel` would draw the over-cover visualizer itself with the
    /// cover panels drawing the layers `layers` says
    /// ([`Self::over_cover_host_with`]): Now Playing on screen beside no
    /// Visualizer panel, or the Browsing Art pane while it shows the playing
    /// song and neither of those is on screen, or while it follows Radios
    /// and the station's panel it draws there hosts it. False for every
    /// other panel.
    fn panel_hosts_visualizer_with(&self, panel: PanelKind, layers: PanelLayers) -> bool {
        match (panel, self.over_cover_host_with(layers)) {
            (PanelKind::NowPlaying, Some(OverCoverHost::NowPlaying))
            | (PanelKind::Artwork, Some(OverCoverHost::Artwork)) => true,
            // The station's panel is in the pane only while the pane
            // follows Radios; the browsing panel's Radios tab keeps its own.
            (PanelKind::Artwork, Some(OverCoverHost::Radios)) => {
                self.artwork_pane_subject() == Some(ArtSubject::View(View::Radios))
            }
            _ => false,
        }
    }

    /// Whether `panel` would draw the lyrics with the cover panels drawing
    /// the layers `layers` says ([`Self::lyrics_host_with`]): Now Playing
    /// on screen beside no Lyrics panel, or the Browsing Art pane while it
    /// shows the playing song and neither of those takes them. False for
    /// every other panel.
    fn panel_hosts_lyrics_with(&self, panel: PanelKind, layers: PanelLayers) -> bool {
        let host = match panel {
            PanelKind::NowPlaying => LyricsHost::NowPlaying,
            PanelKind::Artwork => LyricsHost::Artwork,
            _ => return false,
        };
        self.lyrics_host_with(layers) == Some(host)
    }

    /// Let the cover pane `panel` draw `layer` over its cover, or leave it
    /// to the next panel in the layer's order (or to none): a row of its
    /// menu's Over the Cover group. The layer stays on in Theater Mode and
    /// on every other surface. Kept in the layout, so it is saved with it.
    pub(crate) fn set_panel_layer(
        &mut self,
        panel: PanelKind,
        layer: PlayingLayer,
        shown: bool,
    ) -> Task<Message> {
        if !PanelLayers::takes_layers(panel) || self.layout.layers.shows(panel, layer) == shown {
            return Task::none();
        }
        self.layout.layers.set(panel, layer, shown);
        self.pane_layout_changed()
    }

    /// Whether `panel` would draw `layer` if it let itself: what its
    /// menu's Over the Cover row for that layer is about. False while a
    /// panel of the layer's own (Lyrics, Visualizer) or a panel before it in
    /// the layer's order takes the layer, or the visualizer's placement puts
    /// it in the Now Playing card or the bottom band, where the row would
    /// change nothing on screen.
    pub(crate) fn panel_could_host(&self, panel: PanelKind, layer: PlayingLayer) -> bool {
        let mut layers = self.layout.layers;
        layers.set(panel, layer, true);
        match layer {
            PlayingLayer::Lyrics => self.panel_hosts_lyrics_with(panel, layers),
            PlayingLayer::Visualizer => {
                self.mode_goes_over_covers(self.settings.visualization_mode)
                    && self.panel_hosts_visualizer_with(panel, layers)
            }
        }
    }

    /// Whether `mode`'s placement leaves the visualizer to the cover panels:
    /// neither the Now Playing card nor the bottom band has it.
    fn mode_goes_over_covers(&self, mode: VisualizationMode) -> bool {
        let slots = self.visualizer_slots_for(mode, &self.visualizer_config.read());
        slots.card.is_none() && slots.bottom_band.is_none()
    }

    /// Whether `panel`'s menu steps the visualizer: the cover that draws it,
    /// or the one that would while it plays in the Now Playing card or the
    /// bottom band. What this cover's own layer says is about its picture
    /// alone, so there it takes no modes off the menu. Off plays nowhere, so
    /// it asks where any mode would: the menu that turned the visualizer off
    /// can turn it on again.
    pub(crate) fn panel_steps_visualizer(&self, panel: PanelKind) -> bool {
        let mode = self.settings.visualization_mode;
        let over_covers = if mode == VisualizationMode::Off {
            VisualizationMode::ALL
                .into_iter()
                .all(|mode| self.mode_goes_over_covers(mode))
        } else {
            self.mode_goes_over_covers(mode)
        };
        let mut layers = self.layout.layers;
        if !over_covers {
            layers.set(panel, PlayingLayer::Visualizer, true);
        }
        self.panel_hosts_visualizer_with(panel, layers)
    }

    /// Whether the Visualizer panel has the visualizer: it is on screen and
    /// Theater Mode is not covering it. The panel takes whatever mode is
    /// active, a Bars or Lines placed in the bottom band included (a pane
    /// made for the visualizer is where it goes), at the pane's full height.
    pub(crate) fn visualizer_panel_hosts(&self) -> bool {
        self.over_cover_host() == Some(OverCoverHost::Visualizer)
    }

    /// The one panel that draws the lyrics while the pane grid is up: the
    /// Lyrics panel, else Now Playing, else the Browsing Art pane while it shows
    /// the playing song, else the queue's artwork panel. The
    /// sheet's scroll and sweep are one state, so it draws in one place.
    /// `None` while one view fills the content area or in Theater Mode.
    pub(crate) fn lyrics_host(&self) -> Option<LyricsHost> {
        self.lyrics_host_with(self.layout.layers)
    }

    /// [`Self::lyrics_host`] as it would be with the cover panels drawing
    /// the layers `layers` says.
    fn lyrics_host_with(&self, layers: PanelLayers) -> Option<LyricsHost> {
        if self.theater.active || !self.layout_active() {
            return None;
        }
        let takes = |panel| layers.shows(panel, PlayingLayer::Lyrics);
        if self.layout.has(PanelKind::Lyrics) {
            Some(LyricsHost::Lyrics)
        } else if self.layout.has(PanelKind::NowPlaying) && takes(PanelKind::NowPlaying) {
            Some(LyricsHost::NowPlaying)
        } else if self.artwork_pane_shows_playing() && takes(PanelKind::Artwork) {
            Some(LyricsHost::Artwork)
        } else if self.queue_artwork_on_screen() {
            Some(LyricsHost::Queue)
        } else {
            None
        }
    }

    /// Whether the Track Info panel is on screen with room for the song's
    /// details under its name. The panel draws by this and the tick fetches
    /// by it, so a pane too short for the table costs no request.
    pub(crate) fn track_info_lists_details(&self) -> bool {
        if self.theater.active || !self.panel_on_screen(PanelKind::TrackInfo) {
            return false;
        }
        let Some(pane) = self.layout.pane_of(PanelKind::TrackInfo) else {
            return false;
        };
        self.layout
            .regions(self.layout_grid_size())
            .get(&pane)
            .is_some_and(|region| {
                self.pane_body_height(pane, region) >= TRACK_INFO_TABLE_MIN_HEIGHT
            })
    }

    /// The queue song the Track Info panel names, by id; `None` for a
    /// station or with nothing loaded.
    pub(crate) fn track_info_song(&self) -> Option<&str> {
        if self.playback.title.is_empty() {
            return None;
        }
        self.playing().song_id()
    }

    /// Ask for the playing song's details when the Track Info panel lists
    /// them and does not have them (`TrackInfoState::plan`). Run from the
    /// playback tick, so a song change, the panel coming on screen and a
    /// pane dragged tall enough all get there with no hook of their own.
    ///
    /// The rows are the ones Get Info shows, read fresh from the server
    /// like the queue's Get Info: the queue's own copy of a song can
    /// predate fields the table lists.
    pub(crate) fn track_info_tick(&mut self) -> Option<Task<Message>> {
        self.app_service.as_ref()?;
        let song = self
            .track_info_lists_details()
            .then(|| self.track_info_song().map(str::to_string))
            .flatten();
        let song_id = self.track_info.plan(song.as_deref())?;
        let asked = song_id.clone();
        Some(self.shell_task(
            move |shell| async move {
                let api = shell.songs_api().await?;
                let song = api.load_song_by_id(&song_id).await?;
                Ok(nokkvi_data::types::info_modal::InfoModalItem::from_song(&song).properties())
            },
            move |result: Result<Vec<(String, String)>, anyhow::Error>| match result {
                Ok(rows) => Message::Layout(LayoutMessage::TrackInfoLoaded(asked, Some(rows))),
                Err(error) => {
                    crate::update::components::session_expired_message(&error).unwrap_or_else(
                        || {
                            warn!(" [LAYOUT] Track Info: the song's details did not load: {error}");
                            Message::Layout(LayoutMessage::TrackInfoLoaded(asked, None))
                        },
                    )
                }
            },
        ))
    }

    /// What the Track Info panel has to show; `None` with nothing loaded
    /// (the panel then says so).
    pub(crate) fn track_info_lines(&self) -> Option<TrackInfoLines> {
        let playback = &self.playback;
        let (first, second, third, is_radio) = match &self.active_playback {
            crate::state::ActivePlayback::Radio(state) => (
                state.station.name.clone(),
                state.icy_title.clone().unwrap_or_default(),
                state.icy_artist.clone().unwrap_or_default(),
                true,
            ),
            crate::state::ActivePlayback::Queue => (
                playback.title.clone(),
                playback.artist.clone(),
                playback.album.clone(),
                false,
            ),
        };
        if first.is_empty() {
            return None;
        }
        let format = crate::widgets::format_info::format_audio_info_split(
            &playback.format_suffix,
            playback.sample_rate as f32 / 1000.0,
            playback.bitrate,
        )
        .map(|(codec, kbps)| match kbps {
            Some(kbps) => format!("{codec} \u{b7} {kbps}"),
            None => codec,
        });
        Some(TrackInfoLines {
            first,
            second,
            third,
            format,
            is_radio,
        })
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
            ) | (Some(LyricsHost::Artwork), Some(OverCoverHost::Artwork))
                | (Some(LyricsHost::Queue), Some(OverCoverHost::Queue))
        )
    }

    /// Whether `panel` leaves the lyrics to another panel, or to none
    /// (a cover pane that draws no lyrics, [`Self::lyrics_host`]). Never
    /// without panes or in Theater Mode, where one panel draws everything.
    pub(crate) fn lyrics_yields(&self, panel: LyricsHost) -> bool {
        !self.theater.active && self.layout_active() && self.lyrics_host() != Some(panel)
    }

    /// Whether `panel` leaves the over-cover visualizer to another panel, or
    /// to none ([`Self::over_cover_host`]). Never without panes or in
    /// Theater Mode, where only one of them is drawn at a time.
    pub(crate) fn over_cover_yields(&self, panel: OverCoverHost) -> bool {
        !self.theater.active && self.layout_active() && self.over_cover_host() != Some(panel)
    }

    /// The window y of the bottom edge of the pane that draws the over-cover
    /// visualizer ([`Self::over_cover_host`]). `None` while one view fills
    /// the content area.
    pub(crate) fn over_cover_pane_floor(&self) -> Option<f32> {
        let host = match self.over_cover_host()? {
            OverCoverHost::Visualizer => PanelKind::Visualizer,
            OverCoverHost::NowPlaying => PanelKind::NowPlaying,
            OverCoverHost::Artwork => PanelKind::Artwork,
            OverCoverHost::Queue => self.view_panel_kind(View::Queue),
            // The station's panel is in the Browsing Art pane while that
            // follows Radios, else in the view's own column.
            OverCoverHost::Radios if self.artwork_pane_on_screen() => PanelKind::Artwork,
            OverCoverHost::Radios => self.view_panel_kind(View::Radios),
        };
        let pane = self.layout.pane_of(host)?;
        let regions = self.layout.regions(self.layout_grid_size());
        let region = regions.get(&pane)?;
        // A bar docked on the pane's bottom edge is under the panel.
        Some(
            self.layout_grid_origin().y + region.y + region.height
                - self.grid_pane_chrome(pane, ChromeEdge::Bottom),
        )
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
        // The keyboard steers a list that is drawn: a pinned view behind
        // another tab of its pane hands it to the main pane's.
        if self.layout.is_pinned(self.current_view) && !self.layout.shows_pinned(self.current_view)
        {
            self.current_view = self.layout.main_view;
        }
        if self.layout.has_main() {
            // The main view has its pane: nothing opens over the panes.
            self.layout.main_zoomed = false;
        } else if pane_view_of(self.current_view).is_some()
            && !self.layout.is_pinned(self.current_view)
            && !self.main_view_zoomed()
            && let Some(view) = self.first_pinned_view_on_screen()
        {
            // No main pane, and the focused view is not up over the panes:
            // the keyboard goes to a list that is drawn, when there is one.
            self.current_view = view;
        }
    }

    /// The pinned view shown in the first pane in reading order (top to
    /// bottom, then left to right); `None` when no pane shows a view.
    fn first_pinned_view_on_screen(&self) -> Option<View> {
        let regions = self.layout.regions(self.layout_grid_size());
        self.layout
            .grid
            .iter()
            .filter_map(|(pane, kind)| match kind {
                PanelKind::View(pane_view) => regions
                    .get(pane)
                    .map(|region| (view_of(*pane_view), *region)),
                PanelKind::Main
                | PanelKind::NowPlaying
                | PanelKind::Visualizer
                | PanelKind::Lyrics
                | PanelKind::Artwork
                | PanelKind::TrackInfo
                | PanelKind::MetadataStrip
                | PanelKind::SeekBar
                | PanelKind::PlayerBar
                | PanelKind::NowPlayingCard
                | PanelKind::Navigation
                | PanelKind::Empty => None,
            })
            .min_by(|(_, a), (_, b)| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)))
            .map(|(view, _)| view)
    }

    /// `view` took the keyboard: when it is kept as a tab of a pane behind
    /// another tab, bring its tab up (and save which tab is up).
    pub(crate) fn reveal_view_tab(&mut self, view: View) {
        let Some(kind) = pane_view_of(view).map(PanelKind::View) else {
            return;
        };
        if self.layout.has(kind) {
            return;
        }
        if let Some(pane) = self.layout.pane_of(kind)
            && self.layout.show_tab(pane, kind)
        {
            debug!(" [LAYOUT] tab {kind:?} comes up for the view switch");
            self.persist_pane_layout();
        }
    }

    /// Move the docks saved under the panel `from` to `to`: the pane they
    /// are on is about to hold `to` and no longer `from`.
    fn retarget_docks(&mut self, from: PanelKind, to: PanelKind) {
        self.layout.chrome.retarget(from, to);
    }

    // =========================================================================
    // Focus
    // =========================================================================

    /// The view a pane shows; `None` for a pane that shows no view.
    pub(super) fn pane_view(&self, pane: Pane) -> Option<View> {
        match self.layout.grid.get(pane)? {
            PanelKind::Main => Some(self.layout.main_view),
            PanelKind::View(pane_view) => Some(view_of(*pane_view)),
            PanelKind::NowPlaying
            | PanelKind::Visualizer
            | PanelKind::Lyrics
            | PanelKind::Artwork
            | PanelKind::TrackInfo
            | PanelKind::MetadataStrip
            | PanelKind::SeekBar
            | PanelKind::PlayerBar
            | PanelKind::NowPlayingCard
            | PanelKind::Navigation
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
    pub(super) fn focus_view(&mut self, view: View) {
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
        let ring = self.show_focus_ring();
        // The card stands in a layer over the grid, so a search field under
        // it never sees the press that takes the keyboard off it.
        if self.layout.pane_of(PanelKind::NowPlayingCard) == Some(pane) {
            return Task::batch([super::components::unfocus_all(), ring]);
        }
        ring
    }

    /// The pane held by its title bar, from the press on. `pane_grid` stops
    /// drawing a pane in the grid the moment it is picked and paints it as
    /// an overlay clipped to a box that starts at the grab point (a TODO in
    /// the widget), so even a pane held still shows only what lies right of
    /// and below the cursor. The grid therefore draws nothing for a held
    /// pane, and `pane_drag_layers` draws its place (and, once it moves,
    /// a tag at the cursor).
    pub(crate) fn lifted_pane(&self) -> Option<Pane> {
        self.layout.dragging
    }

    /// Whether the held pane has been carried past the deadband: a press
    /// and release in place moves nothing, and shows no tag.
    pub(crate) fn pane_carried(&self) -> bool {
        let cursor = self.cross_pane_drag.last_cursor_position;
        self.layout.dragging.is_some()
            && cursor.distance(self.layout.drag_origin) > crate::state::PANE_LIFT_DISTANCE
    }

    /// Whether the ring around the focused pane is drawn: for a while after
    /// a key press or a pane click ([`FOCUS_RING_LINGER`]), and all the
    /// time in the layout editor. An idle window shows none.
    pub(crate) fn focus_ring_shown(&self) -> bool {
        self.layout.editing || self.layout.ring_until.is_some()
    }

    /// The user pressed a key or clicked in a pane: bring the focus ring up
    /// (or keep it up) for [`FOCUS_RING_LINGER`]. Nothing without panes.
    pub(crate) fn show_focus_ring(&mut self) -> Task<Message> {
        if self.layout.is_single() {
            return Task::none();
        }
        self.layout.ring_until = Some(std::time::Instant::now() + FOCUS_RING_LINGER);
        if self.layout.ring_timer {
            // The running timer finds the later deadline and re-arms.
            return Task::none();
        }
        self.layout.ring_timer = true;
        Self::focus_ring_timer(FOCUS_RING_LINGER)
    }

    fn focus_ring_timer(wait: Duration) -> Task<Message> {
        Task::perform(async move { tokio::time::sleep(wait).await }, |()| {
            Message::Layout(LayoutMessage::FocusRingTick)
        })
    }

    /// The focus ring's timer ran out: hide the ring, or wait out what an
    /// interaction since then added.
    fn handle_focus_ring_tick(&mut self) -> Task<Message> {
        let now = std::time::Instant::now();
        match self.layout.ring_until {
            Some(until) if until > now => Self::focus_ring_timer(until - now),
            Some(_) | None => {
                self.layout.ring_until = None;
                self.layout.ring_timer = false;
                Task::none()
            }
        }
    }

    /// Move the keyboard to the nearest pane showing a view in `direction`
    /// ([`Self::view_pane_towards`]).
    fn handle_focus_neighbour(&mut self, direction: Direction) -> Task<Message> {
        // Theater Mode hides the panes: the keyboard does not move unseen.
        if self.theater.active {
            return Task::none();
        }
        let Some(pane) = self.focused_pane() else {
            return Task::none();
        };
        if let Some(view) = self
            .view_pane_towards(pane, direction)
            .and_then(|next| self.pane_view(next))
        {
            self.focus_view(view);
        }
        // Up even when nothing lay that way: it says where the keyboard is.
        self.show_focus_ring()
    }

    /// The pane showing a view that lies in `direction` of `from`, by where
    /// the panes are on screen: of the panes wholly on that side, one
    /// straight across (sharing some of `from`'s extent on the other axis)
    /// before one that is only diagonal, then the nearest, then the one
    /// whose centre is nearest `from`'s, then reading order.
    ///
    /// Panes with no list (Now Playing, Lyrics, Visualizer, an empty
    /// pane) are never candidates and never in the way. `pane_grid`'s own
    /// `adjacent` is not used: it answers with the one pane touching the
    /// corner of `from`, so a walk along it runs along that edge only, and
    /// a list further down the next column was never reached.
    fn view_pane_towards(&self, from: Pane, direction: Direction) -> Option<Pane> {
        let regions = self.layout.regions(self.layout_grid_size());
        let here = *regions.get(&from)?;
        // (start, length) of a rectangle along the axis of travel, and
        // across it.
        let spans = |rect: &Rectangle| match direction {
            Direction::Left | Direction::Right => ((rect.x, rect.width), (rect.y, rect.height)),
            Direction::Up | Direction::Down => ((rect.y, rect.height), (rect.x, rect.width)),
        };
        let ((here_at, here_len), (here_side, here_side_len)) = spans(&here);
        regions
            .iter()
            .filter(|(pane, _)| **pane != from && self.pane_view(**pane).is_some())
            .filter_map(|(pane, rect)| {
                let ((at, len), (side, side_len)) = spans(rect);
                // How far past `from`'s edge the pane starts. Half a pixel
                // of slack: the regions are rounded to whole pixels.
                let gap = match direction {
                    Direction::Right | Direction::Down => at - (here_at + here_len),
                    Direction::Left | Direction::Up => here_at - (at + len),
                };
                if gap < -0.5 {
                    return None;
                }
                // How far apart the two are across the axis of travel: none
                // when they share some of it.
                let shared = (here_side + here_side_len).min(side + side_len) - here_side.max(side);
                let apart = (-shared).max(0.0);
                let off_centre =
                    ((side + side_len / 2.0) - (here_side + here_side_len / 2.0)).abs();
                Some((
                    *pane,
                    [
                        apart.min(1.0).ceil(),
                        gap,
                        apart,
                        off_centre,
                        rect.y,
                        rect.x,
                    ],
                ))
            })
            .min_by(|(_, a), (_, b)| {
                a.iter()
                    .zip(b)
                    .map(|(a, b)| a.total_cmp(b))
                    .find(|order| order.is_ne())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(pane, _)| pane)
    }

    // =========================================================================
    // Editing
    // =========================================================================

    pub(crate) fn handle_layout(&mut self, msg: LayoutMessage) -> Task<Message> {
        // The panes as they are, for an edit to be taken back to
        // (`Self::panes_keep_room`).
        let guard = self.pane_guard();
        match msg {
            LayoutMessage::PaneClicked(pane) => self.handle_pane_clicked(pane),
            LayoutMessage::FocusNeighbour(direction) => self.handle_focus_neighbour(direction),
            LayoutMessage::Resized(event) => {
                // A step of a drag that began before the lock went on (or
                // before the editor closed) moves nothing and arms no save.
                if !self.pane_gaps_resize() {
                    return Task::none();
                }
                // A side kept square has the size its shape gives it: its
                // divider is not the user's to drag.
                if self
                    .layout
                    .fixed
                    .get(&event.split)
                    .is_some_and(|side| side.is_square())
                {
                    return Task::none();
                }
                // Nor beside a Player Bar pane stepping aside for the lifted
                // bar (Over the Cover): it moves nothing now, and a saved
                // drag would bring the pane back at that share.
                if self.layout.collapsed.iter().any(|&pane| {
                    self.bar_pane_steps_aside(pane)
                        && self
                            .pane_parent_split(pane)
                            .is_some_and(|(split, ..)| split == event.split)
                }) {
                    return Task::none();
                }
                // Where the user put the divider is the split's intent; the
                // panes' minimums hold it back where it would squeeze one
                // (`fit_panes`), so it stops at the limit and no further.
                let _ = self.layout.intent.insert(event.split, event.ratio);
                // A side kept at a pixel size is dragged to a new size.
                if let Some(side) = self.layout.fixed.get(&event.split).copied()
                    && side.pixels().is_some()
                    && let Some(length) = self.split_length(event.split)
                {
                    let first = length * event.ratio - PANE_SPACING / 2.0;
                    let px = if side.first {
                        first
                    } else {
                        length - PANE_SPACING - first
                    };
                    let kept = FixedSide::px(side.first, px).clamped();
                    let _ = self.layout.fixed.insert(event.split, kept);
                }
                self.fit_panes();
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
                    self.layout.drag_origin = self.cross_pane_drag.last_cursor_position;
                    Task::none()
                }
                pane_grid::DragEvent::Dropped { pane, target } => {
                    self.layout.dragging = None;
                    self.layout.grid.drop(pane, target);
                    if !self.panes_keep_room(guard) {
                        // Put back as it was, with nothing carried.
                        self.layout.dragging = None;
                        return Task::none();
                    }
                    self.pane_layout_changed()
                }
                pane_grid::DragEvent::Canceled { .. } => {
                    self.layout.dragging = None;
                    Task::none()
                }
            },
            LayoutMessage::Split(pane, axis) => {
                if self.layout_is_full() {
                    return Task::none();
                }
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
                if !self.panes_keep_room(guard) {
                    return Task::none();
                }
                self.pane_layout_changed()
            }
            LayoutMessage::SplitPlayerBar(axis) => {
                // Only the docked bar under its handle: a bar that is a
                // pane already (shown, or behind a tab) has that pane's
                // title bar to split it by.
                if !self.chrome_handles_shown() || self.layout.bar_panel().is_some() {
                    return Task::none();
                }
                let now = self.layout.layout();
                // Two more panels: the bar's own, and the split's.
                if now.leaves().len() + 2 > MAX_PANES {
                    self.toast_warn(format!("A layout holds at most {MAX_PANES} panels"));
                    return Task::none();
                }
                // As high as the bar is while the grid is drawn, so it
                // looks as it did on its edge.
                let (player, band) = self.player_panel();
                let layout = now.with_player_bar_split(player, axis, band, PANE_SPACING);
                self.layout.set_layout(&layout);
                if !self.panes_keep_room(guard) {
                    return Task::none();
                }
                self.pane_layout_changed()
            }
            LayoutMessage::Close(pane) => {
                let Some(kind) = self.layout.grid.get(pane).copied() else {
                    return Task::none();
                };
                if kind == PanelKind::Main
                    && let Some((heir, pane_view)) = self.main_pane_heir()
                {
                    return self.close_main_pane(pane, heir, pane_view, guard);
                }
                if self.layout.grid.close(pane).is_none() {
                    return Task::none();
                }
                // The tabs behind the one shown go with their pane.
                self.layout.stacks.remove(&pane);
                // A bar that was docked on the pane goes back to the
                // window's edge, which takes its height from every pane.
                if !self.panes_keep_room(guard) {
                    return Task::none();
                }
                self.release_focus_from(kind);
                self.pane_layout_changed()
            }
            LayoutMessage::ShowTab(pane, kind) => self.show_pane_tab(pane, kind),
            LayoutMessage::CycleTab(forward) => {
                // Theater Mode and a single view hide the panes: nothing
                // changes unseen.
                if self.theater.active || !self.layout_active() {
                    return Task::none();
                }
                let Some(pane) = self.tab_keys_pane() else {
                    return Task::none();
                };
                let (Some(tabs), Some(shown)) =
                    (self.layout.tabs(pane), self.layout.grid.get(pane).copied())
                else {
                    return Task::none();
                };
                let at = tabs.iter().position(|tab| *tab == shown).unwrap_or(0);
                let step = if forward { 1 } else { tabs.len() - 1 };
                let next = tabs[(at + step) % tabs.len()];
                self.show_pane_tab(pane, next)
            }
            LayoutMessage::PickTab(pane) => {
                self.layout.adding_tab = if self.layout.adding_tab == Some(pane) {
                    None
                } else {
                    (self.layout.editing && self.layout.grid.get(pane).is_some()).then_some(pane)
                };
                // One picker at a time has the pane's body.
                self.layout.choosing_panel = None;
                Task::none()
            }
            LayoutMessage::PickPanel(pane) => {
                self.layout.choosing_panel = if self.layout.choosing_panel == Some(pane) {
                    None
                } else {
                    (self.layout.editing && self.layout.grid.get(pane).is_some()).then_some(pane)
                };
                self.layout.adding_tab = None;
                Task::none()
            }
            LayoutMessage::AddTab(pane, kind) => {
                let Some(shown) = self.layout.grid.get(pane).copied() else {
                    return Task::none();
                };
                // The main view keeps a pane to itself (it is never a tab),
                // and an empty pane is filled, not stacked.
                if shown == PanelKind::Main
                    || kind == PanelKind::Main
                    || shown.repeats()
                    || kind.repeats()
                {
                    return Task::none();
                }
                if let Err(reason) = self.layout.layout().can_place(kind, PanelKind::Empty) {
                    self.toast_warn(reason.to_string());
                    return Task::none();
                }
                if self.layout_is_full() {
                    return Task::none();
                }
                self.layout.add_tab(pane, kind);
                // The strip of tabs a first second tab brings needs a row.
                if !self.panes_keep_room(guard) {
                    return Task::none();
                }
                self.layout.last_stack = Some(pane);
                self.tab_took_over(shown, kind);
                self.pane_layout_changed()
            }
            LayoutMessage::RemoveTab(pane, kind) => {
                let Some(shown) = self.layout.grid.get(pane).copied() else {
                    return Task::none();
                };
                // A bar docked on the pane is saved under its first tab.
                let first = self
                    .layout
                    .tabs(pane)
                    .and_then(|tabs| tabs.first().copied());
                if !self.layout.remove_tab(pane, kind) {
                    return Task::none();
                }
                if first == Some(kind)
                    && let Some(now_first) = self
                        .layout
                        .tabs(pane)
                        .and_then(|tabs| tabs.first().copied())
                        .or_else(|| self.layout.grid.get(pane).copied())
                {
                    self.retarget_docks(kind, now_first);
                }
                if shown == kind {
                    self.release_focus_from(kind);
                }
                self.pane_layout_changed()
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
                if let Some(slot) = self.layout.grid.get_mut(pane) {
                    *slot = kind;
                }
                // The pane starts over with one panel: its other tabs go.
                self.layout.stacks.remove(&pane);
                // A bar docked on this pane stays on it under its new panel
                // (an empty pane has no name to dock on: the bar goes back,
                // which is why the title bar's "Choose another panel" picks
                // in place, `PickPanel`, and never empties the pane first).
                if !kind.repeats() {
                    self.retarget_docks(current, kind);
                }
                if !self.panes_keep_room(guard) {
                    return Task::none();
                }
                self.release_focus_from(current);
                self.pane_layout_changed()
            }
            LayoutMessage::ApplyPreset(key) => match self.preset_layout(key) {
                Ok(layout) => {
                    if guard.fitted && !self.layout_would_fit(&layout) {
                        self.toast_warn("The window is too small for that layout");
                        return Task::none();
                    }
                    self.pick_pane_layout(&layout)
                }
                Err(error) => {
                    warn!(" [LAYOUT] preset {key:?} did not parse: {error}");
                    Task::none()
                }
            },
            LayoutMessage::ApplySaved(name) => {
                let Some(layout) = self.saved_layouts().get(&name).map(|s| s.layout.clone()) else {
                    return Task::none();
                };
                if guard.fitted && !self.layout_would_fit(&layout) {
                    self.toast_warn("The window is too small for that layout");
                    return Task::none();
                }
                self.pick_pane_layout(&layout)
            }
            LayoutMessage::SaveAs => {
                // Offer the name of the saved layout on screen, so saving
                // again after an edit updates it. Only a layout that is what
                // is saved under the name: one whose view pane took the main
                // role since keeps its chip lit, but Enter on its name would
                // replace the saved layout with what a nav click made of it.
                let current = self.exact_saved_layout().unwrap_or_default();
                self.text_input_dialog.open(
                    "Save Layout",
                    current,
                    "A name for this layout",
                    crate::widgets::text_input_dialog::TextInputDialogAction::SaveLayout,
                );
                // Straight into the name: the chip was the click.
                crate::widgets::focus_text_input(crate::widgets::text_input_dialog::DIALOG_INPUT_ID)
            }
            LayoutMessage::SaveNamed(name) => {
                let _stored = self.save_layout_as(&name);
                Task::none()
            }
            LayoutMessage::DeleteSaved(name) => {
                self.delete_saved_layout(&name);
                Task::none()
            }
            LayoutMessage::ToggleFixed(pane) => {
                let Some((split, axis, first)) = self.pane_parent_split(pane) else {
                    return Task::none();
                };
                let kept = self
                    .layout
                    .fixed
                    .get(&split)
                    .is_some_and(|side| side.first == first && side.pixels().is_some());
                if kept {
                    self.release_side_lock(split, pane, axis, first);
                } else if let Some(px) = self.pane_extent(pane, axis) {
                    let side = FixedSide::px(first, px).clamped();
                    let _ = self.layout.fixed.insert(split, side);
                }
                self.fit_panes();
                self.persist_pane_layout();
                Task::none()
            }
            LayoutMessage::ToggleSquare(pane) => {
                let Some((split, axis, first)) = self.pane_parent_split(pane) else {
                    return Task::none();
                };
                let square = self
                    .layout
                    .fixed
                    .get(&split)
                    .is_some_and(|side| side.first == first && side.is_square());
                if square {
                    self.release_side_lock(split, pane, axis, first);
                } else {
                    let _ = self.layout.fixed.insert(split, FixedSide::square(first));
                }
                self.fit_panes();
                self.persist_pane_layout();
                // The editor keeps every pane on screen: say so when this
                // one will not be once it closes.
                if !square && self.square_pane_would_hide(pane) {
                    self.toast_info(
                        "No room for a square here: this pane hides until its neighbour has room",
                    );
                }
                Task::none()
            }
            LayoutMessage::ToggleLine(split) => {
                // Only a split the grid has: a dot pressed as its pane
                // closed names one that is gone.
                if !self.layout.lines.remove(&split)
                    && self.layout.grid.layout().splits().any(|id| *id == split)
                {
                    let _ = self.layout.lines.insert(split);
                }
                self.persist_pane_layout();
                Task::none()
            }
            LayoutMessage::ToggleAutoWidth(name) => {
                self.toggle_auto_width(&name);
                Task::none()
            }
            LayoutMessage::AutoLayoutSettled(generation) => {
                if generation != self.layout.auto.generation {
                    return Task::none();
                }
                self.settle_auto_layout()
            }
            LayoutMessage::ToggleEdit => self.handle_toggle_layout_editor(),
            LayoutMessage::FocusRingTick => self.handle_focus_ring_tick(),
            LayoutMessage::TrackInfoLoaded(song_id, rows) => {
                self.track_info.land(&song_id, rows);
                Task::none()
            }
            LayoutMessage::SetPaneSetting(setting, value) => {
                self.handle_set_pane_setting(setting, value)
            }
            LayoutMessage::ResetPaneSettings(panel) => self.handle_reset_pane_settings(panel),
            LayoutMessage::ResetCoverCardSettings => self.handle_reset_cover_card_settings(),
            LayoutMessage::ChromeGrabbed(chrome) => {
                if self.chrome_handles_shown() && self.chrome_movable(chrome) {
                    self.layout.carrying = Some(Carried::Bar(chrome));
                    self.open_menu = None;
                }
                Task::none()
            }
            LayoutMessage::SideNavGrabbed => {
                if self.chrome_handles_shown() && self.side_nav_place().is_some() {
                    self.layout.carrying = Some(Carried::SideNav);
                    self.open_menu = None;
                }
                Task::none()
            }
            LayoutMessage::DockSideNav(dock) => self.dock_side_nav_at(dock),
            LayoutMessage::DockChrome(chrome, dock) => self.dock_chrome_at(chrome, dock),
        }
    }

    /// The view whose toolbar carries the library picker: `Some` only while a
    /// Navigation pane draws the navigation, whose bars would have it, and
    /// while the user has not hidden it. It is the view the nav tabs change:
    /// the main pane's, or in a layout without one the pane a tab would take
    /// over ([`Self::main_pane_heir`]), so it keeps its place across views.
    /// `None` in a layout where neither shows a list.
    pub(crate) fn library_toolbar_view(&self) -> Option<View> {
        let hidden = self
            .nav_hidden()
            .hides(crate::widgets::nav_bar::NavItem::Libraries);
        if hidden || !self.nav_pane_drawn() {
            return None;
        }
        if self.layout.has_main() {
            return Some(self.layout.main_view);
        }
        self.main_pane_heir()
            .map(|(_, pane_view)| view_of(pane_view))
    }

    /// Whether `host` draws the library picker's trigger in this layout.
    pub(crate) fn draws_library_picker(&self, host: crate::app_message::LibraryHost) -> bool {
        use crate::app_message::LibraryHost;
        match host {
            LibraryHost::Bar => !self.nav_pane_drawn(),
            LibraryHost::Toolbar(view) => self.library_toolbar_view() == Some(view),
        }
    }

    /// The pane that takes the nav tabs over when the main pane closes: the
    /// largest pane showing a pinned view (one with no tabs behind it, as
    /// the main view keeps a pane to itself). `None` when no pane could:
    /// the main pane then closes like any other, and the layout is left
    /// without one.
    fn main_pane_heir(&self) -> Option<(Pane, PaneView)> {
        let regions = self.layout.regions(self.layout_grid_size());
        self.layout
            .lone_view_panes()
            .filter_map(|(pane, pane_view)| {
                let region = regions.get(&pane)?;
                Some((pane, pane_view, region.width * region.height, *region))
            })
            // The largest; of equals, the first in reading order.
            .max_by(|(_, _, a, at), (_, _, b, bt)| {
                a.total_cmp(b)
                    .then(bt.y.total_cmp(&at.y))
                    .then(bt.x.total_cmp(&at.x))
            })
            .map(|(pane, pane_view, ..)| (pane, pane_view))
    }

    /// Give a layout without a main pane one: the pane
    /// [`Self::main_pane_heir`] names (the largest showing a pinned view,
    /// with no tabs behind it) takes the role, its view no longer pinned,
    /// and keeps the bars docked on it. Returns whether a pane did.
    ///
    /// A view switch calls it for a view that has no pane to open in, so
    /// the nav tabs change what a view pane shows and every other pane
    /// stays where it is. Opened over the panes instead (which is what is
    /// left for a layout with no pane to take the role), the view took a
    /// Navigation pane and everything else off screen with it (the owner's
    /// `col(navigation, queue)`, 2026-12-05). The pane looks the same
    /// before and after: a pinned view and the main view draw alike.
    ///
    /// The caller settles the change (`pane_layout_changed`).
    pub(crate) fn adopt_main_pane(&mut self) -> bool {
        if self.layout.has_main() {
            return false;
        }
        let Some((heir, pane_view)) = self.main_pane_heir() else {
            return false;
        };
        let Some(slot) = self.layout.grid.get_mut(heir) else {
            return false;
        };
        *slot = PanelKind::Main;
        self.retarget_docks(PanelKind::View(pane_view), PanelKind::Main);
        // Under a size rule the layout is still saved with that view pinned.
        if self.layout.auto.active.is_some() && !self.layout.auto.picked {
            self.layout.auto.adopted = Some(PanelKind::View(pane_view));
        }
        debug!(
            " [LAYOUT] {:?}'s pane is the main pane now: a view with no pane opened",
            view_of(pane_view)
        );
        true
    }

    /// Close the main pane and hand the nav tabs to `heir`
    /// ([`Self::main_pane_heir`]): it becomes the main pane, still showing
    /// its view, which is then no longer pinned. Closing the left pane of
    /// `row(main, queue)` so leaves the one view the window always showed,
    /// with the tabs working as ever.
    fn close_main_pane(
        &mut self,
        main: Pane,
        heir: Pane,
        pane_view: PaneView,
        guard: PaneGuard,
    ) -> Task<Message> {
        let view = view_of(pane_view);
        if self.layout.grid.close(main).is_none() {
            return Task::none();
        }
        // A bar docked on the closed pane goes back to the window's edge;
        // one docked on the heir stays on it under its new name.
        for chrome in Chrome::ALL {
            if matches!(
                self.layout.chrome.of(chrome),
                ChromeDock::Pane(PanelKind::Main, _)
            ) {
                self.layout.chrome.set(chrome, ChromeDock::Default);
            }
        }
        if matches!(
            self.layout.chrome.side_nav,
            SideDock::Pane(PanelKind::Main, _)
        ) {
            self.layout.chrome.side_nav = SideDock::default();
        }
        if let Some(slot) = self.layout.grid.get_mut(heir) {
            *slot = PanelKind::Main;
        }
        self.retarget_docks(PanelKind::View(pane_view), PanelKind::Main);
        if !self.panes_keep_room(guard) {
            return Task::none();
        }
        debug!(" [LAYOUT] the main pane closed; {view:?}'s pane is the main pane now");
        // The heir keeps showing its view. The keyboard stays on a pinned
        // view that is still on screen, and otherwise goes to the heir (it
        // was on the view the closed pane showed).
        self.layout.main_view = view;
        if !self.layout.shows_pinned(self.current_view) {
            self.current_view = view;
        }
        self.pane_layout_changed()
    }

    /// Whether the layout holds as many panels as a saved layout may
    /// (`MAX_PANES`: every pane's panel and every tab behind one), saying
    /// so when it does. One more, by a split or a tab, would save a spec
    /// the next launch refuses to read.
    fn layout_is_full(&mut self) -> bool {
        let full = self.layout.layout().leaves().len() >= MAX_PANES;
        if full {
            self.toast_warn(format!("A layout holds at most {MAX_PANES} panels"));
        }
        full
    }

    /// An editor action just changed the panes (`guard` holds them as they
    /// were). Keep the change when every pane still has its room; when it
    /// left one without (a pane with a bar dropped into a short slot, a
    /// split of a pane already near its minimum, a bar sent back to the
    /// window's edge by its pane closing), put the panes back and say so.
    /// Without this the grid would stop being drawn mid-edit, as it does in
    /// a window too small for it ([`Self::layout_fits`]). Returns whether
    /// the change stays.
    fn panes_keep_room(&mut self, guard: PaneGuard) -> bool {
        // What `pane_layout_changed` is about to settle: the new splits'
        // ratios, and a bar docked on a panel that just left goes back.
        self.layout.sync_intent();
        let settled = self.layout.layout();
        self.layout.chrome = settled.chrome();
        self.layout.layers = settled.layers();
        // The least heights are read off the bar the new panes' player is.
        self.sync_pane_hosts();
        if !guard.fitted || self.layout_fits() {
            return true;
        }
        debug!(" [LAYOUT] an edit left a pane without room; taken back");
        self.restore_layout(guard.saved);
        self.toast_warn("There is not enough room for that here");
        false
    }

    /// The panes as they are, for an edit to be taken back to
    /// ([`Self::panes_keep_room`]).
    pub(super) fn pane_guard(&self) -> PaneGuard {
        PaneGuard {
            fitted: self.layout_fits(),
            saved: self.layout.clone(),
        }
    }

    /// Whether the panes of `layout` would all have their room in this
    /// window, without applying it. Nothing on screen hears of it: the lifted
    /// player's motion and an open menu are set aside meanwhile, or a layout
    /// tried without its cover had the player drop out of sight, slide in
    /// again and lose its menu. The bar keeps the mode buttons it had folded,
    /// and an open Settings page its rows (`LayoutState::only_tried`).
    pub(super) fn layout_would_fit(&mut self, layout: &PaneLayout) -> bool {
        let mut saved = self.layout.clone();
        let lifted_bar = std::mem::take(&mut self.lifted_bar);
        let open_menu = self.open_menu.take();
        let folded = self.player_bar_layout;
        saved.only_tried = true;
        self.layout.only_tried = true;
        self.layout.set_layout(layout);
        // With the bar its own player is drawn as; back with the panes.
        self.sync_pane_hosts();
        // Whether one of its own covers takes the player, or it docks.
        self.fit_panes();
        let fits = self.layout_fits();
        self.restore_layout(saved);
        self.layout.only_tried = false;
        self.player_bar_layout = folded;
        self.lifted_bar = lifted_bar;
        self.open_menu = open_menu;
        fits
    }

    /// The built-in layout with this key: it arranges the panes and leaves the
    /// bars where the user docked them (as far as its panes allow).
    fn preset_layout(
        &self,
        key: &str,
    ) -> Result<PaneLayout, nokkvi_data::types::pane_layout::PaneLayoutError> {
        match PaneLayout::preset(key) {
            Some(preset) => Ok(preset
                .in_place_of(&self.layout.layout())?
                .with_layers(self.layout.layers)),
            None => PaneLayout::parse(key),
        }
    }

    /// The layout `text` names: one the user saved, a built-in one by its
    /// key, or a spec, taken as written. A saved one comes first, as it can
    /// have its name from before a built-in layout took it.
    pub(crate) fn layout_named(
        &self,
        text: &str,
    ) -> Result<PaneLayout, nokkvi_data::types::pane_layout::PaneLayoutError> {
        // A layout the user saved comes back whole, bars included: it is
        // what they arranged.
        if let Some(saved) = self.saved_layouts().get(text) {
            return Ok(saved.layout.clone());
        }
        self.preset_layout(text)
    }

    /// The layouts the user saved under a name (`settings.saved_layouts`).
    pub(crate) fn saved_layouts(&self) -> SavedLayouts {
        SavedLayouts::from_entries(&self.settings.saved_layouts)
    }

    /// The saved layout the panes on screen are, bars included; `None` when
    /// they are none of them (or were changed since). What the editor's
    /// banner lights.
    pub(crate) fn active_saved_layout(&self) -> Option<String> {
        self.exact_saved_layout().or_else(|| {
            // One whose view pane has since taken the main role
            // (`adopt_main_pane`) is still that layout in use.
            let now = self.layout.layout();
            self.saved_layouts()
                .iter()
                .find(|saved| saved.layout.adopted_as(&now))
                .map(|saved| saved.name.clone())
        })
    }

    /// The saved layout whose saved panes are exactly the ones on screen.
    fn exact_saved_layout(&self) -> Option<String> {
        let now = self.layout.layout();
        self.saved_layouts()
            .iter()
            .find(|saved| saved.layout == now)
            .map(|saved| saved.name.clone())
    }

    /// Keep `saved` as the list of saved layouts, here and in config.toml.
    fn store_saved_layouts(&mut self, saved: &SavedLayouts) {
        let entries = saved.entries_over(&self.settings.saved_layouts);
        if self.settings.saved_layouts == entries {
            return;
        }
        self.take_as_saved_lines(entries.clone());
        self.shell_spawn("persist_saved_layouts", move |shell| async move {
            shell.settings().set_saved_layouts(entries).await
        });
    }

    /// Save the layout on screen under `name`, in place of the layout that
    /// name already holds. Returns the name as stored; a name that can't be
    /// used toasts why and saves nothing.
    pub(crate) fn save_layout_as(&mut self, name: &str) -> Option<String> {
        let mut saved = self.saved_layouts();
        let replaces = saved.get(name).is_some();
        match saved.put(name, self.layout.layout()) {
            Ok(stored) => {
                self.store_saved_layouts(&saved);
                // Saved under the name of the rule in force, the panes are
                // the rule's layout, exactly as they are: a pick is that
                // layout now, and a view pane that took the main role is
                // saved as the main pane it is.
                if self
                    .layout
                    .auto
                    .active
                    .as_deref()
                    .is_some_and(|active| active.to_lowercase() == stored.to_lowercase())
                {
                    self.layout.auto.picked = false;
                    self.layout.auto.adopted = None;
                }
                self.persist_pane_layout();
                self.toast_success(if replaces {
                    format!("Layout \"{stored}\" updated")
                } else {
                    format!("Layout saved as \"{stored}\"")
                });
                Some(stored)
            }
            Err(reason) => {
                self.toast_warn(reason.to_string());
                None
            }
        }
    }

    /// Forget the layout saved under `name`. The panes stay as they are.
    pub(crate) fn delete_saved_layout(&mut self, name: &str) -> bool {
        let mut saved = self.saved_layouts();
        let stored = saved.get(name).map(|layout| layout.name.clone());
        let Some(stored) = stored else {
            self.toast_warn(format!("No saved layout is named \"{}\"", name.trim()));
            return false;
        };
        saved.remove(&stored);
        self.store_saved_layouts(&saved);
        // Its rules name nothing now.
        let mut rules = self.layout_rules();
        if rules.clear(&stored) {
            self.store_layout_rules(&rules);
        }
        self.toast_info(format!("Layout \"{stored}\" deleted"));
        true
    }

    /// The split `pane` is a child of, its axis, and whether the pane is
    /// its first child: the split a pane's Keep Size toggle sets. `None`
    /// for the only pane.
    pub(crate) fn pane_parent_split(&self, pane: Pane) -> Option<(pane_grid::Split, Axis, bool)> {
        fn find(node: &pane_grid::Node, pane: Pane) -> Option<(pane_grid::Split, Axis, bool)> {
            let pane_grid::Node::Split { id, axis, a, b, .. } = node else {
                return None;
            };
            let is =
                |child: &pane_grid::Node| matches!(child, pane_grid::Node::Pane(p) if *p == pane);
            if is(a) {
                return Some((*id, *axis, true));
            }
            if is(b) {
                return Some((*id, *axis, false));
            }
            find(a, pane).or_else(|| find(b, pane))
        }
        find(self.layout.grid.layout(), pane)
    }

    /// The gap of every split of the grid, in a grid `size`: the strip
    /// `PANE_SPACING` thick between the split's two sides, and whether it
    /// runs across (`Axis::Horizontal`: one side over the other) or down.
    /// A split with a side a square lock keeps off screen is left out: its
    /// gap sits at the split's far edge with nothing on the other side.
    pub(crate) fn pane_gaps(&self, size: iced::Size) -> Vec<(pane_grid::Split, Axis, Rectangle)> {
        fn hidden(node: &pane_grid::Node, collapsed: &[Pane], out: &mut Vec<pane_grid::Split>) {
            if let pane_grid::Node::Split { id, a, b, .. } = node {
                let gone = |side: &pane_grid::Node| matches!(side, pane_grid::Node::Pane(pane) if collapsed.contains(pane));
                if gone(a) || gone(b) {
                    out.push(*id);
                }
                hidden(a, collapsed, out);
                hidden(b, collapsed, out);
            }
        }
        let layout = self.layout.grid.layout();
        let mut gone = Vec::new();
        hidden(layout, &self.layout.collapsed, &mut gone);
        layout
            .split_regions(PANE_SPACING, PANE_GRID_MIN, size)
            .into_iter()
            .filter(|(split, _)| !gone.contains(split))
            .map(|(split, (axis, region, ratio))| {
                (
                    split,
                    axis,
                    axis.split_line_bounds(region, ratio, PANE_SPACING),
                )
            })
            .collect()
    }

    /// The hairlines the layout draws in a grid `size`: one rectangle
    /// `PANE_LINE` thick for each split that has a line
    /// (`LayoutState::lines`), `PANE_LINE_INSET` into that split's gap. The
    /// line is the gap's, so it takes no room from either pane and two
    /// neighbours never draw one each.
    pub(crate) fn pane_lines(&self, size: iced::Size) -> Vec<Rectangle> {
        self.pane_gaps(size)
            .into_iter()
            .filter(|(split, ..)| self.layout.lines.contains(split))
            .map(|(_, axis, gap)| match axis {
                Axis::Horizontal => Rectangle {
                    y: gap.y + PANE_LINE_INSET,
                    height: PANE_LINE,
                    ..gap
                },
                Axis::Vertical => Rectangle {
                    x: gap.x + PANE_LINE_INSET,
                    width: PANE_LINE,
                    ..gap
                },
            })
            .collect()
    }

    /// Whether `pane` is kept at a pixel size by its split
    /// ([`Self::pane_parent_split`]), and along which axis that split runs.
    pub(crate) fn pane_fixed_state(&self, pane: Pane) -> Option<(Axis, bool)> {
        let (split, axis, first) = self.pane_parent_split(pane)?;
        let kept = self
            .layout
            .fixed
            .get(&split)
            .is_some_and(|side| side.first == first && side.pixels().is_some());
        Some((axis, kept))
    }

    /// Whether `pane` is kept square by its split; `None` for the only
    /// pane, which has no split to keep it.
    pub(crate) fn pane_square_state(&self, pane: Pane) -> Option<bool> {
        let (split, _, first) = self.pane_parent_split(pane)?;
        Some(
            self.layout
                .fixed
                .get(&split)
                .is_some_and(|side| side.first == first && side.is_square()),
        )
    }

    /// Let `pane`'s side of `split` follow its share again: the share it
    /// has on screen.
    fn release_side_lock(&mut self, split: pane_grid::Split, pane: Pane, axis: Axis, first: bool) {
        let _ = self.layout.fixed.remove(&split);
        if let Some(length) = self.split_length(split)
            && length > 0.0
            && let Some(size) = self.pane_extent(pane, axis)
        {
            let first_px = if first {
                size
            } else {
                length - PANE_SPACING - size
            };
            let ratio = (first_px + PANE_SPACING / 2.0) / length;
            let _ = self.layout.intent.insert(split, ratio);
        }
    }

    /// The length a split shares out along its axis, in the grid as laid
    /// out now.
    fn split_length(&self, split: pane_grid::Split) -> Option<f32> {
        let regions = self.layout.grid.layout().split_regions(
            PANE_SPACING,
            crate::state::PANE_GRID_MIN,
            self.layout_grid_size(),
        );
        regions.get(&split).map(|(axis, region, _)| match axis {
            Axis::Vertical => region.width,
            Axis::Horizontal => region.height,
        })
    }

    /// `pane`'s size along a split of `axis`: its width beside its sibling,
    /// its height above or below it.
    fn pane_extent(&self, pane: Pane, axis: Axis) -> Option<f32> {
        let regions = self.layout.regions(self.layout_grid_size());
        regions.get(&pane).map(|region| match axis {
            Axis::Vertical => region.width,
            Axis::Horizontal => region.height,
        })
    }

    /// Which saved layout a window size asks for (`settings.layout_rules`).
    pub(crate) fn layout_rules(&self) -> LayoutRules {
        LayoutRules::from_entries(&self.settings.layout_rules)
    }

    /// Keep `rules` as the layout rules, here and in config.toml.
    pub(crate) fn store_layout_rules(&mut self, rules: &LayoutRules) {
        let entries = rules.entries_over(&self.settings.layout_rules);
        if self.settings.layout_rules == entries {
            return;
        }
        self.settings.layout_rules.clone_from(&entries);
        self.shell_spawn("persist_layout_rules", move |shell| async move {
            shell.settings().set_layout_rules(entries).await
        });
    }

    /// A saved layout's size toggle: use it while the window is as narrow
    /// as it is now or narrower, or, when it already has such a rule, stop.
    /// Nothing switches while the editor is open; the rules are read when
    /// it closes.
    pub(crate) fn toggle_auto_width(&mut self, name: &str) {
        let Some(stored) = self.saved_layouts().get(name).map(|s| s.name.clone()) else {
            return;
        };
        let mut rules = self.layout_rules();
        if rules.clear_width_limit(&stored) {
            self.toast_info(format!(
                "\"{stored}\" is no longer switched to by the window's width"
            ));
        } else {
            let width = self.window.width.round();
            rules.set_width_limit(&stored, width);
            self.toast_success(format!(
                "\"{stored}\" is used while the window is {width} px wide or narrower"
            ));
        }
        self.store_layout_rules(&rules);
    }

    /// Start the wait after which the layout rules read the window's size
    /// ([`AUTO_LAYOUT_SETTLE`]): a resize in between starts it over, so a
    /// window dragged across a rule's limit switches once, where it rests.
    /// Nothing without rules (and none in force).
    pub(crate) fn auto_layout_timer(&mut self) -> Task<Message> {
        if self.settings.layout_rules.is_empty() && self.layout.auto.active.is_none() {
            return Task::none();
        }
        self.layout.auto.generation = self.layout.auto.generation.wrapping_add(1);
        let generation = self.layout.auto.generation;
        Task::perform(
            async move {
                tokio::time::sleep(AUTO_LAYOUT_SETTLE).await;
                generation
            },
            |generation| Message::Layout(LayoutMessage::AutoLayoutSettled(generation)),
        )
    }

    /// Let the layout rules pick the layout for the window's size: the
    /// first rule that holds puts its saved layout on screen (remembering
    /// what was there, the first time), and when none holds any more that
    /// layout comes back, always: nothing done under a rule replaces it
    /// ([`Self::persist_pane_layout`]). A layout the user picked by hand
    /// under a rule stays until the rules name another one or let go.
    /// Never under the open editor, and a rule's layout the window has no
    /// room for is passed over. Nor behind Theater Mode, which may have the
    /// window fill the screen: another layout there could swap the player on
    /// screen, and its way out reads the rules again.
    pub(crate) fn settle_auto_layout(&mut self) -> Task<Message> {
        if self.layout.editing || self.theater.active || self.screen != crate::Screen::Home {
            return Task::none();
        }
        let saved = self.saved_layouts();
        let rules = self.layout_rules();
        let (width, height) = (self.window.width, self.window.height);
        // A slip in the line of the layout on screen is no layout deleted: the
        // panes wait for it to be put right.
        if self.line_in_force_error().is_some()
            && let Some(name) = &self.layout.auto.active
            && rules.asks_first_for(name, width, height, &saved)
        {
            return Task::none();
        }
        let target = rules.first_match(width, height, &saved).cloned();
        match target {
            Some(wanted) => {
                let in_force = self
                    .layout
                    .auto
                    .active
                    .as_deref()
                    .is_some_and(|name| name.to_lowercase() == wanted.name.to_lowercase());
                if in_force || !self.layout_would_fit(&wanted.layout) {
                    return Task::none();
                }
                debug!(" [LAYOUT] the window's size asks for {:?}", wanted.name);
                if self.layout.auto.active.is_none() {
                    self.layout.auto.return_to = Some(self.layout.layout());
                }
                self.layout.auto.active = Some(wanted.name);
                self.layout.auto.picked = false;
                self.layout.auto.adopted = None;
                self.show_kept_layout(&wanted.layout)
            }
            None => {
                if self.layout.auto.active.is_none() {
                    return Task::none();
                }
                debug!(" [LAYOUT] no rule holds: back to the layout before them");
                self.end_the_rule()
            }
        }
    }

    /// The size rule in force lets go: the layout from before it comes back.
    fn end_the_rule(&mut self) -> Task<Message> {
        let auto = &mut self.layout.auto;
        auto.active = None;
        auto.picked = false;
        auto.adopted = None;
        match auto.return_to.take() {
            Some(back) => self.show_kept_layout(&back),
            None => Task::none(),
        }
    }

    /// Put a layout the settings hold already on screen. No edit, so nothing
    /// is saved: a `pane_layout` that can't be read outlives the window's
    /// switching between layouts.
    fn show_kept_layout(&mut self, layout: &PaneLayout) -> Task<Message> {
        let dock = self.layout.player_dock;
        self.layout.set_layout(layout);
        let settled = self.settle_changed_panes();
        self.show_a_player_the_window_lifted(dock);
        settled
    }

    /// The left button came up with a bar carried: dock it on the edge under
    /// the cursor (`position`). A release over no edge leaves it where it
    /// was. Returns `None` when no bar was carried.
    pub(crate) fn release_carried_chrome(&mut self, position: Point) -> Option<Task<Message>> {
        let carried = self.layout.carrying.take()?;
        if !self.chrome_handles_shown() {
            return Some(Task::none());
        }
        Some(match carried {
            Carried::Bar(chrome) => match self.chrome_drop_target(position) {
                Some(dock) => self.dock_chrome_at(chrome, dock),
                None => Task::none(),
            },
            Carried::SideNav => match self.side_nav_drop_target(position) {
                Some(dock) => self.dock_side_nav_at(dock),
                None => Task::none(),
            },
        })
    }

    /// Dock the sidebar at `dock`, where the pane has the room.
    fn dock_side_nav_at(&mut self, dock: SideDock) -> Task<Message> {
        if self.grid_nav_layout() != NavLayout::Side {
            return Task::none();
        }
        let previous = self.layout.chrome;
        self.layout.chrome.side_nav = dock;
        self.layout.chrome = self.layout.layout().chrome();
        if self.layout.chrome == previous {
            return Task::none();
        }
        if !self.layout_fits() {
            self.layout.chrome = previous;
            self.toast_warn("That pane is too narrow for the sidebar");
            return Task::none();
        }
        debug!(
            " [LAYOUT] sidebar docked at {:?}",
            self.layout.chrome.side_nav
        );
        self.pane_layout_changed()
    }

    /// Dock `chrome` at `dock`, where the panes have the room.
    fn dock_chrome_at(&mut self, chrome: Chrome, dock: ChromeDock) -> Task<Message> {
        if !self.chrome_movable(chrome) {
            return Task::none();
        }
        let previous = self.layout.chrome;
        self.layout.chrome.set(chrome, dock);
        // The same dock under another name (the window's bottom edge for the
        // player bar) is no change.
        self.layout.chrome = self.layout.layout().chrome();
        if self.layout.chrome == previous {
            return Task::none();
        }
        if !self.layout_fits() {
            self.layout.chrome = previous;
            self.toast_warn(format!(
                "That pane is too small for the {}",
                chrome.label().to_lowercase()
            ));
            return Task::none();
        }
        debug!(
            " [LAYOUT] {chrome:?} docked at {:?}",
            self.layout.chrome.of(chrome)
        );
        self.pane_layout_changed()
    }

    /// Bring the tab `kind` of `pane` up.
    fn show_pane_tab(&mut self, pane: Pane, kind: PanelKind) -> Task<Message> {
        let Some(shown) = self.layout.grid.get(pane).copied() else {
            return Task::none();
        };
        if !self.layout.show_tab(pane, kind) {
            return Task::none();
        }
        self.layout.last_stack = Some(pane);
        self.tab_took_over(shown, kind);
        Task::batch([self.pane_layout_changed(), self.show_focus_ring()])
    }

    /// The pane the tab keys step through: the one the keyboard is in when
    /// it holds tabs, else the one whose tabs were used last, else the first
    /// pane with tabs in reading order.
    fn tab_keys_pane(&self) -> Option<Pane> {
        if let Some(focused) = self.focused_pane()
            && self.layout.tabs(focused).is_some()
        {
            return Some(focused);
        }
        if let Some(last) = self.layout.last_stack
            && self.layout.tabs(last).is_some()
        {
            return Some(last);
        }
        let regions = self.layout.regions(self.layout_grid_size());
        self.layout
            .stacks
            .keys()
            .filter_map(|pane| regions.get(pane).map(|region| (*pane, *region)))
            .min_by(|(_, a), (_, b)| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)))
            .map(|(pane, _)| pane)
    }

    /// The tab `now` came up over `was` in one pane: the keyboard follows
    /// to a view, and leaves a view that went behind.
    fn tab_took_over(&mut self, was: PanelKind, now: PanelKind) {
        if let PanelKind::View(pane_view) = now {
            self.focus_view(view_of(pane_view));
        } else {
            self.release_focus_from(was);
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
    ///
    /// Theater Mode covers the panes, so it goes first, and an editor that was
    /// open behind it shows again instead of closing unseen.
    pub(crate) fn handle_toggle_layout_editor(&mut self) -> Task<Message> {
        if self.theater.active {
            let left = self.exit_theater();
            if self.layout.editing {
                return left;
            }
            return Task::batch([left, self.handle_toggle_layout_editor()]);
        }
        if self.layout.editing {
            self.layout.editing = false;
            self.layout.dragging = None;
            self.layout.carrying = None;
            self.layout.adding_tab = None;
            self.layout.choosing_panel = None;
            self.fit_panes();
            self.open_menu = None;
            self.persist_pane_layout();
            // The rules held off while the panes were being edited.
            let ruled = self.settle_auto_layout();
            return Task::batch([ruled, self.prefetch_on_screen_artwork()]);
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
        // So would a view opened over a layout without a main pane.
        let unzoom = self.unzoom_main_view();
        // Never refused for want of room: the editor is where a layout that
        // has outgrown its window is fixed (`layout_active` draws the grid
        // for it regardless).
        self.layout.editing = true;
        self.open_menu = None;
        // The panes make room for their title bars and the bars' handles.
        self.fit_panes();
        Task::batch([leave_settings, unzoom])
    }

    /// The user picked a whole layout (a built-in or saved layout's chip,
    /// `nokkvi layout <name>`): [`Self::apply_pane_layout`], and under a
    /// size rule in force the panes are that pick from here on, not the
    /// rule's layout being edited (`AutoLayout::picked`; picking the rule's
    /// own layout ends it, in `keep_under_rule`).
    pub(crate) fn pick_pane_layout(&mut self, layout: &PaneLayout) -> Task<Message> {
        if self.layout.auto.active.is_some() {
            self.layout.auto.picked = true;
            self.layout.auto.adopted = None;
        }
        self.apply_pane_layout(layout)
    }

    /// Replace the panes with `layout`, save it, and bring the views it put
    /// on screen up to date.
    pub(crate) fn apply_pane_layout(&mut self, layout: &PaneLayout) -> Task<Message> {
        self.layout.set_layout(layout);
        self.pane_layout_changed()
    }

    /// The panes changed shape or content: settle everything that depended
    /// on the old ones, and save. What the change put on screen loads, and a
    /// list it took off screen stops, in the settle after the message
    /// ([`Self::settle_pane_layout`]).
    pub(crate) fn pane_layout_changed(&mut self) -> Task<Message> {
        let task = self.settle_changed_panes();
        self.persist_pane_layout();
        task
    }

    /// [`Self::pane_layout_changed`] less the save.
    pub(super) fn settle_changed_panes(&mut self) -> Task<Message> {
        // Anchored menus point at the old geometry, and a pane that moved in
        // the tree is rebuilt, so its header's hover and dropdown flags can't
        // be cleared by the widgets that set them (as on a view switch).
        self.open_menu = None;
        self.clear_all_toolbar_reveal_locks();
        self.clear_stranded_within_list_drag();
        // A drag between panes was aimed at the old ones.
        self.cancel_cross_pane_drag();
        // A list that stays on screen can have moved in the tree too.
        self.forget_hovered_rows();
        // The Now Playing card is drawn over the panes, wherever it is, and
        // stays: no second enter would follow, so its hold does too.
        // A split the change made has the ratio it was made with.
        self.layout.sync_intent();
        // A bar docked on a panel that just left the panes goes back, and
        // a cover panel that left draws both layers if it comes back.
        let settled = self.layout.layout();
        self.layout.chrome = settled.chrome();
        self.layout.layers = settled.layers();
        // The pickers were for the pane as it was.
        self.layout.adding_tab = None;
        self.layout.choosing_panel = None;
        // A Metadata Strip or Seek Bar pane that came or went moves the
        // strip or the seek bar off or back onto its bar, which resizes the
        // grid read below.
        self.sync_pane_hosts();
        // The panes' sizes are read below: fit them to their minimums first.
        self.fit_panes();
        self.sync_main_view();
        if self.card_takes_more_room() {
            self.resync_slot_counts_on_the_cursors();
        } else {
            self.resync_slot_counts();
        }

        let mut tasks = vec![self.reconcile_browsing_tab()];
        // The views that stayed changed size: their rows need artwork. (The
        // ones that came are entered by the settle.)
        let stayed: Vec<View> = self
            .views_on_screen()
            .into_iter()
            .filter(|view| {
                self.layout
                    .shown
                    .as_ref()
                    .is_some_and(|shown| shown.views.contains(view))
            })
            .collect();
        for view in stayed {
            tasks.push(self.prefetch_view_artwork(view));
        }
        Task::batch(tasks)
    }

    /// What is on screen now ([`OnScreen`]), the record each message's end
    /// is compared against.
    pub(crate) fn on_screen(&self) -> OnScreen {
        OnScreen {
            views: self.views_on_screen(),
            playing_panels: self.playing_panels_on_screen(),
            queue_panel: self.queue_artwork_on_screen(),
            // `lyrics_surface_visible` less Theater Mode, whose entry asks
            // for the lyrics itself.
            lyrics_drawn: self.queue_artwork_on_screen() || self.lyrics_host().is_some(),
            browsing_tab: self.browsing_tab_drawn(),
        }
    }

    /// What came on screen or left it since the last message ended
    /// ([`LayoutState::shown`]), and the record moved on to now. Panes come
    /// on screen by more routes than an edit of the layout: Settings closing
    /// over them, the window growing back to their size, a settings load
    /// that gives them room, the layout editor opening, the split view
    /// closing or zooming, a session starting with a saved layout. Nothing
    /// is drawn off the Home screen, and a session's first settle only
    /// records (the session start loads its own: `load_pane_layout_setting`).
    /// `None` when nothing changed.
    ///
    /// [`LayoutState::shown`]: crate::state::LayoutState::shown
    fn take_screen_change(&mut self) -> Option<ScreenChange> {
        if self.screen != crate::Screen::Home {
            if self.layout.shown.take().is_some() {
                self.forget_hovered_rows();
            }
            return None;
        }
        let now = self.on_screen();
        if (self.layout.shown.as_ref()).is_some_and(|before| !before.same_lists(&now)) {
            self.forget_hovered_rows();
        }
        let change = self
            .layout
            .shown
            .as_ref()
            .map(|before| before.change_to(&now));
        self.layout.shown = Some(now);
        change.filter(|change| !change.is_quiet())
    }

    /// Bring up to date what `change` brought on screen, and stop the work
    /// of a list it took off: each view that came runs what a switch to it
    /// runs ([`Self::view_entered_task`]), and a surface showing the playing
    /// song that appeared (a Now Playing, Visualizer or Lyrics panel, the
    /// queue's artwork panel, a pane taking the lyrics back) asks for the
    /// playing cover at full size and the playing song's lyrics, which only
    /// a surface that draws them asks for.
    fn screen_change_task(&mut self, change: &ScreenChange) -> Task<Message> {
        if change.left {
            self.stop_work_on_hidden_lists();
        }
        let mut tasks = Vec::new();
        for view in &change.came {
            tasks.push(self.view_entered_task(*view));
        }
        if change.playing_panel {
            if self.playing_art_panel_on_screen() {
                tasks.extend(self.theater_large_art_task());
            }
            tasks.push(self.lyrics_kick_if_unresolved());
        }
        // The queue's artwork panel can come up under a queue that stayed
        // on screen (the window shrank under the panes, the pane beside it
        // closed, the split view zoomed over a narrow pane): no view entered,
        // yet a lyrics surface appeared. A queue in a pane is none, so a song
        // that changed there resolved nothing and loaded no full-size cover.
        if change.queue_panel {
            tasks.extend(self.theater_large_art_task());
            tasks.extend(self.center_large_artwork_load_task(View::Queue));
            tasks.push(self.lyrics_kick_if_unresolved());
        }
        // A cover pane that took the lyrics back (its menu's Over the Cover
        // row) is a lyrics surface that appeared with no panel coming up.
        else if change.lyrics && !change.playing_panel {
            tasks.push(self.lyrics_kick_if_unresolved());
        }
        Task::batch(tasks)
    }

    /// Save the panes where they belong, unless the store already holds
    /// them (`LayoutState::saved_spec`; `settings.pane_layout` itself is
    /// replaced by every settings load, a stale one included).
    ///
    /// `settings.pane_layout` is the user's own layout: what the window
    /// shows while no size rule holds. Under a rule in force it keeps the
    /// layout to go back to (`auto.return_to`), whatever is done to the
    /// panes, and the panes are saved as the rule's layout instead
    /// ([`Self::keep_under_rule`]). Panes changed under a rule were once
    /// saved here as the user's own layout, with nothing to go back to: a
    /// divider tweaked in the narrow window after a Save left the narrow
    /// layout on screen at every window size (the owner, 2026-12-05).
    fn persist_pane_layout(&mut self) {
        let LayoutSave { saved, spec } = self.pane_layout_to_save();
        if let Some(entries) = saved {
            self.shell_spawn("persist_saved_layouts", move |shell| async move {
                shell.settings().set_saved_layouts(entries).await
            });
        }
        if let Some(spec) = spec {
            self.shell_spawn("persist_pane_layout", move |shell| async move {
                shell.settings().set_pane_layout(spec).await
            });
        }
    }

    /// The saved layouts' entries with an edit of the panes a size rule put up;
    /// `None` when they stay as they are.
    fn rule_layouts_to_save(&mut self) -> Option<Vec<String>> {
        let name = self.layout.auto.active.clone()?;
        let edited = self.keep_under_rule(&name)?;
        let entries = edited.entries_over(&self.settings.saved_layouts);
        if entries == self.settings.saved_layouts {
            return None;
        }
        self.take_as_saved_lines(entries.clone());
        Some(entries)
    }

    /// Take `lines` as the `saved_layouts` the store holds from here on, for
    /// the caller to save.
    pub(super) fn take_as_saved_lines(&mut self, lines: Vec<String>) {
        let replaced = std::mem::replace(&mut self.settings.saved_layouts, lines);
        self.layout.superseded_lines = Some((replaced, std::time::Instant::now()));
    }

    /// What [`Self::persist_pane_layout`] has to write, taken as written: the
    /// app's own copies hold it from here on.
    fn pane_layout_to_save(&mut self) -> LayoutSave {
        let saved = self.rule_layouts_to_save();
        let spec = self.own_layout().to_setting();
        // A text typed by hand that says the same stays as it was typed.
        let same = PaneLayout::parse(&self.layout.saved_spec)
            .is_ok_and(|typed| typed.to_setting() == spec);
        LayoutSave {
            saved,
            spec: (!same).then(|| self.take_as_saved(spec)),
        }
    }

    /// The user's own layout, what the window shows while no size rule holds:
    /// the panes on screen, or under a rule in force the ones to go back to.
    pub(super) fn own_layout(&self) -> PaneLayout {
        let auto = &self.layout.auto;
        match auto.return_to.as_ref().filter(|_| auto.active.is_some()) {
            Some(back) => back.clone(),
            None => self.layout.layout(),
        }
    }

    /// Take `spec` as the `pane_layout` the store holds from here on, for the
    /// caller to save.
    pub(super) fn take_as_saved(&mut self, spec: String) -> String {
        debug!(" [LAYOUT] saving {spec:?}");
        let replaced = std::mem::replace(&mut self.layout.saved_spec, spec.clone());
        self.layout.superseded = Some((replaced, std::time::Instant::now()));
        self.settings.pane_layout.clone_from(&spec);
        spec
    }

    /// The layout of the size rule in force where the panes on screen are that
    /// layout, kept as an edit of them would be: with the view a nav tab
    /// opened over it (`AutoLayout::adopted`) pinned again. `None` with no rule
    /// in force, under a layout picked by hand and once the rule's is deleted.
    pub(super) fn rules_layout_on_screen(&self) -> Option<SavedLayout> {
        let auto = &self.layout.auto;
        let name = auto.active.as_deref().filter(|_| !auto.picked)?;
        let name = self.saved_layouts().get(name)?.name.clone();
        let layout = self.rules_layout_as_kept();
        Some(SavedLayout { name, layout })
    }

    /// The panes on screen, a view pane that took the main role under the rule
    /// in force pinned to its view again.
    fn rules_layout_as_kept(&self) -> PaneLayout {
        let now = self.layout.layout();
        self.layout
            .auto
            .adopted
            .and_then(|view| now.with_main_as(view))
            .unwrap_or(now)
    }

    /// The panes changed while the size rule naming the saved layout `name`
    /// is in force: an edit of them is an edit of that layout, kept under
    /// its name at once, as an edit of the user's own layout is kept in
    /// `pane_layout` (no Save needed, and none to forget before the window
    /// changes size). Not while they are a whole layout the user picked
    /// instead (`AutoLayout::picked`: that one lasts until the rules have
    /// their next say and is saved nowhere), until the panes are the rule's
    /// layout again. A view pane that took the main role since
    /// (`AutoLayout::adopted`) is saved as the pinned view it was: a nav
    /// tab is no edit of the layout.
    ///
    /// Returns the saved layouts with the edit in them; `None` when they
    /// stay as they are.
    fn keep_under_rule(&mut self, name: &str) -> Option<SavedLayouts> {
        let mut saved = self.saved_layouts();
        // A rule whose layout was deleted lets go at the next settle.
        let stored = saved.get(name).map(|saved| saved.layout.clone())?;
        let kept = self.rules_layout_as_kept();
        if stored == kept {
            self.layout.auto.picked = false;
            return None;
        }
        if self.layout.auto.picked {
            return None;
        }
        match saved.put(name, kept) {
            Ok(stored) => {
                debug!(" [LAYOUT] the edit is kept in the rule's layout {stored:?}");
                Some(saved)
            }
            Err(reason) => {
                warn!(" [LAYOUT] the rule's layout {name:?} was not updated: {reason}");
                None
            }
        }
    }

    /// What is wrong with the line of the size rule's layout in force; `None`
    /// where it can be read or is gone, and with no rule in force.
    fn line_in_force_error(&self) -> Option<nokkvi_data::types::pane_layout::PaneLayoutError> {
        let name = self.layout.auto.active.as_deref()?;
        SavedLayouts::error_of(&self.settings.saved_layouts, name)
    }

    /// A settings load brought `saved_layouts`, where the app held `before`.
    /// The line of the rule's layout on screen edited by hand is put on screen
    /// at once, as an edited `pane_layout` is: the next edit of the panes is
    /// written into that line, and the panes from before would take the place
    /// of what was typed. Nothing is written here. One that can't be read now
    /// leaves the panes and says so ([`Self::settle_auto_layout`] waits for it,
    /// and no edit is saved over it). For one the window has no room for the
    /// rule lets go, as it passes over it at the next crossing.
    pub(crate) fn saved_layouts_loaded(&mut self, before: Vec<String>) -> Task<Message> {
        if before == self.settings.saved_layouts {
            return Task::none();
        }
        if let Some((replaced, at)) = &self.layout.superseded_lines
            && *replaced == self.settings.saved_layouts
            && at.elapsed() < STALE_LOAD_WINDOW
        {
            debug!(" [LAYOUT] a load older than the last save carried the saved layouts; ignored");
            self.settings.saved_layouts = before;
            return Task::none();
        }
        self.layout.superseded_lines = None;
        let auto = &self.layout.auto;
        let Some(name) = auto.active.clone().filter(|_| !auto.picked) else {
            return Task::none();
        };
        if let Some(error) = self.line_in_force_error() {
            warn!(" [LAYOUT] the saved layout {name:?} can't be read: {error}");
            self.toast_warn(format!("The layout \"{name}\" can't be read: {error}"));
            return Task::none();
        }
        let line_in = |saved: SavedLayouts| saved.get(&name).map(|saved| saved.layout.clone());
        // Deleted or renamed, the rule lets go at the next settle.
        let Some(line) = line_in(self.saved_layouts()) else {
            return Task::none();
        };
        // Panes an edit is still on its way from are not the line's to take.
        if line_in(SavedLayouts::from_entries(&before)).as_ref() == Some(&line)
            || line == self.rules_layout_as_kept()
        {
            return Task::none();
        }
        debug!(" [LAYOUT] the layout on screen, {name:?}, was edited by hand");
        // Not under the editor or Theater Mode, where the rules have no say.
        if !self.layout.editing
            && !self.theater.active
            && self.layout_fits()
            && !self.layout_would_fit(&line)
        {
            self.toast_warn(format!("The window is too small for the layout \"{name}\""));
            return self.end_the_rule();
        }
        // A view a nav tab opened stays, where its pane still is.
        let adopted = self.layout.auto.adopted;
        let panes = adopted.and_then(|view| line.adopting(view));
        if panes.is_none() {
            self.layout.auto.adopted = None;
        }
        self.show_kept_layout(panes.as_ref().unwrap_or(&line))
    }

    /// A settings load arrived carrying `spec` (a launch, a config.toml hot
    /// reload). Rebuild the panes only when the value is news
    /// ([`Self::rebuild_panes_if_news`]). A spec that can't be read keeps the
    /// panes as they are.
    ///
    /// `session_start` marks the load that follows a login: the library was
    /// just emptied, so every pane's view counts as coming on screen and
    /// loads in the settle after the load, whether or not the layout itself
    /// is news; only the start view is loaded by its own path. What the
    /// rest of the load uncovers (the nav layout, the strip and rounded
    /// corners resize the content area, `layout_fits`) loads there too.
    pub(crate) fn pane_layout_setting_loaded(
        &mut self,
        spec: &str,
        session_start: bool,
    ) -> Task<Message> {
        let loaded = self.load_pane_layout_setting(spec, session_start);
        // The load can bring rules, saved layouts or a session: the rules
        // read the window's size once it has settled.
        Task::batch([loaded, self.auto_layout_timer()])
    }

    /// Start on the panes, the navigation, the card, the columns and the view
    /// config.toml names, so the first frame of a resumed session is drawn as
    /// the ones after its settings load. Those are what the app holds itself;
    /// the rest of the look is seeded with the theme
    /// (`theme::apply_settings_look`). The settings load still brings every
    /// setting and loads what is on screen.
    pub(crate) fn start_on_saved_look(
        &mut self,
        startup: &nokkvi_data::types::player_settings::LivePlayerSettings,
    ) {
        self.settings.nav_one_strip = startup.nav_one_strip;
        self.settings.nav_view_button = startup.nav_view_button;
        self.settings.nav_menu_at_end = startup.nav_menu_at_end;
        self.settings.nav_tab_order = startup.nav_tab_order.clone();
        self.settings.nav_hidden_items = startup.nav_hidden_items.clone();
        self.settings.queue_layout = startup.queue_layout;
        self.settings.list_row_height = startup.list_row_height;
        self.settings.list_spacing = startup.list_spacing;
        self.settings.library_lists = startup.library_lists.clone();
        self.settings.player_bar_card_surface = startup.player_bar_card_surface;
        self.settings.player_bar_card_corners = startup.player_bar_card_corners;
        self.settings.player_bar_card_position = startup.player_bar_card_position;
        self.settings.player_bar_card_rating = startup.player_bar_card_rating;
        self.settings.player_bar_card_keys = startup.player_bar_card_keys;
        self.settings.player_bar_over_cover = startup.player_bar_over_cover;
        self.settings.player_bar_over_cover_style = startup.player_bar_over_cover_style;
        self.settings.player_bar_over_cover_auto_hide = startup.player_bar_over_cover_auto_hide;
        self.settings.player_bar_card = startup.player_bar_card;
        self.settings.player_bar_style = startup.player_bar_style;
        self.settings.player_bar_menu_modes = startup.player_bar_menu_modes.clone();
        self.settings.player_bar_show_active_modes = startup.player_bar_show_active_modes;
        // For the light mode switch before a login (`write_light_mode`).
        self.settings.visualizer = startup.visualizer.clone();
        self.restore_columns(startup);
        self.current_view = View::from_start_view_name(&startup.start_view).unwrap_or(View::Queue);
        self.rebuild_panes_if_news(&startup.pane_layout);
        self.sync_player_style();
        self.sync_main_view();
    }

    fn load_pane_layout_setting(&mut self, spec: &str, session_start: bool) -> Task<Message> {
        if session_start {
            // Only the start view is loaded by its own path.
            self.layout.shown = Some(OnScreen {
                views: vec![self.current_view],
                playing_panels: Vec::new(),
                queue_panel: false,
                lyrics_drawn: false,
                browsing_tab: None,
            });
        }
        let rebuilt = self.rebuild_panes_if_news(spec);
        // A session that starts on the default layout has no pane to settle.
        if rebuilt || (session_start && !self.layout.is_single()) {
            return self.pane_layout_changed();
        }
        // The panes are the panes they were: the ones the load resized
        // fetch their artwork.
        if self.layout_active() {
            self.prefetch_on_screen_artwork()
        } else {
            Task::none()
        }
    }

    /// Whether the browsing panel is on a tab it may not show
    /// ([`Self::browsing_tab_allowed`]).
    fn browsing_tab_out_of_place(&self) -> bool {
        self.browsing_panel
            .as_ref()
            .is_some_and(|panel| !self.browsing_tab_allowed(panel.active_view))
    }

    /// What the Browsing Art pane must load now that it shows `subject` and did
    /// not a message ago. Its subject changes by every route that moves the
    /// keyboard between views (a tab, a view key, a click on a pane,
    /// Ctrl+Arrow, a play that goes to the Queue) or brings the pane on
    /// screen, so the edge is read after every message
    /// ([`Self::settle_pane_layout`]) and no route has a hook of its own.
    ///
    /// Back on the playing song it is a now-playing surface that just
    /// appeared: the playing cover at full size and the song's lyrics,
    /// neither of which was asked for while the pane followed a view
    /// (`lyrics_surface_visible`). On a view it shows that view's centred
    /// row, whose full-size cover may have left the cache since the row was
    /// centred. A genre's or a playlist's collage is loaded when its row is
    /// centred and has the row's thumbnail to fall back on.
    fn artwork_subject_changed_task(&mut self, subject: ArtSubject) -> Option<Task<Message>> {
        match subject {
            ArtSubject::Playing => {
                let mut tasks: Vec<Task<Message>> =
                    self.theater_large_art_task().into_iter().collect();
                tasks.push(self.lyrics_kick_if_unresolved());
                Some(Task::batch(tasks))
            }
            ArtSubject::View(View::Harbour) => Some(self.warm_harbour_current_center()),
            ArtSubject::View(view) => self.center_large_artwork_load_task(view),
        }
    }

    /// Hold what must be true of the panes after every message, whatever
    /// route changed what is on screen (the root `update` calls this, like
    /// `resync_slot_counts`):
    /// - what came on screen since the last message loads, and the work of
    ///   a list that left stops ([`Self::take_screen_change`]). A handler
    ///   that calls `update` itself has its nested settle use this edge up,
    ///   so it returns that call's task;
    /// - the browsing panel shows no view that has a pane of its own. The
    ///   panes can come back under a tab picked while they were off screen
    ///   (a window grown back to their size, a zoomed split view closing),
    ///   and a page drawn twice shares one state and one search-input id;
    /// - no pane or bar stays "carried" once the grid that would see its
    ///   drop is no longer drawn (Settings, Theater Mode, a small window, a
    ///   logout);
    /// - the theme and an open Settings follow what the player is
    ///   ([`Self::sync_player_style`]).
    pub(crate) fn settle_pane_layout(&mut self) -> Option<Task<Message>> {
        // Whether the panes are drawn changes by routes all over the app
        // too (Settings, Theater Mode, the window's size), and the metadata
        // strip and the seek bar go back to their bar with them: the bars
        // change height.
        // The counts are read after the fit below, which sizes the panes for
        // the bars' new heights (a Player Bar pane steps aside or back with
        // Over the Cover): read before it, they held for one message.
        let mut hosts_changed = self.sync_pane_hosts();
        // Before the hold below records where the card is now.
        let card_grew = self.card_takes_more_room();
        // A new song or station, a play, a pause or a mode brings the lifted
        // player bar up, whichever route changed it.
        self.note_bar_changes();
        // The grid's size changes by routes all over the app (the window, a
        // strip or nav setting, the editor): keep every pane at its minimum.
        // A fit can take a square Browsing Art pane off screen or bring it back,
        // and the views' own artwork columns with it.
        let art_pane = self.artwork_pane_on_screen();
        // The player can lift or dock with no pane stepping aside: a cover that
        // had its room all along, asked again once the panes are fitted.
        if self.fit_panes() || self.layout.player_dock != self.player_dock() {
            // Whether the panes are drawn read the panes that had stepped
            // aside before the fit, and the navigation's form follows that.
            hosts_changed |= self.sync_nav_line();
            // So did where the player is, and the strip and the seek bar with
            // it: they change the height the panes were fitted in.
            if self.sync_pane_hosts() {
                hosts_changed = true;
                self.fit_panes();
            }
        }
        if card_grew {
            self.resync_slot_counts_on_the_cursors();
        } else if hosts_changed || art_pane != self.artwork_pane_on_screen() {
            self.resync_slot_counts();
        }
        self.settle_line_form();
        self.hold_the_cards_keys();
        if (self.layout.dragging.is_some() || self.layout.carrying.is_some())
            && !self.chrome_handles_shown()
        {
            self.layout.dragging = None;
            self.layout.carrying = None;
        }
        // What came on screen since the last message loads, and a list that
        // left stops, whichever route did it: one comparison against the
        // record, so no route needs a snapshot of its own (a pane kept
        // square that got its room back, a divider dragged, are routes too).
        // The counts are read by the artwork prefetch of a view that came.
        let came = self.take_screen_change().map(|change| {
            self.resync_slot_counts();
            self.screen_change_task(&change)
        });
        let reconcile = self
            .browsing_tab_out_of_place()
            .then(|| self.reconcile_browsing_tab());
        // What the Browsing Art pane shows follows the keyboard: load for a
        // subject it did not show a message ago. Nothing is drawn off the
        // Home screen, and a session that starts later starts from `None`.
        let subject = (self.screen == crate::Screen::Home)
            .then(|| self.artwork_pane_subject())
            .flatten();
        let art = if subject == self.layout.art_subject {
            None
        } else {
            self.layout.art_subject = subject;
            subject.and_then(|subject| self.artwork_subject_changed_task(subject))
        };
        let search = self.refocus_moved_search();
        let tasks: Vec<Task<Message>> = [came, reconcile, art, search]
            .into_iter()
            .flatten()
            .collect();
        match tasks.len() {
            0 => None,
            _ => Some(Task::batch(tasks)),
        }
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
        // Under a size rule in force `pane_layout` is the layout to go back
        // to, not the panes: a hand edit of it is that layout.
        if self.layout.auto.active.is_some() {
            match PaneLayout::parse(spec) {
                Ok(layout) => {
                    debug!(" [LAYOUT] loaded {spec:?}, the layout to go back to");
                    self.settings.pane_layout = layout.to_setting();
                    self.layout.auto.return_to = Some(layout);
                }
                Err(error) => {
                    warn!(" [LAYOUT] pane_layout {spec:?} can't be read: {error}");
                    self.toast_warn(format!("The saved layout can't be read: {error}"));
                }
            }
            return false;
        }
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
            let origin = self.layout_grid_origin();
            let (origin_x, origin_y) = (origin.x, origin.y);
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
                        "body_height": self.pane_body_height(pane, &region),
                        "tabs": self
                            .layout
                            .tabs(pane)
                            .map(|tabs| tabs.iter().map(|tab| tab.key()).collect::<Vec<_>>()),
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        let bars: Vec<serde_json::Value> = Chrome::ALL
            .into_iter()
            .map(|chrome| {
                let rect = self.chrome_rect(chrome);
                let on = match self.chrome_place(chrome) {
                    ChromePlace::Window(_) => "window".to_string(),
                    ChromePlace::Pane(pane, _) => self
                        .layout
                        .grid
                        .get(pane)
                        .map_or_else(String::new, |kind| kind.key().to_string()),
                    ChromePlace::Panel(_) => "its own pane".to_string(),
                };
                serde_json::json!({
                    "bar": chrome.key(),
                    "on": on,
                    "edge": match self.chrome_place(chrome).edge() {
                        ChromeEdge::Top => "top",
                        ChromeEdge::Bottom => "bottom",
                    },
                    "movable": self.chrome_movable(chrome),
                    "x": rect.x,
                    "y": rect.y,
                    "width": rect.width,
                    "height": rect.height,
                })
            })
            .collect();
        serde_json::json!({
            "layout": self.layout.layout().to_spec(),
            "bars": bars,
            "side_nav": self.side_nav_place().map(|place| match place {
                SideNavPlace::Window(edge) => serde_json::json!({
                    "on": "window",
                    "edge": side_name(edge),
                }),
                SideNavPlace::Pane(pane, edge) => serde_json::json!({
                    "on": self.layout.grid.get(pane).map(|kind| kind.key()),
                    "edge": side_name(edge),
                }),
            }),
            "carrying": self.layout.carrying.map(|carried| match carried {
                Carried::Bar(chrome) => chrome.key(),
                Carried::SideNav => SIDE_NAV_KEY,
            }),
            "editing": self.layout.editing,
            "active": active,
            "focus": format!("{:?}", self.current_view),
            "main": format!("{:?}", self.layout.main_view),
            "panes": panes,
            "saved": self
                .saved_layouts()
                .iter()
                .map(|saved| saved.name.clone())
                .collect::<Vec<_>>(),
            "saved_active": self.active_saved_layout(),
            "rules": self.layout_rules().entries(),
            "rule_in_force": self.layout.auto.active,
        })
    }
}
