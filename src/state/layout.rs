//! The window's pane layout as the UI holds it: an iced `pane_grid` whose
//! panes each show one [`PanelKind`]. The persisted form is
//! [`PaneLayout`] (`nokkvi_data::types::pane_layout`), one config.toml
//! string; this state is rebuilt from it and written back as it.

use std::collections::BTreeMap;

use iced::{
    Rectangle, Size,
    widget::pane_grid::{self, Axis, Configuration, Node, Pane},
};
use nokkvi_data::types::{
    pane_layout::{
        Chrome, ChromeDocks, FixedSide, PaneLayout, PaneNode, PaneView, PanelKind, PanelLayers,
        SplitAxis,
    },
    player_settings::{OverCoverStyle, PlayerBarStyle, PlayerStyle},
};

use crate::{View, views::BrowsingView};

/// The gap between two panes. It is also the whole grab strip of the divider
/// between them (no leeway into the panes, whose edge holds a scrollbar).
pub(crate) const PANE_SPACING: f32 = 4.0;
/// The least width of any pane, and the least height of a pane showing a
/// view (or a cover, lyrics, a visualizer). Panels that are a line or a bar
/// (Track Info, the player bar) have a lower one of their own
/// (`Nokkvi::pane_min_size`).
pub(crate) const PANE_MIN_SIZE: f32 = 160.0;
/// The minimum the `pane_grid` widget itself holds every pane to: none. The
/// widget knows one minimum for every pane and both axes, so the real,
/// per-pane minimums are applied to the splits' ratios before it lays out
/// (`Nokkvi::fit_panes`), and a pane kept square that has no room is given
/// no size at all (`LayoutState::collapsed`), which any floor here would
/// turn into a sliver.
pub(crate) const PANE_GRID_MIN: f32 = 0.0;
/// Height of the banner the layout editor docks above the panes.
pub(crate) const EDIT_BANNER_HEIGHT: f32 = 44.0;
/// Height of the title bar each pane carries while the editor is open.
pub(crate) const PANE_TITLE_HEIGHT: f32 = 32.0;

/// Height of the strip of tabs a pane with several panels carries above the
/// one it shows.
pub(crate) const TAB_STRIP_HEIGHT: f32 = 30.0;
/// How long the ring around the pane the keyboard steers stays up after the
/// last key press or pane click. Long enough to see where the keyboard went,
/// short enough that an idle window (a screenshot) shows no ring.
pub(crate) const FOCUS_RING_LINGER: std::time::Duration = std::time::Duration::from_millis(2500);
/// How far the cursor travels from where a pane was picked up before the
/// pane counts as carried. `pane_grid`'s own deadband: a release inside it
/// drops nothing.
pub(crate) const PANE_LIFT_DISTANCE: f32 = 10.0;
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

/// How long the window's size must rest before the layout rules read it
/// (`Nokkvi::auto_layout_timer`): a window dragged across a rule's limit
/// switches layout once, where it stops.
pub(crate) const AUTO_LAYOUT_SETTLE: std::time::Duration = std::time::Duration::from_millis(250);

/// The size a page lays out against inside a pane.
///
/// `height` is a virtual window height: the pane's own height plus the chrome
/// docked above and below the content area, because the slot-list arithmetic
/// (`chrome_height_with_header`) subtracts that chrome itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PaneBox {
    pub width: f32,
    pub height: f32,
    /// Whether the box is a pane of a custom layout, beside other panes.
    /// `false` for a page that fills the content area, and for the default
    /// layout's only pane while its editor is open (the grid is drawn then,
    /// around the one view the window showed anyway). Carried here so the
    /// size and this fact come from one read: Auto's artwork column never
    /// stacks over a list in such a pane
    /// (`BaseSlotListLayoutConfig::in_pane`).
    pub in_pane: bool,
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
        PaneView::History => View::History,
        PaneView::Stats => View::Stats,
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
        View::History => Some(PaneView::History),
        View::Stats => Some(PaneView::Stats),
        View::Harbour => Some(PaneView::Harbour),
        View::Settings | View::PlaylistEditor => None,
    }
}

/// Where a layout is kept, for a pick of the player to know it again
/// (`Nokkvi::pick_player_style`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LayoutPlace {
    /// The user's own layout (`pane_layout`).
    Own,
    /// The saved layout a size rule names, by its name in lower case.
    Saved(String),
    /// On screen and kept nowhere: one picked by hand under a size rule.
    Screen,
}

/// The texts one layout had with each player a pick put in it. A pick of a
/// player that was there gives its text back to the letter for as long as the
/// layout still reads as the last pick left it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PlayerTexts {
    pub place: LayoutPlace,
    pub texts: Vec<PlayerText>,
}

