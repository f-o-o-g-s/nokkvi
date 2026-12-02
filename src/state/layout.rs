//! The window's pane layout as the UI holds it: an iced `pane_grid` whose
//! panes each show one [`PanelKind`]. The persisted form is
//! [`PaneLayout`] (`nokkvi_data::types::pane_layout`), one config.toml
//! string; this state is rebuilt from it and written back as it.

use std::collections::BTreeMap;

use iced::{
    Rectangle, Size,
    widget::pane_grid::{self, Axis, Configuration, Node, Pane},
};
use nokkvi_data::types::pane_layout::{
    Chrome, ChromeDocks, PaneLayout, PaneNode, PaneView, PanelKind, SplitAxis,
};

use crate::View;

/// The gap between two panes. It is also the whole grab strip of the divider
/// between them (no leeway into the panes, whose edge holds a scrollbar).
pub(crate) const PANE_SPACING: f32 = 4.0;
/// The smallest a pane gets on either axis.
pub(crate) const PANE_MIN_SIZE: f32 = 160.0;
/// Height of the banner the layout editor docks above the panes.
pub(crate) const EDIT_BANNER_HEIGHT: f32 = 44.0;
/// Height of the title bar each pane carries while the editor is open.
pub(crate) const PANE_TITLE_HEIGHT: f32 = 32.0;

/// The least height a pane keeps for its panel once the bars docked on it
/// (and its title bar) have theirs.
pub(crate) const PANE_BODY_MIN: f32 = 96.0;
/// How near an edge of the grid a carried bar must be dropped to dock on
/// the window's edge and not on the pane under the cursor.
pub(crate) const WINDOW_EDGE_DROP_ZONE: f32 = 36.0;

/// A bar held by its handle in the layout editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Carried {
    /// The player bar or the top navigation bar.
    Bar(Chrome),
    /// The sidebar.
    SideNav,
}

/// How long after a save a settings load carrying the value it replaced is
/// read as older than the save (`LayoutState::superseded`).
pub(crate) const STALE_LOAD_WINDOW: std::time::Duration = std::time::Duration::from_secs(2);

/// The size a page lays out against inside a pane.
///
/// `height` is a virtual window height: the pane's own height plus the chrome
/// docked above and below the content area, because the slot-list arithmetic
/// (`chrome_height_with_header`) subtracts that chrome itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PaneBox {
    pub width: f32,
    pub height: f32,
}

/// The view a pinnable pane view names.
pub(crate) const fn view_of(pane_view: PaneView) -> View {
    match pane_view {
        PaneView::Queue => View::Queue,
        PaneView::Albums => View::Albums,
        PaneView::Artists => View::Artists,
        PaneView::Songs => View::Songs,
        PaneView::Genres => View::Genres,
        PaneView::Playlists => View::Playlists,
        PaneView::Radios => View::Radios,
        PaneView::Harbour => View::Harbour,
    }
}

/// The pinnable pane view of a view; `None` for Settings and the playlist
/// editor, which always render full-size.
pub(crate) const fn pane_view_of(view: View) -> Option<PaneView> {
    match view {
        View::Queue => Some(PaneView::Queue),
        View::Albums => Some(PaneView::Albums),
        View::Artists => Some(PaneView::Artists),
        View::Songs => Some(PaneView::Songs),
        View::Genres => Some(PaneView::Genres),
        View::Playlists => Some(PaneView::Playlists),
        View::Radios => Some(PaneView::Radios),
        View::Harbour => Some(PaneView::Harbour),
        View::Settings | View::PlaylistEditor => None,
    }
}

/// The order the main pane looks for a view to show in, when the one it
/// showed gets pinned elsewhere.
const MAIN_VIEW_FALLBACKS: [View; 8] = [
    View::Harbour,
    View::Albums,
    View::Artists,
    View::Songs,
    View::Genres,
    View::Playlists,
    View::Queue,
    View::Radios,
];

