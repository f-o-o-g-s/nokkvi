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

    fn write_spec(&self, out: &mut String) {
        match self {
            PaneNode::Leaf(kind) => out.push_str(kind.key()),
            PaneNode::Split { axis, ratio, a, b } => {
                out.push_str(axis.key());
                out.push('(');
                out.push_str(&format_percent(*ratio));
                out.push_str(", ");
                a.write_spec(out);
                out.push_str(", ");
                b.write_spec(out);
                out.push(')');
            }
        }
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
}

impl Default for PaneLayout {
    /// The main view alone.
    fn default() -> Self {
        Self {
            root: PaneNode::Leaf(PanelKind::Main),
        }
    }
}

impl PaneLayout {
    /// A layout from a tree, brought within the invariants.
    pub fn from_root(root: PaneNode) -> Self {
        Self { root }.sanitized()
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

    /// Whether this is the default layout, the main view alone.
    pub fn is_default(&self) -> bool {
        matches!(self.root, PaneNode::Leaf(PanelKind::Main))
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
        Ok(Self { root }.sanitized())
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
    pub fn to_spec(&self) -> String {
        let mut out = String::new();
        self.root.write_spec(&mut out);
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
        self
    }
}

/// A recursive-descent reader for layout specs.
struct Parser<'a> {
    text: &'a str,
    pos: usize,
    /// How many splits deep the node being read sits.
    depth: usize,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            pos: 0,
            depth: 0,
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
                self.expect('(', "an opening bracket")?;
                let ratio = self.percent()?;
                self.expect(',', "a comma")?;
                let a = self.node()?;
                self.expect(',', "a comma")?;
                let b = self.node()?;
                self.expect(')', "a closing bracket")?;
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