impl PlayerTexts {
    /// The text the layout had with `style`.
    pub(crate) fn of(&self, style: PlayerStyle) -> Option<&PlayerText> {
        self.texts.iter().find(|known| known.style == style)
    }

    /// Keep `text` as the one of its style, in place of the last.
    pub(crate) fn set(&mut self, text: PlayerText) {
        self.texts.retain(|known| known.style != text.style);
        self.texts.push(text);
    }
}

/// A layout's text with the player as `style`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PlayerText {
    pub style: PlayerStyle,
    pub text: String,
    /// Whether a pick worked the player's height out. It is worked out again
    /// for the next one: a setting in between can have made the player lower or
    /// higher.
    pub worked_out: bool,
}

/// What was on screen at one moment: the views drawn, and the panels that
/// show the playing song (Now Playing, Visualizer, Lyrics). The last one is
/// kept ([`LayoutState::shown`]) and each message's end is compared against
/// it ([`OnScreen::change_to`]), so what a change brings on screen loads
/// whichever route made the change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OnScreen {
    pub views: Vec<View>,
    pub playing_panels: Vec<PanelKind>,
    /// Whether the queue drew its artwork panel
    /// (`Nokkvi::queue_artwork_on_screen`): it can come up under a queue
    /// that stays on screen.
    pub queue_panel: bool,
    /// Whether a surface of the content area drew the lyrics: the queue's
    /// artwork panel or the pane that hosts them (`Nokkvi::lyrics_host`). A
    /// cover pane can take them back with no panel coming on screen. Theater
    /// Mode is left out: its entry loads what its panel needs, and counted
    /// here it would ask for the lyrics a second time.
    pub lyrics_drawn: bool,
    /// The tab the browsing panel drew beside the queue or the editor.
    pub browsing_tab: Option<BrowsingView>,
}

impl OnScreen {
    /// Whether the lists drawn at this moment are the ones drawn `now`, each
    /// where it was. Songs alone in the window and Songs in the browsing panel
    /// share a page, not their rows.
    pub(crate) fn same_lists(&self, now: &Self) -> bool {
        self.views == now.views && self.browsing_tab == now.browsing_tab
    }

    /// What changed between this moment and `now`: the views that came on
    /// screen, whether one left, and the surfaces showing the playing song
    /// that appeared. A pure function of the two records.
    pub(crate) fn change_to(&self, now: &Self) -> ScreenChange {
        let playing_panel = now
            .playing_panels
            .iter()
            .any(|kind| !self.playing_panels.contains(kind));
        ScreenChange {
            came: now
                .views
                .iter()
                .copied()
                .filter(|view| !self.views.contains(view))
                .collect(),
            left: self.views.iter().any(|view| !now.views.contains(view)),
            playing_panel,
            queue_panel: now.queue_panel && !self.queue_panel,
            lyrics: now.lyrics_drawn && !self.lyrics_drawn,
        }
    }
}

/// What came on screen or left it between two [`OnScreen`] records.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ScreenChange {
    /// The views drawn now that were not, each to be entered.
    pub came: Vec<View>,
    /// Whether a view that was drawn no longer is: its spin or find chain
    /// stops (`Nokkvi::stop_work_on_hidden_lists`).
    pub left: bool,
    /// A panel showing the playing song came up.
    pub playing_panel: bool,
    /// The queue's artwork panel came up (under a queue that may have
    /// stayed on screen).
    pub queue_panel: bool,
    /// Some surface of the content area draws the lyrics where none did.
    pub lyrics: bool,
}

impl ScreenChange {
    /// Nothing came and nothing left.
    pub(crate) fn is_quiet(&self) -> bool {
        *self == Self::default()
    }
}

/// The order the main pane looks for a view to show in, when the one it
/// showed gets pinned elsewhere: every view a pane can show, once (checked
/// below as the code compiles).
const MAIN_VIEW_FALLBACKS: [View; 10] = [
    View::Harbour,
    View::Albums,
    View::Artists,
    View::Songs,
    View::Genres,
    View::Playlists,
    View::Queue,
    View::Radios,
    View::History,
    View::Stats,
];

// The fallbacks hold each pinnable view once. `PaneView::ALL` holds every one
// (its own check), so a view added there and left out here, which the main
// pane would never fall back to, stops the build.
const _: () = {
    assert!(MAIN_VIEW_FALLBACKS.len() == PaneView::ALL.len());
    let mut pinnable = 0;
    while pinnable < PaneView::ALL.len() {
        let view = view_of(PaneView::ALL[pinnable]) as usize;
        let mut copies = 0;
        let mut place = 0;
        while place < MAIN_VIEW_FALLBACKS.len() {
            if MAIN_VIEW_FALLBACKS[place] as usize == view {
                copies += 1;
            }
            place += 1;
        }
        assert!(
            copies == 1,
            "MAIN_VIEW_FALLBACKS must hold each pinnable view once"
        );
        pinnable += 1;
    }
};