/// The pane layout and its editor's state.
#[derive(Debug, Clone)]
pub(crate) struct LayoutState {
    /// The panes and the split tree between them.
    pub grid: pane_grid::State<PanelKind>,
    /// The view the main pane shows. Never a pinned view, Settings or the
    /// playlist editor. With the default layout it follows `current_view`.
    pub main_view: View,
    /// Whether the layout editor is open (banner + pane title bars).
    pub editing: bool,
    /// Bumped by every divider drag step. The settle timer started by a step
    /// saves the layout only if no later step came.
    pub resize_generation: u64,
    /// The pane held by its title bar, from the press until the drop or the
    /// release. It draws as a plain slab meanwhile: `pane_grid` draws a
    /// carried pane clipped to a box anchored where it was grabbed, which
    /// cuts a live page into an odd slice.
    pub dragging: Option<Pane>,
    /// Where the player bar and the navigation (the top bar, the sidebar)
    /// are docked. Kept within what the panes allow by
    /// `pane_layout_changed`.
    pub chrome: ChromeDocks,
    /// The bar held by its handle in the editor, from the press until the
    /// release: the release docks it on the edge under the cursor.
    pub carrying: Option<Carried>,
    /// The `pane_layout` value the settings store is known to hold: the last
    /// load's, or the last one saved from here. A load carrying it again is
    /// no news, and a save of it is no change.
    pub saved_spec: String,
    /// The value the last save from here replaced, and when. A settings load
    /// that was already on its way when the save went out still carries it:
    /// for [`STALE_LOAD_WINDOW`] after the save, that value is taken for
    /// such a load and not for a hand edit back to it.
    pub superseded: Option<(String, std::time::Instant)>,
}

impl Default for LayoutState {
    fn default() -> Self {
        Self {
            grid: grid_from(&PaneLayout::default()),
            main_view: View::Harbour,
            editing: false,
            resize_generation: 0,
            dragging: None,
            chrome: ChromeDocks::default(),
            carrying: None,
            saved_spec: String::new(),
            superseded: None,
        }
    }
}

fn configuration_of(node: &PaneNode) -> Configuration<PanelKind> {
    match node {
        PaneNode::Leaf(kind) => Configuration::Pane(*kind),
        PaneNode::Split { axis, ratio, a, b } => Configuration::Split {
            axis: match axis {
                // iced names a split by its divider line: side-by-side panes
                // are split by a vertical one.
                SplitAxis::Row => Axis::Vertical,
                SplitAxis::Column => Axis::Horizontal,
            },
            ratio: *ratio,
            a: Box::new(configuration_of(a)),
            b: Box::new(configuration_of(b)),
        },
    }
}

fn grid_from(layout: &PaneLayout) -> pane_grid::State<PanelKind> {
    pane_grid::State::with_configuration(configuration_of(layout.root()))
}

impl LayoutState {
    /// Replace the panes with `layout`'s. Every pane gets a new id, so the
    /// widget state inside the panes starts over.
    pub(crate) fn set_layout(&mut self, layout: &PaneLayout) {
        self.grid = grid_from(layout);
        self.chrome = layout.chrome();
        // The old panes' ids mean nothing in the new grid.
        self.dragging = None;
        self.carrying = None;
    }

    /// The layout the panes and the bars form now, within the invariants.
    pub(crate) fn layout(&self) -> PaneLayout {
        PaneLayout::from_parts(self.node_of(self.grid.layout()), self.chrome)
    }

    /// The ratio of the split `split` sits at.
    pub(crate) fn split_ratio(&self, split: pane_grid::Split) -> Option<f32> {
        fn find(node: &Node, split: pane_grid::Split) -> Option<f32> {
            match node {
                Node::Pane(_) => None,
                Node::Split {
                    id, ratio, a, b, ..
                } => {
                    if *id == split {
                        Some(*ratio)
                    } else {
                        find(a, split).or_else(|| find(b, split))
                    }
                }
            }
        }
        find(self.grid.layout(), split)
    }

    fn node_of(&self, node: &Node) -> PaneNode {
        match node {
            Node::Pane(pane) => {
                PaneNode::Leaf(self.grid.get(*pane).copied().unwrap_or(PanelKind::Empty))
            }
            Node::Split {
                axis, ratio, a, b, ..
            } => PaneNode::split(
                match axis {
                    Axis::Vertical => SplitAxis::Row,
                    Axis::Horizontal => SplitAxis::Column,
                },
                *ratio,
                self.node_of(a),
                self.node_of(b),
            ),
        }
    }

    /// Whether the layout is one pane (the main view alone).
    pub(crate) fn is_single(&self) -> bool {
        self.grid.len() <= 1
    }

    /// The pane showing `kind`, if one does.
    pub(crate) fn pane_of(&self, kind: PanelKind) -> Option<Pane> {
        self.grid
            .iter()
            .find_map(|(pane, shown)| (*shown == kind).then_some(*pane))
    }

    /// Whether some pane shows `kind`.
    pub(crate) fn has(&self, kind: PanelKind) -> bool {
        self.pane_of(kind).is_some()
    }

    /// Whether `view` is pinned to a pane of its own.
    pub(crate) fn is_pinned(&self, view: View) -> bool {
        pane_view_of(view).is_some_and(|pane_view| self.has(PanelKind::View(pane_view)))
    }

