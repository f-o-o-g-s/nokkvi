//! The window's pane layout: a binary split tree whose leaves are panels.
//!
//! This is the persisted, iced-free form. The UI crate mirrors it into an
//! iced `pane_grid::State` and writes it back as one config.toml string
//! (`pane_layout`), e.g. `row(62, main, col(50, now-playing, queue))`.
//!
//! Invariants, held by [`PaneLayout::sanitized`] and checked by
//! [`PaneLayout::can_place`]:
//! - exactly one [`PanelKind::Main`] (the pane that follows the nav tabs);
//! - every other panel at most once, [`PanelKind::Empty`] aside;
//! - at least one view stays unpinned, so Main always has one to show;
//! - at most [`MAX_PANES`] leaves.

use std::fmt;

/// The most panes one layout holds. A spec with more is refused.
pub const MAX_PANES: usize = 12;

/// The smallest and largest share a split gives its first child.
pub const MIN_SPLIT_RATIO: f32 = 0.05;
pub const MAX_SPLIT_RATIO: f32 = 0.95;

/// A view that can be pinned to a pane of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PaneView {
    Queue,
    Albums,
    Artists,
    Songs,
    Genres,
    Playlists,
    Radios,
    Harbour,
}

impl PaneView {
    /// Every pinnable view, in the order pickers list them.
    pub const ALL: [PaneView; 8] = [
        PaneView::Queue,
        PaneView::Albums,
        PaneView::Artists,
        PaneView::Songs,
        PaneView::Genres,
        PaneView::Playlists,
        PaneView::Radios,
        PaneView::Harbour,
    ];

    /// The name a spec writes this view as. Wire strings: never rename one.
    pub const fn key(self) -> &'static str {
        match self {
            PaneView::Queue => "queue",
            PaneView::Albums => "albums",
            PaneView::Artists => "artists",
            PaneView::Songs => "songs",
            PaneView::Genres => "genres",
            PaneView::Playlists => "playlists",
            PaneView::Radios => "radios",
            PaneView::Harbour => "harbour",
        }
    }

    /// The name a picker shows.
    pub const fn label(self) -> &'static str {
        match self {
            PaneView::Queue => "Queue",
            PaneView::Albums => "Albums",
            PaneView::Artists => "Artists",
            PaneView::Songs => "Songs",
            PaneView::Genres => "Genres",
            PaneView::Playlists => "Playlists",
            PaneView::Radios => "Radios",
            PaneView::Harbour => "Harbour",
        }
    }
}

/// What one pane shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PanelKind {
    /// The pane that follows the nav tabs: it shows whichever view is not
    /// pinned elsewhere. Every layout has exactly one.
    Main,
    /// A view pinned to this pane.
    View(PaneView),
    /// The playing cover with the over-cover visualizer and the lyrics, all
    /// three stacked in one pane.
    NowPlaying,
    /// The playing cover alone.
    Cover,
    /// The visualizer alone, filling its pane.
    Visualizer,
    /// The playing song's lyrics alone.
    Lyrics,
    /// Nothing yet: the pane draws a picker.
    Empty,
}

impl PanelKind {
    /// The name a spec writes this panel as.
    pub const fn key(self) -> &'static str {
        match self {
            PanelKind::Main => "main",
            PanelKind::View(view) => view.key(),
            PanelKind::NowPlaying => "now-playing",
            PanelKind::Cover => "cover",
            PanelKind::Visualizer => "visualizer",
            PanelKind::Lyrics => "lyrics",
            PanelKind::Empty => "empty",
        }
    }

    /// The name a title bar or a picker shows.
    pub const fn label(self) -> &'static str {
        match self {
            PanelKind::Main => "Main View",
            PanelKind::View(view) => view.label(),
            PanelKind::NowPlaying => "Now Playing",
            PanelKind::Cover => "Cover",
            PanelKind::Visualizer => "Visualizer",
            PanelKind::Lyrics => "Lyrics",
            PanelKind::Empty => "Empty",
        }
    }

    /// The panel a spec name stands for: any case, `_` for `-`, and `radio`
    /// (the nav tab's key) for `radios`.
    pub fn from_key(key: &str) -> Option<Self> {
        let key = key.trim().to_ascii_lowercase().replace('_', "-");
        match key.as_str() {
            "main" => Some(PanelKind::Main),
            "now-playing" | "nowplaying" => Some(PanelKind::NowPlaying),
            "cover" => Some(PanelKind::Cover),
            "visualizer" => Some(PanelKind::Visualizer),
            "lyrics" => Some(PanelKind::Lyrics),
            "empty" => Some(PanelKind::Empty),
            "radio" => Some(PanelKind::View(PaneView::Radios)),
            other => PaneView::ALL
                .into_iter()
                .find(|view| view.key() == other)
                .map(PanelKind::View),
        }
    }

    /// Whether a layout may hold this panel more than once.
    pub const fn repeats(self) -> bool {
        matches!(self, PanelKind::Empty)
    }
}

/// A bar of the window's chrome that can be docked somewhere else than its
/// usual edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Chrome {
    /// The player bar (with the strip it carries).
    PlayerBar,
    /// The top navigation bar (with the strip row under it), in the top-nav
    /// layout. The sidebar of the side-nav layout docks on its own
    /// ([`SideDock`]).
    NavBar,
}

impl Chrome {
    /// Both bars, in the order a pane stacks them from its top edge down
    /// (and the window's top chrome: the nav above the player bar).
    pub const ALL: [Chrome; 2] = [Chrome::NavBar, Chrome::PlayerBar];

    /// The name a spec writes this bar as.
    pub const fn key(self) -> &'static str {
        match self {
            Chrome::PlayerBar => "player-bar",
            Chrome::NavBar => "nav",
        }
    }

    /// The name the layout editor shows.
    pub const fn label(self) -> &'static str {
        match self {
            Chrome::PlayerBar => "Player Bar",
            Chrome::NavBar => "Navigation",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        let key = key.trim().to_ascii_lowercase().replace('_', "-");
        match key.as_str() {
            "player-bar" | "playerbar" | "player" => Some(Chrome::PlayerBar),
            "nav" | "nav-bar" | "navbar" | "navigation" => Some(Chrome::NavBar),
            _ => None,
        }
    }
}

/// The edge of the window, or of a pane, a bar sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChromeEdge {
    Top,
    Bottom,
}