/// What the Browsing Art pane shows (`Nokkvi::artwork_pane_subject`): the
/// artwork column of the view the keyboard is in, moved into a pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArtSubject {
    /// The playing song, as Now Playing shows it (cover, visualizer,
    /// lyrics): under the Queue, whose own artwork panel is exactly that,
    /// and wherever the keyboard is on no list with a panel of its own.
    Playing,
    /// The artwork panel of a view on screen, following its centred row.
    View(View),
}

/// The pane layout and its editor's state.
#[derive(Debug, Clone)]
pub(crate) struct LayoutState {
    /// The panes and the split tree between them. Each pane's value is the
    /// panel it SHOWS.
    pub grid: pane_grid::State<PanelKind>,
    /// The panes that hold several panels as tabs: every tab in order, the
    /// shown one (the grid's value) among them. A pane with one panel has no
    /// entry. `pane_grid` keeps a pane's id through moves and swaps, so an
    /// entry follows its pane.
    pub stacks: BTreeMap<Pane, Vec<PanelKind>>,
    /// The pane whose tabs were last switched or added to: the one the
    /// tab keys step through while the keyboard is in a pane without tabs.
    pub last_stack: Option<Pane>,
    /// Until when the focus ring is up; `None` while it is hidden. Set by
    /// every key press and pane click, cleared by the ring's timer.
    pub ring_until: Option<std::time::Instant>,
    /// Whether the ring's timer is running (one at a time: it re-arms
    /// itself for what is left when the ring was extended meanwhile).
    pub ring_timer: bool,
    /// The pane whose body is the "add a tab" picker, in the editor.
    pub adding_tab: Option<Pane>,
    /// The pane whose body is the "choose another panel" picker, in the
    /// editor. The pane still holds its panel meanwhile, so a bar docked on
    /// it stays (a pane emptied first lost its docks: an empty pane has no
    /// name to dock on). At most one of the two pickers is open.
    pub choosing_panel: Option<Pane>,
    /// The view the main pane shows. Never a pinned view, Settings or the
    /// playlist editor. With the default layout it follows `current_view`.
    pub main_view: View,
    /// Whether the layout editor is open (banner + pane title bars).
    pub editing: bool,
    /// Bumped by every divider drag step. The settle timer started by a step
    /// saves the layout only if no later step came.
    pub resize_generation: u64,
    /// The ratio the user (or the saved layout) gave each split. The grid's
    /// own ratios are these fitted to the panes' minimum sizes for the
    /// window as it is now (`Nokkvi::fit_panes`), so a small window squeezes
    /// a split without changing what is saved, and growing it back restores
    /// the split.
    pub intent: std::collections::HashMap<pane_grid::Split, f32>,
    /// The splits that keep one side at a pixel size (`FixedSide`): the
    /// fit gives that side its pixels in place of the split's share, so a
    /// sidebar stays as wide as it was set whatever the window's size.
    pub fixed: std::collections::HashMap<pane_grid::Split, FixedSide>,
    /// The splits that draw a hairline in their gap (`PaneNode::Split`'s
    /// `line`): part of the layout, filled and written back like `fixed`.
    pub lines: std::collections::HashSet<pane_grid::Split>,
    /// The panes a square side lock keeps off screen right now: the square
    /// would leave the other side too little room, so the pane has no size
    /// and draws nothing, as the views' artwork column steps aside in a
    /// narrow window (`Nokkvi::fit_panes` writes it at every fit). Not part
    /// of the layout: what is saved keeps the pane and its lock. [`Self::has`]
    /// leaves these panes out, so nothing treats their panels as on screen.
    pub collapsed: Vec<pane_grid::Pane>,
    /// Whether a cover on screen has room for the player Over the Cover lifts,
    /// as the last fit of the panes left it (`Nokkvi::fit_panes`): without one
    /// it stays docked. `true` until a fit says otherwise.
    pub cover_has_room: bool,
    /// The way back of each layout a pick of the Player Style changed, one
    /// each. By their texts, not by what is on screen, so it holds when a size
    /// rule brings up another layout in between.
    pub player_texts: Vec<PlayerTexts>,
    /// The bar's own stored style as it was under the card, while the picks
    /// since then started there (`Nokkvi::pick_player_style`).
    pub bar_under_card: Option<PlayerBarStyle>,
    /// The Over the Cover Style a bar picked on the card replaced, for the way
    /// back to the card (`Nokkvi::bar_over_cover_picked`).
    pub over_cover_under_card: Option<OverCoverStyle>,
    /// Whether the panes are a layout that is only tried
    /// (`Nokkvi::layout_would_fit`): an open Settings page hears nothing of its
    /// player.
    pub only_tried: bool,
    /// What was on screen when the last message ended: the one record a
    /// change is measured against (`Nokkvi::settle_pane_layout` diffs it
    /// after every message and loads what came on screen, by whatever
    /// route). `None` until a session's first settle, which only records.
    pub shown: Option<OnScreen>,
    /// The pane held by its title bar, from the press until the drop or the
    /// release. It draws as a plain slab meanwhile: `pane_grid` draws a
    /// carried pane clipped to a box anchored where it was grabbed, which
    /// cuts a live page into an odd slice.
    pub dragging: Option<Pane>,
    /// Where the cursor was when the pane was picked up. The pane counts as
    /// carried (its tag shows) once the cursor is [`PANE_LIFT_DISTANCE`]
    /// from here.
    pub drag_origin: iced::Point,
    /// Where the player bar and the navigation (the top bar, the sidebar)
    /// are docked. Kept within what the panes allow by
    /// `pane_layout_changed`.
    pub chrome: ChromeDocks,
    /// Which layers the cover panels (Now Playing, Browsing Art) draw over
    /// their cover: each pane's own, set from its menu. Kept to the panels
    /// the panes hold by `pane_layout_changed`, like `chrome`.
    pub layers: PanelLayers,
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
    /// The same for `saved_layouts`: the lines the last save from here
    /// replaced, and when.
    pub superseded_lines: Option<(Vec<String>, std::time::Instant)>,
    /// What the Browsing Art pane showed when the panes were last settled
    /// (`Nokkvi::settle_pane_layout`); `None` while it is not drawn. A
    /// change is the edge that loads for the new subject. Not part of the
    /// layout.
    pub art_subject: Option<ArtSubject>,
    /// What the player was when this app last told the theme
    /// (`theme::player_bar_style`, `Nokkvi::sync_player_style`), and whether a
    /// pane held it: Settings lists the rows of the style it is.
    pub player_style: PlayerStyle,
    pub player_in_pane: bool,
    /// Whether this app last told the bars that a pane draws the metadata
    /// strip (`theme::strip_in_pane`, `Nokkvi::sync_strip_host`). Not part
    /// of the layout: it is what was said, kept across a layout taken back.
    pub strip_drawn: bool,
    /// The same record for the seek bar (`theme::seek_in_pane`,
    /// `Nokkvi::sync_seek_host`).
    pub seek_drawn: bool,
    /// The same record for what the player does at its dock: the bar, the
    /// Now Playing card, or lifted off it over a cover
    /// (`theme::player_dock`, `Nokkvi::sync_bar_host`).
    pub(crate) player_dock: crate::theme::PlayerDock,
    /// Whether a Navigation pane was on screen when this app last settled
    /// what follows from it (`Nokkvi::sync_nav_host`): the edge that closes
    /// the player bar's own app menu and refolds its modes.
    pub nav_drawn: bool,
    /// Whether the top bar was the line it shares with a list's toolbar when
    /// this app last said so (One Strip: `theme::nav_on_line`,
    /// `Nokkvi::sync_nav_line`). The same kind of record.
    pub nav_on_line: bool,
    /// Where the toolbar of the keyboard's view was drawn when the last
    /// message ended (`Nokkvi::refocus_moved_search`).
    pub toolbar_spot: Option<crate::update::nav_line::ToolbarSpot>,
    /// Whether the main view is up over the panes of a layout that has no
    /// main pane: a nav tab opened a view that has no pane of its own, and
    /// it fills the content area until the tab is pressed again, Escape, or
    /// the keyboard goes to a pane. Read through
    /// `Nokkvi::main_view_zoomed`, which also asks that the layout still
    /// has no main pane and the focused view no pane.
    pub main_zoomed: bool,
    /// The layout rules' say: which saved layout the window's size put on
    /// screen, and what to go back to (`Nokkvi::settle_auto_layout`).
    pub auto: AutoLayout,
}