    /// Every pinned view.
    pub(crate) fn pinned_views(&self) -> impl Iterator<Item = View> + '_ {
        self.grid.iter().filter_map(|(_, kind)| match kind {
            PanelKind::View(pane_view) => Some(view_of(*pane_view)),
            PanelKind::Main
            | PanelKind::NowPlaying
            | PanelKind::Cover
            | PanelKind::Visualizer
            | PanelKind::Lyrics
            | PanelKind::Empty => None,
        })
    }

    /// The view the main pane should show: `wanted` unless it is pinned or
    /// never renders in a pane, else the first unpinned fallback.
    pub(crate) fn main_view_for(&self, wanted: View) -> View {
        if pane_view_of(wanted).is_some() && !self.is_pinned(wanted) {
            return wanted;
        }
        MAIN_VIEW_FALLBACKS
            .into_iter()
            .find(|view| !self.is_pinned(*view))
            // Unreachable: a layout always leaves one view unpinned.
            .unwrap_or(View::Harbour)
    }

    /// Each pane's rectangle inside a grid of `size`, from the same call the
    /// `pane_grid` widget lays out with.
    pub(crate) fn regions(&self, size: Size) -> BTreeMap<Pane, Rectangle> {
        self.grid
            .layout()
            .pane_regions(PANE_SPACING, PANE_MIN_SIZE, size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_of(spec: &str) -> LayoutState {
        let mut state = LayoutState::default();
        state.set_layout(&PaneLayout::parse(spec).unwrap());
        state
    }

    #[test]
    fn the_default_layout_is_the_main_view_alone() {
        let state = LayoutState::default();
        assert!(state.is_single());
        assert!(state.has(PanelKind::Main));
        assert!(state.layout().is_default());
        assert!(!state.editing);
    }

    #[test]
    fn a_layout_survives_the_grid_and_back() {
        for spec in [
            "row(62, main, queue)",
            "row(60, main, col(50, now-playing, queue))",
            "col(30, albums, row(40, main, empty))",
            "row(26, artists, row(46, main, col(50, now-playing, queue)))",
        ] {
            assert_eq!(state_of(spec).layout().to_spec(), spec);
        }
    }

    #[test]
    fn the_bars_docks_survive_the_grid_and_back() {
        for spec in [
            "over(row(62, main, queue), player-bar)",
            "row(60, main, col(50, now-playing, under(over(queue, nav), player-bar)))",
        ] {
            assert_eq!(state_of(spec).layout().to_spec(), spec);
        }
    }

    #[test]
    fn a_split_reports_its_ratio() {
        let state = state_of("row(62, main, queue)");
        let Node::Split { id, .. } = state.grid.layout() else {
            panic!("a two-pane layout is one split");
        };
        assert_eq!(state.split_ratio(*id), Some(0.62));
    }

    #[test]
    fn pinned_views_are_found() {
        let state = state_of("row(26, artists, row(46, main, col(50, now-playing, queue)))");
        assert!(state.is_pinned(View::Artists));
        assert!(state.is_pinned(View::Queue));
        assert!(!state.is_pinned(View::Albums));
        assert!(!state.is_pinned(View::Settings));
        let mut pinned: Vec<View> = state.pinned_views().collect();
        pinned.sort_by_key(|view| format!("{view:?}"));
        assert_eq!(pinned, vec![View::Artists, View::Queue]);
        assert!(state.has(PanelKind::NowPlaying));
        assert!(!state.has(PanelKind::Empty));
    }

    #[test]
    fn the_main_view_never_lands_on_a_pinned_view() {
        let state = state_of("row(50, main, row(50, harbour, queue))");
        assert_eq!(state.main_view_for(View::Albums), View::Albums);
        // Pinned: the first unpinned fallback instead.
        assert_eq!(state.main_view_for(View::Harbour), View::Albums);
        assert_eq!(state.main_view_for(View::Queue), View::Albums);
        // Settings and the editor never render in a pane.
        assert_eq!(state.main_view_for(View::Settings), View::Albums);
        assert_eq!(
            LayoutState::default().main_view_for(View::PlaylistEditor),
            View::Harbour
        );
    }

    #[test]
    fn regions_split_the_grid_and_leave_the_gap() {
        let state = state_of("row(50, main, queue)");
        let regions = state.regions(Size::new(1004.0, 600.0));
        let main = regions[&state.pane_of(PanelKind::Main).unwrap()];
        let queue = regions[&state.pane_of(PanelKind::View(PaneView::Queue)).unwrap()];
        assert_eq!(main.x, 0.0);
        assert_eq!(main.width, 500.0);
        assert_eq!(queue.x, 500.0 + PANE_SPACING);
        assert_eq!(queue.width, 500.0);
        assert_eq!(main.height, 600.0);
    }

    #[test]
    fn every_pane_view_maps_to_a_view_and_back() {
        for pane_view in PaneView::ALL {
            assert_eq!(pane_view_of(view_of(pane_view)), Some(pane_view));
        }
    }
}