/// Where a bar is docked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ChromeDock {
    /// Where it always was: the player bar along the window's bottom edge,
    /// the navigation where Settings puts it.
    #[default]
    Default,
    /// Along the window's top or bottom edge, as wide as the content area.
    Window(ChromeEdge),
    /// On the top or bottom edge of the pane showing this panel, as wide as
    /// that pane. A layout without the panel docks the bar by default.
    Pane(PanelKind, ChromeEdge),
}

/// The side of the window, or of a pane, the sidebar sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SideEdge {
    Left,
    Right,
}

/// Where the sidebar (the navigation in the side-nav layout) is docked. It
/// runs the full height of what it is docked on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SideDock {
    /// Along the window's left edge (where it always was) or its right.
    Window(SideEdge),
    /// On the left or right edge of the pane showing this panel. A layout
    /// without the panel docks the sidebar on the window's left edge.
    Pane(PanelKind, SideEdge),
}

impl Default for SideDock {
    fn default() -> Self {
        SideDock::Window(SideEdge::Left)
    }
}

/// The name a spec writes the sidebar as.
pub const SIDE_NAV_KEY: &str = "side-nav";

fn is_side_nav_key(key: &str) -> bool {
    let key = key.trim().to_ascii_lowercase().replace('_', "-");
    matches!(key.as_str(), "side-nav" | "sidenav" | "sidebar" | "side")
}

/// Where the bars are docked: the player bar, and the navigation as the top
/// bar and as the sidebar (each nav layout keeps its own dock, so switching
/// the nav layout in Settings loses neither).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ChromeDocks {
    pub player_bar: ChromeDock,
    pub nav: ChromeDock,
    pub side_nav: SideDock,
}

impl ChromeDocks {
    /// Where `chrome` is docked.
    pub const fn of(&self, chrome: Chrome) -> ChromeDock {
        match chrome {
            Chrome::PlayerBar => self.player_bar,
            Chrome::NavBar => self.nav,
        }
    }

    /// Dock `chrome` at `dock`.
    pub fn set(&mut self, chrome: Chrome, dock: ChromeDock) {
        match chrome {
            Chrome::PlayerBar => self.player_bar = dock,
            Chrome::NavBar => self.nav = dock,
        }
    }

    /// Whether every bar sits where it always did.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Which way a split lays its two children out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SplitAxis {
    /// Side by side: the first child on the left.
    Row,
    /// Stacked: the first child on top.
    Column,
}

impl SplitAxis {
    const fn key(self) -> &'static str {
        match self {
            SplitAxis::Row => "row",
            SplitAxis::Column => "col",
        }
    }
}

/// One node of the layout tree.
#[derive(Debug, Clone, PartialEq)]
pub enum PaneNode {
    Split {
        axis: SplitAxis,
        /// The first child's share of the split, in `0.0..=1.0`.
        ratio: f32,
        a: Box<PaneNode>,
        b: Box<PaneNode>,
    },
    Leaf(PanelKind),
}

impl PaneNode {
    /// A split of two nodes.
    pub fn split(axis: SplitAxis, ratio: f32, a: PaneNode, b: PaneNode) -> Self {
        PaneNode::Split {
            axis,
            ratio,
            a: Box::new(a),
            b: Box::new(b),
        }
    }

    fn collect_leaves(&self, out: &mut Vec<PanelKind>) {
        match self {
            PaneNode::Leaf(kind) => out.push(*kind),
            PaneNode::Split { a, b, .. } => {
                a.collect_leaves(out);
                b.collect_leaves(out);
            }
        }
    }

    fn for_each_leaf_mut(&mut self, f: &mut impl FnMut(&mut PanelKind)) {
        match self {
            PaneNode::Leaf(kind) => f(kind),
            PaneNode::Split { a, b, .. } => {
                a.for_each_leaf_mut(f);
                b.for_each_leaf_mut(f);
            }
        }
    }

    fn clamp_ratios(&mut self) {
        if let PaneNode::Split { ratio, a, b, .. } = self {
            *ratio = round_ratio(*ratio);
            a.clamp_ratios();
            b.clamp_ratios();
        }
    }

    fn write_spec(&self, out: &mut String, chrome: &ChromeDocks) {
        match self {
            PaneNode::Leaf(kind) => {
                let mut leaf = kind.key().to_string();
                for bar in Chrome::ALL {
                    if let ChromeDock::Pane(on, edge) = chrome.of(bar)
                        && on == *kind
                    {
                        leaf = wrap_spec(&leaf, edge_word(edge), bar.key());
                    }
                }
                if let SideDock::Pane(on, edge) = chrome.side_nav
                    && on == *kind
                {
                    leaf = wrap_spec(&leaf, side_word(edge), SIDE_NAV_KEY);
                }
                out.push_str(&leaf);
            }
            PaneNode::Split { axis, ratio, a, b } => {
                out.push_str(axis.key());
                out.push('(');
                out.push_str(&format_percent(*ratio));
                out.push_str(", ");
                a.write_spec(out, chrome);
                out.push_str(", ");
                b.write_spec(out, chrome);
                out.push(')');
            }
        }
    }
}

/// `inner` with the bar `key` docked on the edge `word` names:
/// `over(inner, nav)`, `right(inner, side-nav)`.
fn wrap_spec(inner: &str, word: &str, key: &str) -> String {
    format!("{word}({inner}, {key})")
}

const fn edge_word(edge: ChromeEdge) -> &'static str {
    match edge {
        ChromeEdge::Top => "over",
        ChromeEdge::Bottom => "under",
    }
}

const fn side_word(edge: SideEdge) -> &'static str {
    match edge {
        SideEdge::Left => "left",
        SideEdge::Right => "right",
    }
}

/// A split's ratio as a spec stores it: clamped, to a tenth of a percent.
/// Rounding here makes `to_spec` → `parse` → `to_spec` a fixed point, which
/// is how the UI tells its own saved layout from a hand edit.
pub fn round_ratio(ratio: f32) -> f32 {
    let ratio = if ratio.is_finite() { ratio } else { 0.5 };
    let clamped = ratio.clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO);
    (clamped * 1000.0).round() / 1000.0
}