/// What the layout rules (`settings.layout_rules`) have done.
#[derive(Debug, Clone, Default)]
pub(crate) struct AutoLayout {
    /// The saved layout a rule put on screen; `None` while no rule holds.
    pub active: Option<String>,
    /// The layout that was on screen before a rule first took over, the
    /// user's own: what comes back when no rule holds any more, and what
    /// `pane_layout` holds meanwhile. `Some` for as long as a rule is in
    /// force: nothing done to the panes under a rule replaces it.
    pub return_to: Option<PaneLayout>,
    /// The user picked another whole layout under the rule in force (a
    /// built-in or saved layout's chip, `nokkvi layout <name>`): the panes
    /// are that pick until the window's size changes rule, and edits to
    /// them are not the rule's layout's.
    pub picked: bool,
    /// The pinned view whose pane took the main role under the rule in
    /// force (`Nokkvi::adopt_main_pane`): the rule's layout is saved with
    /// that view still pinned.
    pub adopted: Option<PanelKind>,
    /// Bumped by every window resize: the settle timer a resize starts
    /// reads the rules only if no later resize came.
    pub generation: u64,
}

impl Default for LayoutState {
    fn default() -> Self {
        Self {
            grid: grid_from(&PaneLayout::default()),
            intent: std::collections::HashMap::new(),
            fixed: std::collections::HashMap::new(),
            lines: std::collections::HashSet::new(),
            collapsed: Vec::new(),
            cover_has_room: true,
            player_texts: Vec::new(),
            bar_under_card: None,
            over_cover_under_card: None,
            only_tried: false,
            shown: None,
            stacks: BTreeMap::new(),
            last_stack: None,
            ring_until: None,
            ring_timer: false,
            adding_tab: None,
            choosing_panel: None,
            main_view: View::Harbour,
            editing: false,
            resize_generation: 0,
            dragging: None,
            drag_origin: iced::Point::ORIGIN,
            chrome: ChromeDocks::default(),
            layers: PanelLayers::default(),
            carrying: None,
            saved_spec: String::new(),
            superseded: None,
            superseded_lines: None,
            art_subject: None,
            player_style: PlayerStyle::Bar,
            player_in_pane: false,
            strip_drawn: false,
            seek_drawn: false,
            player_dock: crate::theme::PlayerDock::Bar,
            nav_drawn: false,
            nav_on_line: false,
            toolbar_spot: None,
            main_zoomed: false,
            auto: AutoLayout::default(),
        }
    }
}

