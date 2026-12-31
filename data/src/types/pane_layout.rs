//! The window's pane layout: a binary split tree whose leaves are panels.
//!
//! This is the persisted, iced-free form. The UI crate mirrors it into an
//! iced `pane_grid::State` and writes it back as one config.toml string
//! (`pane_layout`), e.g. `row(62, main, col(50, now-playing, queue))`.
//!
//! Invariants, held by [`PaneLayout::sanitized`] and checked by
//! [`PaneLayout::can_place`]:
//! - at most one [`PanelKind::Main`] (the pane that follows the nav tabs);
//!   a layout without one draws only what its panes hold;
//! - every other panel at most once, [`PanelKind::Empty`] aside;
//! - at least one view stays unpinned, so Main always has one to show;
//! - at most [`MAX_PANES`] leaves.

use std::fmt;

/// The most panes one layout holds. A spec with more is refused.
pub const MAX_PANES: usize = 12;

/// The smallest and largest share a split gives its first child. Only a
/// bound on what a spec may say: what keeps a pane usable is its own
/// minimum size, applied when the panes are fitted to the window. The
/// bound is this loose so a one-row pane (the metadata strip, 24 px) can
/// be its own height in a tall window, which 5% of 1300 px was not.
pub const MIN_SPLIT_RATIO: f32 = 0.01;
pub const MAX_SPLIT_RATIO: f32 = 0.99;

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
    History,
    Stats,
    Harbour,
}

impl PaneView {
    /// Every pinnable view, in the order pickers list them, each once:
    /// [`Self::ordinal`] and the check below the impl refuse to compile a
    /// list that leaves one out or holds one twice.
    pub const ALL: [PaneView; 10] = [
        PaneView::Queue,
        PaneView::Albums,
        PaneView::Artists,
        PaneView::Songs,
        PaneView::Genres,
        PaneView::Playlists,
        PaneView::Radios,
        PaneView::History,
        PaneView::Stats,
        PaneView::Harbour,
    ];

    /// This view's place in [`Self::ALL`]. Exhaustive, and each arm finds
    /// its view in `ALL` as the code compiles ([`Self::listed_at`]), so a new
    /// variant fails to compile until it has an arm here and a place there.
    pub const fn ordinal(self) -> usize {
        match self {
            PaneView::Queue => const { Self::listed_at(PaneView::Queue) },
            PaneView::Albums => const { Self::listed_at(PaneView::Albums) },
            PaneView::Artists => const { Self::listed_at(PaneView::Artists) },
            PaneView::Songs => const { Self::listed_at(PaneView::Songs) },
            PaneView::Genres => const { Self::listed_at(PaneView::Genres) },
            PaneView::Playlists => const { Self::listed_at(PaneView::Playlists) },
            PaneView::Radios => const { Self::listed_at(PaneView::Radios) },
            PaneView::History => const { Self::listed_at(PaneView::History) },
            PaneView::Stats => const { Self::listed_at(PaneView::Stats) },
            PaneView::Harbour => const { Self::listed_at(PaneView::Harbour) },
        }
    }

    /// Where `view` first sits in [`Self::ALL`]. Evaluated as the code
    /// compiles (each arm of [`Self::ordinal`]), where a view that sits
    /// nowhere stops the build.
    const fn listed_at(view: PaneView) -> usize {
        let mut place = 0;
        while place < Self::ALL.len() {
            if Self::ALL[place] as usize == view as usize {
                return place;
            }
            place += 1;
        }
        panic!("a PaneView is missing from PaneView::ALL")
    }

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
            PaneView::History => "history",
            PaneView::Stats => "stats",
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
            PaneView::History => "History",
            PaneView::Stats => "Stats",
            PaneView::Harbour => "Harbour",
        }
    }
}

// `PaneView::ALL` holds every pinnable view once: `PaneView::ordinal` does
// not compile for a view the list leaves out, and this does not for one it
// holds twice (the second copy's place is the first's).
const _: () = {
    let mut place = 0;
    while place < PaneView::ALL.len() {
        assert!(
            PaneView::ALL[place].ordinal() == place,
            "PaneView::ALL holds a view twice"
        );
        place += 1;
    }
};

/// What one pane shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PanelKind {
    /// The pane that follows the nav tabs: it shows whichever view is not
    /// pinned elsewhere. Every layout has exactly one.
    Main,
    /// A view pinned to this pane.
    View(PaneView),
    /// The playing cover with the over-cover visualizer and the lyrics, all
    /// three stacked in one pane. A layer that has a panel of its own
    /// (Visualizer, Lyrics) draws there instead, so beside both this pane is
    /// the cover alone.
    NowPlaying,
    /// The visualizer alone, filling its pane.
    Visualizer,
    /// The playing song's lyrics alone.
    Lyrics,
    /// Browsing Art: the views' artwork column as a pane, what the focused
    /// view would show beside its list (the centred album's cover and
    /// notes, an artist's picture and biography, a playlist's collage, a
    /// station's logo, Harbour's Trawl scene), and under the Queue the
    /// playing song as Now Playing shows it. While its pane is drawn, no
    /// view in a pane draws an artwork column of its own. Named `Artwork`
    /// in code since v0.34; `label` and `key` are what the user reads.
    Artwork,
    /// The playing song's title, artist and album as lines of text (what
    /// the mini player shows beside its controls), with its format.
    TrackInfo,
    /// The metadata strip (the one-line strip the player bar or the top bar
    /// can carry: format, title, artist, album, bitrate) as a pane's panel.
    /// While its pane is drawn, no bar carries the strip.
    MetadataStrip,
    /// The seek bar (the track the player bar carries, with the elapsed
    /// time and the duration) as a pane's panel, as wide and as tall as its
    /// pane. While its pane is drawn, the player bar carries no seek bar.
    SeekBar,
    /// The player bar as a pane's panel, in place of the bar docked on an
    /// edge: it can then sit beside another pane (Track Info to its left).
    /// While a pane shows it, no docked player bar is drawn.
    PlayerBar,
    /// The Now Playing card (what Over the Cover draws on a cover) as a
    /// pane's panel, filling its pane: the player bar in another shape, so a
    /// layout holds this or [`PanelKind::PlayerBar`], never both
    /// ([`PanelKind::is_player_bar`]).
    NowPlayingCard,
    /// The navigation as a pane's panel: the tabs the bars show, Harbour
    /// among them, laid out to fit the pane, a row in a wide one and a
    /// list in a tall one, at the pane's size. While a pane shows it, no
    /// docked navigation is drawn: the top bar or the sidebar the Nav
    /// Layout setting names is back wherever the panes are not.
    Navigation,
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
            PanelKind::Visualizer => "visualizer",
            PanelKind::Lyrics => "lyrics",
            PanelKind::Artwork => "browsing-art",
            PanelKind::TrackInfo => "track-info",
            PanelKind::MetadataStrip => "metadata-strip",
            PanelKind::SeekBar => "seek-bar",
            PanelKind::PlayerBar => "player-bar",
            PanelKind::NowPlayingCard => "now-playing-card",
            PanelKind::Navigation => "navigation",
            PanelKind::Empty => "empty",
        }
    }

    /// The name a title bar or a picker shows.
    pub const fn label(self) -> &'static str {
        match self {
            PanelKind::Main => "Main View",
            PanelKind::View(view) => view.label(),
            PanelKind::NowPlaying => "Now Playing",
            PanelKind::Visualizer => "Visualizer",
            PanelKind::Lyrics => "Lyrics",
            PanelKind::Artwork => "Browsing Art",
            PanelKind::TrackInfo => "Track Info",
            PanelKind::MetadataStrip => "Metadata Strip",
            PanelKind::SeekBar => "Seek Bar",
            PanelKind::PlayerBar => "Player Bar",
            PanelKind::NowPlayingCard => "Now Playing Card",
            PanelKind::Navigation => "Navigation",
            PanelKind::Empty => "Empty",
        }
    }

    /// The panel a spec name stands for: any case, `_` for `-`, and `radio`
    /// (the nav tab's key) for `radios`.
    pub fn from_key(key: &str) -> Option<Self> {
        let key = key.trim().to_ascii_lowercase().replace('_', "-");
        match key.as_str() {
            "main" => Some(PanelKind::Main),
            // `cover` named a panel of its own (the cover alone) from v0.34.0
            // through v0.35.0, folded into Now Playing since. Keep reading it
            // forever: saved and named layouts, size rules and `nokkvi
            // layout` specs written then still use it. A layout that held
            // both now holds Now Playing twice, and `sanitized` empties the
            // second.
            "now-playing" | "nowplaying" | "cover" => Some(PanelKind::NowPlaying),
            "visualizer" => Some(PanelKind::Visualizer),
            "lyrics" => Some(PanelKind::Lyrics),
            // Browsing Art was `artwork` through v0.35.0. Keep reading the
            // old keys forever: saved and named layouts, size rules and
            // `nokkvi layout` specs written then still use them.
            "browsing-art" | "browsingart" | "artwork" | "art" | "view-artwork" => {
                Some(PanelKind::Artwork)
            }
            "track-info" | "trackinfo" | "info" | "metadata" => Some(PanelKind::TrackInfo),
            "metadata-strip" | "metadatastrip" | "strip" => Some(PanelKind::MetadataStrip),
            "seek-bar" | "seekbar" | "seek" => Some(PanelKind::SeekBar),
            "player-bar" | "playerbar" | "player" => Some(PanelKind::PlayerBar),
            "now-playing-card" | "nowplayingcard" | "player-card" | "card" => {
                Some(PanelKind::NowPlayingCard)
            }
            // Not `nav`: that names the docked bar in `over(queue, nav)`.
            "navigation" | "nav-panel" | "tabs-panel" => Some(PanelKind::Navigation),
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

    /// Whether this panel is the player bar, in its own shape or as the Now
    /// Playing card: a pane that shows it takes the docked bar's place, so a
    /// layout holds one of them at most (two would open each other's menus).
    pub const fn is_player_bar(self) -> bool {
        matches!(self, PanelKind::PlayerBar | PanelKind::NowPlayingCard)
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
            Chrome::PlayerBar => "Player",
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

/// A layer the playing song's cover can carry: what a panel that shows
/// that cover (Now Playing, Browsing Art) may draw over it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlayingLayer {
    Lyrics,
    /// The over-cover visualizer (and MilkDrop).
    Visualizer,
}

impl PlayingLayer {
    pub const ALL: [PlayingLayer; 2] = [PlayingLayer::Lyrics, PlayingLayer::Visualizer];

    /// What a menu calls the layer.
    pub const fn label(self) -> &'static str {
        match self {
            PlayingLayer::Lyrics => "Lyrics",
            PlayingLayer::Visualizer => "Visualizer",
        }
    }
}

/// Which layers one panel takes over its cover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LayerSet {
    lyrics: bool,
    visualizer: bool,
}

impl LayerSet {
    const BOTH: Self = Self {
        lyrics: true,
        visualizer: true,
    };
    const NONE: Self = Self {
        lyrics: false,
        visualizer: false,
    };

    const fn shows(self, layer: PlayingLayer) -> bool {
        match layer {
            PlayingLayer::Lyrics => self.lyrics,
            PlayingLayer::Visualizer => self.visualizer,
        }
    }

    /// The option a spec writes after the panel's name: none for both
    /// layers (the panel as it always was), `cover` for neither.
    const fn option(self) -> Option<&'static str> {
        match (self.lyrics, self.visualizer) {
            (true, true) => None,
            (true, false) => Some("lyrics"),
            (false, true) => Some("visualizer"),
            (false, false) => Some("cover"),
        }
    }

    /// The set a spec option names: what the panel draws over its cover.
    fn from_option(option: &str) -> Option<Self> {
        let option = option.trim().to_ascii_lowercase().replace('_', "-");
        match option.as_str() {
            "cover" | "bare" | "none" => Some(Self::NONE),
            "lyrics" => Some(Self {
                lyrics: true,
                visualizer: false,
            }),
            "visualizer" | "viz" => Some(Self {
                lyrics: false,
                visualizer: true,
            }),
            "all" | "both" => Some(Self::BOTH),
            _ => None,
        }
    }
}

/// Which layers each panel that shows the playing cover draws over it: a
/// pane's own choice (its right-click menu's Over the Cover rows), so
/// leaving the lyrics or the visualizer off one pane takes them off no
/// other surface, Theater Mode included. Both by default. A layer a panel
/// leaves goes to the next panel in that layer's order, or nowhere in the
/// panes. Like the bars' docks it is the layout's: a spec writes it after
/// the panel's name (`now-playing:cover`, `browsing-art:lyrics`), so a saved
/// layout keeps its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PanelLayers {
    now_playing: LayerSet,
    artwork: LayerSet,
}

impl Default for PanelLayers {
    fn default() -> Self {
        Self {
            now_playing: LayerSet::BOTH,
            artwork: LayerSet::BOTH,
        }
    }
}

impl PanelLayers {
    /// Whether `panel` can carry layers over a cover: Now Playing and
    /// Browsing Art.
    pub const fn takes_layers(panel: PanelKind) -> bool {
        matches!(panel, PanelKind::NowPlaying | PanelKind::Artwork)
    }

    const fn set_of(&self, panel: PanelKind) -> Option<LayerSet> {
        match panel {
            PanelKind::NowPlaying => Some(self.now_playing),
            PanelKind::Artwork => Some(self.artwork),
            _ => None,
        }
    }

    /// Whether `panel` draws `layer` where it would host it. True for every
    /// panel that carries no layers by choice.
    pub const fn shows(&self, panel: PanelKind, layer: PlayingLayer) -> bool {
        match self.set_of(panel) {
            Some(set) => set.shows(layer),
            None => true,
        }
    }

    /// Let `panel` draw `layer`, or not. Nothing for a panel that carries
    /// no layers by choice.
    pub fn set(&mut self, panel: PanelKind, layer: PlayingLayer, shown: bool) {
        let set = match panel {
            PanelKind::NowPlaying => &mut self.now_playing,
            PanelKind::Artwork => &mut self.artwork,
            _ => return,
        };
        match layer {
            PlayingLayer::Lyrics => set.lyrics = shown,
            PlayingLayer::Visualizer => set.visualizer = shown,
        }
    }

    /// These layers with `panel` drawing every layer again.
    #[must_use]
    pub fn reset(mut self, panel: PanelKind) -> Self {
        for layer in PlayingLayer::ALL {
            self.set(panel, layer, true);
        }
        self
    }