/// `0.625` → `62.5`, `0.62` → `62`.
fn format_percent(ratio: f32) -> String {
    let tenths = (round_ratio(ratio) * 1000.0).round() as u32;
    if tenths.is_multiple_of(10) {
        format!("{}", tenths / 10)
    } else {
        format!("{}.{}", tenths / 10, tenths % 10)
    }
}

/// Why a layout spec was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaneLayoutError {
    /// The text is not a layout: what was wrong, and where.
    Syntax { at: usize, expected: &'static str },
    /// A panel name no panel has.
    UnknownPanel(String),
    /// More than [`MAX_PANES`] panes.
    TooManyPanes(usize),
    /// Splits nested deeper than any layout of [`MAX_PANES`] panes needs.
    TooDeep,
}

impl fmt::Display for PaneLayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PaneLayoutError::Syntax { at, expected } => {
                write!(f, "expected {expected} at character {}", at + 1)
            }
            PaneLayoutError::UnknownPanel(name) => write!(f, "no panel is called \"{name}\""),
            PaneLayoutError::TooManyPanes(count) => {
                write!(f, "{count} panes, and a layout holds at most {MAX_PANES}")
            }
            PaneLayoutError::TooDeep => {
                write!(f, "splits nested more than {MAX_PANES} deep")
            }
        }
    }
}

impl std::error::Error for PaneLayoutError {}

/// Why a panel can't go into a pane (see [`PaneLayout::can_place`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceError {
    /// The layout already shows this panel in another pane.
    AlreadyShown,
    /// Pinning this view would leave the main pane with none to show.
    LastUnpinnedView,
    /// The main pane stays the main pane.
    MainIsFixed,
}

impl fmt::Display for PlaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PlaceError::AlreadyShown => "That panel is already in the layout",
            PlaceError::LastUnpinnedView => "The main view needs one view left to show",
            PlaceError::MainIsFixed => "The main view can't be replaced",
        })
    }
}

/// A built-in layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutPreset {
    /// The name `nokkvi layout <key>` takes.
    pub key: &'static str,
    /// The name the edit banner shows.
    pub label: &'static str,
    /// The layout, as a spec.
    pub spec: &'static str,
}

/// The built-in layouts, in the order the edit banner lists them. The first
/// is the default: the main view alone.
pub const LAYOUT_PRESETS: [LayoutPreset; 7] = [
    LayoutPreset {
        key: "classic",
        label: "Classic",
        spec: "main",
    },
    LayoutPreset {
        key: "queue-side",
        label: "Queue Sidebar",
        spec: "row(66, main, queue)",
    },
    LayoutPreset {
        key: "now-playing-side",
        label: "Now Playing Sidebar",
        spec: "row(66, main, now-playing)",
    },
    LayoutPreset {
        key: "stack",
        label: "Stack",
        spec: "row(60, main, col(50, now-playing, queue))",
    },
    LayoutPreset {
        key: "columns",
        label: "Three Columns",
        spec: "row(36, main, row(52, queue, now-playing))",
    },
    LayoutPreset {
        key: "browser",
        label: "Browser",
        spec: "row(26, artists, row(46, main, col(50, now-playing, queue)))",
    },
    // The now-playing layers each in a pane of their own: the cover over the
    // queue, the lyrics beside the main view, the visualizer along the bottom.
    LayoutPreset {
        key: "stage",
        label: "Stage",
        spec: "col(72, row(22, col(42, cover, queue), row(64, main, lyrics)), visualizer)",
    },
];

/// The window's pane layout.
#[derive(Debug, Clone, PartialEq)]
pub struct PaneLayout {
    root: PaneNode,
    chrome: ChromeDocks,
}

impl Default for PaneLayout {
    /// The main view alone, the bars where they always were.
    fn default() -> Self {
        Self {
            root: PaneNode::Leaf(PanelKind::Main),
            chrome: ChromeDocks::default(),
        }
    }
}

impl PaneLayout {
    /// A layout from a tree, brought within the invariants.
    pub fn from_root(root: PaneNode) -> Self {
        Self::from_parts(root, ChromeDocks::default())
    }

    /// A layout from a tree and the bars' docks, brought within the
    /// invariants.
    pub fn from_parts(root: PaneNode, chrome: ChromeDocks) -> Self {
        Self { root, chrome }.sanitized()
    }

    /// Where the player bar and the navigation are docked.
    pub fn chrome(&self) -> ChromeDocks {
        self.chrome
    }

    /// The tree's root.
    pub fn root(&self) -> &PaneNode {
        &self.root
    }

    /// Every pane's panel, left to right, top to bottom.
    pub fn leaves(&self) -> Vec<PanelKind> {
        let mut out = Vec::new();
        self.root.collect_leaves(&mut out);
        out
    }

    /// Whether some pane shows `kind`.
    pub fn contains(&self, kind: PanelKind) -> bool {
        self.leaves().contains(&kind)
    }

    /// The panes alone as a spec, without the bars' docks: what a built-in
    /// layout is compared against (a preset arranges panes and leaves the
    /// bars where the user put them).
    pub fn panes_spec(&self) -> String {
        let mut out = String::new();
        self.root.write_spec(&mut out, &ChromeDocks::default());
        out
    }

    /// This layout's panes with the bars docked as `chrome` says, where the
    /// panes allow it.
    #[must_use]
    pub fn with_chrome(mut self, chrome: ChromeDocks) -> Self {
        self.chrome = chrome;
        self.sanitized()
    }

    /// Whether this is the default layout: the main view alone, the bars
    /// where they always were.
    pub fn is_default(&self) -> bool {
        matches!(self.root, PaneNode::Leaf(PanelKind::Main)) && self.chrome.is_default()
    }

    /// Read a spec such as `row(62, main, col(50, now-playing, queue))`, then
    /// bring it within the invariants ([`Self::sanitized`]). An empty spec is
    /// the default layout.
    pub fn parse(spec: &str) -> Result<Self, PaneLayoutError> {
        if spec.trim().is_empty() {
            return Ok(Self::default());
        }
        let mut parser = Parser::new(spec);
        let root = parser.node()?;
        parser.end()?;
        let mut leaves = Vec::new();
        root.collect_leaves(&mut leaves);
        if leaves.len() > MAX_PANES {
            return Err(PaneLayoutError::TooManyPanes(leaves.len()));
        }
        Ok(Self {
            root,
            chrome: parser.chrome,
        }
        .sanitized())
    }