fn configuration_of(node: &PaneNode) -> Configuration<PanelKind> {
    match node {
        PaneNode::Leaf(kind) => Configuration::Pane(*kind),
        PaneNode::Tabs { .. } => Configuration::Pane(node.shown().unwrap_or(PanelKind::Empty)),
        PaneNode::Split {
            axis, ratio, a, b, ..
        } => Configuration::Split {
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

/// The fixed sides and the hairlines of `node`'s splits, keyed by the id
/// the grid gave each: `grid` is the tree built from `node`, so the two have
/// one shape.
fn collect_split_marks(
    node: &PaneNode,
    grid: &Node,
    fixed_out: &mut std::collections::HashMap<pane_grid::Split, FixedSide>,
    lines_out: &mut std::collections::HashSet<pane_grid::Split>,
) {
    if let (
        PaneNode::Split {
            fixed, line, a, b, ..
        },
        Node::Split {
            id,
            a: grid_a,
            b: grid_b,
            ..
        },
    ) = (node, grid)
    {
        if let Some(side) = fixed {
            fixed_out.insert(*id, *side);
        }
        if *line {
            lines_out.insert(*id);
        }
        collect_split_marks(a, grid_a, fixed_out, lines_out);
        collect_split_marks(b, grid_b, fixed_out, lines_out);
    }
}

/// Every stack of tabs in `node`, left to right.
fn collect_stacks<'a>(node: &'a PaneNode, out: &mut Vec<&'a [PanelKind]>) {
    match node {
        PaneNode::Leaf(_) => {}
        PaneNode::Tabs { panels, .. } => out.push(panels),
        PaneNode::Split { a, b, .. } => {
            collect_stacks(a, out);
            collect_stacks(b, out);
        }
    }
}

impl LayoutState {
    /// A route that ran `view`'s entry itself (a view switch re-enters a
    /// view already drawn: the queue reloads, Harbour re-rolls; a session
    /// start loads its start view) puts it on record, so the settle after
    /// the message does not enter it a second time.
    pub(crate) fn note_entered(&mut self, view: View) {
        if let Some(shown) = &mut self.shown
            && !shown.views.contains(&view)
        {
            shown.views.push(view);
        }
    }

    /// Replace the panes with `layout`'s. Every pane gets a new id, so the
    /// widget state inside the panes starts over.
    pub(crate) fn set_layout(&mut self, layout: &PaneLayout) {
        self.grid = grid_from(layout);
        // Ids of the grid that went: a new pane can have the same one.
        self.collapsed.clear();
        self.intent.clear();
        self.sync_intent();
        // The grid is the layout's own tree: walk the two together to give
        // each fixed side and each hairline its split's id.
        self.fixed.clear();
        self.lines.clear();
        collect_split_marks(
            layout.root(),
            self.grid.layout(),
            &mut self.fixed,
            &mut self.lines,
        );
        // A stack's pane is the one showing one of its tabs (a panel is in
        // the layout once, so there is one such pane).
        let mut stacks = Vec::new();
        collect_stacks(layout.root(), &mut stacks);
        self.stacks = stacks
            .into_iter()
            .filter_map(|panels| {
                let pane = self
                    .grid
                    .iter()
                    .find_map(|(pane, shown)| panels.contains(shown).then_some(*pane))?;
                Some((pane, panels.to_vec()))
            })
            .collect();
        self.adding_tab = None;
        self.choosing_panel = None;
        self.last_stack = None;
        self.chrome = layout.chrome();
        self.layers = layout.layers();
        // The old panes' ids mean nothing in the new grid.
        self.dragging = None;
        self.carrying = None;
    }

    /// The layout the panes and the bars form now, within the invariants.
    pub(crate) fn layout(&self) -> PaneLayout {
        PaneLayout::from_parts(self.node_of(self.grid.layout()), self.chrome)
            .with_layers(self.layers)
    }

    /// The ratio the user gave the split `split` (not the fitted one the
    /// grid lays out with).
    #[cfg(test)]
    pub(crate) fn split_ratio(&self, split: pane_grid::Split) -> Option<f32> {
        self.intent.get(&split).copied()
    }

    /// Bring `intent` in step with the grid after its structure changed:
    /// splits that are gone are forgotten, and a new split's ratio (the
    /// grid's own, as made) becomes its intent.
    pub(crate) fn sync_intent(&mut self) {
        fn collect(node: &Node, out: &mut Vec<(pane_grid::Split, f32)>) {
            if let Node::Split {
                id, ratio, a, b, ..
            } = node
            {
                out.push((*id, *ratio));
                collect(a, out);
                collect(b, out);
            }
        }
        let mut splits = Vec::new();
        collect(self.grid.layout(), &mut splits);
        self.intent
            .retain(|id, _| splits.iter().any(|(split, _)| split == id));
        self.fixed
            .retain(|id, _| splits.iter().any(|(split, _)| split == id));
        self.lines
            .retain(|id| splits.iter().any(|(split, _)| split == id));
        for (id, ratio) in splits {
            self.intent.entry(id).or_insert(ratio);
        }
    }

    fn node_of(&self, node: &Node) -> PaneNode {
        match node {
            Node::Pane(pane) => {
                let shown = self.grid.get(*pane).copied().unwrap_or(PanelKind::Empty);
                match self.stacks.get(pane) {
                    Some(panels) => PaneNode::Tabs {
                        active: panels.iter().position(|kind| *kind == shown).unwrap_or(0),
                        panels: panels.clone(),
                    },
                    None => PaneNode::Leaf(shown),
                }
            }
            Node::Split {
                id,
                axis,
                ratio,
                a,
                b,
                ..
            } => PaneNode::Split {
                axis: match axis {
                    Axis::Vertical => SplitAxis::Row,
                    Axis::Horizontal => SplitAxis::Column,
                },
                // What the user set, not what this window squeezed it to.
                ratio: self.intent.get(id).copied().unwrap_or(*ratio),
                fixed: self.fixed.get(id).copied(),
                line: self.lines.contains(id),
                a: Box::new(self.node_of(a)),
                b: Box::new(self.node_of(b)),
            },
        }
    }

    /// Whether the layout is one pane, whatever it shows.
    pub(crate) fn is_single(&self) -> bool {
        self.grid.len() <= 1
    }

    /// Whether a pane shows the main view (the one that follows the nav
    /// tabs). The main view is never a tab, so a pane that holds it shows
    /// it.
    pub(crate) fn has_main(&self) -> bool {
        self.has(PanelKind::Main)
    }

    /// Whether the panes are the default arrangement: the main view alone,
    /// which draws as the one view filling the content area. One pane that
    /// shows anything else (a pinned view, a cover, the blank canvas's
    /// empty pane) is drawn as a pane.
    pub(crate) fn is_classic(&self) -> bool {
        self.is_single() && self.has_main()
    }

    /// The pane that holds `kind`: the one showing it, or the one with it
    /// among its tabs. Where `kind` is drawn, or would be once its tab is up.
    pub(crate) fn pane_of(&self, kind: PanelKind) -> Option<Pane> {
        self.grid
            .iter()
            .find_map(|(pane, shown)| (*shown == kind).then_some(*pane))
            .or_else(|| {
                self.stacks
                    .iter()
                    .find_map(|(pane, panels)| panels.contains(&kind).then_some(*pane))
            })
    }

    /// The pane that holds the player bar as its panel, and in which shape:
    /// the bar or the Now Playing card (a layout holds one of them).
    pub(crate) fn bar_panel(&self) -> Option<(Pane, PanelKind)> {
        [PanelKind::PlayerBar, PanelKind::NowPlayingCard]
            .into_iter()
            .find_map(|kind| self.pane_of(kind).map(|pane| (pane, kind)))
    }

    /// Whether the layout holds a Now Playing Card pane (behind a tab too):
    /// the card then stays in its pane beside any cover, and Settings lists
    /// its Card Surface.
    pub(crate) fn holds_card(&self) -> bool {
        self.pane_of(PanelKind::NowPlayingCard).is_some()
    }

    /// Whether some pane SHOWS `kind` (a tab that is not up does not count,
    /// nor does a pane a square lock keeps off screen).
    pub(crate) fn has(&self, kind: PanelKind) -> bool {
        self.grid
            .iter()
            .any(|(pane, shown)| *shown == kind && !self.collapsed.contains(pane))
    }

    /// Whether `view` is pinned: it has a pane of its own or a tab in one,
    /// shown or not. A pinned view never shows in the main pane.
    pub(crate) fn is_pinned(&self, view: View) -> bool {
        pane_view_of(view)
            .is_some_and(|pane_view| self.pane_of(PanelKind::View(pane_view)).is_some())
    }

    /// Whether a pane shows `view` as its pinned panel.
    pub(crate) fn shows_pinned(&self, view: View) -> bool {
        pane_view_of(view).is_some_and(|pane_view| self.has(PanelKind::View(pane_view)))
    }

    /// The tabs of `pane`, when it holds several panels.
    pub(crate) fn tabs(&self, pane: Pane) -> Option<&[PanelKind]> {
        self.stacks.get(&pane).map(Vec::as_slice)
    }

    /// The panes that show a pinned view with no tabs behind them, with that
    /// view: the panes that could take the main pane's role
    /// (`main_pane_heir`) and that the nav tabs could reach without one
    /// (`nav_tabs_pane`).
    pub(crate) fn lone_view_panes(&self) -> impl Iterator<Item = (Pane, PaneView)> + '_ {
        self.grid
            .iter()
            .filter(|(pane, _)| self.tabs(**pane).is_none())
            .filter_map(|(pane, kind)| match kind {
                PanelKind::View(pane_view) => Some((*pane, *pane_view)),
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
    }

    /// Bring the tab `kind` of `pane` up. Returns whether that changed what
    /// the pane shows.
    pub(crate) fn show_tab(&mut self, pane: Pane, kind: PanelKind) -> bool {
        if !self.tabs(pane).is_some_and(|tabs| tabs.contains(&kind)) {
            return false;
        }
        match self.grid.get_mut(pane) {
            Some(shown) if *shown != kind => {
                *shown = kind;
                true
            }
            Some(_) | None => false,
        }
    }

    /// Add `kind` to `pane` as a new last tab and bring it up. The caller
    /// has checked the layout may hold it.
    pub(crate) fn add_tab(&mut self, pane: Pane, kind: PanelKind) {
        let Some(shown) = self.grid.get_mut(pane) else {
            return;
        };
        let before = *shown;
        *shown = kind;
        self.stacks
            .entry(pane)
            .or_insert_with(|| vec![before])
            .push(kind);
    }

    /// Take the tab `kind` out of `pane`. The tab after it (else the one
    /// before) comes up if it was the one shown, and a pane left with one
    /// tab is a plain pane again. Returns whether a tab was removed.
    pub(crate) fn remove_tab(&mut self, pane: Pane, kind: PanelKind) -> bool {
        let Some(panels) = self.stacks.get_mut(&pane) else {
            return false;
        };
        let Some(index) = panels.iter().position(|tab| *tab == kind) else {
            return false;
        };
        panels.remove(index);
        let next = panels.get(index).or_else(|| panels.last()).copied();
        if let (Some(next), Some(shown)) = (next, self.grid.get_mut(pane))
            && *shown == kind
        {
            *shown = next;
        }
        if panels.len() < 2 {
            self.stacks.remove(&pane);
        }
        true
    }

    /// Every pinned view that is SHOWN (a pane's own panel, or the tab that
    /// is up).
    pub(crate) fn pinned_views(&self) -> impl Iterator<Item = View> + '_ {
        self.grid.iter().filter_map(|(_, kind)| match kind {
            PanelKind::View(pane_view) => Some(view_of(*pane_view)),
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
            // Every view pinned, which only a layout with no main pane
            // allows: nothing draws the main view there, and no view is
            // left to open over the panes.
            .unwrap_or(View::Harbour)
    }

    /// Each pane's rectangle inside a grid of `size`, from the same call the
    /// `pane_grid` widget lays out with.
    pub(crate) fn regions(&self, size: Size) -> BTreeMap<Pane, Rectangle> {
        self.grid
            .layout()
            .pane_regions(PANE_SPACING, PANE_GRID_MIN, size)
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
    fn the_saved_ratio_is_the_users_not_the_fitted_one() {
        let mut state = state_of("row(62, main, queue)");
        let Node::Split { id, .. } = state.grid.layout().clone() else {
            panic!("a two-pane layout is one split");
        };
        // A small window squeezed the split; the layout still says 62.
        state.grid.resize(id, 0.4);
        assert_eq!(state.layout().to_spec(), "row(62, main, queue)");
        // The user moving it is what changes it.
        let _ = state.intent.insert(id, 0.7);
        assert_eq!(state.layout().to_spec(), "row(70, main, queue)");
        // A split made later takes the grid's ratio as its intent.
        let queue = state.pane_of(PanelKind::View(PaneView::Queue)).unwrap();
        let _ = state.grid.split(Axis::Horizontal, queue, PanelKind::Empty);
        state.sync_intent();
        assert_eq!(
            state.layout().to_spec(),
            "row(70, main, col(50, queue, empty))"
        );
    }

    #[test]
    fn a_stack_of_tabs_survives_the_grid_and_back() {
        for spec in [
            "row(60, main, tabs(lyrics, now-playing, albums))",
            "row(60, main, col(50, queue, tabs(lyrics, *now-playing, albums)))",
            "row(60, main, under(tabs(lyrics, *now-playing), player-bar))",
        ] {
            assert_eq!(state_of(spec).layout().to_spec(), spec);
        }
    }

    #[test]
    fn a_hidden_tab_is_held_but_not_shown() {
        let mut state = state_of("row(60, main, tabs(lyrics, now-playing, albums))");
        let albums = PanelKind::View(PaneView::Albums);
        let pane = state.pane_of(PanelKind::Lyrics).unwrap();
        assert_eq!(state.tabs(pane).map(<[_]>::len), Some(3));

        assert!(state.has(PanelKind::Lyrics));
        assert!(!state.has(albums));
        assert_eq!(state.pane_of(albums), Some(pane));
        // Pinned all the same: the main pane never shows it.
        assert!(state.is_pinned(View::Albums));
        assert!(!state.shows_pinned(View::Albums));
        assert_eq!(state.pinned_views().count(), 0);
        assert_eq!(state.main_view_for(View::Albums), View::Harbour);

        assert!(state.show_tab(pane, albums));
        assert!(!state.show_tab(pane, albums), "already up");
        assert!(state.has(albums));
        assert!(!state.has(PanelKind::Lyrics));
        assert!(state.shows_pinned(View::Albums));
        assert_eq!(
            state.layout().to_spec(),
            "row(60, main, tabs(lyrics, now-playing, *albums))"
        );
        // A panel that is no tab of the pane is refused.
        assert!(!state.show_tab(pane, PanelKind::Visualizer));
    }

    #[test]
    fn tabs_are_added_and_removed() {
        let mut state = state_of("row(60, main, lyrics)");
        let pane = state.pane_of(PanelKind::Lyrics).unwrap();
        assert!(state.tabs(pane).is_none());

        state.add_tab(pane, PanelKind::NowPlaying);
        state.add_tab(pane, PanelKind::Visualizer);
        assert_eq!(
            state.layout().to_spec(),
            "row(60, main, tabs(lyrics, now-playing, *visualizer))"
        );

        // The shown tab goes: the one before it comes up (it was the last).
        assert!(state.remove_tab(pane, PanelKind::Visualizer));
        assert_eq!(
            state.layout().to_spec(),
            "row(60, main, tabs(lyrics, *now-playing))"
        );
        // A hidden tab goes: the shown one stays, and one tab is a pane.
        assert!(state.remove_tab(pane, PanelKind::Lyrics));
        assert_eq!(state.layout().to_spec(), "row(60, main, now-playing)");
        assert!(state.tabs(pane).is_none());
        assert!(!state.remove_tab(pane, PanelKind::NowPlaying));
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