    /// Whether every panel draws both layers.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// `panel`'s name as a spec writes it: with its option when it leaves a
    /// layer off.
    fn spec_name(&self, panel: PanelKind) -> String {
        match self.set_of(panel).and_then(LayerSet::option) {
            Some(option) => format!("{}:{option}", panel.key()),
            None => panel.key().to_string(),
        }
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

    /// Move the docks saved under the panel `from` to `to`: the pane they
    /// are on now holds `to` in its place.
    pub fn retarget(&mut self, from: PanelKind, to: PanelKind) {
        for chrome in Chrome::ALL {
            if let ChromeDock::Pane(on, edge) = self.of(chrome)
                && on == from
            {
                self.set(chrome, ChromeDock::Pane(to, edge));
            }
        }
        if let SideDock::Pane(on, edge) = self.side_nav
            && on == from
        {
            self.side_nav = SideDock::Pane(to, edge);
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

/// The smallest and largest size a split may keep one side at.
pub const FIXED_PX_MIN: f32 = 24.0;
pub const FIXED_PX_MAX: f32 = 8000.0;

/// One side of a split kept at a size of its own whatever the window's
/// size, the other side taking the rest: a size in logical pixels (its
/// width in a row, its height in a column), written `row(300px, queue,
/// main)` for the first side and `row(-300px, main, queue)` for the second,
/// or a square (`row(square, now-playing, main)`, `row(-square, main, now-playing)`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FixedSide {
    /// Whether it is the split's first child (left, or top) that is kept.
    pub first: bool,
    pub size: SideSize,
}

/// The size a [`FixedSide`] keeps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SideSize {
    /// So many logical pixels along the split.
    Px(f32),
    /// As long along the split as the split is across it, so the side is a
    /// square: a cover's own shape. Where the other side would be left too
    /// little room the side is not drawn at all, as the views' artwork
    /// column is not (the app decides; the saved layout keeps the side).
    Square,
}

impl FixedSide {
    /// A side kept `px` logical pixels long.
    pub const fn px(first: bool, px: f32) -> Self {
        Self {
            first,
            size: SideSize::Px(px),
        }
    }

    /// A side kept square.
    pub const fn square(first: bool) -> Self {
        Self {
            first,
            size: SideSize::Square,
        }
    }

    /// The pixel size kept; `None` for a square side.
    pub const fn pixels(self) -> Option<f32> {
        match self.size {
            SideSize::Px(px) => Some(px),
            SideSize::Square => None,
        }
    }

    pub const fn is_square(self) -> bool {
        matches!(self.size, SideSize::Square)
    }

    /// A pixel size within [`FIXED_PX_MIN`]..=[`FIXED_PX_MAX`], to a whole
    /// pixel. A square side is itself.
    #[must_use]
    pub fn clamped(self) -> Self {
        let SideSize::Px(px) = self.size else {
            return self;
        };
        let px = if px.is_finite() { px } else { FIXED_PX_MIN };
        Self::px(self.first, px.clamp(FIXED_PX_MIN, FIXED_PX_MAX).round())
    }
}

/// One node of the layout tree.
#[derive(Debug, Clone, PartialEq)]
pub enum PaneNode {
    Split {
        axis: SplitAxis,
        /// The first child's share of the split, in `0.0..=1.0`. With
        /// `fixed` set it is only where the split starts from.
        ratio: f32,
        /// One side kept at a pixel size, in place of the shares.
        fixed: Option<FixedSide>,
        /// Whether a hairline is drawn in the gap between the two sides
        /// (spec: a trailing `line`, as in `col(10, navigation, main, line)`).
        /// The line belongs to the gap, not to either pane, so two
        /// neighbours never draw one each, and it takes no room.
        line: bool,
        a: Box<PaneNode>,
        b: Box<PaneNode>,
    },
    Leaf(PanelKind),
    /// Several panels sharing one pane behind a strip of tabs, one shown at
    /// a time. Two panels at least, never the main view (the nav tabs need
    /// it on screen) or an empty pane; [`PaneLayout::sanitized`] turns a
    /// shorter one into a plain leaf.
    Tabs {
        panels: Vec<PanelKind>,
        /// Index into `panels` of the one shown.
        active: usize,
    },
}

impl PaneNode {
    /// A split of two nodes.
    pub fn split(axis: SplitAxis, ratio: f32, a: PaneNode, b: PaneNode) -> Self {
        PaneNode::Split {
            axis,
            ratio,
            fixed: None,
            line: false,
            a: Box::new(a),
            b: Box::new(b),
        }
    }

    /// The panel a pane of this node shows; `None` for a split.
    pub fn shown(&self) -> Option<PanelKind> {
        match self {
            PaneNode::Leaf(kind) => Some(*kind),
            PaneNode::Tabs { panels, active } => {
                panels.get(*active).or_else(|| panels.first()).copied()
            }
            PaneNode::Split { .. } => None,
        }
    }

    /// Every panel, the hidden tabs of a stack included.
    fn collect_leaves(&self, out: &mut Vec<PanelKind>) {
        match self {
            PaneNode::Leaf(kind) => out.push(*kind),
            PaneNode::Tabs { panels, .. } => out.extend(panels.iter().copied()),
            PaneNode::Split { a, b, .. } => {
                a.collect_leaves(out);
                b.collect_leaves(out);
            }
        }
    }

    /// Bring every pane within the invariants, left to right: a panel
    /// `keep` refuses (a second copy, the view that must stay unpinned)
    /// empties its pane or leaves its stack, a stack sheds the main view
    /// and empty panes, and a stack left with one panel is a plain pane.
    fn settle_panels(&mut self, keep: &mut impl FnMut(PanelKind) -> bool) {
        match self {
            PaneNode::Leaf(kind) => {
                if !kind.repeats() && !keep(*kind) {
                    *kind = PanelKind::Empty;
                }
            }
            PaneNode::Tabs { panels, active } => {
                let shown = panels.get(*active).copied();
                panels.retain(|kind| *kind != PanelKind::Main && !kind.repeats() && keep(*kind));
                *active = shown
                    .and_then(|shown| panels.iter().position(|kind| *kind == shown))
                    .unwrap_or(0);
                match panels.as_slice() {
                    [] => *self = PaneNode::Leaf(PanelKind::Empty),
                    [only] => *self = PaneNode::Leaf(*only),
                    _ => {}
                }
            }
            PaneNode::Split { a, b, .. } => {
                a.settle_panels(keep);
                b.settle_panels(keep);
            }
        }
    }

    /// The panel a dock on the pane holding `kind` is saved under: the
    /// pane's own, or its stack's first tab. `None` when no pane holds it.
    fn dock_anchor(&self, kind: PanelKind) -> Option<PanelKind> {
        match self {
            PaneNode::Leaf(leaf) => (*leaf == kind).then_some(kind),
            PaneNode::Tabs { panels, .. } => panels
                .contains(&kind)
                .then(|| panels.first().copied())
                .flatten(),
            PaneNode::Split { a, b, .. } => a.dock_anchor(kind).or_else(|| b.dock_anchor(kind)),
        }
    }

    /// Put `to` in the place of the panel `from`, behind a tab too. Returns
    /// whether a pane held it.
    fn swap_panel(&mut self, from: PanelKind, to: PanelKind) -> bool {
        match self {
            PaneNode::Leaf(leaf) => {
                let held = *leaf == from;
                if held {
                    *leaf = to;
                }
                held
            }
            PaneNode::Tabs { panels, .. } => match panels.iter_mut().find(|kind| **kind == from) {
                Some(kind) => {
                    *kind = to;
                    true
                }
                None => false,
            },
            PaneNode::Split { a, b, .. } => a.swap_panel(from, to) || b.swap_panel(from, to),
        }
    }

    /// Keep the pane of `kind` `now` pixels high: its own pane where a
    /// horizontal divider sets the height of that pane alone, whatever height
    /// it had, and a side it shares only where that is as low as it goes, at the
    /// height `was` or under it. A neighbour kept square stays so. Returns whether this
    /// node holds `kind`, and whether it is that pane and nothing else.
    fn keep_height(&mut self, kind: PanelKind, was: f32, now: f32) -> Option<bool> {
        match self {
            PaneNode::Leaf(leaf) => (*leaf == kind).then_some(true),
            PaneNode::Tabs { panels, .. } => panels.contains(&kind).then_some(false),
            PaneNode::Split {
                axis, fixed, a, b, ..
            } => {
                let (first, alone) = match a.keep_height(kind, was, now) {
                    Some(alone) => (true, alone),
                    None => (false, b.keep_height(kind, was, now)?),
                };
                let own = fixed.filter(|side| side.first == first);
                let as_low_as_it_went = own
                    .and_then(FixedSide::pixels)
                    .is_some_and(|px| px < was + 1.0);
                let beside_a_square = own.is_none() && fixed.is_some_and(FixedSide::is_square);
                if *axis == SplitAxis::Column && (as_low_as_it_went || (alone && !beside_a_square))
                {
                    *fixed = Some(FixedSide::px(first, now).clamped());
                }
                Some(false)
            }
        }
    }

    /// The pixels the nearest horizontal divider keeps the side with `kind` at:
    /// what [`Self::keep_height`] sets. `None` where it keeps none.
    fn kept_height(&self, kind: PanelKind) -> Option<f32> {
        let PaneNode::Split {
            axis, fixed, a, b, ..
        } = self
        else {
            return None;
        };
        let mut held = Vec::new();
        a.collect_leaves(&mut held);
        let first = held.contains(&kind);
        let inner = if first { a } else { b }.kept_height(kind);
        let own = fixed.filter(|side| side.first == first && *axis == SplitAxis::Column);
        inner.or_else(|| own.and_then(FixedSide::pixels))
    }

    /// Put `to` into the pane whose own panel is `from` (a pane with tabs
    /// is left alone). Returns whether a pane took it.
    fn replace_pane(&mut self, from: PanelKind, to: PanelKind) -> bool {
        match self {
            PaneNode::Leaf(leaf) if *leaf == from => {
                *leaf = to;
                true
            }
            PaneNode::Leaf(_) | PaneNode::Tabs { .. } => false,
            PaneNode::Split { a, b, .. } => a.replace_pane(from, to) || b.replace_pane(from, to),
        }
    }

    /// `bar` stacked on `edge` of `content`, kept `px` high.
    fn stacked(content: PaneNode, bar: PaneNode, edge: ChromeEdge, px: f32) -> PaneNode {
        let first = edge == ChromeEdge::Top;
        let (a, b, ratio) = if first {
            (bar, content, 0.2)
        } else {
            (content, bar, 0.8)
        };
        PaneNode::Split {
            axis: SplitAxis::Column,
            ratio,
            fixed: Some(FixedSide::px(first, px)),
            line: false,
            a: Box::new(a),
            b: Box::new(b),
        }
    }

    /// Stack `bar` on `edge` of the pane holding `kind` (its own panel, or
    /// one of its tabs), kept `px` high. Takes `bar` only when a pane does.
    fn stack_on_pane(
        &mut self,
        kind: PanelKind,
        edge: ChromeEdge,
        px: f32,
        bar: &mut Option<PaneNode>,
    ) {
        let holds = match self {
            PaneNode::Leaf(leaf) => *leaf == kind,
            PaneNode::Tabs { panels, .. } => panels.contains(&kind),
            PaneNode::Split { a, b, .. } => {
                a.stack_on_pane(kind, edge, px, bar);
                b.stack_on_pane(kind, edge, px, bar);
                false
            }
        };
        if holds && let Some(bar) = bar.take() {
            let content = std::mem::replace(self, PaneNode::Leaf(PanelKind::Empty));
            *self = PaneNode::stacked(content, bar, edge, px);
        }
    }

    fn clamp_ratios(&mut self) {
        if let PaneNode::Split {
            ratio, fixed, a, b, ..
        } = self
        {
            *ratio = round_ratio(*ratio);
            *fixed = fixed.map(FixedSide::clamped);
            a.clamp_ratios();
            b.clamp_ratios();
        }
    }

    fn write_spec(&self, out: &mut String, chrome: &ChromeDocks, layers: &PanelLayers) {
        // One pane: its panel (or its tabs, the shown one starred unless it
        // is the first), inside the bars docked on the pane.
        let pane = |name: String, holds: &dyn Fn(PanelKind) -> bool| {
            let mut leaf = name;
            for bar in Chrome::ALL {
                if let ChromeDock::Pane(on, edge) = chrome.of(bar)
                    && holds(on)
                {
                    leaf = wrap_spec(&leaf, edge_word(edge), bar.key());
                }
            }
            if let SideDock::Pane(on, edge) = chrome.side_nav
                && holds(on)
            {
                leaf = wrap_spec(&leaf, side_word(edge), SIDE_NAV_KEY);
            }
            leaf
        };
        match self {
            PaneNode::Leaf(kind) => {
                out.push_str(&pane(layers.spec_name(*kind), &|on| on == *kind));
            }
            PaneNode::Tabs { panels, active } => {
                let names: Vec<String> = panels
                    .iter()
                    .enumerate()
                    .map(|(index, kind)| {
                        if index == *active && index != 0 {
                            format!("*{}", layers.spec_name(*kind))
                        } else {
                            layers.spec_name(*kind)
                        }
                    })
                    .collect();
                out.push_str(&pane(format!("tabs({})", names.join(", ")), &|on| {
                    panels.contains(&on)
                }));
            }
            PaneNode::Split {
                axis,
                ratio,
                fixed,
                line,
                a,
                b,
            } => {
                out.push_str(axis.key());
                out.push('(');
                match fixed {
                    // A size of the side's own: the second side's is
                    // written negative.
                    Some(side) => {
                        if !side.first {
                            out.push('-');
                        }
                        match side.size {
                            SideSize::Px(px) => out.push_str(&format!("{px}px")),
                            SideSize::Square => out.push_str("square"),
                        }
                    }
                    None => out.push_str(&format_percent(*ratio)),
                }
                out.push_str(", ");
                a.write_spec(out, chrome, layers);
                out.push_str(", ");
                b.write_spec(out, chrome, layers);
                if *line {
                    out.push_str(", line");
                }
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
    /// Another pane is the player bar already, in its other shape.
    PlayerBarShown,
    /// Pinning this view would leave the main pane with none to show.
    LastUnpinnedView,
}

impl fmt::Display for PlaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PlaceError::AlreadyShown => "That panel is already in the layout",
            PlaceError::PlayerBarShown => "The player already has a pane in this layout",
            PlaceError::LastUnpinnedView => "The main view needs one view left to show",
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
    /// Its panes, as a spec.
    pub spec: &'static str,
    /// Where it puts the navigation while that sits where it always did. A
    /// navigation the user docked somewhere stays there.
    pub nav: ChromeDock,
}

impl LayoutPreset {
    /// This layout in place of `shown`, the bars where the user docked them.
    /// A built-in layout that docked the navigation itself takes it along
    /// when it goes. It is known by its panels, so one whose panes were
    /// resized or added to still is that layout, and so is one with the
    /// player in its other shape.
    pub fn in_place_of(&self, shown: &PaneLayout) -> Result<PaneLayout, PaneLayoutError> {
        let mut chrome = shown.chrome();
        let docked_by = |preset: &LayoutPreset| {
            preset.nav == chrome.nav
                && PaneLayout::parse(preset.spec).is_ok_and(|own| {
                    own.leaves().into_iter().all(|panel| {
                        shown.contains(panel)
                            || (panel.is_player_bar()
                                && shown.leaves().into_iter().any(PanelKind::is_player_bar))
                    })
                })
        };
        if chrome.nav != ChromeDock::Default && LAYOUT_PRESETS.iter().any(docked_by) {
            chrome.nav = ChromeDock::Default;
        }
        self.layout(chrome)
    }

    /// This layout in a window whose bars are docked as `chrome` says.
    pub fn layout(&self, chrome: ChromeDocks) -> Result<PaneLayout, PaneLayoutError> {
        let nav = match chrome.nav {
            ChromeDock::Default => self.nav,
            docked => docked,
        };
        Ok(PaneLayout::parse(self.spec)?.with_chrome(ChromeDocks { nav, ..chrome }))
    }
}

/// The layout a new install starts with ("Gallery" in [`LAYOUT_PRESETS`]):
/// the list, with the top bar on it, over the Now Playing card, beside a
/// Browsing Art pane as wide as the window is tall. The square steps aside
/// where the list would have too little room, so a narrow window is the list
/// over the card. An empty or missing `pane_layout`
/// still means the main view alone (`TomlSettings::default()`).
pub const SHIPPED_LAYOUT: &str =
    "row(-square, col(-24px, over(main, nav), now-playing-card, line), browsing-art, line)";

/// The built-in layouts, in the order the edit banner lists them. The first
/// is the main view alone, what an empty spec means; the second is the one a
/// new install starts with. The last is the blank canvas: one empty pane,
/// with nothing placed.
pub const LAYOUT_PRESETS: [LayoutPreset; 9] = [
    LayoutPreset {
        key: "classic",
        label: "Classic",
        spec: "main",
        nav: ChromeDock::Default,
    },
    LayoutPreset {
        key: "gallery",
        label: "Gallery",
        spec: "row(-square, col(-24px, main, now-playing-card, line), browsing-art, line)",
        nav: ChromeDock::Pane(PanelKind::Main, ChromeEdge::Top),
    },
    LayoutPreset {
        key: "queue-side",
        label: "Queue Sidebar",
        spec: "row(66, main, queue)",
        nav: ChromeDock::Default,
    },
    LayoutPreset {
        key: "now-playing-side",
        label: "Now Playing Sidebar",
        spec: "row(66, main, now-playing)",
        nav: ChromeDock::Default,
    },
    LayoutPreset {
        key: "stack",
        label: "Stack",
        spec: "row(60, main, col(50, now-playing, queue))",
        nav: ChromeDock::Default,
    },
    LayoutPreset {
        key: "columns",
        label: "Three Columns",
        spec: "row(36, main, row(52, queue, now-playing))",
        nav: ChromeDock::Default,
    },
    LayoutPreset {
        key: "browser",
        label: "Browser",
        spec: "row(26, artists, row(46, main, col(50, now-playing, queue)))",
        nav: ChromeDock::Default,
    },
    // The now-playing layers each in a pane of their own: Now Playing over the
    // queue (the lyrics and the visualizer have panes, so it shows the cover
    // alone), the lyrics beside the main view, the visualizer along the
    // bottom.
    LayoutPreset {
        key: "stage",
        label: "Stage",
        spec: "col(72, row(22, col(42, now-playing, queue), row(64, main, lyrics)), visualizer)",
        nav: ChromeDock::Default,
    },
    // Nothing placed: one empty pane to split and fill, the main view
    // included or left out.
    LayoutPreset {
        key: "blank",
        label: "Blank",
        spec: "empty",
        nav: ChromeDock::Default,
    },
];

/// The window's pane layout.
#[derive(Debug, Clone, PartialEq)]
pub struct PaneLayout {
    root: PaneNode,
    chrome: ChromeDocks,
    layers: PanelLayers,
}

impl Default for PaneLayout {
    /// The main view alone, the bars where they always were.
    fn default() -> Self {
        Self {
            root: PaneNode::Leaf(PanelKind::Main),
            chrome: ChromeDocks::default(),
            layers: PanelLayers::default(),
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
        Self {
            root,
            chrome,
            layers: PanelLayers::default(),
        }
        .sanitized()
    }

    /// Where the player bar and the navigation are docked.
    pub fn chrome(&self) -> ChromeDocks {
        self.chrome
    }

    /// Which layers the panels that show the playing cover draw over it.
    pub fn layers(&self) -> PanelLayers {
        self.layers
    }

    /// This layout with its cover panels drawing the layers `layers` says,
    /// for the ones it holds.
    #[must_use]
    pub fn with_layers(mut self, layers: PanelLayers) -> Self {
        self.layers = layers;
        self.sanitized()
    }

    /// The tree's root.
    pub fn root(&self) -> &PaneNode {
        &self.root
    }

    /// Every panel in the layout, left to right, top to bottom: each pane's
    /// own, and every tab of a stack whether or not it is the one shown.
    pub fn leaves(&self) -> Vec<PanelKind> {
        let mut out = Vec::new();
        self.root.collect_leaves(&mut out);
        out
    }

    /// Whether some pane holds `kind`, shown or as a hidden tab.
    pub fn contains(&self, kind: PanelKind) -> bool {
        self.leaves().contains(&kind)
    }

    /// Whether a pane shows the main view (the one that follows the nav
    /// tabs). A layout without one draws only what its panes hold, and a
    /// view with no pane opens over them.
    pub fn has_main(&self) -> bool {
        self.contains(PanelKind::Main)
    }

    /// The panes alone as a spec, without the bars' docks: what a built-in
    /// layout is compared against (a preset arranges panes and leaves the
    /// bars where the user put them).
    pub fn panes_spec(&self) -> String {
        let mut out = String::new();
        self.root
            .write_spec(&mut out, &ChromeDocks::default(), &PanelLayers::default());
        out
    }

    /// This layout's panes with the bars docked as `chrome` says, where the
    /// panes allow it.
    #[must_use]
    pub fn with_chrome(mut self, chrome: ChromeDocks) -> Self {
        self.chrome = chrome;
        self.sanitized()
    }

    /// This layout with the player's pane holding `player` (the bar or the
    /// card) in the place of the other: the pane, its tab, its size and the
    /// bars docked on it stay. The layout itself where no pane holds the
    /// player.
    #[must_use]
    pub fn with_player(&self, player: PanelKind) -> Self {
        let held = self.leaves().into_iter().find(|leaf| leaf.is_player_bar());
        let Some(held) = held.filter(|held| *held != player && player.is_player_bar()) else {
            return self.clone();
        };
        let mut swapped = self.clone();
        swapped.root.swap_panel(held, player);
        swapped.chrome.retarget(held, player);
        swapped.sanitized()
    }

    /// This layout with the player's own pane kept `now` pixels high, so a
    /// player put in the place of another comes at its own height. A pane it
    /// shares (by a tab, or side by side) keeps the height its neighbour has,
    /// unless a split keeps that at `was` or under it, the least height of
    /// the player that was there.
    #[must_use]
    pub fn with_player_height(&self, was: f32, now: f32) -> Self {
        let mut resized = self.clone();
        if let Some(player) = self.leaves().into_iter().find(|leaf| leaf.is_player_bar()) {
            resized.root.keep_height(player, was, now);
        }
        resized
    }

    /// The pixels the player's pane is kept high, as
    /// [`Self::with_player_height`] sets them; `None` where a share of the
    /// window sets its height, or no pane holds the player.
    pub fn player_height(&self) -> Option<f32> {
        let player = self
            .leaves()
            .into_iter()
            .find(|leaf| leaf.is_player_bar())?;
        self.root.kept_height(player)
    }

    /// This layout with the player as a pane of its own, split in two
    /// along `axis` (the player first, an empty pane after it): what the
    /// editor's split buttons on the docked player do, so something can sit
    /// beside it or under it without building its pane by hand. `player` is
    /// the panel it is, the bar or the Now Playing card.
    ///
    /// The bar's pane takes the place of the dock: along the window edge the
    /// bar was docked on (the bottom one by default), or stacked on that
    /// edge of the pane it was docked on, kept at `bar_px` high (a split's
    /// fixed side), so the bar looks as it did. Split down, the empty pane
    /// under the bar starts as tall as the bar, `gap_px` being the gap
    /// between two panes. A layout that already holds the player bar as a
    /// panel ([`PanelKind::is_player_bar`]) is returned as it is.
    #[must_use]
    pub fn with_player_bar_split(
        &self,
        player: PanelKind,
        axis: SplitAxis,
        bar_px: f32,
        gap_px: f32,
    ) -> Self {
        if self.leaves().iter().any(|leaf| leaf.is_player_bar()) {
            return self.clone();
        }
        let bar = PaneNode::Leaf(player);
        let empty = PaneNode::Leaf(PanelKind::Empty);
        // The bar and the pane the split adds, and the height the two take
        // from where the bar was docked.
        let (halves, px) = match axis {
            SplitAxis::Row => (PaneNode::split(SplitAxis::Row, 0.5, bar, empty), bar_px),
            SplitAxis::Column => (
                PaneNode::Split {
                    axis: SplitAxis::Column,
                    ratio: 0.5,
                    fixed: Some(FixedSide::px(true, bar_px)),
                    line: false,
                    a: Box::new(bar),
                    b: Box::new(empty),
                },
                bar_px * 2.0 + gap_px,
            ),
        };
        let mut root = self.root.clone();
        let mut halves = Some(halves);
        if let ChromeDock::Pane(kind, edge) = self.chrome.player_bar {
            root.stack_on_pane(kind, edge, px, &mut halves);
        }
        // Along a window edge, or on a pane the tree does not hold: across
        // the whole grid.
        if let Some(halves) = halves {
            let edge = match self.chrome.player_bar {
                ChromeDock::Window(edge) => edge,
                ChromeDock::Default | ChromeDock::Pane(..) => ChromeEdge::Bottom,
            };
            root = PaneNode::stacked(root, halves, edge, px);
        }
        let mut chrome = self.chrome;
        chrome.player_bar = ChromeDock::Default;
        Self::from_parts(root, chrome).with_layers(self.layers)
    }

    /// Whether `shown` is this layout after one of its view panes took the
    /// main role: the same tree, but for one pane that holds a pinned view
    /// here and the main view there, with the bars docked on that pane
    /// still on it. A layout with no main pane gets one that way the first
    /// time a view with no pane is opened, so the panes on screen are still
    /// this layout to whoever asks "is this saved layout up?".
    pub fn adopted_as(&self, shown: &PaneLayout) -> bool {
        if self.has_main() || !shown.has_main() {
            return false;
        }
        self.leaves()
            .into_iter()
            .any(|kind| self.adopting(kind).as_ref() == Some(shown))
    }

    /// This layout with the pane of `view` showing the main view instead, the
    /// bars docked on that pane still on it: what a view pane taking the main
    /// role makes of it ([`Self::adopted_as`]). `None` where the layout has a
    /// main pane, `view` is no view, or no pane shows it alone (behind a tab it
    /// keeps its pane: the main view has one to itself).
    pub fn adopting(&self, view: PanelKind) -> Option<PaneLayout> {
        if !matches!(view, PanelKind::View(_)) || self.has_main() {
            return None;
        }
        let mut root = self.root.clone();
        if !root.replace_pane(view, PanelKind::Main) {
            return None;
        }
        let mut chrome = self.chrome;
        chrome.retarget(view, PanelKind::Main);
        Some(Self::from_parts(root, chrome).with_layers(self.layers))
    }

    /// This layout with its main pane pinned to `view` instead, the bars
    /// docked on that pane still on it: the reverse of a view pane taking
    /// the main role ([`Self::adopting`]). `None` when there is no main
    /// pane to turn back, `view` is no view, or the layout already holds it.
    pub fn with_main_as(&self, view: PanelKind) -> Option<PaneLayout> {
        if !matches!(view, PanelKind::View(_)) || self.leaves().contains(&view) {
            return None;
        }
        let mut root = self.root.clone();
        if !root.replace_pane(PanelKind::Main, view) {
            return None;
        }
        let mut chrome = self.chrome;
        chrome.retarget(PanelKind::Main, view);
        Some(Self::from_parts(root, chrome).with_layers(self.layers))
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
            layers: parser.layers,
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
            Some(preset) => preset.layout(ChromeDocks::default()),
            None => Self::parse(wanted),
        }
    }

    /// The spec that reads back as this layout.
    ///
    /// A bar docked on a pane wraps that pane's name (`under(queue,
    /// player-bar)`); one docked on a window edge wraps the whole layout
    /// (`over(row(60, main, queue), player-bar)`). A bar where it always was
    /// is not written. A cover panel that leaves a layer off carries what it
    /// draws after its name (`now-playing:cover`).
    pub fn to_spec(&self) -> String {
        let mut out = String::new();
        self.root.write_spec(&mut out, &self.chrome, &self.layers);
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
        if kind == replacing || kind.repeats() {
            return Ok(());
        }
        let leaves = self.leaves();
        if leaves.contains(&kind) {
            return Err(PlaceError::AlreadyShown);
        }
        if kind.is_player_bar()
            && leaves
                .iter()
                .any(|leaf| leaf.is_player_bar() && *leaf != replacing)
        {
            return Err(PlaceError::PlayerBarShown);
        }
        // The main view needs a view to show, and each view is drawn once:
        // beside a main pane one view stays unpinned. A layout with no main
        // pane may pin all of them, and then takes no main pane.
        let pinned = leaves
            .iter()
            .filter(|leaf| matches!(leaf, PanelKind::View(_)) && **leaf != replacing)
            .count();
        let main_after = kind == PanelKind::Main
            || (replacing != PanelKind::Main && leaves.contains(&PanelKind::Main));
        let pinned_after = pinned + usize::from(matches!(kind, PanelKind::View(_)));
        if main_after && pinned_after >= PaneView::ALL.len() {
            return Err(PlaceError::LastUnpinnedView);
        }
        Ok(())
    }

    /// The same layout within the invariants: ratios clamped and rounded, a
    /// second copy of a panel emptied (the main view's and the player bar's
    /// other shape too) and one view
    /// kept unpinned. A layout that holds no main pane is left without one.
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
        // Beside a main pane one view stays unpinned, for it to show; a
        // layout with no main pane may pin every view.
        let has_main = self.has_main();
        self.root.settle_panels(&mut |kind| {
            let over_view_limit = has_main
                && matches!(kind, PanelKind::View(_))
                && pinned_views + 1 >= PaneView::ALL.len();
            let second_bar = kind.is_player_bar() && seen.iter().any(|panel| panel.is_player_bar());
            if seen.contains(&kind) || second_bar || over_view_limit {
                return false;
            }
            if matches!(kind, PanelKind::View(_)) {
                pinned_views += 1;
            }
            seen.push(kind);
            true
        });

        // A cover panel the layout does not hold draws as it always did
        // when it comes back.
        let leaves = self.leaves();
        for panel in [PanelKind::NowPlaying, PanelKind::Artwork] {
            if !leaves.contains(&panel) {
                self.layers = self.layers.reset(panel);
            }
        }

        // The player bar as a pane's panel is the player bar: there is no
        // second one to dock on an edge.
        if self.leaves().iter().any(|leaf| leaf.is_player_bar()) {
            self.chrome.player_bar = ChromeDock::Default;
        }
        // A bar docked on a panel the layout does not hold (or on an empty
        // pane, which names no one pane) goes back to where it always was.
        // One docked on a stack of tabs is saved under the first tab,
        // whichever tab it was dropped on.
        let anchor = |kind: PanelKind| {
            if kind.repeats() {
                None
            } else {
                self.root.dock_anchor(kind)
            }
        };
        for chrome in Chrome::ALL {
            if let ChromeDock::Pane(kind, edge) = self.chrome.of(chrome) {
                let dock =
                    anchor(kind).map_or(ChromeDock::Default, |on| ChromeDock::Pane(on, edge));
                self.chrome.set(chrome, dock);
            }
        }
        if let SideDock::Pane(kind, edge) = self.chrome.side_nav {
            self.chrome.side_nav =
                anchor(kind).map_or_else(SideDock::default, |on| SideDock::Pane(on, edge));
        }
        // One pane fills the window: its edge is the window's, which is what
        // a spec reads `over(main, player-bar)` as.
        if matches!(self.root, PaneNode::Leaf(_) | PaneNode::Tabs { .. }) {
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
    /// Every panel read so far, in tree order (the order
    /// [`PaneLayout::sanitized`] keeps the first copy of a panel by).
    panels: Vec<PanelKind>,
    /// What the cover panels draw over their cover, as their first copies
    /// say.
    layers: PanelLayers,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            pos: 0,
            depth: 0,
            split_depth: 0,
            chrome: ChromeDocks::default(),
            panels: Vec::new(),
            layers: PanelLayers::default(),
        }
    }

    /// A panel's name at the cursor and the layers it names after a `:`
    /// (`now-playing:cover`), which only a cover panel takes. The old
    /// `cover` panel, read as Now Playing, was the cover alone: with no
    /// option of its own it draws neither layer, as it did. A syntax error
    /// naming `expected` when there is no name at the cursor.
    fn panel_name(
        &mut self,
        expected: &'static str,
    ) -> Result<(PanelKind, Option<LayerSet>), PaneLayoutError> {
        self.skip_space();
        let at = self.pos;
        let word = self.word();
        if word.is_empty() {
            return Err(PaneLayoutError::Syntax { at, expected });
        }
        let kind = PanelKind::from_key(word)
            .ok_or_else(|| PaneLayoutError::UnknownPanel(word.to_string()))?;
        let legacy_cover = word.trim().eq_ignore_ascii_case("cover");
        self.skip_space();
        if !self.text[self.pos..].starts_with(':') {
            return Ok((kind, legacy_cover.then_some(LayerSet::NONE)));
        }
        self.pos += 1;
        self.skip_space();
        let option_at = self.pos;
        let option = self.word();
        if !PanelLayers::takes_layers(kind) {
            return Err(PaneLayoutError::Syntax {
                at: option_at,
                expected: "no option after a panel that shows no playing cover",
            });
        }
        let set = LayerSet::from_option(option).ok_or(PaneLayoutError::Syntax {
            at: option_at,
            expected: "cover, lyrics or visualizer",
        })?;
        Ok((kind, Some(set)))
    }

    /// Note what the first copy of `kind` draws over its cover (a second
    /// copy is emptied by `sanitized`, and takes nothing of its own).
    fn record_layers(&mut self, kind: PanelKind, set: Option<LayerSet>, earlier: &[PanelKind]) {
        if let Some(set) = set
            && !self.panels.contains(&kind)
            && !earlier.contains(&kind)
        {
            for layer in PlayingLayer::ALL {
                self.layers.set(kind, layer, set.shows(layer));
            }
        }
    }

    /// The panel a bar docked on `pane` (one pane a wrapper just read) is
    /// recorded under: one that [`PaneLayout::sanitized`] keeps in that pane.
    /// `before` is how many panels the spec named ahead of it. A panel named
    /// there already is a second copy, which `sanitized` takes out of this
    /// pane: recorded under its kind, the dock would land on the pane that
    /// kept the first (`cover` and `now-playing` name one panel). `None`
    /// when the pane keeps none of its panels: the bar goes home, as from
    /// any panel the layout loses. The main view leaves a stack of tabs.
    fn dock_panel(&self, pane: &PaneNode, before: usize) -> Option<PanelKind> {
        let earlier = &self.panels[..before];
        let kept = |kind: &PanelKind| !kind.repeats() && !earlier.contains(kind);
        match pane {
            PaneNode::Leaf(kind) => Some(*kind).filter(kept),
            PaneNode::Tabs { panels, .. } => panels
                .iter()
                .copied()
                .find(|kind| *kind != PanelKind::Main && kept(kind)),
            PaneNode::Split { .. } => None,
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

    /// A split's size: the first side's share (`62`, `62%`), one side's
    /// size in pixels (`300px` the first side's, `-300px` the second's), or
    /// one side kept square (`square`, `-square`).
    fn split_size(&mut self) -> Result<(f32, Option<FixedSide>), PaneLayoutError> {
        self.skip_space();
        let at = self.pos;
        let second = self.text[self.pos..].starts_with('-');
        if second {
            self.pos += 1;
        }
        self.skip_space();
        const SQUARE: &str = "square";
        if self.text[self.pos..]
            .get(..SQUARE.len())
            .is_some_and(|word| word.eq_ignore_ascii_case(SQUARE))
        {
            self.pos += SQUARE.len();
            return Ok((0.5, Some(FixedSide::square(!second))));
        }
        let share = self.percent()?;
        self.skip_space();
        let rest = &self.text[self.pos..];
        if rest.len() >= 2 && rest[..2].eq_ignore_ascii_case("px") {
            self.pos += 2;
            return Ok((0.5, Some(FixedSide::px(!second, share * 100.0))));
        }
        if second {
            return Err(PaneLayoutError::Syntax {
                at,
                expected: "a percentage, or a size in px",
            });
        }
        Ok((share, None))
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
            let before = self.panels.len();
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
                match inner.shown() {
                    Some(kind) if !kind.repeats() => self
                        .dock_panel(&inner, before)
                        .map_or_else(SideDock::default, |kind| SideDock::Pane(kind, side)),
                    Some(_) | None => {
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
            let before = self.panels.len();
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
                match inner.shown() {
                    Some(kind) if !kind.repeats() => self
                        .dock_panel(&inner, before)
                        .map_or(ChromeDock::Default, |kind| ChromeDock::Pane(kind, edge)),
                    Some(_) | None => {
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
        if word.eq_ignore_ascii_case("tabs") {
            return self.tabs();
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
                let (ratio, fixed) = self.split_size()?;
                self.expect(',', "a comma")?;
                let a = self.node()?;
                self.expect(',', "a comma")?;
                let b = self.node()?;
                let line = self.split_line()?;
                self.expect(')', "a closing bracket")?;
                self.split_depth -= 1;
                self.depth -= 1;
                Ok(PaneNode::Split {
                    axis,
                    ratio,
                    fixed,
                    line,
                    a: Box::new(a),
                    b: Box::new(b),
                })
            }
            None => {
                // A panel: read its name again with any option after it.
                self.pos = at;
                let (kind, set) = self.panel_name("a panel name, row(...) or col(...)")?;
                self.record_layers(kind, set, &[]);
                self.panels.push(kind);
                Ok(PaneNode::Leaf(kind))
            }
        }
    }

    /// A split's trailing `, line` (a hairline in its gap), after its
    /// second side: `true` when it is there. Anything else after a comma
    /// is an error, since a split has two sides.
    fn split_line(&mut self) -> Result<bool, PaneLayoutError> {
        self.skip_space();
        if !self.text[self.pos..].starts_with(',') {
            return Ok(false);
        }
        self.pos += 1;
        let at = self.pos;
        if self.word().eq_ignore_ascii_case("line") {
            Ok(true)
        } else {
            Err(PaneLayoutError::Syntax {
                at,
                expected: "the word line",
            })
        }
    }

    /// `tabs(lyrics, *now-playing, albums)`, after the word: panel names, the one
    /// shown starred (the first when none is).
    fn tabs(&mut self) -> Result<PaneNode, PaneLayoutError> {
        self.expect('(', "an opening bracket")?;
        let mut panels = Vec::new();
        let mut active = 0;
        loop {
            self.skip_space();
            if self.text[self.pos..].starts_with('*') {
                self.pos += 1;
                active = panels.len();
            }
            let (kind, set) = self.panel_name("a panel name")?;
            self.record_layers(kind, set, &panels);
            panels.push(kind);
            // The whole layout holds `MAX_PANES` panels: a longer list is
            // refused here, before it is all read.
            if panels.len() > MAX_PANES {
                return Err(PaneLayoutError::TooManyPanes(panels.len()));
            }
            self.skip_space();
            if self.text[self.pos..].starts_with(',') {
                self.pos += 1;
            } else {
                break;
            }
        }
        self.expect(')', "a closing bracket")?;
        // The main view leaves a stack (`settle_panels`), so a main tab is
        // no first copy for `dock_panel` to count.
        self.panels.extend(
            panels
                .iter()
                .copied()
                .filter(|kind| *kind != PanelKind::Main),
        );
        Ok(PaneNode::Tabs { panels, active })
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

/// The most layouts the user may save. A longer list is cut when read.
pub const MAX_SAVED_LAYOUTS: usize = 24;
/// The most characters a saved layout's name keeps.
pub const SAVED_LAYOUT_NAME_MAX: usize = 32;

/// Why a name can't be given to a saved layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SavedNameError {
    /// Nothing but spaces.
    Empty,
    /// A built-in layout's key, or a word `nokkvi layout` reads as a command.
    Reserved,
    /// The list is full and the name is a new one.
    Full,
}

impl fmt::Display for SavedNameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SavedNameError::Empty => "A saved layout needs a name",
            SavedNameError::Reserved => "That name is taken by a built-in layout or a command",
            SavedNameError::Full => "The list of saved layouts is full: delete one first",
        })
    }
}

/// A layout the user saved under a name.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedLayout {
    pub name: String,
    pub layout: PaneLayout,
}

impl SavedLayout {
    /// The line it is persisted as.
    pub fn entry(&self) -> String {
        format!("{}: {}", self.name, self.layout.to_spec())
    }
}

/// The user's saved layouts, in the order they were saved.
///
/// Persisted as one list of `"<name>: <spec>"` strings (`saved_layouts`), a
/// line per layout that can be written by hand. Reading is lenient: an entry
/// that is not a name and a layout that parses is skipped, a name seen
/// before (any case) is skipped, and the list stops at
/// [`MAX_SAVED_LAYOUTS`]. A name is unique whatever its case. One that a
/// built-in layout has taken since it was saved stays the user's.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SavedLayouts(Vec<SavedLayout>);

impl SavedLayouts {
    /// The words `nokkvi layout <word>` reads as a command, which a saved
    /// layout therefore can't be named.
    const COMMANDS: [&'static str; 6] = ["edit", "show", "save", "delete", "list", "rule"];

    /// Read a persisted list.
    pub fn from_entries(entries: &[String]) -> Self {
        let mut saved = Self::default();
        for read in entries.iter().filter_map(|entry| Self::read(entry)) {
            if saved.get(&read.name).is_none() && saved.0.len() < MAX_SAVED_LAYOUTS {
                saved.0.push(read);
            }
        }
        saved
    }

    /// The layout one persisted entry holds; `None` for an entry that is no
    /// name and a layout that parses.
    pub fn read(entry: &str) -> Option<SavedLayout> {
        let (name, spec) = entry.split_once(':')?;
        let name = Self::tidy_name(name);
        if name.is_empty() || Self::is_command(&name) {
            return None;
        }
        let layout = PaneLayout::parse(spec).ok()?;
        Some(SavedLayout { name, layout })
    }

    /// Which of `entries` the layout saved under `name`, whatever its case, is
    /// read from: the first that holds one under that name.
    pub fn entry_of(entries: &[String], name: &str) -> Option<usize> {
        let wanted = name.trim().to_lowercase();
        entries
            .iter()
            .position(|entry| Self::read(entry).is_some_and(|r| r.name.to_lowercase() == wanted))
    }

    /// Why the layout under `name` in `entries` can't be read: what is wrong
    /// with the first line of that name. `None` where a line of it can be, or
    /// there is none.
    pub fn error_of(entries: &[String], name: &str) -> Option<PaneLayoutError> {
        if Self::entry_of(entries, name).is_some() {
            return None;
        }
        let wanted = name.trim().to_lowercase();
        entries.iter().find_map(|entry| {
            let (named, spec) = entry.split_once(':')?;
            (Self::tidy_name(named).to_lowercase() == wanted)
                .then(|| PaneLayout::parse(spec).err())?
        })
    }

    /// The list to persist.
    pub fn entries(&self) -> Vec<String> {
        self.0.iter().map(SavedLayout::entry).collect()
    }

    /// The list to persist in the place of `typed`, the lines this one was read
    /// from: a layout saved or deleted since changes its own line, and every
    /// other one stays as it was typed, read or not (one that can't be, the
    /// second of a name, one past the most that are kept). A layout saved under
    /// the name of a line that can't be read takes its place.
    pub fn entries_over(&self, typed: &[String]) -> Vec<String> {
        let was = Self::from_entries(typed);
        let mut left: Vec<&SavedLayout> = self.0.iter().collect();
        let mut lines = Vec::with_capacity(typed.len().max(left.len()));
        for line in typed {
            let read = Self::read(line);
            let name = line
                .split_once(':')
                .map(|(name, _)| Self::tidy_name(name).to_lowercase())
                .filter(|name| read.is_some() || was.get(name).is_none());
            let deleted = |name: &String| was.get(name).is_some() && self.get(name).is_none();
            if name.as_ref().is_some_and(deleted) {
                continue;
            }
            let at = left
                .iter()
                .position(|saved| Some(saved.name.to_lowercase()) == name);
            lines.push(match at.map(|at| left.remove(at)) {
                Some(saved) if read.as_ref() != Some(saved) => saved.entry(),
                Some(_) | None => line.clone(),
            });
        }
        lines.extend(left.into_iter().map(SavedLayout::entry));
        lines
    }

    /// The name as it is stored: trimmed, inner runs of spaces single, cut
    /// at [`SAVED_LAYOUT_NAME_MAX`] characters, without the characters the
    /// stored line or a spec gives a meaning (`:`, `(`, `)`, `,`, quotes) or
    /// control characters.
    fn tidy_name(name: &str) -> String {
        let kept: String = name
            .chars()
            .filter(|c| !c.is_control() && !matches!(c, ':' | '(' | ')' | ',' | '"' | '\''))
            .collect();
        kept.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(SAVED_LAYOUT_NAME_MAX)
            .collect::<String>()
            .trim_end()
            .to_string()
    }

    /// Whether `nokkvi layout <name>` reads as a command: the word alone, or
    /// leading the name (`layout save me` saves).
    fn is_command(name: &str) -> bool {
        let first = name.split(' ').next().unwrap_or_default();
        Self::COMMANDS
            .iter()
            .any(|word| word.eq_ignore_ascii_case(first))
    }

    /// The name a NEW saved layout gets ([`Self::tidy_name`]). Refused when
    /// nothing is left, or when it is a built-in layout's key or a
    /// `nokkvi layout` command.
    pub fn clean_name(name: &str) -> Result<String, SavedNameError> {
        let name = Self::tidy_name(name);
        if name.is_empty() {
            Err(SavedNameError::Empty)
        } else if PaneLayout::preset(&name).is_some() || Self::is_command(&name) {
            Err(SavedNameError::Reserved)
        } else {
            Ok(name)
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &SavedLayout> {
        self.0.iter()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The layout saved under `name`, whatever its case.
    pub fn get(&self, name: &str) -> Option<&SavedLayout> {
        let wanted = name.trim();
        self.0
            .iter()
            .find(|saved| saved.name.to_lowercase() == wanted.to_lowercase())
    }

    /// Save `layout` under `name`: in place of the layout that name already
    /// holds (the name keeps its stored spelling and its place), else at the
    /// end. Returns the name as stored.
    pub fn put(&mut self, name: &str, layout: PaneLayout) -> Result<String, SavedNameError> {
        let lower = Self::tidy_name(name).to_lowercase();
        if let Some(saved) = self
            .0
            .iter_mut()
            .find(|saved| saved.name.to_lowercase() == lower)
        {
            saved.layout = layout;
            return Ok(saved.name.clone());
        }
        let name = Self::clean_name(name)?;
        if self.0.len() >= MAX_SAVED_LAYOUTS {
            return Err(SavedNameError::Full);
        }
        self.0.push(SavedLayout {
            name: name.clone(),
            layout,
        });
        Ok(name)
    }

    /// Forget the layout saved under `name`. Whether there was one.
    pub fn remove(&mut self, name: &str) -> bool {
        let lower = name.trim().to_lowercase();
        let before = self.0.len();
        self.0.retain(|saved| saved.name.to_lowercase() != lower);
        self.0.len() != before
    }
}

/// A rule's pixel limit to a tenth, so the stored line reads back as itself.
fn round_px(px: f32) -> f32 {
    (px * 10.0).round() / 10.0
}

/// The most layout rules kept. A longer list is cut when read.
pub const MAX_LAYOUT_RULES: usize = 32;

/// How a rule compares the window's width or height with its number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeCmp {
    AtMost,
    Under,
    AtLeast,
    Over,
}

impl SizeCmp {
    const fn sign(self) -> &'static str {
        match self {
            SizeCmp::AtMost => "<=",
            SizeCmp::Under => "<",
            SizeCmp::AtLeast => ">=",
            SizeCmp::Over => ">",
        }
    }

    fn holds(self, value: f32, limit: f32) -> bool {
        match self {
            SizeCmp::AtMost => value <= limit,
            SizeCmp::Under => value < limit,
            SizeCmp::AtLeast => value >= limit,
            SizeCmp::Over => value > limit,
        }
    }
}

/// One condition of a layout rule, on the window's size in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SizeCond {
    /// `w<=900`, `w<900`, `w>=900`, `w>900`.
    Width(SizeCmp, f32),
    /// `h<=600` and so on.
    Height(SizeCmp, f32),
    /// Taller than wide.
    Portrait,
    /// At least as wide as tall.
    Landscape,
}

impl SizeCond {
    fn parse(text: &str) -> Option<Self> {
        let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        let text = text.to_ascii_lowercase();
        match text.as_str() {
            "portrait" => return Some(SizeCond::Portrait),
            "landscape" => return Some(SizeCond::Landscape),
            _ => {}
        }
        let (axis, rest) = text.split_at_checked(1)?;
        // The two-character signs first: `<=` starts with `<`.
        let (cmp, number) = [
            ("<=", SizeCmp::AtMost),
            (">=", SizeCmp::AtLeast),
            ("<", SizeCmp::Under),
            (">", SizeCmp::Over),
        ]
        .into_iter()
        .find_map(|(sign, cmp)| rest.strip_prefix(sign).map(|number| (cmp, number)))?;
        let limit: f32 = number.trim_end_matches("px").parse().ok()?;
        if !limit.is_finite() || limit <= 0.0 {
            return None;
        }
        match axis {
            "w" => Some(SizeCond::Width(cmp, limit)),
            "h" => Some(SizeCond::Height(cmp, limit)),
            _ => None,
        }
    }

    fn holds(self, width: f32, height: f32) -> bool {
        match self {
            SizeCond::Width(cmp, limit) => cmp.holds(width, limit),
            SizeCond::Height(cmp, limit) => cmp.holds(height, limit),
            SizeCond::Portrait => height > width,
            SizeCond::Landscape => width >= height,
        }
    }
}

impl fmt::Display for SizeCond {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SizeCond::Width(cmp, limit) => write!(f, "w{}{}", cmp.sign(), round_px(*limit)),
            SizeCond::Height(cmp, limit) => write!(f, "h{}{}", cmp.sign(), round_px(*limit)),
            SizeCond::Portrait => f.write_str("portrait"),
            SizeCond::Landscape => f.write_str("landscape"),
        }
    }
}

/// "While the window is like this, use that saved layout."
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutRule {
    /// Every one of these holds (never empty).
    pub when: Vec<SizeCond>,
    /// The saved layout's name.
    pub layout: String,
}

impl LayoutRule {
    /// The conditions as the stored line writes them (`w<=900 & h<=600`).
    pub fn condition(&self) -> String {
        self.when
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(" & ")
    }

    fn parse(entry: &str) -> Option<Self> {
        let (when, layout) = entry.split_once(':')?;
        let when: Option<Vec<SizeCond>> = when.split('&').map(SizeCond::parse).collect();
        let when = when.filter(|conds| !conds.is_empty())?;
        let layout = layout.trim();
        (!layout.is_empty()).then(|| Self {
            when,
            layout: layout.to_string(),
        })
    }

    fn holds(&self, width: f32, height: f32) -> bool {
        self.when.iter().all(|cond| cond.holds(width, height))
    }

    /// The limit of a rule that is exactly "at most this wide": the kind
    /// the layout editor's toggle writes.
    fn width_limit(&self) -> Option<f32> {
        match self.when.as_slice() {
            [SizeCond::Width(SizeCmp::AtMost, limit)] => Some(*limit),
            _ => None,
        }
    }
}

/// The user's layout rules, in order: the first whose conditions hold for
/// the window's size, and whose layout is saved, names the layout to use.
///
/// Persisted as one list of `"<conditions>: <saved layout's name>"` strings
/// (`layout_rules`), e.g. `"w<=900: Compact"`, `"w<=900 & h<=600: Tiny"`,
/// `"portrait: Tall"`. Reading is lenient: an entry that can't be read is
/// skipped, and the list stops at [`MAX_LAYOUT_RULES`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LayoutRules(Vec<LayoutRule>);

impl LayoutRules {
    pub fn from_entries(entries: &[String]) -> Self {
        Self(
            entries
                .iter()
                .filter_map(|entry| LayoutRule::parse(entry))
                .take(MAX_LAYOUT_RULES)
                .collect(),
        )
    }

    pub fn entries(&self) -> Vec<String> {
        self.0
            .iter()
            .map(|rule| format!("{}: {}", rule.condition(), rule.layout))
            .collect()
    }

    /// The list to persist in the place of `typed`, the lines this one was read
    /// from: a rule that is still there stays as it was typed, and so does a
    /// line that is not read (one that can't be, where it was, and one past the
    /// most that are kept).
    pub fn entries_over(&self, typed: &[String]) -> Vec<String> {
        let mut lines = self.entries();
        let mut left: Vec<usize> = (0..lines.len()).collect();
        let (mut slips, mut past, mut read) = (Vec::new(), Vec::new(), 0);
        for (at, line) in typed.iter().enumerate() {
            let Some(rule) = LayoutRule::parse(line) else {
                slips.push((at, line));
                continue;
            };
            read += 1;
            if read > MAX_LAYOUT_RULES {
                past.push(line.clone());
            } else if let Some(same) = left.iter().position(|&kept| self.0[kept] == rule) {
                lines[left.remove(same)].clone_from(line);
            }
        }
        for (at, line) in slips {
            lines.insert(at.min(lines.len()), line.clone());
        }
        lines.extend(past);
        lines
    }

    pub fn iter(&self) -> impl Iterator<Item = &LayoutRule> {
        self.0.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The saved layout the window's size asks for: the first rule that
    /// holds and names a layout in `saved`. `None` when no rule does.
    pub fn first_match<'a>(
        &self,
        width: f32,
        height: f32,
        saved: &'a SavedLayouts,
    ) -> Option<&'a SavedLayout> {
        self.0
            .iter()
            .filter(|rule| rule.holds(width, height))
            .find_map(|rule| saved.get(&rule.layout))
    }

    /// Whether the window's size asks for `name` before any layout in `saved`,
    /// for a `name` that has no layout there.
    pub fn asks_first_for(
        &self,
        name: &str,
        width: f32,
        height: f32,
        saved: &SavedLayouts,
    ) -> bool {
        let lower = name.trim().to_lowercase();
        let named = |rule: &LayoutRule| rule.layout.to_lowercase() == lower;
        self.0
            .iter()
            .filter(|rule| rule.holds(width, height))
            .find(|rule| named(rule) || saved.get(&rule.layout).is_some())
            .is_some_and(named)
    }

    /// The width at or under which `name` is used, when a rule of exactly
    /// that kind names it (what the editor's toggle shows).
    pub fn width_limit(&self, name: &str) -> Option<f32> {
        let lower = name.trim().to_lowercase();
        self.0
            .iter()
            .filter(|rule| rule.layout.to_lowercase() == lower)
            .find_map(LayoutRule::width_limit)
    }

    /// Use `name` while the window is at most `width` wide, in place of the
    /// rule of that kind it had. The narrower limits come first, so the
    /// narrowest that fits wins.
    pub fn set_width_limit(&mut self, name: &str, width: f32) {
        let lower = name.trim().to_lowercase();
        self.0
            .retain(|rule| !(rule.layout.to_lowercase() == lower && rule.width_limit().is_some()));
        let rule = LayoutRule {
            when: vec![SizeCond::Width(SizeCmp::AtMost, round_px(width))],
            layout: name.trim().to_string(),
        };
        let at = self
            .0
            .iter()
            .position(|other| other.width_limit().is_some_and(|limit| limit > width))
            .unwrap_or(self.0.len());
        self.0.insert(at, rule);
        self.0.truncate(MAX_LAYOUT_RULES);
    }

    /// Add `entry` (`"<conditions>: <name>"`) at the end, in place of a rule
    /// with the same conditions. `false` when it can't be read.
    pub fn put_entry(&mut self, entry: &str) -> bool {
        let Some(rule) = LayoutRule::parse(entry) else {
            return false;
        };
        self.0.retain(|other| other.when != rule.when);
        self.0.push(rule);
        self.0.truncate(MAX_LAYOUT_RULES);
        true
    }

    /// Drop every rule that names `name`. Whether there was one.
    pub fn clear(&mut self, name: &str) -> bool {
        let lower = name.trim().to_lowercase();
        let before = self.0.len();
        self.0.retain(|rule| rule.layout.to_lowercase() != lower);
        self.0.len() != before
    }

    /// Drop the "at most this wide" rule that names `name`, if it has one.
    pub fn clear_width_limit(&mut self, name: &str) -> bool {
        let lower = name.trim().to_lowercase();
        let before = self.0.len();
        self.0
            .retain(|rule| !(rule.layout.to_lowercase() == lower && rule.width_limit().is_some()));
        self.0.len() != before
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
    fn every_preset_parses_to_itself_and_holds_at_most_one_main() {
        for preset in LAYOUT_PRESETS {
            let layout = PaneLayout::parse(preset.spec).unwrap();
            assert_eq!(layout.to_spec(), preset.spec, "{}", preset.key);
            let mains = layout
                .leaves()
                .into_iter()
                .filter(|kind| *kind == PanelKind::Main)
                .count();
            // Blank is the one built-in layout with nothing placed.
            let expected = usize::from(preset.key != "blank");
            assert_eq!(mains, expected, "{}", preset.key);
            let named = PaneLayout::from_preset_or_spec(preset.key).unwrap();
            assert_eq!(named.panes_spec(), layout.panes_spec());
            assert_eq!(named.chrome().nav, preset.nav, "{}", preset.key);
        }
        assert!(
            PaneLayout::parse(LAYOUT_PRESETS[0].spec)
                .unwrap()
                .is_default()
        );
    }

    fn saved(pairs: &[(&str, &str)]) -> SavedLayouts {
        let mut out = SavedLayouts::default();
        for (name, spec) in pairs {
            out.put(name, PaneLayout::parse(spec).unwrap()).unwrap();
        }
        out
    }

    #[test]
    fn the_docked_player_bar_splits_into_a_pane_where_it_was_docked() {
        let split = |spec: &str, axis| {
            PaneLayout::parse(spec)
                .unwrap()
                .with_player_bar_split(PanelKind::PlayerBar, axis, 72.0, 4.0)
                .to_spec()
        };
        // At home, along the window's bottom edge: a row under the panes,
        // as high as the bar.
        assert_eq!(
            split("empty", SplitAxis::Row),
            "col(-72px, empty, row(50, player-bar, empty))"
        );
        assert_eq!(
            split("row(60, main, queue)", SplitAxis::Row),
            "col(-72px, row(60, main, queue), row(50, player-bar, empty))"
        );
        // Split down, the new pane goes under the bar, as tall as the bar.
        assert_eq!(
            split("empty", SplitAxis::Column),
            "col(-148px, empty, col(72px, player-bar, empty))"
        );
        // Along the window's top edge it stays on top.
        assert_eq!(
            split("over(main, player-bar)", SplitAxis::Row),
            "col(72px, row(50, player-bar, empty), main)"
        );
        // On a pane's edge it stacks on that pane alone.
        assert_eq!(
            split("row(50, main, under(queue, player-bar))", SplitAxis::Row),
            "row(50, main, col(-72px, queue, row(50, player-bar, empty)))"
        );
        assert_eq!(
            split(
                "row(50, over(tabs(lyrics, *now-playing), player-bar), main)",
                SplitAxis::Row
            ),
            "row(50, col(72px, row(50, player-bar, empty), tabs(lyrics, *now-playing)), main)"
        );
        // The navigation keeps its dock.
        assert_eq!(
            split("under(queue, nav)", SplitAxis::Row),
            "under(col(-72px, queue, row(50, player-bar, empty)), nav)"
        );
        // A layout that holds the panel already has nothing to split off.
        assert_eq!(
            split("col(-72px, main, player-bar)", SplitAxis::Row),
            "col(-72px, main, player-bar)"
        );
    }

    #[test]
    fn a_layout_is_still_itself_after_a_view_pane_took_the_main_role() {
        let adopted = |saved: &str, shown: &str| {
            PaneLayout::parse(saved)
                .unwrap()
                .adopted_as(&PaneLayout::parse(shown).unwrap())
        };
        assert!(adopted(
            "col(10, navigation, queue)",
            "col(10, navigation, main)"
        ));
        // Either of two view panes can be the one that took it.
        assert!(adopted("row(30, queue, albums)", "row(30, queue, main)"));
        assert!(adopted("row(30, queue, albums)", "row(30, main, albums)"));
        // The bars docked on the pane stay on it.
        assert!(adopted(
            "row(30, queue, under(albums, player-bar))",
            "row(30, queue, under(main, player-bar))"
        ));
        assert!(!adopted(
            "row(30, queue, under(albums, player-bar))",
            "row(30, queue, main)"
        ));
        // Not itself, not another shape, not two panes changed, and never a
        // layout that had its main pane all along.
        assert!(!adopted("row(30, queue, albums)", "row(30, queue, albums)"));
        assert!(!adopted("row(30, queue, albums)", "row(40, queue, main)"));
        assert!(!adopted(
            "row(30, queue, albums)",
            "row(30, now-playing, main)"
        ));
        assert!(!adopted("row(30, main, albums)", "row(30, main, albums)"));
        // A view behind a tab keeps its pane: the main view has no tabs.
        assert!(!adopted(
            "row(30, now-playing, tabs(queue, albums))",
            "row(30, now-playing, main)"
        ));
    }

    #[test]
    fn a_split_draws_a_hairline_in_its_gap() {
        for spec in [
            "col(10, navigation, main, line)",
            "row(-square, col(10, navigation, main, line), now-playing)",
            "row(300px, queue, col(80, main, seek-bar, line), line)",
            "col(40, tabs(lyrics, *now-playing), queue, line)",
        ] {
            assert_eq!(PaneLayout::parse(spec).unwrap().to_spec(), spec, "{spec}");
        }
        let layout = PaneLayout::parse("col(10, navigation, main ,  LINE )").unwrap();
        assert_eq!(layout.to_spec(), "col(10, navigation, main, line)");
        let PaneNode::Split { line, .. } = layout.root() else {
            panic!("a split");
        };
        assert!(*line);
        // A plain split draws none.
        let PaneNode::Split { line, .. } = PaneLayout::parse("row(60, main, queue)")
            .unwrap()
            .root()
            .clone()
        else {
            panic!("a split");
        };
        assert!(!line);
        // A split has two sides: a third is not taken for a line.
        assert!(PaneLayout::parse("row(60, main, queue, now-playing)").is_err());
        assert!(PaneLayout::parse("row(60, main, queue, )").is_err());
        assert!(PaneLayout::parse("row(60, main, queue, line, line)").is_err());
    }

    #[test]
    fn a_split_keeps_one_side_at_a_pixel_size() {
        for spec in [
            "row(300px, queue, main)",
            "row(-320px, main, queue)",
            "col(-72px, row(60, main, queue), player-bar)",
            "row(260px, queue, col(-200px, main, track-info))",
        ] {
            assert_eq!(PaneLayout::parse(spec).unwrap().to_spec(), spec, "{spec}");
        }
        let layout = PaneLayout::parse("row( -320 PX , main, queue)").unwrap();
        assert_eq!(layout.to_spec(), "row(-320px, main, queue)");
        let PaneNode::Split { fixed, .. } = layout.root() else {
            panic!("a split");
        };
        assert_eq!(*fixed, Some(FixedSide::px(false, 320.0)));
        // Clamped and rounded like a ratio is.
        assert_eq!(
            PaneLayout::parse("row(3px, queue, main)")
                .unwrap()
                .to_spec(),
            "row(24px, queue, main)"
        );
        assert_eq!(
            PaneLayout::parse("row(300.6px, queue, main)")
                .unwrap()
                .to_spec(),
            "row(301px, queue, main)"
        );
        // A share is never negative.
        assert!(PaneLayout::parse("row(-30, main, queue)").is_err());
        // A side kept square, either one.
        for spec in [
            "row(square, now-playing, main)",
            "row(-square, main, now-playing)",
            "row(60, main, col(square, now-playing, queue))",
        ] {
            assert_eq!(PaneLayout::parse(spec).unwrap().to_spec(), spec, "{spec}");
        }
        let layout = PaneLayout::parse("row( - SQUARE , main, now-playing)").unwrap();
        assert_eq!(layout.to_spec(), "row(-square, main, now-playing)");
        let PaneNode::Split { fixed, .. } = layout.root() else {
            panic!("a split");
        };
        assert_eq!(*fixed, Some(FixedSide::square(false)));
        assert_eq!(FixedSide::square(false).clamped().pixels(), None);
        // A plain split has no fixed side.
        let PaneNode::Split { fixed, .. } = PaneLayout::parse("row(60, main, queue)")
            .unwrap()
            .root()
            .clone()
        else {
            panic!("a split");
        };
        assert_eq!(fixed, None);
    }

    #[test]
    fn layout_rules_round_trip_and_read_leniently() {
        let entries: Vec<String> = [
            "w<=900: Compact",
            "W < 700 & h>=400 : Tiny",
            "portrait: Tall",
            "landscape:Wide",
            "h<=500px: Short",
            "nonsense: Compact",
            "w<=0: Compact",
            "w<=900",
            "w<=900: ",
            "x<=900: Compact",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let rules = LayoutRules::from_entries(&entries);
        assert_eq!(
            rules.entries(),
            vec![
                "w<=900: Compact",
                "w<700 & h>=400: Tiny",
                "portrait: Tall",
                "landscape: Wide",
                "h<=500: Short",
            ]
        );
        assert_eq!(LayoutRules::from_entries(&rules.entries()), rules);
    }

    #[test]
    fn the_first_rule_that_holds_and_names_a_saved_layout_wins() {
        let saved = saved(&[
            ("Compact", "row(50, main, queue)"),
            ("Tall", "col(50, main, queue)"),
        ]);
        let rules = LayoutRules::from_entries(&[
            "w<=600: Gone".to_string(),
            "w<=900: Compact".to_string(),
            "portrait: Tall".to_string(),
        ]);
        let name = |w: f32, h: f32| rules.first_match(w, h, &saved).map(|s| s.name.as_str());
        // The first rule holds too, but its layout was never saved.
        assert_eq!(name(500.0, 400.0), Some("Compact"));
        assert_eq!(name(900.0, 400.0), Some("Compact"));
        // Past the width: only the portrait rule can hold.
        assert_eq!(name(901.0, 2000.0), Some("Tall"));
        assert_eq!(name(1600.0, 900.0), None);
        // Order decides between two that hold.
        assert_eq!(name(800.0, 1200.0), Some("Compact"));
        assert_eq!(LayoutRules::default().first_match(10.0, 10.0, &saved), None);
    }

    #[test]
    fn the_editors_width_rule_is_one_per_layout_and_the_narrowest_comes_first() {
        let mut rules = LayoutRules::from_entries(&["portrait: Tall".to_string()]);
        rules.set_width_limit("Compact", 900.0);
        rules.set_width_limit("Tiny", 600.4);
        rules.set_width_limit("Mid", 1200.0);
        assert_eq!(
            rules.entries(),
            vec![
                "portrait: Tall",
                "w<=600.4: Tiny",
                "w<=900: Compact",
                "w<=1200: Mid",
            ]
        );
        assert_eq!(rules.width_limit("compact"), Some(900.0));
        assert_eq!(rules.width_limit("Tall"), None);
        // Again for the same layout: its old limit goes.
        rules.set_width_limit("compact", 1500.0);
        assert_eq!(
            rules.entries(),
            vec![
                "portrait: Tall",
                "w<=600.4: Tiny",
                "w<=1200: Mid",
                "w<=1500: compact",
            ]
        );
        assert!(rules.clear_width_limit("Tiny"));
        assert!(!rules.clear_width_limit("Tiny"));
        assert!(!rules.clear_width_limit("Tall"));
        assert!(rules.clear("tall"));
        assert_eq!(rules.entries(), vec!["w<=1200: Mid", "w<=1500: compact"]);
    }

    #[test]
    fn a_written_rule_replaces_the_rule_with_the_same_conditions() {
        let mut rules = LayoutRules::default();
        assert!(rules.put_entry("w<=900 & portrait: Tall"));
        assert!(rules.put_entry("h<=500: Short"));
        assert!(rules.put_entry(" portrait & w<=900 : Other"));
        assert!(rules.put_entry("w <= 900 & portrait: Third"));
        assert!(!rules.put_entry("no rule here"));
        assert_eq!(
            rules.entries(),
            vec![
                "h<=500: Short",
                "portrait & w<=900: Other",
                "w<=900 & portrait: Third",
            ]
        );
    }

    #[test]
    fn saved_layouts_round_trip_as_one_line_each() {
        let mut saved = SavedLayouts::default();
        let console = PaneLayout::parse("row(30, queue, col(60, now-playing, lyrics))").unwrap();
        assert_eq!(
            saved.put("  Console ", console.clone()),
            Ok("Console".to_string())
        );
        assert_eq!(
            saved.put(
                "Wide: one",
                PaneLayout::parse("row(60, main, queue)").unwrap()
            ),
            Ok("Wide one".to_string())
        );
        let entries = saved.entries();
        assert_eq!(
            entries,
            vec![
                "Console: row(30, queue, col(60, now-playing, lyrics))".to_string(),
                "Wide one: row(60, main, queue)".to_string(),
            ]
        );
        assert_eq!(SavedLayouts::from_entries(&entries), saved);
        // Any case finds it; the stored spelling is kept.
        assert_eq!(saved.get("CONSOLE").map(|s| &s.layout), Some(&console));
        // The default layout is saved as its own word.
        saved.put("Plain", PaneLayout::default()).unwrap();
        assert_eq!(saved.entries()[2], "Plain: main");
        assert!(
            SavedLayouts::from_entries(&saved.entries())
                .get("plain")
                .is_some_and(|s| s.layout.is_default())
        );
    }

    #[test]
    fn saving_under_a_taken_name_replaces_that_layout_in_place() {
        let mut saved = SavedLayouts::default();
        saved
            .put("One", PaneLayout::parse("row(50, main, queue)").unwrap())
            .unwrap();
        saved
            .put(
                "Two",
                PaneLayout::parse("row(50, main, now-playing)").unwrap(),
            )
            .unwrap();
        let again = PaneLayout::parse("row(50, main, lyrics)").unwrap();
        assert_eq!(saved.put("one", again.clone()), Ok("One".to_string()));
        assert_eq!(saved.len(), 2);
        assert_eq!(saved.iter().next().map(|s| &s.layout), Some(&again));
        assert!(saved.remove("TWO"));
        assert!(!saved.remove("Two"));
        assert_eq!(saved.len(), 1);
    }

    #[test]
    fn a_saved_layout_is_found_in_the_line_it_is_read_from() {
        let entries = [
            "Tall: col(50, queue",
            "TALL : col( 50, queue, main )",
            "tall: queue",
            "edit: main",
            "Plain: main",
        ]
        .map(ToString::to_string);
        let saved = SavedLayouts::from_entries(&entries);
        assert_eq!(saved.len(), 2);
        for (name, at) in [("tall", Some(1)), (" Tall ", Some(1)), ("plain", Some(4))] {
            assert_eq!(SavedLayouts::entry_of(&entries, name), at, "{name}");
            let read = at.and_then(|at| SavedLayouts::read(&entries[at]));
            assert_eq!(saved.get(name), read.as_ref(), "{name}");
        }
        for gone in ["edit", "gone", ""] {
            assert_eq!(SavedLayouts::entry_of(&entries, gone), None);
        }
    }

    #[test]
    fn a_view_pane_takes_the_main_role_and_gives_it_back() {
        for spec in [
            "col(95.2, queue, now-playing-card, line)",
            "row(30, queue, under(albums, player-bar))",
            "over(row(-320px, albums, tabs(lyrics, queue)), nav)",
        ] {
            let layout = PaneLayout::parse(spec).unwrap();
            for view in layout.leaves() {
                let Some(adopted) = layout.adopting(view) else {
                    continue;
                };
                assert!(layout.adopted_as(&adopted), "{spec}");
                assert_eq!(adopted.with_main_as(view), Some(layout.clone()), "{spec}");
                assert_eq!(adopted.adopting(view), None, "it has a main pane");
            }
        }
        let behind = PaneLayout::parse("row(50, albums, tabs(queue, lyrics))").unwrap();
        assert_eq!(behind.adopting(PanelKind::View(PaneView::Queue)), None);
        assert_eq!(behind.adopting(PanelKind::Lyrics), None);
    }

    /// A save changes the lines it is about and no other: what was typed stays
    /// as it was typed, also a line that can't be read.
    #[test]
    fn a_save_leaves_the_other_lines_as_typed() {
        let typed: Vec<String> = [
            "Desk :  row( 50 , main, queue )",
            "narrow: col(80, queue",
            "no layout at all",
            "Wide: row(60, main, queue)",
            "wide: main",
        ]
        .map(String::from)
        .to_vec();
        let mut saved = SavedLayouts::from_entries(&typed);
        assert_eq!(saved.entries_over(&typed), typed, "read, not changed");
        assert!(SavedLayouts::error_of(&typed, "Narrow").is_some());
        assert_eq!(SavedLayouts::error_of(&typed, "desk"), None);
        assert_eq!(SavedLayouts::error_of(&typed, "gone"), None);

        let layout = |spec| PaneLayout::parse(spec).expect("a spec");
        saved.put("wide", layout("main")).expect("a name");
        saved.put("new", layout("queue")).expect("a name");
        saved.remove("desk");
        let lines = saved.entries_over(&typed);
        assert_eq!(lines[..2], typed[1..3]);
        // The second line of a name is not read, and no save's to drop.
        assert_eq!(lines[2..], ["Wide: main", "wide: main", "new: queue"]);

        saved.put("narrow", layout("queue")).expect("a name");
        assert_eq!(saved.entries_over(&typed)[0], "narrow: queue");
        assert_eq!(saved.entries_over(&typed).len(), 5);
        // A layout deleted goes with every line of its name.
        saved.remove("wide");
        let lines = saved.entries_over(&typed);
        assert_eq!(lines, ["narrow: queue", "no layout at all", "new: queue"]);

        // Lines past the most that are read stay too.
        let many: Vec<String> = (0..MAX_SAVED_LAYOUTS + 3)
            .map(|n| format!("l{n}:  main"))
            .collect();
        let mut saved = SavedLayouts::from_entries(&many);
        assert_eq!(saved.entries_over(&many), many);
        saved.remove("l3");
        assert_eq!(saved.entries_over(&many).len(), many.len() - 1);
    }

    /// The same for the size rules, whose order says which one wins.
    #[test]
    fn a_changed_rule_leaves_the_other_lines_as_typed() {
        let typed: Vec<String> = [
            "w <= 788 : narrow",
            "w<=900 middle",
            "h<600 & landscape: low",
        ]
        .map(String::from)
        .to_vec();
        let mut rules = LayoutRules::from_entries(&typed);
        assert_eq!(rules.entries_over(&typed), typed);
        rules.set_width_limit("tiny", 400.0);
        assert_eq!(
            rules.entries_over(&typed),
            ["w<=400: tiny", &typed[1], &typed[0], &typed[2]]
        );
        rules.clear("narrow");
        rules.clear("tiny");
        assert_eq!(rules.entries_over(&typed), [&*typed[2], &*typed[1]]);

        let many: Vec<String> = (0..MAX_LAYOUT_RULES + 3)
            .map(|n| format!("w <= {} : low", 300 + n / 2))
            .collect();
        let rules = LayoutRules::from_entries(&many);
        assert_eq!(rules.entries_over(&many), many);
    }

    #[test]
    fn a_saved_layouts_name_is_cleaned_and_some_names_are_refused() {
        assert_eq!(
            SavedLayouts::clean_name("  My   desk (wide), v2 "),
            Ok("My desk wide v2".to_string())
        );
        assert_eq!(SavedLayouts::clean_name("   "), Err(SavedNameError::Empty));
        assert_eq!(SavedLayouts::clean_name(":()"), Err(SavedNameError::Empty));
        for taken in [
            "classic", "Stage", "BLANK", "edit", "Show", "save", "delete", "list", "rule",
            "save me", "Rule one",
        ] {
            assert_eq!(
                SavedLayouts::clean_name(taken),
                Err(SavedNameError::Reserved),
                "{taken}"
            );
        }
        let long = "x".repeat(80);
        assert_eq!(
            SavedLayouts::clean_name(&long).map(|name| name.chars().count()),
            Ok(SAVED_LAYOUT_NAME_MAX)
        );
    }

    #[test]
    fn a_hand_written_saved_list_keeps_what_it_can_read() {
        let entries: Vec<String> = [
            "Good: row(50, main, queue)",
            "no separator here",
            "Broken: row(50, main",
            ": row(50, main, queue)",
            "list: row(50, main, queue)",
            "good: row(50, main, now-playing)",
            "Other:row(50,main,lyrics)",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let saved = SavedLayouts::from_entries(&entries);
        let names: Vec<_> = saved.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["Good", "Other"]);
        assert_eq!(
            saved.get("good").map(|s| s.layout.to_spec()),
            Some("row(50, main, queue)".to_string())
        );
    }

    /// A layout saved before a built-in one took its name is still there, can
    /// be saved over and deleted; only a new one is refused the name.
    #[test]
    fn a_saved_layout_outlives_a_built_in_one_of_its_name() {
        let entries = vec!["Gallery: row(50, main, queue)".to_string()];
        let mut saved = SavedLayouts::from_entries(&entries);
        assert_eq!(saved.entries(), entries);
        let again = PaneLayout::parse("row(40, main, queue)").unwrap();
        assert_eq!(saved.put("gallery", again.clone()), Ok("Gallery".into()));
        assert_eq!(saved.get("gallery").map(|s| &s.layout), Some(&again));
        assert!(saved.remove("gallery"));
        assert_eq!(saved.put("Gallery", again), Err(SavedNameError::Reserved));
    }

    #[test]
    fn the_saved_list_holds_a_bounded_number_of_layouts() {
        let mut saved = SavedLayouts::default();
        for i in 0..MAX_SAVED_LAYOUTS {
            saved.put(&format!("L{i}"), PaneLayout::default()).unwrap();
        }
        assert_eq!(
            saved.put("One more", PaneLayout::default()),
            Err(SavedNameError::Full)
        );
        // A name already in the list is still replaced.
        assert!(
            saved
                .put("l3", PaneLayout::parse("row(50, main, queue)").unwrap())
                .is_ok()
        );
        let mut entries = saved.entries();
        entries.push("Extra: row(50, main, queue)".to_string());
        assert_eq!(
            SavedLayouts::from_entries(&entries).len(),
            MAX_SAVED_LAYOUTS
        );
    }

    #[test]
    fn a_main_pane_that_was_a_view_pane_gets_its_view_back() {
        let saved = PaneLayout::parse("col(10, navigation, under(queue, player-bar))").unwrap();
        let shown = PaneLayout::parse("col(10, navigation, under(main, player-bar))").unwrap();
        assert!(saved.adopted_as(&shown));
        let queue = PanelKind::View(PaneView::Queue);
        assert_eq!(shown.with_main_as(queue), Some(saved.clone()));
        // An edit made since rides along.
        let edited =
            PaneLayout::parse("col(30, navigation, under(main, player-bar), line)").unwrap();
        assert_eq!(
            edited.with_main_as(queue).unwrap().to_spec(),
            "col(30, navigation, under(queue, player-bar), line)"
        );
        // No main pane to turn back, a view the layout holds, no view at all.
        assert_eq!(saved.with_main_as(queue), None);
        let both = PaneLayout::parse("row(50, main, queue)").unwrap();
        assert_eq!(both.with_main_as(queue), None);
        assert_eq!(shown.with_main_as(PanelKind::NowPlaying), None);
    }

    #[test]
    fn the_navigation_panel_is_a_panel_and_not_the_docked_bar() {
        let layout =
            PaneLayout::parse("row(20, navigation, col(50, now-playing, lyrics))").unwrap();
        assert_eq!(
            layout.to_spec(),
            "row(20, navigation, col(50, now-playing, lyrics))"
        );
        assert!(layout.contains(PanelKind::Navigation));
        assert_eq!(layout.chrome(), ChromeDocks::default());
        // Once per layout, like every named panel; a tab like any other.
        assert_eq!(
            PaneLayout::parse("row(50, navigation, navigation)")
                .unwrap()
                .to_spec(),
            "row(50, navigation, empty)"
        );
        assert_eq!(
            PaneLayout::parse("row(50, main, tabs(navigation, lyrics))")
                .unwrap()
                .to_spec(),
            "row(50, main, tabs(navigation, lyrics))"
        );
        // The docked bar keeps its own word.
        let docked = PaneLayout::parse("row(50, over(main, nav), navigation)").unwrap();
        assert_eq!(
            docked.chrome().nav,
            ChromeDock::Pane(PanelKind::Main, ChromeEdge::Top)
        );
        assert!(docked.contains(PanelKind::Navigation));
    }

    #[test]
    fn the_blank_layout_is_one_empty_pane() {
        let blank = PaneLayout::from_preset_or_spec("blank").unwrap();
        assert_eq!(blank.leaves(), vec![PanelKind::Empty]);
        assert!(!blank.has_main());
        // Not the default: it is saved, and read back as itself.
        assert!(!blank.is_default());
        assert_eq!(blank.to_setting(), "empty");
        assert_eq!(PaneLayout::parse("empty").unwrap(), blank);
        // The main view goes into it like any other panel.
        assert_eq!(blank.can_place(PanelKind::Main, PanelKind::Empty), Ok(()));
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
    fn a_layout_without_a_main_pane_stays_without_one() {
        for spec in [
            "row(50, queue, empty)",
            "row(50, queue, albums)",
            "queue",
            "col(50, now-playing, lyrics)",
        ] {
            let layout = PaneLayout::parse(spec).unwrap();
            assert_eq!(layout.to_spec(), spec);
            assert!(!layout.has_main(), "{spec}");
        }
        assert!(PaneLayout::default().has_main());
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
            "row(1, main, queue)"
        );
        assert_eq!(
            PaneLayout::parse("row(100, main, queue)")
                .unwrap()
                .to_spec(),
            "row(99, main, queue)"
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
        let spec = "row(60, main, col(50, now-playing, over(under(queue, player-bar), nav)))";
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
            "row(60, main, col(50, now-playing, under(over(queue, nav), player-bar)))"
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
            "row(50, main, left(col(50, now-playing, queue), side-nav))",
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
        assert_eq!(
            stage.panes_spec(),
            PaneLayout::preset("stage").unwrap().spec
        );
        // No queue pane in this one: the player bar goes back, the nav stays.
        let side = PaneLayout::from_preset_or_spec("now-playing-side")
            .unwrap()
            .with_chrome(docks);
        assert_eq!(side.chrome().player_bar, ChromeDock::Default);
        assert_eq!(side.chrome().nav, ChromeDock::Window(ChromeEdge::Bottom));
    }

    /// Gallery from the editor is the layout a new install starts with, bars
    /// included, also after Classic (which has no list pane to hold the
    /// navigation, so it goes home). A navigation docked elsewhere stays.
    #[test]
    fn gallery_is_the_layout_a_new_install_starts_with() {
        let shipped = PaneLayout::parse(SHIPPED_LAYOUT).unwrap();
        assert_eq!(shipped.to_spec(), SHIPPED_LAYOUT);
        let gallery = PaneLayout::preset("gallery").unwrap();
        assert_eq!(gallery.layout(ChromeDocks::default()).unwrap(), shipped);

        let classic = PaneLayout::preset("classic").unwrap();
        let classic = classic.layout(shipped.chrome()).unwrap();
        assert!(classic.is_default());
        assert_eq!(gallery.layout(classic.chrome()).unwrap(), shipped);

        let docks = ChromeDocks {
            nav: ChromeDock::Window(ChromeEdge::Bottom),
            ..ChromeDocks::default()
        };
        assert_eq!(gallery.layout(docks).unwrap().chrome(), docks);

        // Left for another layout, it takes its navigation along; one the
        // user docked on the list of a layout of their own stays.
        let side = PaneLayout::preset("queue-side").unwrap();
        assert_eq!(
            side.in_place_of(&shipped).unwrap().to_spec(),
            "row(66, main, queue)"
        );
        // Also once its divider was dragged or a pane was added to it.
        for changed in [
            "row(-square, col(-260px, over(main, nav), now-playing-card), browsing-art, line)",
            "row(70, row(-square, col(-24px, over(main, nav), now-playing-card), browsing-art), queue)",
            // And with the player picked as a bar.
            "row(-square, col(-72px, over(main, nav), player-bar, line), browsing-art, line)",
        ] {
            let shown = PaneLayout::parse(changed).unwrap();
            assert_eq!(
                side.in_place_of(&shown).unwrap().to_spec(),
                "row(66, main, queue)",
                "{changed}"
            );
        }
        let own = PaneLayout::parse("row(50, over(main, nav), queue)").unwrap();
        assert_eq!(side.in_place_of(&own).unwrap().chrome(), own.chrome());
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
            PaneLayout::parse("row(50, main, over(col(50, now-playing, queue), nav))"),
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
    fn panels_share_a_pane_as_tabs() {
        let spec = "row(60, main, tabs(lyrics, *now-playing, visualizer, albums))";
        let layout = PaneLayout::parse(spec).unwrap();
        assert_eq!(layout.to_spec(), spec);
        assert_eq!(PaneLayout::parse(&layout.to_spec()).unwrap(), layout);
        // Every tab is in the layout, shown or not.
        let albums = PanelKind::View(PaneView::Albums);
        assert!(layout.contains(albums));
        assert!(layout.contains(PanelKind::Lyrics));
        assert_eq!(
            layout.can_place(PanelKind::NowPlaying, PanelKind::Empty),
            Err(PlaceError::AlreadyShown)
        );
        let PaneNode::Split { b, .. } = layout.root() else {
            panic!("a split");
        };
        assert_eq!(b.shown(), Some(PanelKind::NowPlaying));

        // The first tab is the one shown unless another is starred.
        let layout = PaneLayout::parse("row(60, main, tabs(lyrics, now-playing))").unwrap();
        let PaneNode::Split { b, .. } = layout.root() else {
            panic!("a split");
        };
        assert_eq!(b.shown(), Some(PanelKind::Lyrics));
        assert_eq!(layout.to_spec(), "row(60, main, tabs(lyrics, now-playing))");
    }

    #[test]
    fn a_stack_of_tabs_is_kept_within_the_invariants() {
        // The main view and empty panes are never tabs; a panel shows once;
        // one tab left is a plain pane, none an empty one.
        for (spec, settled) in [
            (
                "row(50, main, tabs(main, lyrics, now-playing))",
                "row(50, main, tabs(lyrics, now-playing))",
            ),
            (
                "row(50, main, tabs(empty, lyrics, empty))",
                "row(50, main, lyrics)",
            ),
            (
                "row(50, main, tabs(lyrics, lyrics))",
                "row(50, main, lyrics)",
            ),
            ("row(50, main, tabs(main, empty))", "row(50, main, empty)"),
            (
                "row(50, queue, row(50, main, tabs(lyrics, queue, *now-playing)))",
                "row(50, queue, row(50, main, tabs(lyrics, *now-playing)))",
            ),
            // No main pane named: the stack fills the window as written.
            ("tabs(lyrics, now-playing)", "tabs(lyrics, now-playing)"),
        ] {
            assert_eq!(
                PaneLayout::parse(spec).unwrap().to_spec(),
                settled,
                "{spec}"
            );
        }
        // The shown tab stays the shown one when a tab before it goes.
        let layout = PaneLayout::parse("row(50, main, tabs(main, lyrics, *now-playing))").unwrap();
        assert_eq!(
            layout.to_spec(),
            "row(50, main, tabs(lyrics, *now-playing))"
        );
        for bad in [
            "row(50, main, tabs())",
            "row(50, main, tabs(lyrics,))",
            "tabs(row(50, a, b))",
        ] {
            assert!(PaneLayout::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_bar_docks_on_a_stack_of_tabs_under_its_first_tab() {
        let spec = "row(60, main, right(under(tabs(lyrics, *now-playing), player-bar), side-nav))";
        let layout = PaneLayout::parse(spec).unwrap();
        assert_eq!(
            layout.chrome().player_bar,
            ChromeDock::Pane(PanelKind::Lyrics, ChromeEdge::Bottom)
        );
        assert_eq!(
            layout.chrome().side_nav,
            SideDock::Pane(PanelKind::Lyrics, SideEdge::Right)
        );
        assert_eq!(layout.to_spec(), spec);
        // Dropped on whichever tab was up: the same dock.
        let docks = ChromeDocks {
            player_bar: ChromeDock::Pane(PanelKind::NowPlaying, ChromeEdge::Bottom),
            side_nav: SideDock::Pane(PanelKind::NowPlaying, SideEdge::Right),
            ..ChromeDocks::default()
        };
        assert_eq!(layout.clone().with_chrome(docks), layout);
    }

    #[test]
    fn the_track_info_panel_is_a_panel_like_the_other_layers() {
        let spec = "row(60, main, col(30, track-info, now-playing))";
        let layout = PaneLayout::parse(spec).unwrap();
        assert!(layout.contains(PanelKind::TrackInfo));
        assert_eq!(layout.to_spec(), spec);
        assert_eq!(
            PaneLayout::parse("row(60, main, metadata)")
                .unwrap()
                .to_spec(),
            "row(60, main, track-info)"
        );
        // One of it, like every named panel.
        assert_eq!(
            layout.can_place(PanelKind::TrackInfo, PanelKind::Empty),
            Err(PlaceError::AlreadyShown)
        );
    }

    /// The Now Playing card is the player bar in another shape: a layout
    /// holds one of the two, each can take the other's pane, and the bar's
    /// dock goes with either.
    #[test]
    fn a_layout_holds_the_player_bar_in_one_shape() {
        let layout = PaneLayout::parse("row(60, main, now-playing-card)").unwrap();
        assert!(layout.contains(PanelKind::NowPlayingCard));
        assert_eq!(layout.to_spec(), "row(60, main, now-playing-card)");
        assert_eq!(
            layout.can_place(PanelKind::PlayerBar, PanelKind::Empty),
            Err(PlaceError::PlayerBarShown)
        );
        assert_eq!(
            layout.can_place(PanelKind::PlayerBar, PanelKind::NowPlayingCard),
            Ok(())
        );
        assert_eq!(
            layout.with_player_bar_split(PanelKind::PlayerBar, SplitAxis::Row, 56.0, 4.0),
            layout,
            "the bar has a pane already"
        );
        let both = PaneLayout::parse("row(60, player-bar, col(50, card, main))")
            .unwrap()
            .sanitized();
        assert!(both.contains(PanelKind::PlayerBar));
        assert!(!both.contains(PanelKind::NowPlayingCard), "{both:?}");
        let docked = PaneLayout::parse("over(row(60, main, card), player-bar)")
            .unwrap()
            .sanitized();
        assert_eq!(docked.chrome().player_bar, ChromeDock::Default);
    }

    #[test]
    fn the_player_bar_can_be_a_panes_panel() {
        // Beside Track Info, along the bottom.
        let spec = "col(80, row(60, main, queue), row(30, track-info, player-bar))";
        let layout = PaneLayout::parse(spec).unwrap();
        assert!(layout.contains(PanelKind::PlayerBar));
        assert_eq!(layout.to_spec(), spec);
        // As a panel it is the player bar: a dock for it is dropped.
        let both =
            PaneLayout::parse("over(col(80, main, row(30, track-info, player-bar)), player-bar)")
                .unwrap();
        assert_eq!(both.chrome().player_bar, ChromeDock::Default);
        assert_eq!(
            both.to_spec(),
            "col(80, main, row(30, track-info, player-bar))"
        );
        // The dock syntax still reads the same word as the bar to dock.
        let docked = PaneLayout::parse("row(60, main, under(queue, player-bar))").unwrap();
        assert!(!docked.contains(PanelKind::PlayerBar));
        assert_eq!(
            docked.chrome().player_bar,
            ChromeDock::Pane(PanelKind::View(PaneView::Queue), ChromeEdge::Bottom)
        );
    }

    #[test]
    fn the_seek_bar_panel_is_a_panel_of_its_own() {
        let spec = "col(90, row(60, main, queue), seek-bar)";
        let layout = PaneLayout::parse(spec).unwrap();
        assert!(layout.contains(PanelKind::SeekBar));
        assert_eq!(layout.to_spec(), spec);
        assert_eq!(
            PaneLayout::parse("col(90, main, seekbar)")
                .unwrap()
                .to_spec(),
            "col(90, main, seek-bar)"
        );
        // Beside the player bar's own panel, and one of it like every named
        // panel.
        let both = PaneLayout::parse("col(80, main, row(50, player-bar, seek-bar))").unwrap();
        assert!(both.contains(PanelKind::PlayerBar));
        assert!(both.contains(PanelKind::SeekBar));
        assert_eq!(
            layout.can_place(PanelKind::SeekBar, PanelKind::Empty),
            Err(PlaceError::AlreadyShown)
        );
    }

    #[test]
    fn the_metadata_strip_panel_is_a_panel_of_its_own() {
        let spec = "col(90, row(60, main, queue), metadata-strip)";
        let layout = PaneLayout::parse(spec).unwrap();
        assert!(layout.contains(PanelKind::MetadataStrip));
        assert_eq!(layout.to_spec(), spec);
        assert_eq!(
            PaneLayout::parse("col(90, main, strip)").unwrap().to_spec(),
            "col(90, main, metadata-strip)"
        );
        // Not Track Info under another name: the two sit side by side.
        let both = PaneLayout::parse("col(80, main, row(50, track-info, metadata-strip))").unwrap();
        assert!(both.contains(PanelKind::TrackInfo));
        assert!(both.contains(PanelKind::MetadataStrip));
        // One of it, like every named panel.
        assert_eq!(
            layout.can_place(PanelKind::MetadataStrip, PanelKind::Empty),
            Err(PlaceError::AlreadyShown)
        );
    }

    #[test]
    fn the_now_playing_layers_each_take_one_pane() {
        let layout = PaneLayout::parse(
            "row(50, main, col(30, now-playing, col(50, lyrics, col(50, visualizer, now-playing))))",
        )
        .unwrap();
        // A second Now Playing is emptied like a second copy of any panel.
        assert_eq!(
            layout.to_spec(),
            "row(50, main, col(30, now-playing, col(50, lyrics, col(50, visualizer, empty))))"
        );
        assert_eq!(
            layout.can_place(PanelKind::Lyrics, PanelKind::Empty),
            Err(PlaceError::AlreadyShown)
        );
        // Now Playing sits beside its own layers' panels (it then shows what
        // they leave it: the cover).
        let beside = PaneLayout::parse("row(50, main, col(30, lyrics, visualizer))").unwrap();
        assert_eq!(
            beside.can_place(PanelKind::NowPlaying, PanelKind::Lyrics),
            Ok(())
        );
    }

    /// `cover` named the Cover panel (the cover alone) from v0.34.0 through
    /// v0.35.0. It folded into Now Playing, and the key stays an alias so a
    /// layout saved then (a saved or named layout, a size rule, a `nokkvi
    /// layout` spec) still loads. It was the cover alone, so it is written
    /// back as `now-playing:cover`: Now Playing drawing neither layer.
    #[test]
    fn the_old_cover_key_reads_as_now_playing() {
        assert_eq!(PanelKind::from_key("cover"), Some(PanelKind::NowPlaying));
        assert_eq!(PanelKind::from_key("COVER"), Some(PanelKind::NowPlaying));
        let stage = PaneLayout::parse(
            "col(72, row(22, col(42, cover, queue), row(64, main, lyrics)), visualizer)",
        )
        .unwrap();
        assert_eq!(
            stage.to_spec(),
            "col(72, row(22, col(42, now-playing:cover, queue), row(64, main, lyrics)), visualizer)"
        );
        let alone = PaneLayout::parse("row(-square, main, cover)").unwrap();
        assert_eq!(alone.to_spec(), "row(-square, main, now-playing:cover)");
        for layer in PlayingLayer::ALL {
            assert!(!alone.layers().shows(PanelKind::NowPlaying, layer));
        }
        // An option written after `cover` is the panel's own.
        assert_eq!(
            PaneLayout::parse("row(50, main, cover:lyrics)")
                .unwrap()
                .to_spec(),
            "row(50, main, now-playing:lyrics)"
        );
    }

    /// A layout saved with both a `cover` and a `now-playing` pane now holds
    /// Now Playing twice. The first in tree order (a split's first side
    /// before its second, a stack's tabs left to right) keeps it, whichever
    /// key it was written with; the other pane is emptied (it draws the
    /// picker), and a second copy in a stack of tabs is dropped from it.
    #[test]
    fn a_layout_with_both_cover_and_now_playing_keeps_the_first() {
        // Two leaves: the second becomes an empty pane, either way round.
        assert_eq!(
            PaneLayout::parse("row(50, main, col(50, cover, now-playing))")
                .unwrap()
                .to_spec(),
            "row(50, main, col(50, now-playing:cover, empty))"
        );
        assert_eq!(
            PaneLayout::parse("row(50, main, col(50, now-playing, cover))")
                .unwrap()
                .to_spec(),
            "row(50, main, col(50, now-playing, empty))"
        );
        // A leaf before a stack: the stack loses its copy.
        assert_eq!(
            PaneLayout::parse("row(50, cover, row(50, main, tabs(lyrics, *now-playing, queue)))")
                .unwrap()
                .to_spec(),
            "row(50, now-playing:cover, row(50, main, tabs(lyrics, queue)))"
        );
        // Both in one stack: the first tab keeps it, and a stack left with
        // one tab is a plain pane.
        assert_eq!(
            PaneLayout::parse("row(50, main, tabs(cover, now-playing))")
                .unwrap()
                .to_spec(),
            "row(50, main, now-playing:cover)"
        );
        // A stack before a leaf: the leaf is emptied.
        assert_eq!(
            PaneLayout::parse("row(50, tabs(lyrics, cover), row(50, main, now-playing))")
                .unwrap()
                .to_spec(),
            "row(50, tabs(lyrics, now-playing:cover), row(50, main, empty))"
        );
    }

    /// A cover panel names what it draws over its cover after a colon, and
    /// a spec writes it back that way; drawing both layers writes nothing.
    #[test]
    fn a_cover_panel_names_the_layers_it_draws() {
        for (spec, lyrics, visualizer) in [
            ("row(50, main, now-playing:cover)", false, false),
            ("row(50, main, now-playing:lyrics)", true, false),
            ("row(50, main, now-playing:visualizer)", false, true),
            ("row(50, main, now-playing)", true, true),
        ] {
            let layout = PaneLayout::parse(spec).unwrap();
            assert_eq!(layout.to_spec(), spec);
            let layers = layout.layers();
            assert_eq!(
                layers.shows(PanelKind::NowPlaying, PlayingLayer::Lyrics),
                lyrics,
                "{spec}"
            );
            assert_eq!(
                layers.shows(PanelKind::NowPlaying, PlayingLayer::Visualizer),
                visualizer,
                "{spec}"
            );
            // The other cover panel keeps both.
            assert!(layers.shows(PanelKind::Artwork, PlayingLayer::Lyrics));
        }
        // Read loosely, written one way.
        for (spec, written) in [
            (
                "row(50, main, now-playing : cover)",
                "row(50, main, now-playing:cover)",
            ),
            (
                "row(50, main, tabs(queue, *now-playing :lyrics))",
                "row(50, main, tabs(queue, *now-playing:lyrics))",
            ),
            (
                "row(50, main, Now_Playing:BOTH)",
                "row(50, main, now-playing)",
            ),
            (
                "row(50, main, now-playing:none)",
                "row(50, main, now-playing:cover)",
            ),
            (
                "row(50, main, artwork:viz)",
                "row(50, main, browsing-art:visualizer)",
            ),
        ] {
            assert_eq!(PaneLayout::parse(spec).unwrap().to_spec(), written);
        }
        // In a stack of tabs and under a docked bar.
        for spec in [
            "row(50, main, tabs(queue, *browsing-art:lyrics))",
            "row(50, main, under(now-playing:cover, player-bar))",
            "row(50, main, col(50, browsing-art:cover, now-playing:visualizer))",
        ] {
            assert_eq!(PaneLayout::parse(spec).unwrap().to_spec(), spec);
        }
        // The panes alone, as a built-in layout is compared, leave it out.
        assert_eq!(
            PaneLayout::parse("row(50, main, now-playing:cover)")
                .unwrap()
                .panes_spec(),
            "row(50, main, now-playing)"
        );
    }

    /// Only a panel that shows the playing cover takes an option, and only
    /// one of the words that name its layers.
    #[test]
    fn a_layer_option_is_refused_where_it_means_nothing() {
        for spec in [
            "row(50, main, queue:cover)",
            "row(50, main, lyrics:visualizer)",
            "row(50, main, now-playing:artwork)",
            "row(50, main, now-playing:)",
            "row(50, main, tabs(queue, now-playing:x))",
        ] {
            assert!(
                matches!(PaneLayout::parse(spec), Err(PaneLayoutError::Syntax { .. })),
                "{spec}"
            );
        }
        // The error points at the option, past any space before it.
        let spec = "row(50, main, now-playing: bogus)";
        assert_eq!(
            PaneLayout::parse(spec),
            Err(PaneLayoutError::Syntax {
                at: spec.find("bogus").unwrap(),
                expected: "cover, lyrics or visualizer",
            })
        );
    }

    /// A second copy of a cover panel is emptied, and what it named goes
    /// with it: the first copy's layers stand.
    #[test]
    fn a_second_copy_takes_no_layers_of_its_own() {
        assert_eq!(
            PaneLayout::parse("row(50, now-playing, row(50, main, now-playing:cover))")
                .unwrap()
                .to_spec(),
            "row(50, now-playing, row(50, main, empty))"
        );
        assert_eq!(
            PaneLayout::parse("row(50, main, tabs(now-playing:lyrics, cover))")
                .unwrap()
                .to_spec(),
            "row(50, main, now-playing:lyrics)"
        );
    }

    /// A cover panel the layout no longer holds draws both layers when it
    /// comes back, and the layout's other changes keep the layers of the
    /// ones it still holds.
    #[test]
    fn layers_follow_the_panels_the_layout_holds() {
        let mut layers = PanelLayers::default();
        layers.set(PanelKind::NowPlaying, PlayingLayer::Lyrics, false);
        layers.set(PanelKind::Artwork, PlayingLayer::Visualizer, false);
        // Only Browsing Art is in this one.
        let layout = PaneLayout::parse("row(50, main, browsing-art)")
            .unwrap()
            .with_layers(layers);
        assert!(
            layout
                .layers()
                .shows(PanelKind::NowPlaying, PlayingLayer::Lyrics)
        );
        assert!(
            !layout
                .layers()
                .shows(PanelKind::Artwork, PlayingLayer::Visualizer)
        );
        assert_eq!(layout.to_spec(), "row(50, main, browsing-art:lyrics)");
        // A view pane taking the main role and back keeps them.
        let pinned = PaneLayout::parse("row(50, queue, now-playing:cover)").unwrap();
        let adopted = pinned.with_main_as(PanelKind::View(PaneView::Albums));
        assert!(adopted.is_none(), "no main pane to turn back");
        let with_main = PaneLayout::parse("row(50, main, now-playing:cover)").unwrap();
        let turned = with_main
            .with_main_as(PanelKind::View(PaneView::Queue))
            .unwrap();
        assert_eq!(turned.to_spec(), "row(50, queue, now-playing:cover)");
        assert!(turned.adopted_as(&with_main));
        // The player bar split off its dock keeps them too.
        let split =
            with_main.with_player_bar_split(PanelKind::PlayerBar, SplitAxis::Row, 72.0, 4.0);
        assert!(split.to_spec().contains("now-playing:cover"));
        // Setting a panel that takes no layers changes nothing.
        let mut layers = PanelLayers::default();
        layers.set(PanelKind::Lyrics, PlayingLayer::Visualizer, false);
        assert!(layers.is_default());
        assert!(layers.shows(PanelKind::Lyrics, PlayingLayer::Visualizer));
    }

    /// The Browsing Art pane is a panel like the rest: one of it, in the
    /// spec under its own name, beside Now Playing where the user wants
    /// both.
    #[test]
    fn the_browsing_art_pane_takes_one_pane_beside_now_playing() {
        let layout = PaneLayout::parse(
            "row(40, col(50, browsing-art, now-playing), row(50, main, browsing-art))",
        )
        .unwrap();
        assert_eq!(
            layout.to_spec(),
            "row(40, col(50, browsing-art, now-playing), row(50, main, empty))"
        );
        assert!(layout.contains(PanelKind::Artwork));
        assert_eq!(
            layout.can_place(PanelKind::Artwork, PanelKind::Empty),
            Err(PlaceError::AlreadyShown)
        );
        // A tab like any other panel.
        let tabbed = PaneLayout::parse("row(40, tabs(lyrics, *browsing-art), main)").unwrap();
        assert_eq!(
            tabbed.to_spec(),
            "row(40, tabs(lyrics, *browsing-art), main)"
        );
    }

    /// The pane was `artwork` through v0.35.0: layouts saved then (and
    /// named layouts, size rules, `nokkvi layout` specs) keep loading, and
    /// are written back under the new name.
    #[test]
    fn the_old_artwork_keys_read_as_browsing_art() {
        for key in ["artwork", "art", "view-artwork", "Artwork", "browsing_art"] {
            assert_eq!(PanelKind::from_key(key), Some(PanelKind::Artwork), "{key}");
        }
        assert_eq!(PanelKind::Artwork.key(), "browsing-art");
        assert_eq!(PanelKind::Artwork.label(), "Browsing Art");
        let old = PaneLayout::parse("row(40, tabs(lyrics, *artwork), col(50, main, art))").unwrap();
        assert_eq!(
            old.to_spec(),
            "row(40, tabs(lyrics, *browsing-art), col(50, main, empty))"
        );
    }

    /// A bar docked on a pane the duplicate rule empties goes back to where
    /// it always was, as a bar docked on any panel the layout loses does. It
    /// never jumps to the pane that kept the panel: `cover` and `now-playing`
    /// name one panel now, so a bar under an old Cover pane would otherwise
    /// land under Now Playing.
    #[test]
    fn a_bar_docked_on_an_emptied_duplicate_goes_home() {
        for (spec, kept) in [
            (
                "row(50, now-playing, under(cover, player-bar))",
                "row(50, now-playing, empty)",
            ),
            (
                "row(50, main, col(50, now-playing, over(cover, nav)))",
                "row(50, main, col(50, now-playing, empty))",
            ),
            // The other alias pair, and a panel written twice under one key.
            (
                "row(50, browsing-art, under(artwork, player-bar))",
                "row(50, browsing-art, empty)",
            ),
            (
                "row(50, main, col(50, queue, under(queue, player-bar)))",
                "row(50, main, col(50, queue, empty))",
            ),
            (
                "row(50, main, col(50, lyrics, right(lyrics, side-nav)))",
                "row(50, main, col(50, lyrics, empty))",
            ),
        ] {
            let layout = PaneLayout::parse(spec).unwrap();
            assert_eq!(layout.to_spec(), kept, "{spec}");
            assert!(layout.chrome().is_default(), "{spec}");
        }
        // A bar on the copy that is kept stays on it.
        let kept = PaneLayout::parse("row(50, under(cover, player-bar), now-playing)").unwrap();
        assert_eq!(
            kept.to_spec(),
            "row(50, under(now-playing:cover, player-bar), empty)"
        );
        // A stack that loses its copy keeps its other tabs, and the bar
        // stays on the stack.
        let stack =
            PaneLayout::parse("row(50, now-playing, under(tabs(*cover, queue), player-bar))")
                .unwrap();
        assert_eq!(
            stack.to_spec(),
            "row(50, now-playing, under(queue, player-bar))"
        );
        let stack = PaneLayout::parse(
            "row(50, now-playing, row(50, main, over(tabs(*cover, queue, lyrics), nav)))",
        )
        .unwrap();
        assert_eq!(
            stack.to_spec(),
            "row(50, now-playing, row(50, main, over(tabs(queue, lyrics), nav)))"
        );
        // A main view written into a stack leaves it, so it is no first copy:
        // the bar on the real main pane stays there.
        let main_tab =
            PaneLayout::parse("row(50, tabs(main, queue), under(main, player-bar))").unwrap();
        assert_eq!(
            main_tab.to_spec(),
            "row(50, queue, under(main, player-bar))"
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
        // The main view is a panel like the others: its pane takes another,
        // and it goes into a pane of a layout that has none.
        assert_eq!(layout.can_place(albums, PanelKind::Main), Ok(()));
        assert_eq!(layout.can_place(PanelKind::Empty, PanelKind::Main), Ok(()));
        assert_eq!(
            layout.can_place(PanelKind::Main, PanelKind::Empty),
            Err(PlaceError::AlreadyShown)
        );
        let without = PaneLayout::parse("row(50, queue, empty)").unwrap();
        assert_eq!(without.can_place(PanelKind::Main, PanelKind::Empty), Ok(()));
        assert_eq!(without.can_place(PanelKind::Main, queue), Ok(()));
    }

    /// The owner's layout, 2026-12-03: seven views pinned across tabs, no
    /// main pane, and Radios missing from the picker.
    #[test]
    fn a_layout_without_a_main_pane_pins_every_view() {
        let mut spec = String::from("empty");
        for view in &PaneView::ALL[..PaneView::ALL.len() - 1] {
            spec = format!("row(50, {spec}, {})", view.key());
        }
        let layout = PaneLayout::parse(&spec).unwrap();
        let last = PanelKind::View(PaneView::ALL[PaneView::ALL.len() - 1]);
        assert_eq!(layout.can_place(last, PanelKind::Empty), Ok(()));

        // And a layout read from disk keeps all eight.
        let mut all = String::from("now-playing");
        for view in PaneView::ALL {
            all = format!("row(50, {all}, {})", view.key());
        }
        let layout = PaneLayout::parse(&all).unwrap();
        let pinned = layout
            .leaves()
            .into_iter()
            .filter(|kind| matches!(kind, PanelKind::View(_)))
            .count();
        assert_eq!(pinned, PaneView::ALL.len());
        assert!(!layout.contains(PanelKind::Empty));
        assert_eq!(layout.to_spec(), all);
    }

    #[test]
    fn the_main_view_stays_out_of_a_layout_that_pins_every_view() {
        let mut spec = String::from("empty");
        for view in PaneView::ALL {
            spec = format!("row(50, {spec}, {})", view.key());
        }
        let layout = PaneLayout::parse(&spec).unwrap();
        // It would have no view left to show.
        assert_eq!(
            layout.can_place(PanelKind::Main, PanelKind::Empty),
            Err(PlaceError::LastUnpinnedView)
        );
        // In a pinned view's pane it frees that view.
        let first = PanelKind::View(PaneView::ALL[0]);
        assert_eq!(layout.can_place(PanelKind::Main, first), Ok(()));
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
    fn panels_keep_their_saved_names() {
        use PanelKind as P;
        // Refuses to compile until a new panel is listed below.
        match P::Main {
            P::Main
            | P::View(_)
            | P::NowPlaying
            | P::Visualizer
            | P::Lyrics
            | P::Artwork
            | P::TrackInfo
            | P::MetadataStrip
            | P::SeekBar
            | P::PlayerBar
            | P::NowPlayingCard
            | P::Navigation
            | P::Empty => {}
        }
        let panels = [
            P::Main,
            P::NowPlaying,
            P::Visualizer,
            P::Lyrics,
            P::Artwork,
            P::TrackInfo,
            P::MetadataStrip,
            P::SeekBar,
            P::PlayerBar,
            P::NowPlayingCard,
            P::Navigation,
            P::Empty,
        ];
        crate::types::saved_names::assert_frozen(
            "panels",
            panels.into_iter().chain(PaneView::ALL.map(P::View)),
            |panel| panel.key().to_owned(),
            P::from_key,
        );
        assert_eq!(PanelKind::from_key("nope"), None);
    }
}