    /// The built-in layout `text` names by its key, if it names one.
    pub fn preset(text: &str) -> Option<&'static LayoutPreset> {
        let wanted = text.trim();
        LAYOUT_PRESETS
            .iter()
            .find(|preset| preset.key.eq_ignore_ascii_case(wanted))
    }

    /// The layout a preset key or a spec names.
    pub fn from_preset_or_spec(text: &str) -> Result<Self, PaneLayoutError> {
        let wanted = text.trim();
        match LAYOUT_PRESETS
            .iter()
            .find(|preset| preset.key.eq_ignore_ascii_case(wanted))
        {
            Some(preset) => Self::parse(preset.spec),
            None => Self::parse(wanted),
        }
    }

    /// The spec that reads back as this layout.
    ///
    /// A bar docked on a pane wraps that pane's name (`under(queue,
    /// player-bar)`); one docked on a window edge wraps the whole layout
    /// (`over(row(60, main, queue), player-bar)`). A bar where it always was
    /// is not written.
    pub fn to_spec(&self) -> String {
        let mut out = String::new();
        self.root.write_spec(&mut out, &self.chrome);
        for chrome in Chrome::ALL {
            if let ChromeDock::Window(edge) = self.chrome.of(chrome) {
                out = wrap_spec(&out, edge_word(edge), chrome.key());
            }
        }
        // The window's left edge is where the sidebar always was.
        if self.chrome.side_nav == SideDock::Window(SideEdge::Right) {
            out = wrap_spec(&out, side_word(SideEdge::Right), SIDE_NAV_KEY);
        }
        out
    }

    /// The value config.toml stores: the spec, or nothing for the default
    /// layout (which the sparse config then leaves out).
    pub fn to_setting(&self) -> String {
        if self.is_default() {
            String::new()
        } else {
            self.to_spec()
        }
    }

    /// Whether `kind` may go into a pane that now shows `replacing`.
    pub fn can_place(&self, kind: PanelKind, replacing: PanelKind) -> Result<(), PlaceError> {
        if replacing == PanelKind::Main || kind == PanelKind::Main {
            return Err(PlaceError::MainIsFixed);
        }
        if kind == replacing || kind.repeats() {
            return Ok(());
        }
        let leaves = self.leaves();
        if leaves.contains(&kind) {
            return Err(PlaceError::AlreadyShown);
        }
        if matches!(kind, PanelKind::View(_)) {
            let pinned = leaves
                .iter()
                .filter(|leaf| matches!(leaf, PanelKind::View(_)) && **leaf != replacing)
                .count();
            if pinned + 1 >= PaneView::ALL.len() {
                return Err(PlaceError::LastUnpinnedView);
            }
        }
        Ok(())
    }

    /// The same layout within the invariants: ratios clamped and rounded, a
    /// second copy of a panel emptied, one view kept unpinned, and a main
    /// pane put in when none is there (in the first empty pane, else beside
    /// everything else).
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        self.root.clamp_ratios();
        // The window's bottom edge is where the player bar always was, and
        // its top edge the navigation's.
        if self.chrome.player_bar == ChromeDock::Window(ChromeEdge::Bottom) {
            self.chrome.player_bar = ChromeDock::Default;
        }
        if self.chrome.nav == ChromeDock::Window(ChromeEdge::Top) {
            self.chrome.nav = ChromeDock::Default;
        }

        let mut seen: Vec<PanelKind> = Vec::new();
        let mut pinned_views = 0usize;
        self.root.for_each_leaf_mut(&mut |kind| {
            if kind.repeats() {
                return;
            }
            let over_view_limit =
                matches!(kind, PanelKind::View(_)) && pinned_views + 1 >= PaneView::ALL.len();
            if seen.contains(kind) || over_view_limit {
                *kind = PanelKind::Empty;
                return;
            }
            if matches!(kind, PanelKind::View(_)) {
                pinned_views += 1;
            }
            seen.push(*kind);
        });

        if !seen.contains(&PanelKind::Main) {
            let mut placed = false;
            self.root.for_each_leaf_mut(&mut |kind| {
                if !placed && *kind == PanelKind::Empty {
                    *kind = PanelKind::Main;
                    placed = true;
                }
            });
            if !placed {
                let rest = std::mem::replace(&mut self.root, PaneNode::Leaf(PanelKind::Main));
                self.root =
                    PaneNode::split(SplitAxis::Row, 0.6, PaneNode::Leaf(PanelKind::Main), rest);
            }
        }
        // A bar docked on a panel the layout does not hold (or on an empty
        // pane, which names no one pane) goes back to where it always was.
        let leaves = self.leaves();
        for chrome in Chrome::ALL {
            if let ChromeDock::Pane(kind, _) = self.chrome.of(chrome)
                && (kind.repeats() || !leaves.contains(&kind))
            {
                self.chrome.set(chrome, ChromeDock::Default);
            }
        }
        if let SideDock::Pane(kind, _) = self.chrome.side_nav
            && (kind.repeats() || !leaves.contains(&kind))
        {
            self.chrome.side_nav = SideDock::default();
        }
        // One pane fills the window: its edge is the window's, which is what
        // a spec reads `over(main, player-bar)` as.
        if matches!(self.root, PaneNode::Leaf(_)) {
            if let SideDock::Pane(_, edge) = self.chrome.side_nav {
                self.chrome.side_nav = SideDock::Window(edge);
            }
            for chrome in Chrome::ALL {
                if let ChromeDock::Pane(_, edge) = self.chrome.of(chrome) {
                    self.chrome.set(chrome, ChromeDock::Window(edge));
                }
            }
            if self.chrome.player_bar == ChromeDock::Window(ChromeEdge::Bottom) {
                self.chrome.player_bar = ChromeDock::Default;
            }
            if self.chrome.nav == ChromeDock::Window(ChromeEdge::Top) {
                self.chrome.nav = ChromeDock::Default;
            }
        }
        self
    }
}

/// How many bar wrappers (`over`, `under`, `left`, `right`) a spec can nest
/// with a meaning: one per bar.
const WRAPPERS: usize = Chrome::ALL.len() + 1;

/// A recursive-descent reader for layout specs.
struct Parser<'a> {
    text: &'a str,
    pos: usize,
    /// How many splits and bar wrappers deep the node being read sits.
    depth: usize,
    /// How many splits deep: 0 while the node is the layout as a whole.
    split_depth: usize,
    /// Where the spec docks the bars.
    chrome: ChromeDocks,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            pos: 0,
            depth: 0,
            split_depth: 0,
            chrome: ChromeDocks::default(),
        }
    }

    fn skip_space(&mut self) {
        let rest = &self.text[self.pos..];
        self.pos += rest.len() - rest.trim_start().len();
    }

    fn expect(&mut self, ch: char, expected: &'static str) -> Result<(), PaneLayoutError> {
        self.skip_space();
        if self.text[self.pos..].starts_with(ch) {
            self.pos += ch.len_utf8();
            Ok(())
        } else {
            Err(PaneLayoutError::Syntax {
                at: self.pos,
                expected,
            })
        }
    }

    /// The run of name characters at the cursor.
    fn word(&mut self) -> &'a str {
        self.skip_space();
        let rest = &self.text[self.pos..];
        let len = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .unwrap_or(rest.len());
        self.pos += len;
        &rest[..len]
    }

    fn percent(&mut self) -> Result<f32, PaneLayoutError> {
        self.skip_space();
        let at = self.pos;
        let rest = &self.text[self.pos..];
        let len = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(rest.len());
        let number: f32 = rest[..len].parse().map_err(|_| PaneLayoutError::Syntax {
            at,
            expected: "a percentage",
        })?;
        self.pos += len;
        // An optional `%` reads better in a hand-written spec.
        self.skip_space();
        if self.text[self.pos..].starts_with('%') {
            self.pos += 1;
        }
        Ok(number / 100.0)
    }

    fn node(&mut self) -> Result<PaneNode, PaneLayoutError> {
        self.skip_space();
        let at = self.pos;
        let word = self.word();
        if word.is_empty() {
            return Err(PaneLayoutError::Syntax {
                at,
                expected: "a panel name, row(...) or col(...)",
            });
        }
        let edge = if word.eq_ignore_ascii_case("over") {
            Some(ChromeEdge::Top)
        } else if word.eq_ignore_ascii_case("under") {
            Some(ChromeEdge::Bottom)
        } else {
            None
        };
        let side = if word.eq_ignore_ascii_case("left") {
            Some(SideEdge::Left)
        } else if word.eq_ignore_ascii_case("right") {
            Some(SideEdge::Right)
        } else {
            None
        };
        if let Some(side) = side {
            // `right(<node>, side-nav)`: the sidebar on the node's right
            // edge, read like a bar's `over(...)` below.
            if self.depth >= MAX_PANES + WRAPPERS {
                return Err(PaneLayoutError::TooDeep);
            }
            self.depth += 1;
            self.expect('(', "an opening bracket")?;
            let inner = self.node()?;
            self.expect(',', "a comma")?;
            self.skip_space();
            let bar_at = self.pos;
            if !is_side_nav_key(self.word()) {
                return Err(PaneLayoutError::Syntax {
                    at: bar_at,
                    expected: "side-nav",
                });
            }
            self.expect(')', "a closing bracket")?;
            self.depth -= 1;
            self.chrome.side_nav = if self.split_depth == 0 {
                SideDock::Window(side)
            } else {
                match &inner {
                    PaneNode::Leaf(kind) if !kind.repeats() => SideDock::Pane(*kind, side),
                    PaneNode::Leaf(_) | PaneNode::Split { .. } => {
                        return Err(PaneLayoutError::Syntax {
                            at,
                            expected: "one named pane for the sidebar to dock on",
                        });
                    }
                }
            };
            return Ok(inner);
        }
        if let Some(edge) = edge {
            // `over(<node>, <bar>)`: the bar on the node's top edge. Around
            // the layout as a whole that is the window's edge; inside a
            // split the node must be one pane.
            if self.depth >= MAX_PANES + WRAPPERS {
                return Err(PaneLayoutError::TooDeep);
            }
            self.depth += 1;
            self.expect('(', "an opening bracket")?;
            let inner = self.node()?;
            self.expect(',', "a comma")?;
            self.skip_space();
            let bar_at = self.pos;
            let bar_word = self.word();
            let chrome = Chrome::from_key(bar_word).ok_or(PaneLayoutError::Syntax {
                at: bar_at,
                expected: "player-bar or nav",
            })?;
            self.expect(')', "a closing bracket")?;
            self.depth -= 1;
            let dock = if self.split_depth == 0 {
                ChromeDock::Window(edge)
            } else {
                match &inner {
                    PaneNode::Leaf(kind) if !kind.repeats() => ChromeDock::Pane(*kind, edge),
                    PaneNode::Leaf(_) | PaneNode::Split { .. } => {
                        return Err(PaneLayoutError::Syntax {
                            at,
                            expected: "one named pane for the bar to dock on",
                        });
                    }
                }
            };
            self.chrome.set(chrome, dock);
            return Ok(inner);
        }
        let axis = if word.eq_ignore_ascii_case("row") {
            Some(SplitAxis::Row)
        } else if word.eq_ignore_ascii_case("col") || word.eq_ignore_ascii_case("column") {
            Some(SplitAxis::Column)
        } else {
            None
        };
        match axis {
            Some(axis) => {
                // A tree of `MAX_PANES` leaves is at most that many splits
                // deep. Refusing more here bounds the recursion: a spec of
                // thousands of nested splits (a config.toml line is read at
                // every launch) would otherwise overflow the stack.
                if self.depth >= MAX_PANES {
                    return Err(PaneLayoutError::TooDeep);
                }
                self.depth += 1;
                self.split_depth += 1;
                self.expect('(', "an opening bracket")?;
                let ratio = self.percent()?;
                self.expect(',', "a comma")?;
                let a = self.node()?;
                self.expect(',', "a comma")?;
                let b = self.node()?;
                self.expect(')', "a closing bracket")?;
                self.split_depth -= 1;
                self.depth -= 1;
                Ok(PaneNode::split(axis, ratio, a, b))
            }
            None => PanelKind::from_key(word)
                .map(PaneNode::Leaf)
                .ok_or_else(|| PaneLayoutError::UnknownPanel(word.to_string())),
        }
    }

    fn end(&mut self) -> Result<(), PaneLayoutError> {
        self.skip_space();
        if self.pos == self.text.len() {
            Ok(())
        } else {
            Err(PaneLayoutError::Syntax {
                at: self.pos,
                expected: "the end of the layout",
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_spec_is_the_default_layout() {
        assert_eq!(PaneLayout::parse("").unwrap(), PaneLayout::default());
        assert_eq!(PaneLayout::parse("  ").unwrap(), PaneLayout::default());
        assert_eq!(PaneLayout::parse("main").unwrap(), PaneLayout::default());
        assert!(PaneLayout::default().is_default());
        assert_eq!(PaneLayout::default().to_setting(), "");
    }

    #[test]
    fn a_spec_round_trips() {
        for spec in [
            "row(62, main, queue)",
            "row(62.5, main, col(50, now-playing, queue))",
            "col(30, albums, row(40, main, empty))",
            "row(26, artists, row(46, main, col(50, now-playing, queue)))",
        ] {
            let layout = PaneLayout::parse(spec).unwrap();
            assert_eq!(layout.to_spec(), spec);
            assert_eq!(layout.to_setting(), spec);
            assert_eq!(PaneLayout::parse(&layout.to_spec()).unwrap(), layout);
        }
    }

    #[test]
    fn a_hand_written_spec_is_read_loosely() {
        let layout =
            PaneLayout::parse(" ROW( 62% ,Main,\n COLUMN(50,Now_Playing,radio) ) ").unwrap();
        assert_eq!(
            layout.to_spec(),
            "row(62, main, col(50, now-playing, radios))"
        );
    }

    #[test]
    fn every_preset_parses_to_itself_and_holds_one_main() {
        for preset in LAYOUT_PRESETS {
            let layout = PaneLayout::parse(preset.spec).unwrap();
            assert_eq!(layout.to_spec(), preset.spec, "{}", preset.key);
            let mains = layout
                .leaves()
                .into_iter()
                .filter(|kind| *kind == PanelKind::Main)
                .count();
            assert_eq!(mains, 1, "{}", preset.key);
            assert_eq!(PaneLayout::from_preset_or_spec(preset.key).unwrap(), layout);
        }
        assert!(
            PaneLayout::parse(LAYOUT_PRESETS[0].spec)
                .unwrap()
                .is_default()
        );
    }

    #[test]
    fn a_bad_spec_says_what_is_wrong() {
        assert_eq!(
            PaneLayout::parse("row(50, main, sidebar)"),
            Err(PaneLayoutError::UnknownPanel("sidebar".to_string()))
        );
        assert!(matches!(
            PaneLayout::parse("row(50, main queue)"),
            Err(PaneLayoutError::Syntax { .. })
        ));
        assert!(matches!(
            PaneLayout::parse("row(main, queue)"),
            Err(PaneLayoutError::Syntax { .. })
        ));
        assert!(matches!(
            PaneLayout::parse("row(50, main, queue) extra"),
            Err(PaneLayoutError::Syntax { .. })
        ));
        assert!(matches!(
            PaneLayout::parse("row(50, main, queue"),
            Err(PaneLayoutError::Syntax { .. })
        ));
    }

    #[test]
    fn too_many_panes_are_refused() {
        let mut spec = String::from("main");
        for _ in 0..MAX_PANES {
            spec = format!("row(50, empty, {spec})");
        }
        assert_eq!(
            PaneLayout::parse(&spec),
            Err(PaneLayoutError::TooManyPanes(MAX_PANES + 1))
        );
    }

    #[test]
    fn a_spec_nested_without_end_is_refused_before_it_can_overflow_the_stack() {
        let depth = 200_000;
        let mut spec = "row(50, main, ".repeat(depth);
        spec.push_str("queue");
        spec.push_str(&")".repeat(depth));
        assert_eq!(PaneLayout::parse(&spec), Err(PaneLayoutError::TooDeep));
        // The deepest tree a layout can hold still reads.
        let mut spec = String::from("main");
        for _ in 0..MAX_PANES - 1 {
            spec = format!("row(50, empty, {spec})");
        }
        assert!(PaneLayout::parse(&spec).is_ok());
    }

    #[test]
    fn a_layout_without_a_main_pane_gets_one() {
        // In the first empty pane when there is one.
        assert_eq!(
            PaneLayout::parse("row(50, queue, empty)")
                .unwrap()
                .to_spec(),
            "row(50, queue, main)"
        );
        // Beside everything else when there is none.
        assert_eq!(
            PaneLayout::parse("row(50, queue, albums)")
                .unwrap()
                .to_spec(),
            "row(60, main, row(50, queue, albums))"
        );
        assert_eq!(
            PaneLayout::parse("queue").unwrap().to_spec(),
            "row(60, main, queue)"
        );
    }

    #[test]
    fn a_second_copy_of_a_panel_is_emptied() {
        assert_eq!(
            PaneLayout::parse("row(50, main, row(50, queue, queue))")
                .unwrap()
                .to_spec(),
            "row(50, main, row(50, queue, empty))"
        );
        assert_eq!(
            PaneLayout::parse("row(50, main, main)").unwrap().to_spec(),
            "row(50, main, empty)"
        );
        assert_eq!(
            PaneLayout::parse("row(50, main, col(50, now-playing, now-playing))")
                .unwrap()
                .to_spec(),
            "row(50, main, col(50, now-playing, empty))"
        );
    }

    #[test]
    fn one_view_always_stays_unpinned() {
        // All eight views pinned beside main: the last one is emptied.
        let mut spec = String::from("main");
        for view in PaneView::ALL {
            spec = format!("row(50, {spec}, {})", view.key());
        }
        let layout = PaneLayout::parse(&spec).unwrap();
        let pinned = layout
            .leaves()
            .into_iter()
            .filter(|kind| matches!(kind, PanelKind::View(_)))
            .count();
        assert_eq!(pinned, PaneView::ALL.len() - 1);
        assert!(layout.contains(PanelKind::Empty));
    }

    #[test]
    fn ratios_are_clamped_and_rounded() {
        assert_eq!(
            PaneLayout::parse("row(0, main, queue)").unwrap().to_spec(),
            "row(5, main, queue)"
        );
        assert_eq!(
            PaneLayout::parse("row(100, main, queue)")
                .unwrap()
                .to_spec(),
            "row(95, main, queue)"
        );
        assert_eq!(
            PaneLayout::parse("row(33.3333, main, queue)")
                .unwrap()
                .to_spec(),
            "row(33.3, main, queue)"
        );
        assert_eq!(round_ratio(f32::NAN), 0.5);
        // A drag's raw ratio settles on a value that reads back as itself.
        let dragged = PaneLayout::from_root(PaneNode::split(
            SplitAxis::Row,
            0.618_034,
            PaneNode::Leaf(PanelKind::Main),
            PaneNode::Leaf(PanelKind::View(PaneView::Queue)),
        ));
        assert_eq!(dragged.to_spec(), "row(61.8, main, queue)");
        assert_eq!(PaneLayout::parse(&dragged.to_spec()).unwrap(), dragged);
    }

    #[test]
    fn the_bars_dock_on_a_window_edge_or_on_a_pane() {
        // Around the layout as a whole: the window's edge.
        let layout = PaneLayout::parse("over(row(60, main, queue), player-bar)").unwrap();
        assert_eq!(
            layout.chrome().player_bar,
            ChromeDock::Window(ChromeEdge::Top)
        );
        assert_eq!(layout.chrome().nav, ChromeDock::Default);
        assert_eq!(layout.to_spec(), "over(row(60, main, queue), player-bar)");
        assert!(!layout.is_default());

        // Inside a split: the pane's edge.
        let spec = "row(60, main, col(50, cover, over(under(queue, player-bar), nav)))";
        let layout = PaneLayout::parse(spec).unwrap();
        let queue = PanelKind::View(PaneView::Queue);
        assert_eq!(
            layout.chrome().player_bar,
            ChromeDock::Pane(queue, ChromeEdge::Bottom)
        );
        assert_eq!(
            layout.chrome().nav,
            ChromeDock::Pane(queue, ChromeEdge::Top)
        );
        // Written nav first, then the player bar: it reads back the same.
        let written = layout.to_spec();
        assert_eq!(
            written,
            "row(60, main, col(50, cover, under(over(queue, nav), player-bar)))"
        );
        assert_eq!(PaneLayout::parse(&written).unwrap(), layout);

        // The one pane of the default layout with the bar on top.
        let layout = PaneLayout::parse("over(main, player-bar)").unwrap();
        assert_eq!(layout.to_spec(), "over(main, player-bar)");
        assert_eq!(layout.to_setting(), "over(main, player-bar)");
        // Both bars on window edges.
        let layout = PaneLayout::parse("under(over(main, player-bar), nav)").unwrap();
        assert_eq!(layout.chrome().nav, ChromeDock::Window(ChromeEdge::Bottom));
        assert_eq!(layout.to_spec(), "over(under(main, nav), player-bar)");
        assert_eq!(PaneLayout::parse(&layout.to_spec()).unwrap(), layout);
    }

    #[test]
    fn the_sidebar_docks_on_a_side_of_the_window_or_of_a_pane() {
        let layout = PaneLayout::parse("right(row(60, main, queue), side-nav)").unwrap();
        assert_eq!(layout.chrome().side_nav, SideDock::Window(SideEdge::Right));
        assert_eq!(layout.to_spec(), "right(row(60, main, queue), side-nav)");
        assert!(!layout.is_default());

        // On a pane, beside a bar docked on the same pane.
        let spec = "row(60, main, right(under(queue, player-bar), side-nav))";
        let layout = PaneLayout::parse(spec).unwrap();
        let queue = PanelKind::View(PaneView::Queue);
        assert_eq!(
            layout.chrome().side_nav,
            SideDock::Pane(queue, SideEdge::Right)
        );
        assert_eq!(
            layout.chrome().player_bar,
            ChromeDock::Pane(queue, ChromeEdge::Bottom)
        );
        assert_eq!(layout.to_spec(), spec);
        assert_eq!(PaneLayout::parse(&layout.to_spec()).unwrap(), layout);

        // With bars on the window's edges too: the sidebar is the outer one.
        let spec = "right(over(row(60, main, queue), player-bar), side-nav)";
        let layout = PaneLayout::parse(spec).unwrap();
        assert_eq!(layout.to_spec(), spec);
        assert_eq!(
            PaneLayout::parse("right(main, sidebar)").unwrap().to_spec(),
            "right(main, side-nav)"
        );

        // The window's left edge is where it always was.
        assert!(
            PaneLayout::parse("left(main, side-nav)")
                .unwrap()
                .is_default()
        );
        assert_eq!(
            PaneLayout::parse("left(row(60, main, queue), side-nav)")
                .unwrap()
                .to_spec(),
            "row(60, main, queue)"
        );
    }

    #[test]
    fn a_sidebar_docked_on_a_missing_or_unnamed_pane_goes_back() {
        let docks = ChromeDocks {
            side_nav: SideDock::Pane(PanelKind::View(PaneView::Queue), SideEdge::Right),
            ..ChromeDocks::default()
        };
        let layout = PaneLayout::from_parts(
            PaneNode::split(
                SplitAxis::Row,
                0.5,
                PaneNode::Leaf(PanelKind::Main),
                PaneNode::Leaf(PanelKind::Empty),
            ),
            docks,
        );
        assert!(layout.chrome().is_default());
        // The only pane's side is the window's.
        let docks = ChromeDocks {
            side_nav: SideDock::Pane(PanelKind::Main, SideEdge::Right),
            ..ChromeDocks::default()
        };
        let layout = PaneLayout::from_parts(PaneNode::Leaf(PanelKind::Main), docks);
        assert_eq!(layout.chrome().side_nav, SideDock::Window(SideEdge::Right));
        // Only the sidebar goes on a side, and only on one named pane.
        for bad in [
            "right(main, player-bar)",
            "over(main, side-nav)",
            "row(50, main, right(empty, side-nav))",
            "row(50, main, left(col(50, cover, queue), side-nav))",
        ] {
            assert!(
                matches!(PaneLayout::parse(bad), Err(PaneLayoutError::Syntax { .. })),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_bar_docked_where_it_always_was_is_not_written() {
        let layout = PaneLayout::parse("under(row(60, main, queue), player-bar)").unwrap();
        assert_eq!(layout.chrome().player_bar, ChromeDock::Default);
        assert_eq!(layout.to_spec(), "row(60, main, queue)");
        assert!(
            PaneLayout::parse("under(main, player-bar)")
                .unwrap()
                .is_default()
        );
        assert!(PaneLayout::parse("over(main, nav)").unwrap().is_default());
    }

    #[test]
    fn a_bar_on_the_only_pane_is_on_the_window_edge() {
        let docks = ChromeDocks {
            player_bar: ChromeDock::Pane(PanelKind::Main, ChromeEdge::Top),
            nav: ChromeDock::Pane(PanelKind::Main, ChromeEdge::Top),
            ..ChromeDocks::default()
        };
        let layout = PaneLayout::from_parts(PaneNode::Leaf(PanelKind::Main), docks);
        assert_eq!(
            layout.chrome().player_bar,
            ChromeDock::Window(ChromeEdge::Top)
        );
        assert_eq!(layout.chrome().nav, ChromeDock::Default);
        assert_eq!(PaneLayout::parse(&layout.to_spec()).unwrap(), layout);
    }

    #[test]
    fn a_preset_keeps_the_bars_where_the_panes_allow() {
        let docks = ChromeDocks {
            player_bar: ChromeDock::Pane(PanelKind::View(PaneView::Queue), ChromeEdge::Bottom),
            nav: ChromeDock::Window(ChromeEdge::Bottom),
            ..ChromeDocks::default()
        };
        let stage = PaneLayout::from_preset_or_spec("stage")
            .unwrap()
            .with_chrome(docks);
        assert_eq!(stage.chrome(), docks);
        assert_eq!(stage.panes_spec(), LAYOUT_PRESETS[6].spec);
        // No queue pane in this one: the player bar goes back, the nav stays.
        let side = PaneLayout::from_preset_or_spec("now-playing-side")
            .unwrap()
            .with_chrome(docks);
        assert_eq!(side.chrome().player_bar, ChromeDock::Default);
        assert_eq!(side.chrome().nav, ChromeDock::Window(ChromeEdge::Bottom));
    }

    #[test]
    fn a_bar_docked_on_a_missing_or_unnamed_pane_goes_back() {
        // Built by hand: the editor closes a pane a bar was docked on.
        let docks = ChromeDocks {
            player_bar: ChromeDock::Pane(PanelKind::View(PaneView::Queue), ChromeEdge::Top),
            nav: ChromeDock::Pane(PanelKind::Empty, ChromeEdge::Top),
            ..ChromeDocks::default()
        };
        let layout = PaneLayout::from_parts(
            PaneNode::split(
                SplitAxis::Row,
                0.5,
                PaneNode::Leaf(PanelKind::Main),
                PaneNode::Leaf(PanelKind::Empty),
            ),
            docks,
        );
        assert!(layout.chrome().is_default());
        // A spec can't dock a bar on a split inside the layout, or on an
        // empty pane.
        assert!(matches!(
            PaneLayout::parse("row(50, main, over(col(50, cover, queue), nav))"),
            Err(PaneLayoutError::Syntax { .. })
        ));
        assert!(matches!(
            PaneLayout::parse("row(50, main, over(empty, nav))"),
            Err(PaneLayoutError::Syntax { .. })
        ));
        assert!(matches!(
            PaneLayout::parse("over(main, sidebar)"),
            Err(PaneLayoutError::Syntax { .. })
        ));
    }

    #[test]
    fn the_now_playing_layers_each_take_one_pane() {
        let layout = PaneLayout::parse(
            "row(50, main, col(30, cover, col(50, lyrics, col(50, visualizer, cover))))",
        )
        .unwrap();
        // A second cover is emptied like a second copy of any panel.
        assert_eq!(
            layout.to_spec(),
            "row(50, main, col(30, cover, col(50, lyrics, col(50, visualizer, empty))))"
        );
        assert_eq!(
            layout.can_place(PanelKind::Lyrics, PanelKind::Empty),
            Err(PlaceError::AlreadyShown)
        );
        // The combined panel can sit beside its own parts.
        assert_eq!(
            layout.can_place(PanelKind::NowPlaying, PanelKind::Empty),
            Ok(())
        );
    }

    #[test]
    fn can_place_names_what_is_in_the_way() {
        let layout = PaneLayout::parse("row(50, main, row(50, queue, empty))").unwrap();
        let queue = PanelKind::View(PaneView::Queue);
        let albums = PanelKind::View(PaneView::Albums);
        assert_eq!(layout.can_place(albums, PanelKind::Empty), Ok(()));
        assert_eq!(
            layout.can_place(PanelKind::NowPlaying, PanelKind::Empty),
            Ok(())
        );
        assert_eq!(layout.can_place(PanelKind::Empty, queue), Ok(()));
        // Putting a pane's own panel back is no change.
        assert_eq!(layout.can_place(queue, queue), Ok(()));
        assert_eq!(
            layout.can_place(queue, PanelKind::Empty),
            Err(PlaceError::AlreadyShown)
        );
        assert_eq!(
            layout.can_place(albums, PanelKind::Main),
            Err(PlaceError::MainIsFixed)
        );
        assert_eq!(
            layout.can_place(PanelKind::Main, PanelKind::Empty),
            Err(PlaceError::MainIsFixed)
        );
    }

    #[test]
    fn the_last_unpinned_view_cannot_be_pinned() {
        // Seven of the eight views pinned, one empty pane left.
        let mut spec = String::from("row(50, main, empty)");
        for view in &PaneView::ALL[..PaneView::ALL.len() - 1] {
            spec = format!("row(50, {spec}, {})", view.key());
        }
        let layout = PaneLayout::parse(&spec).unwrap();
        let last = PanelKind::View(PaneView::ALL[PaneView::ALL.len() - 1]);
        assert_eq!(
            layout.can_place(last, PanelKind::Empty),
            Err(PlaceError::LastUnpinnedView)
        );
        // Swapping one pinned view for the unpinned one keeps the count.
        let first = PanelKind::View(PaneView::ALL[0]);
        assert_eq!(layout.can_place(last, first), Ok(()));
    }

    #[test]
    fn panel_keys_read_back() {
        for kind in [
            PanelKind::Main,
            PanelKind::NowPlaying,
            PanelKind::Empty,
            PanelKind::View(PaneView::Queue),
            PanelKind::View(PaneView::Harbour),
            PanelKind::Cover,
            PanelKind::Visualizer,
            PanelKind::Lyrics,
        ] {
            assert_eq!(PanelKind::from_key(kind.key()), Some(kind));
        }
        assert_eq!(PanelKind::from_key("nope"), None);
    }
}
