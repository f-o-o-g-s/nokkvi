//! The pane layout's rendering: the `pane_grid` of panels, and the layout
//! editor's chrome (the banner above the panes, each pane's title bar, the
//! picker an empty pane draws). State and handlers: `update/layout.rs`.

use std::borrow::Cow;

use iced::{
    Alignment, Element, Length, Widget as _,
    widget::{
        Space, column, container, mouse_area,
        pane_grid::{self, PaneGrid},
        row, scrollable, stack, svg, text, tooltip,
    },
};
use nokkvi_data::types::{
    pane_layout::{
        Chrome, ChromeDock, ChromeEdge, LAYOUT_PRESETS, LayoutRules, PaneView, PanelKind,
        SavedLayouts, SideDock, SideEdge, SplitAxis,
    },
    player_settings::NavLayout,
};

use crate::{
    Nokkvi, View,
    app_message::{LayoutMessage, Message},
    embedded_svg,
    state::{
        Carried, EDIT_BANNER_HEIGHT, PANE_GRID_MIN, PANE_SPACING, PANE_TITLE_HEIGHT,
        TAB_STRIP_HEIGHT, view_of,
    },
    theme,
    update::{
        layout::PlayingSurface,
        pane_settings::{PaneSetting, PaneSettingValue},
    },
    widgets::{
        base_slot_list_layout::{ArtworkBleed, artwork_outer_bg, cover_backdrop},
        hover_overlay::HoverOverlay,
        nav_tab::{TabPlace, TabState, tab_face, tab_look},
        press_first::PressFirst,
    },
};

/// A bar docked on one edge of a pane, built by `home_view` and drawn by the
/// grid inside that pane.
pub(crate) struct PaneChrome<'a> {
    pub pane: pane_grid::Pane,
    pub edge: ChromeEdge,
    pub bar: Element<'a, Message>,
}

/// The sidebar docked on one side of a pane.
pub(crate) struct PaneSideNav<'a> {
    pub pane: pane_grid::Pane,
    pub edge: SideEdge,
    pub nav: Element<'a, Message>,
}

/// Everything `home_view` built that the grid draws inside panes.
pub(crate) struct PaneDocked<'a> {
    pub bars: Vec<PaneChrome<'a>>,
    pub side_nav: Option<PaneSideNav<'a>>,
    /// The player bar, for the pane whose panel it is (`PanelKind::PlayerBar`).
    pub panel_bar: Option<Element<'a, Message>>,
}

/// The most bars one edge of a pane holds.
const BARS_PER_EDGE: usize = Chrome::ALL.len();

/// Side of a title-bar icon button.
const BAR_BUTTON_SIZE: f32 = 24.0;
/// Side of the glyph inside it.
const BAR_ICON_SIZE: f32 = 14.0;
/// Width of the ring around the pane the keyboard steers.
const FOCUS_RING_WIDTH: f32 = 2.0;
/// Room a Seek Bar pane keeps above and below its bar, and at its ends.
const SEEK_PANE_PAD_Y: f32 = 2.0;
const SEEK_PANE_PAD_X: f32 = 12.0;
/// The least the bar in a Seek Bar pane is tall (a pane at its minimum,
/// `SEEK_PANE_MIN_HEIGHT`, less the padding): the mini player's scrub's.
const SEEK_BAR_MIN_HEIGHT: f32 = 20.0;

/// The icon a panel's title and picker row carry.
const fn panel_icon(kind: PanelKind) -> &'static str {
    match kind {
        PanelKind::Main => "assets/icons/panels-top-left.svg",
        PanelKind::View(PaneView::Queue) => "assets/icons/list-music.svg",
        PanelKind::View(PaneView::Albums) => "assets/icons/library-big.svg",
        PanelKind::View(PaneView::Artists) => "assets/icons/mic.svg",
        PanelKind::View(PaneView::Songs) => "assets/icons/music.svg",
        PanelKind::View(PaneView::Genres) => "assets/icons/tags.svg",
        PanelKind::View(PaneView::Playlists) => "assets/icons/list-video.svg",
        PanelKind::View(PaneView::Radios) => "assets/icons/radio-tower.svg",
        PanelKind::View(PaneView::Harbour) => crate::widgets::nav_bar::HARBOUR_TAB.1,
        PanelKind::NowPlaying => "assets/icons/circle-play.svg",
        PanelKind::Visualizer => "assets/icons/audio-lines.svg",
        PanelKind::Lyrics => "assets/icons/captions.svg",
        PanelKind::Artwork => "assets/icons/image.svg",
        PanelKind::TrackInfo => "assets/icons/info.svg",
        PanelKind::MetadataStrip => "assets/icons/type.svg",
        PanelKind::SeekBar => "assets/icons/sliders-horizontal.svg",
        PanelKind::PlayerBar => "assets/icons/play.svg",
        PanelKind::NowPlayingCard => "assets/icons/disc-3.svg",
        PanelKind::Navigation => "assets/icons/compass.svg",
        PanelKind::Empty => "assets/icons/plus.svg",
    }
}

/// What a panel is, in a line: the tooltip of its chip in a picker. Two
/// panels show a cover (Browsing Art, Now Playing), so each says whose.
const fn panel_about(kind: PanelKind) -> &'static str {
    match kind {
        PanelKind::Main => "The view the navigation tabs switch",
        PanelKind::View(_) => "This view, always in this pane",
        PanelKind::Artwork => {
            "Follows the view you are browsing: the art of its highlighted album, artist, \
             playlist or station. Under the Queue, the playing song"
        }
        PanelKind::NowPlaying => "The playing song: its cover, the visualizer and the lyrics",
        PanelKind::Visualizer => "The visualizer alone, filling the pane",
        PanelKind::Lyrics => "The playing song's lyrics alone",
        PanelKind::TrackInfo => "The playing song's title, artist, album and details",
        PanelKind::MetadataStrip => "The one-line metadata strip, in place of a bar's",
        PanelKind::SeekBar => "The seek bar, in place of the player bar's",
        PanelKind::PlayerBar => "The player bar, in place of the docked one",
        PanelKind::NowPlayingCard => {
            "The song, the seek bar, the transport and the volume as one card, in place of the \
             docked player bar"
        }
        PanelKind::Navigation => "The navigation tabs, in place of the docked bar",
        PanelKind::Empty => "Nothing yet",
    }
}

/// The panels a picker offers, in its order: its three groups one after
/// the other ([`PickerGroup`]). The views: the main view (placeable only in
/// a layout that has none), every view, Browsing Art (the views' artwork
/// column). The playing song: Now Playing, its two layers that can be
/// panels of their own, Track Info. The controls: the bars' parts and the
/// bars themselves.
fn picker_kinds() -> impl Iterator<Item = PanelKind> {
    std::iter::once(PanelKind::Main)
        .chain(PaneView::ALL.into_iter().map(PanelKind::View))
        .chain(PICKER_PANELS)
}

/// The panels [`picker_kinds`] offers after the views, in its order. Every
/// panel but the views, Main and Empty is here once: [`picker_offers`] and
/// the check below it refuse to compile a list that leaves one out or holds
/// one twice.
const PICKER_PANELS: [PanelKind; 10] = [
    PanelKind::Artwork,
    PanelKind::NowPlaying,
    PanelKind::Visualizer,
    PanelKind::Lyrics,
    PanelKind::TrackInfo,
    PanelKind::MetadataStrip,
    PanelKind::SeekBar,
    PanelKind::PlayerBar,
    PanelKind::NowPlayingCard,
    PanelKind::Navigation,
];

/// Whether the pickers offer `kind`. Exhaustive, and each panel's arm finds
/// it in [`PICKER_PANELS`] as the code compiles ([`picker_lists`]), so a new
/// panel fails to compile until it has an arm here and a place there (or an
/// arm saying the pickers leave it out, as they do Empty). Main and the
/// views are offered by [`picker_kinds`] itself, every [`PaneView`] once.
const fn picker_offers(kind: PanelKind) -> bool {
    match kind {
        PanelKind::Main | PanelKind::View(_) => true,
        // Offered after the groups, beside Cancel, by every picker.
        PanelKind::Empty => false,
        PanelKind::Artwork => const { picker_lists(PanelKind::Artwork) },
        PanelKind::NowPlaying => const { picker_lists(PanelKind::NowPlaying) },
        PanelKind::Visualizer => const { picker_lists(PanelKind::Visualizer) },
        PanelKind::Lyrics => const { picker_lists(PanelKind::Lyrics) },
        PanelKind::TrackInfo => const { picker_lists(PanelKind::TrackInfo) },
        PanelKind::MetadataStrip => const { picker_lists(PanelKind::MetadataStrip) },
        PanelKind::SeekBar => const { picker_lists(PanelKind::SeekBar) },
        PanelKind::PlayerBar => const { picker_lists(PanelKind::PlayerBar) },
        PanelKind::NowPlayingCard => const { picker_lists(PanelKind::NowPlayingCard) },
        PanelKind::Navigation => const { picker_lists(PanelKind::Navigation) },
    }
}

/// Whether [`PICKER_PANELS`] holds `kind` (panels compared by their
/// keys, which are unique), exactly once: anything else stops the build.
const fn picker_lists(kind: PanelKind) -> bool {
    let mut copies = 0;
    let mut place = 0;
    while place < PICKER_PANELS.len() {
        if same_text(PICKER_PANELS[place].key(), kind.key()) {
            copies += 1;
        }
        place += 1;
    }
    assert!(copies == 1, "PICKER_PANELS must hold each such panel once");
    true
}

/// `a == b` for two strings, as the code compiles.
const fn same_text(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut at = 0;
    while at < a.len() {
        if a[at] != b[at] {
            return false;
        }
        at += 1;
    }
    true
}

// Every panel in `PICKER_PANELS` is one the pickers offer, which evaluates
// `picker_offers` (each of its arms) as the code compiles.
const _: () = {
    let mut place = 0;
    while place < PICKER_PANELS.len() {
        assert!(picker_offers(PICKER_PANELS[place]));
        place += 1;
    }
};

/// A heading of the pickers, over the chips of the panels it groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PickerGroup {
    /// The main view, the views pinned to a pane, Browsing Art.
    Views,
    /// What shows the playing song.
    PlayingSong,
    /// The bars and their parts as panes.
    Controls,
}

impl PickerGroup {
    /// The groups in picker order.
    const ALL: [Self; 3] = [Self::Views, Self::PlayingSong, Self::Controls];

    const fn heading(self) -> &'static str {
        match self {
            Self::Views => "Views",
            Self::PlayingSong => "Playing song",
            Self::Controls => "Controls",
        }
    }

    /// The group `kind`'s chip goes under; `None` for Empty, which a
    /// picker offers after the groups, beside Cancel.
    const fn of(kind: PanelKind) -> Option<Self> {
        match kind {
            PanelKind::Main | PanelKind::View(_) | PanelKind::Artwork => Some(Self::Views),
            PanelKind::NowPlaying
            | PanelKind::Visualizer
            | PanelKind::Lyrics
            | PanelKind::TrackInfo => Some(Self::PlayingSong),
            PanelKind::MetadataStrip
            | PanelKind::SeekBar
            | PanelKind::PlayerBar
            | PanelKind::NowPlayingCard
            | PanelKind::Navigation => Some(Self::Controls),
            PanelKind::Empty => None,
        }
    }
}

/// `offered` as a picker lays it out: every group in order with the panels
/// of `offered` it holds, in `offered`'s order (none at all for a group
/// whose panels the layout already shows: its heading stays), then what is
/// in no group (Empty) for the row after them.
fn picker_sections(offered: &[PanelKind]) -> (Vec<(PickerGroup, Vec<PanelKind>)>, Vec<PanelKind>) {
    let groups = PickerGroup::ALL
        .into_iter()
        .map(|group| {
            let kinds = offered
                .iter()
                .copied()
                .filter(|kind| PickerGroup::of(*kind) == Some(group))
                .collect();
            (group, kinds)
        })
        .collect();
    let rest = offered
        .iter()
        .copied()
        .filter(|kind| PickerGroup::of(*kind).is_none())
        .collect();
    (groups, rest)
}

fn tinted_icon<'a>(path: &'static str, size: f32, color: iced::Color) -> svg::Svg<'a> {
    embedded_svg::svg_widget(path)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_theme, _status| svg::Style { color: Some(color) })
}

fn hint<'a>(content: Element<'a, Message>, label: &'static str) -> Element<'a, Message> {
    tooltip(
        content,
        container(text(label).size(11.0).font(theme::ui_font())).padding(4),
        tooltip::Position::Bottom,
    )
    .gap(4)
    .style(theme::container_tooltip)
    .boxed()
}

/// The long side of a gap's dot in the editor (it runs along the gap).
const GAP_DOT_LENGTH: f32 = 28.0;
/// The short side of a gap's dot: the gap and a few pixels of each pane.
const GAP_DOT_THICKNESS: f32 = 12.0;
/// The length of the stroke a gap's dot shows: the line it stands for.
const GAP_DOT_MARK: f32 = 14.0;

/// The editor's dot on the gap of `split`: a pill along the gap with the
/// line it draws as its mark, filled with the accent while the gap has a
/// hairline. `across` is a gap that runs across (one pane over the other).
fn gap_dot<'a>(split: pane_grid::Split, across: bool, on: bool) -> Element<'a, Message> {
    let (ink, fill, edge) = if on {
        (
            theme::on_accent_fill(),
            theme::accent_fill(),
            theme::accent_fill(),
        )
    } else {
        (theme::fg2(), theme::bg1(), theme::border())
    };
    let (width, height, mark_width, mark_height) = if across {
        (GAP_DOT_LENGTH, GAP_DOT_THICKNESS, GAP_DOT_MARK, 2.0)
    } else {
        (GAP_DOT_THICKNESS, GAP_DOT_LENGTH, 2.0, GAP_DOT_MARK)
    };
    let mark = container(Space::new().width(mark_width).height(mark_height)).style(move |_theme| {
        container::Style {
            background: Some(ink.into()),
            ..Default::default()
        }
    });
    let dot = mouse_area(
        HoverOverlay::new(
            container(mark)
                .width(Length::Fixed(width))
                .height(Length::Fixed(height))
                .center_x(Length::Fixed(width))
                .center_y(Length::Fixed(height))
                .style(move |_theme| container::Style {
                    background: Some(fill.into()),
                    border: iced::Border {
                        color: edge,
                        width: 1.0,
                        radius: theme::ui_radius_pill(),
                    },
                    ..Default::default()
                }),
        )
        .border_radius(theme::ui_radius_pill())
        .on_accent_surface(on),
    )
    .on_press(Message::Layout(LayoutMessage::ToggleLine(split)))
    .interaction(iced::mouse::Interaction::Pointer)
    .boxed();
    hint(
        dot,
        if on {
            "Remove the line between these panes"
        } else {
            "Draw a line between these panes"
        },
    )
}

/// A title-bar icon button. `quarter_turn` draws the glyph rotated 90°
/// clockwise (the split-right icon doubles as split-down).
fn bar_button<'a>(
    icon: &'static str,
    quarter_turn: bool,
    label: &'static str,
    on_press: Message,
) -> Element<'a, Message> {
    let mut glyph = tinted_icon(icon, BAR_ICON_SIZE, theme::fg2());
    if quarter_turn {
        glyph = glyph.rotation(iced::Radians(std::f32::consts::FRAC_PI_2));
    }
    let button = mouse_area(
        HoverOverlay::new(
            container(glyph)
                .width(Length::Fixed(BAR_BUTTON_SIZE))
                .height(Length::Fixed(BAR_BUTTON_SIZE))
                .center(Length::Fixed(BAR_BUTTON_SIZE)),
        )
        .border_radius(theme::ui_radius_sm()),
    )
    .on_press(on_press)
    .interaction(iced::mouse::Interaction::Pointer)
    .boxed();
    hint(button, label)
}

/// A text chip: the banner's presets and Done, the picker's rows.
fn chip<'a>(
    icon: Option<&'static str>,
    label: impl iced::widget::text::IntoFragment<'a>,
    active: bool,
    fill_width: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let (ink, fill, edge) = if active {
        (
            theme::on_accent_fill(),
            theme::accent_fill(),
            theme::accent_fill(),
        )
    } else {
        (theme::fg1(), theme::bg1(), theme::border())
    };
    let label = text(label)
        .size(12.0)
        .font(theme::weighted_ui_font(iced::font::Weight::Medium))
        .color(ink);
    let content: Element<'a, Message> = match icon {
        Some(path) => row![tinted_icon(path, 14.0, ink), label]
            .spacing(8)
            .align_y(Alignment::Center)
            .boxed(),
        None => label.boxed(),
    };
    let width = if fill_width {
        Length::Fill
    } else {
        Length::Shrink
    };
    mouse_area(
        HoverOverlay::new(
            container(content)
                .width(width)
                .padding([5, 11])
                .style(move |_theme| container::Style {
                    background: Some(fill.into()),
                    border: iced::Border {
                        color: edge,
                        width: 1.0,
                        radius: theme::ui_radius_sm(),
                    },
                    ..Default::default()
                }),
        )
        .border_radius(theme::ui_radius_sm())
        .on_accent_surface(active),
    )
    .on_press(on_press)
    .interaction(iced::mouse::Interaction::Pointer)
    .boxed()
}

/// What an entry of the app menu sends from a Navigation pane: what it sends
/// from a bar's button, through the bars' own mapping.
pub(crate) fn nav_pane_menu_message(action: crate::widgets::hamburger_menu::MenuAction) -> Message {
    crate::app_view::map_nav_bar_message(crate::widgets::NavBarMessage::from_menu_action(action))
}

/// What a click on a Navigation pane's item sends: what its twin on a bar
/// sends, through the bars' own mapping. (The app menu's item opens through
/// its trigger; a click that reached this opens the menu too.)
pub(crate) fn nav_pane_open_message(target: crate::widgets::nav_pane::NavPaneTarget) -> Message {
    use crate::widgets::{NavBarMessage, nav_bar::NavButton, nav_pane::NavPaneTarget};
    match target {
        NavPaneTarget::Tab(view) => {
            crate::app_view::map_nav_bar_message(NavBarMessage::SwitchView(view))
        }
        NavPaneTarget::Button(NavButton::Harbour) => {
            crate::app_view::map_nav_bar_message(NavBarMessage::SwitchToHarbour)
        }
        NavPaneTarget::Button(NavButton::Menu) => {
            Message::SetOpenMenu(Some(crate::app_message::OpenMenu::NavPaneMenu))
        }
    }
}

/// What a Navigation pane's items do under the left button: a click opens
/// the item as on the bars, a drag moves it in the order the bars share
/// (`MoveNavItem`: the pane's strip holds Harbour beside the tabs, so its
/// index counts one more item than a bar's `MoveTab`).
pub(crate) fn nav_pane_actions() -> crate::widgets::nav_pane::NavPaneActions<Message> {
    use crate::{app_view::map_nav_bar_message, widgets::NavBarMessage};
    crate::widgets::nav_pane::NavPaneActions {
        on_open: nav_pane_open_message,
        on_move: |item, to| {
            Message::Navigation(crate::app_message::NavigationMessage::MoveNavItem { item, to })
        },
        on_drag_cancelled: map_nav_bar_message(NavBarMessage::TabDragCancelled),
    }
}

impl Nokkvi {
    /// The content area as a grid of panes (`layout_active`).
    ///
    /// One shape whether the editor is open or not: a banner slot (empty
    /// while closed) over the grid, and a title bar on every pane (zero-high
    /// while closed), so opening the editor rebuilds no pane's widgets.
    ///
    /// `docked` holds the bars and the sidebar docked on panes; each pane
    /// stacks its own bars above and below its panel, beside its sidebar.
    pub(crate) fn layout_content<'a>(&'a self, docked: PaneDocked<'a>) -> Element<'a, Message> {
        // The grid calls its closure once per pane, here and now; each call
        // takes that pane's bars out.
        let pane_chrome = std::cell::RefCell::new(docked.bars);
        let pane_side_nav = std::cell::RefCell::new(docked.side_nav);
        let panel_bar = std::cell::RefCell::new(docked.panel_bar);
        let editing = self.layout.editing;
        let focused = self.focused_pane();
        // The ring says which pane has the keyboard; with one view on screen
        // there is nothing to tell apart.
        let several_views = self
            .layout
            .grid
            .iter()
            .filter(|(_, kind)| matches!(kind, PanelKind::Main | PanelKind::View(_)))
            .count()
            > 1;
        // What an empty pane may become, worked out once for every picker.
        let layout = self.layout.layout();
        let placeable: Vec<PanelKind> = picker_kinds()
            .filter(|kind| layout.can_place(*kind, PanelKind::Empty).is_ok())
            .collect();

        // The ring shows after a key or a click and goes again when the
        // window is left alone.
        let ring_shown = self.focus_ring_shown();
        // Each pane's rectangle, for a strip of tabs to fit itself to.
        let regions = self.layout.regions(self.layout_grid_size());

        // A pane held by its title bar draws nothing in the grid, from the
        // press on: `pane_grid` paints a picked pane as an overlay clipped
        // to a box that starts at the grab point, so whatever it drew showed
        // as a sliver. `pane_drag_layers` draws its place and a tag instead.
        let lifted = self.lifted_pane();

        let mut grid = PaneGrid::new(&self.layout.grid, |pane, kind, _maximized| {
            if lifted == Some(pane) {
                return pane_grid::Content::new(
                    Space::new()
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .boxed(),
                )
                .title_bar(pane_grid::TitleBar::new(
                    Space::new()
                        .width(Length::Fill)
                        .height(Length::Fixed(PANE_TITLE_HEIGHT))
                        .boxed(),
                ));
            }
            // A pane kept square with no room has no size: it draws nothing
            // (`LayoutState::collapsed`; never under the open editor, so the
            // title bar is the closed one's).
            if self.layout.collapsed.contains(&pane) {
                return pane_grid::Content::new(Space::new().boxed())
                    .title_bar(self.pane_title_bar(pane, *kind));
            }
            let ringed = several_views && focused == Some(pane) && ring_shown;
            // The press that lands in a pane focuses it first, so the row or
            // button under it is handled with the keyboard already there.
            // A bar docked on the pane sits outside that: a press on the
            // player bar is not a press on the pane's view.
            let panel = match kind {
                // The player bar (or the Now Playing card) as this pane's
                // panel, unless the pane is picking a tab to add.
                PanelKind::PlayerBar | PanelKind::NowPlayingCard
                    if self.layout.adding_tab != Some(pane)
                        && self.layout.choosing_panel != Some(pane) =>
                {
                    player_bar_pane(panel_bar.borrow_mut().take(), self.grid_bar_lifted())
                }
                PanelKind::Main
                | PanelKind::View(_)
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
                | PanelKind::Empty => self.panel_content(pane, *kind, &placeable),
            };
            let body = PressFirst::new(
                stack![panel, focus_ring(ringed)],
                Message::Layout(LayoutMessage::PaneClicked(pane)),
            )
            .boxed();
            let (mut above, mut below) = (Vec::new(), Vec::new());
            let mut waiting = pane_chrome.borrow_mut();
            for docked in std::mem::take(&mut *waiting) {
                if docked.pane != pane {
                    waiting.push(docked);
                } else {
                    match docked.edge {
                        ChromeEdge::Top => above.push(docked.bar),
                        // The navigation, which comes first, is the outer one.
                        ChromeEdge::Bottom => below.insert(0, docked.bar),
                    }
                }
            }
            let side_nav = pane_side_nav
                .borrow_mut()
                .take_if(|docked| docked.pane == pane)
                .map(|docked| (docked.edge, docked.nav));
            let tabs = self.layout.tabs(pane).map(|tabs| {
                let width = regions
                    .get(&pane)
                    .map_or(0.0, |region| self.pane_body_width(pane, region));
                tab_strip(
                    pane,
                    tabs,
                    *kind,
                    TabStripFit::for_width(tabs, editing, width),
                )
            });
            pane_grid::Content::new(pane_with_bars(above, tabs, body, below, side_nav))
                .title_bar(self.pane_title_bar(pane, *kind))
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .spacing(PANE_SPACING)
        // The real minimums are per pane, already in the splits' ratios
        // (`fit_panes`); the widget's own is only a floor.
        .min_size(PANE_GRID_MIN)
        .style(|_theme| pane_grid::Style {
            hovered_region: pane_grid::Highlight {
                background: iced::Color {
                    a: 0.25,
                    ..theme::accent()
                }
                .into(),
                border: iced::Border {
                    color: theme::accent_bright(),
                    width: 2.0,
                    radius: theme::ui_border_radius(),
                },
            },
            hovered_split: pane_grid::Line {
                color: theme::accent(),
                width: PANE_SPACING,
            },
            picked_split: pane_grid::Line {
                color: theme::accent_bright(),
                width: PANE_SPACING,
            },
        });
        // With Lock Pane Sizes on, a gap resizes only while the editor is
        // open: without the handler the widget draws no split highlight,
        // shows no resize cursor and picks no split. It is a property of the
        // grid, so the lock rebuilds no pane's widgets.
        if self.pane_gaps_resize() {
            // No leeway: the gap between two panes is the whole grab strip,
            // so a press on a pane's own edge (its scrollbar) never starts a
            // resize.
            grid = grid.on_resize(0.0, |event| Message::Layout(LayoutMessage::Resized(event)));
        }
        if editing {
            grid = grid.on_drag(|event| Message::Layout(LayoutMessage::Dragged(event)));
        }

        let banner: Element<'_, Message> = if editing {
            layout_edit_banner(
                &layout.panes_spec(),
                &self.saved_layouts(),
                &self.layout_rules(),
                self.active_saved_layout().as_deref(),
                self.editor_nav_choices(),
                self.layout_grid_size().width >= BANNER_HINT_MIN_WIDTH,
            )
        } else {
            Space::new().width(Length::Fill).height(0.0).boxed()
        };
        // The hairlines of the splits that have one, under the grid: its
        // gaps are see-through, so the lines show there and nowhere else.
        let grid_size = self.layout_grid_size();
        let lines =
            crate::widgets::pane_lines::pane_lines(self.pane_lines(grid_size), theme::border());
        // The editor's dot on each gap, over the grid. Always a layer, so
        // opening the editor moves no layer of the stack.
        let dots = if editing {
            self.gap_dots(grid_size)
        } else {
            Space::new()
                .width(Length::Fill)
                .height(Length::Fill)
                .boxed()
        };
        // The gaps between the panes show this background.
        let grid = container(stack![lines.boxed(), grid.boxed(), dots])
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_theme| container::Style {
                background: Some(theme::bg0_hard().into()),
                ..Default::default()
            });
        column![banner, grid]
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed()
    }

    /// The editor's dot on every gap between two panes: a press draws a
    /// hairline in that gap or takes it away (`LayoutMessage::ToggleLine`),
    /// and the dot is lit while the gap has one. One layer the grid's size,
    /// each dot centred on its gap.
    fn gap_dots(&self, grid_size: iced::Size) -> Element<'_, Message> {
        use crate::widgets::overflow_pin::OverflowPin;
        let mut layer = iced::widget::Stack::<Element<'_, Message>>::new().push(
            Space::new()
                .width(Length::Fill)
                .height(Length::Fill)
                .boxed(),
        );
        for (split, axis, gap) in self.pane_gaps(grid_size) {
            let across = axis == pane_grid::Axis::Horizontal;
            let (width, height) = if across {
                (GAP_DOT_LENGTH, GAP_DOT_THICKNESS)
            } else {
                (GAP_DOT_THICKNESS, GAP_DOT_LENGTH)
            };
            let centre = gap.center();
            layer = layer.push(
                OverflowPin::new(gap_dot(split, across, self.layout.lines.contains(&split)))
                    .position(iced::Point::new(
                        (centre.x - width / 2.0).round(),
                        (centre.y - height / 2.0).round(),
                    ))
                    .boxed(),
            );
        }
        layer.boxed()
    }

    /// The items a Navigation pane lists: the tabs the bars draw and the
    /// Harbour button while it shows, in the user's order
    /// (`NavTabOrder::items`: Harbour at its own place among the tabs, where
    /// the bars keep it at an end). An item is lit by the bars' own rule:
    /// its view has the keyboard and is drawn, outside Settings and the
    /// playlist editor.
    pub(crate) fn navigation_pane_items(&self) -> Vec<crate::widgets::nav_pane::NavPaneItem> {
        use crate::widgets::{
            nav_bar::{HARBOUR_TAB, NavButton, NavFocus},
            nav_pane::{NavPaneIcon, NavPaneItem, NavPaneTarget},
        };
        let lit = |view: View| self.current_view == view && self.keyboard_has_list();
        self.nav_tab_order()
            .items(&self.nav_hidden())
            .into_iter()
            .map(|item| {
                let (target, label, icon, view) = match item {
                    NavFocus::Tab(tab) => {
                        let (label, icon) = tab.tab();
                        (
                            NavPaneTarget::Tab(tab),
                            label,
                            NavPaneIcon::Path(icon),
                            View::from(tab),
                        )
                    }
                    NavFocus::Harbour => (
                        NavPaneTarget::Button(NavButton::Harbour),
                        HARBOUR_TAB.0,
                        NavPaneIcon::Path(HARBOUR_TAB.1),
                        View::Harbour,
                    ),
                };
                NavPaneItem {
                    target,
                    label,
                    icon,
                    active: lit(view),
                }
            })
            .collect()
    }

    /// The Navigation pane's item whose right-click menu is open, and where
    /// it opened.
    pub(crate) fn nav_pane_item_menu(
        &self,
    ) -> Option<(crate::widgets::nav_pane::NavPaneTarget, iced::Point)> {
        use crate::app_message::{ContextMenuId, OpenMenu};
        match &self.open_menu {
            Some(OpenMenu::Context {
                id: ContextMenuId::NavPaneItem(target),
                position,
            }) => Some((*target, *position)),
            _ => None,
        }
    }

    /// The navigation as a pane's panel: the bars' items laid out to fit
    /// the pane, measured where it is drawn (`widgets::nav_pane`).
    fn navigation_pane(&self) -> Element<'_, Message> {
        use crate::{
            app_message::OpenMenu,
            widgets::{
                hamburger_menu::{HamburgerMenu, PRIVATE_MODE_ICON},
                nav_pane::{NavPaneIcon, NavPaneMenu, NavPaneMenus, NavPaneSide, nav_pane},
            },
        };
        let items = self.navigation_pane_items();
        let actions = nav_pane_actions();
        let mode = theme::nav_display_mode();
        // The app menu's item, under its own open flag: a bar's button can
        // be on screen too, and one flag would open both menus.
        let open = self.open_menu == Some(OpenMenu::NavPaneMenu);
        let light = theme::is_light_mode();
        let tray = self.settings.show_tray_icon;
        let private = self.private_mode.is_on();
        let menu = NavPaneMenu {
            // Private mode shows in the menu's icon, as on the bars.
            icon: if private {
                NavPaneIcon::Path(PRIVATE_MODE_ICON)
            } else {
                NavPaneIcon::Logo
            },
            open,
            at_end: self.settings.nav_menu_at_end,
        };
        // Each item's right-click menu, under the pane's own ids.
        let menus = NavPaneMenus {
            open: self.nav_pane_item_menu(),
            on_toggle: |target, position| {
                Message::SetOpenMenu(position.map(|position| OpenMenu::Context {
                    id: crate::app_message::ContextMenuId::NavPaneItem(target),
                    position,
                }))
            },
            on_entry: |entry| crate::app_view::map_nav_bar_message(entry.message()),
        };
        let side =
            self.layout
                .pane_of(PanelKind::Navigation)
                .map_or_else(NavPaneSide::default, |pane| {
                    let at = self.pane_body_rect(pane).center();
                    NavPaneSide {
                        right: at.x > self.window.width / 2.0,
                        lower: at.y > self.window.height / 2.0,
                    }
                });
        iced::widget::responsive(move |size| {
            // The press target and the menu's anchor, over the item's face.
            let trigger = move |width: f32, height: f32| -> Element<'_, Message> {
                HoverOverlay::new(
                    HamburgerMenu::new(
                        nav_pane_menu_message,
                        |open| Message::SetOpenMenu(open.then_some(OpenMenu::NavPaneMenu)),
                        open,
                        light,
                    )
                    .close_to_tray(tray)
                    .private_mode(private)
                    .bare()
                    .chassis(width, height),
                )
                .border_radius(theme::ui_radius_sm())
                .boxed()
            };
            nav_pane(
                &items,
                actions.clone(),
                Some(menu),
                trigger,
                menus,
                size.width,
                size.height,
                mode,
                side,
            )
        })
        .boxed()
    }

    /// What the "choose another panel" picker of `pane` offers: every panel
    /// the layout may show in place of the pane's own, then Empty (a pane
    /// to fill later; a bar docked on it goes home, since an empty pane has
    /// no name to dock on).
    pub(crate) fn panel_choices(&self, pane: pane_grid::Pane) -> Vec<PanelKind> {
        let Some(current) = self.layout.grid.get(pane).copied() else {
            return Vec::new();
        };
        let layout = self.layout.layout();
        picker_kinds()
            .filter(|kind| *kind != current && layout.can_place(*kind, current).is_ok())
            .chain((current != PanelKind::Empty).then_some(PanelKind::Empty))
            .collect()
    }

    /// What one pane shows.
    fn panel_content(
        &self,
        pane: pane_grid::Pane,
        kind: PanelKind,
        placeable: &[PanelKind],
    ) -> Element<'_, Message> {
        if self.layout.adding_tab == Some(pane) {
            // The main view keeps a pane to itself: it is never a tab.
            let tabbable = placeable
                .strip_prefix(&[PanelKind::Main])
                .unwrap_or(placeable);
            return pane_picker(
                "Add a tab",
                "Choose what shares this pane",
                tabbable,
                |kind| Message::Layout(LayoutMessage::AddTab(pane, kind)),
                Some(Message::Layout(LayoutMessage::PickTab(pane))),
            );
        }
        if self.layout.choosing_panel == Some(pane) {
            // The pane still holds its panel: a pick replaces it under the
            // bars docked on the pane, and Cancel leaves everything as it is.
            return pane_picker(
                "Choose another panel",
                "It takes this pane's place",
                &self.panel_choices(pane),
                |kind| Message::Layout(LayoutMessage::SetPanel(pane, kind)),
                Some(Message::Layout(LayoutMessage::PickPanel(pane))),
            );
        }
        match kind {
            PanelKind::Main => self.view_panel(self.layout.main_view),
            PanelKind::View(pane_view) => self.view_panel(view_of(pane_view)),
            PanelKind::NowPlaying | PanelKind::Visualizer | PanelKind::Lyrics => {
                match PlayingSurface::of_panel(kind) {
                    Some(surface) => self.playing_pane(surface),
                    // Unreachable: the four panels above each have a surface.
                    None => empty_pane_picker(pane, placeable),
                }
            }
            PanelKind::Artwork => self.artwork_pane(),
            PanelKind::TrackInfo => self.track_info_pane(),
            PanelKind::MetadataStrip => self.metadata_strip_pane(),
            PanelKind::SeekBar => self.seek_bar_pane(),
            // The grid hands this pane the player bar `home_view` built
            // (`player_bar_pane`); nothing else draws here.
            PanelKind::PlayerBar | PanelKind::NowPlayingCard => {
                player_bar_pane(None, self.grid_bar_lifted())
            }
            PanelKind::Navigation => self.navigation_pane(),
            PanelKind::Empty => empty_pane_picker(pane, placeable),
        }
    }

    /// A panel showing the playing song ([`Nokkvi::playing_panel`]), centred
    /// on its field as Theater Mode centres it: a cover is a square and its
    /// pane rarely is. A Visualizer or Lyrics pane with nothing to draw says
    /// why (`playing_panel_hint`). The panes that show the cover (Now
    /// Playing, Browsing Art on the playing song) reveal Theater Mode's
    /// expand icon on hover, as the Queue's own cover does.
    fn playing_pane(&self, surface: PlayingSurface) -> Element<'_, Message> {
        let field = if self.playing_cover_hidden(surface) {
            cover_backdrop()
        } else {
            artwork_outer_bg()
        };
        let playing = self.playing_panel(surface);
        let playing = if surface.reveals_theater_corner() {
            // `hover` is the OUTERMOST wrapper so the panel's right-click
            // menu (inside) keeps working; the icon's own `mouse_area`
            // captures only its left press.
            iced::widget::hover(
                playing,
                crate::widgets::theater_corner::enter_layer(
                    Message::Theater(crate::app_message::TheaterMessage::Toggle),
                    surface
                        .panel()
                        .map_or(Some(0.0), |kind| self.theater_corner_rise_on(kind)),
                ),
            )
            .boxed()
        } else {
            playing
        };
        let panel = container(playing)
            .center(Length::Fill)
            .style(move |_theme| container::Style {
                background: Some(field.into()),
                ..Default::default()
            });
        // Always two layers, so a hint coming or going rebuilds nothing.
        let hint: Element<'_, Message> = match self.playing_panel_hint(surface) {
            Some(message) => container(
                text(message)
                    .size(12.0)
                    .font(theme::ui_font())
                    .color(theme::fg3()),
            )
            .center(Length::Fill)
            .boxed(),
            None => Space::new()
                .width(Length::Fill)
                .height(Length::Fill)
                .boxed(),
        };
        stack![panel, hint].boxed()
    }

    /// The Browsing Art pane: the artwork column of the view the keyboard is in,
    /// in a pane of its own (`artwork_pane_subject`). Under a library view
    /// it is that view's own panel (`*Page::artwork_panel`, built from the
    /// view's data and sending the view's messages, so its text overlay,
    /// its links and its menu rows work as in the column), at the pane's
    /// shape (the Cover Pane Fit setting) and centred on its field like a
    /// cover, under the pane's own right-click menu
    /// ([`Self::artwork_pane_view_menu`]).
    /// Under the Queue, whose artwork panel is the playing song, it is the
    /// playing song as Now Playing draws it (`PlayingSurface::Artwork`).
    ///
    /// While it is on screen no view in a pane draws an artwork column
    /// (`SlotListChrome::show_artwork`), so each panel is drawn once.
    pub(crate) fn artwork_pane(&self) -> Element<'_, Message> {
        use crate::state::ArtSubject;
        let Some(ArtSubject::View(view)) = self.artwork_pane_subject() else {
            return self.playing_pane(PlayingSurface::Artwork);
        };
        let shape = self.cover_pane_shape();
        let Some(parts) = self.artwork_view_parts(view, shape) else {
            return self.playing_pane(PlayingSurface::Artwork);
        };
        // One menu for the pane whichever view it follows: the view's own
        // rows, then the pane's settings (under the id the playing song's
        // menu has there, `playing_panel`).
        let entries = self.artwork_pane_view_menu(view, parts.menu);
        let (menu_open, menu_position, on_menu_change) =
            crate::widgets::context_menu::panel_menu_open_state(
                crate::app_message::ContextMenuId::LayoutPanel(PanelKind::Artwork),
                self.open_menu.as_ref(),
                Message::SetOpenMenu,
            );
        let panel = crate::widgets::base_slot_list_layout::wrap_with_panel_menu(
            parts.panel,
            entries,
            menu_open,
            menu_position,
            on_menu_change,
        );
        container(panel)
            .center(Length::Fill)
            .style(|_theme| container::Style {
                background: Some(artwork_outer_bg().into()),
                ..Default::default()
            })
            .boxed()
    }

    /// `view`'s artwork panel and its menu rows as the root's: built from
    /// the data the view itself gets, each message wrapped in the view's
    /// own. `None` for a view with no panel of its own to show there (the
    /// queue's is the playing song; Settings and the playlist editor cover
    /// the panes).
    pub(crate) fn artwork_view_parts(
        &self,
        view: View,
        shape: crate::widgets::base_slot_list_layout::PanelShape,
    ) -> Option<crate::widgets::base_slot_list_layout::ArtworkPanelParts<'_, Message>> {
        use crate::widgets::base_slot_list_layout::ArtworkPanelParts;
        // A view's parts as the root's.
        fn rooted<'a, M: 'a>(
            parts: ArtworkPanelParts<'a, M>,
            wrap: fn(M) -> Message,
        ) -> ArtworkPanelParts<'a, Message> {
            ArtworkPanelParts {
                panel: parts.panel.map(wrap).boxed(),
                menu: parts
                    .menu
                    .into_iter()
                    .map(|entry| entry.map(wrap))
                    .collect(),
            }
        }
        let bleed = ArtworkBleed::NONE;
        let stable = self.settings.stable_viewport;
        Some(match view {
            View::Albums => rooted(
                self.albums_page
                    .artwork_panel(&self.build_albums_view_data(stable, bleed), shape),
                Message::Albums,
            ),
            View::Artists => rooted(
                self.artists_page
                    .artwork_panel(&self.build_artists_view_data(stable, bleed), shape),
                Message::Artists,
            ),
            View::Songs => rooted(
                self.songs_page
                    .artwork_panel(&self.build_songs_view_data(stable, bleed), shape),
                Message::Songs,
            ),
            View::Genres => rooted(
                self.genres_page
                    .artwork_panel(&self.build_genres_view_data(stable, bleed), shape),
                Message::Genres,
            ),
            View::Playlists => rooted(
                self.playlists_page
                    .artwork_panel(&self.build_playlists_view_data(bleed), shape),
                Message::Playlists,
            ),
            View::Radios => rooted(
                self.radios_page
                    .artwork_panel(self.build_radios_view_data(bleed), shape),
                Message::Radios,
            ),
            View::Harbour => rooted(
                self.harbour_page
                    .artwork_panel(&self.build_harbour_view_data(bleed), shape),
                Message::Harbour,
            ),
            View::Queue | View::Settings | View::PlaylistEditor => return None,
        })
    }

    /// The Browsing Art pane's right-click menu while it follows `view`,
    /// under the name of what it follows ([`Self::browsing_art_title`]):
    /// the rows of the view's own panel menu (`own`: Refresh Artwork, a
    /// playlist's or a station's custom artwork; none for Artists, Genres
    /// and Harbour), then the settings the pane lists with their Reset to
    /// Defaults ([`Self::pane_setting_menu`]). So a right-click on the pane
    /// always opens a menu, as it does while the pane shows the playing
    /// song ([`Self::playing_panel_menu`]).
    pub(crate) fn artwork_pane_view_menu(
        &self,
        view: View,
        own: Vec<crate::widgets::context_menu::PanelMenuEntry<Message>>,
    ) -> Vec<crate::widgets::context_menu::PanelMenuEntry<Message>> {
        use crate::{state::ArtSubject, widgets::context_menu};
        let mut groups = vec![own];
        groups.extend(self.pane_setting_menu(PanelKind::Artwork));
        context_menu::with_menu_title(
            self.browsing_art_title(ArtSubject::View(view)),
            context_menu::join_panel_groups(groups),
        )
    }

    /// What the Browsing Art pane's menu names as what it follows, over its
    /// first row: the one thing a view's artwork panel shows (`*Page::
    /// artwork_panel`), or the playing song where the pane shows that
    /// (under the Queue). The pane switches between the two quietly as the
    /// keyboard moves, so its menu says which it is on.
    pub(crate) fn browsing_art_title(&self, subject: crate::state::ArtSubject) -> &'static str {
        use crate::state::ArtSubject;
        match subject {
            // The centred album's, the parent album's under a track.
            ArtSubject::View(View::Albums) => "Album",
            ArtSubject::View(View::Artists) => "Artist",
            // The centred song's cover and its title in the overlay.
            ArtSubject::View(View::Songs) => "Song",
            ArtSubject::View(View::Genres) => "Genre",
            ArtSubject::View(View::Playlists) => "Playlist",
            // The playing station's logo, else the centred station's.
            ArtSubject::View(View::Radios) => "Station",
            // The centred row's preview: a shelf, an album, a playlist, the
            // Trawl scene, so the view's own name.
            ArtSubject::View(View::Harbour) => "Harbour",
            ArtSubject::Playing if self.active_playback.is_radio() => "Playing station",
            // The Queue's panel is the playing song; Settings and the
            // playlist editor cover the panes, and the pane shows the
            // playing song wherever no view's panel can be followed.
            ArtSubject::Playing
            | ArtSubject::View(View::Queue | View::Settings | View::PlaylistEditor) => {
                "Playing song"
            }
        }
    }

    /// The Track Info panel: the playing song's title, artist and album over
    /// its format, and, in a pane with room for them
    /// (`track_info_lists_details`), the song's details under that heading:
    /// the rows Get Info lists (`TrackInfoState`), in a table that scrolls.
    /// A shorter pane shows the heading alone, centred and scaled to it. A
    /// click on the heading does what a click on the metadata strip does,
    /// and a right-click anywhere opens the strip's menu.
    fn track_info_pane(&self) -> Element<'_, Message> {
        use crate::app_message::ContextMenuId;
        let Some(lines) = self.track_info_lines() else {
            return container(
                text("Nothing playing")
                    .size(12.0)
                    .font(theme::ui_font())
                    .color(theme::fg3()),
            )
            .center(Length::Fill)
            .style(|_theme| container::Style {
                background: Some(theme::bg0_hard().into()),
                ..Default::default()
            })
            .boxed();
        };
        let is_radio = lines.is_radio;
        let body: Element<'_, Message> = if self.track_info_lists_details() {
            // The heading at its own height, the details in what is left.
            let heading = mouse_area(
                container(track_info_heading(&lines, 1.0))
                    .width(Length::Fill)
                    .padding([14.0, 14.0]),
            )
            .on_press(Message::StripClicked);
            column![
                heading,
                theme::horizontal_separator::<Message>(1.0),
                track_info_table(self.track_info_details()),
            ]
            .boxed()
        } else {
            let block = iced::widget::responsive(move |size| {
                // One scale from the pane's size: the block is about 360 x
                // 150 at scale 1, and never smaller than the strip's own
                // text.
                let scale = (size.width / 360.0)
                    .min(size.height / 150.0)
                    .clamp(0.85, 2.4);
                container(track_info_heading(&lines, scale))
                    .center(Length::Fill)
                    .padding([0.0, 14.0 * scale])
                    .boxed()
            });
            mouse_area(container(block).width(Length::Fill).height(Length::Fill))
                .on_press(Message::StripClicked)
                .boxed()
        };
        let surface = container(body)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_theme| container::Style {
                background: Some(theme::bg0_hard().into()),
                ..Default::default()
            })
            .boxed();
        let id = ContextMenuId::LayoutPanel(PanelKind::TrackInfo);
        let open_state = crate::widgets::context_menu::open_state_for(self.open_menu.as_ref(), &id);
        crate::widgets::context_menu::wrap_strip_context_menu_as(
            id,
            surface,
            is_radio,
            !self.settings.local_music_path.is_empty(),
            self.is_current_track_starred(),
            open_state,
            Message::StripContextAction,
            Message::SetOpenMenu,
            // The strip's menu as it is on the bars: this panel lists no
            // settings.
            self.pane_setting_menu(PanelKind::TrackInfo),
        )
    }

    /// The rows under the Track Info panel's heading. A queue song: what
    /// Get Info lists for it, less the three lines the heading already
    /// shows; empty while they are on their way. A station: its address and
    /// what the stream is, which is all there is to know of one.
    pub(crate) fn track_info_details(&self) -> Vec<(Cow<'_, str>, Cow<'_, str>)> {
        if let crate::state::ActivePlayback::Radio(state) = &self.active_playback {
            let playback = &self.playback;
            let mut rows = vec![(
                Cow::Borrowed("Stream URL"),
                Cow::Borrowed(state.station.stream_url.as_str()),
            )];
            if !playback.format_suffix.is_empty() {
                rows.push((
                    Cow::Borrowed("Codec"),
                    Cow::Owned(playback.format_suffix.to_uppercase()),
                ));
            }
            if playback.bitrate > 0 {
                rows.push((
                    Cow::Borrowed("Bitrate"),
                    Cow::Owned(format!("{} kbps", playback.bitrate)),
                ));
            }
            if playback.sample_rate > 0 {
                rows.push((
                    Cow::Borrowed("Sample Rate"),
                    Cow::Owned(playback.sample_rate.to_string()),
                ));
            }
            return rows;
        }
        let mut in_heading = TRACK_INFO_HEADING_ROWS.to_vec();
        self.track_info
            .rows_for(self.track_info_song())
            .iter()
            .filter(|(label, _)| {
                // Each of the heading's rows once: a tag further down can
                // carry the same name.
                match in_heading.iter().position(|shown| shown == label) {
                    Some(at) => {
                        let _ = in_heading.swap_remove(at);
                        false
                    }
                    None => true,
                }
            })
            .map(|(label, value)| (Cow::Borrowed(label.as_str()), track_info_value(value)))
            .collect()
    }

    /// The Metadata Strip panel: the strip the player bar or the top bar
    /// carries in the strip modes (`widgets::track_info_strip`, with the
    /// user's fields, labels, separator and click action), across its pane.
    /// The strip is one row high; a taller pane centres it on the strip's
    /// own surface. While this pane is drawn no bar carries the strip
    /// (`Nokkvi::sync_strip_host`), whatever the Metadata Strip setting says.
    fn metadata_strip_pane(&self) -> Element<'_, Message> {
        use crate::app_message::ContextMenuId;
        let data = self.strip_data();
        let strip =
            crate::widgets::track_info_strip::track_info_strip(&data, Some(Message::StripClicked));
        let surface = container(strip)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .style(|_theme| container::Style {
                background: Some(theme::status_strip_bg().into()),
                ..Default::default()
            })
            .boxed();
        let id = ContextMenuId::LayoutPanel(PanelKind::MetadataStrip);
        let open_state = crate::widgets::context_menu::open_state_for(self.open_menu.as_ref(), &id);
        crate::widgets::context_menu::wrap_strip_context_menu_as(
            id,
            surface,
            data.radio_name.is_some(),
            !self.settings.local_music_path.is_empty(),
            self.is_current_track_starred(),
            open_state,
            Message::StripContextAction,
            Message::SetOpenMenu,
            // Under the song's actions: the strip's own settings, which this
            // pane's menu alone lists.
            self.pane_setting_menu(PanelKind::MetadataStrip),
        )
    }

    /// The Seek Bar panel: the seek bar the player bar carries
    /// (`player_bar::seek_bar_panel`: the Seekbar Style in force, the
    /// elapsed time and the duration as its labels), as wide and as tall as
    /// its pane, so a Waveform or a Capsule can be made as large as the user
    /// likes. While this pane is drawn the player bar carries no seek bar
    /// (`Nokkvi::sync_seek_host`). Its right-click menu lists the style.
    fn seek_bar_pane(&self) -> Element<'_, Message> {
        use crate::{
            app_message::ContextMenuId,
            widgets::{context_menu, player_bar},
        };
        let data = player_bar::SeekPanelData {
            position: self.playback.position,
            duration: self.playback.duration,
            playing: self.playback.playing && !self.playback.paused,
            is_radio: self.active_playback.is_radio(),
            seekable: self.seek_available(),
            waveform: self.waveform_for_bar(),
        };
        // The bar takes a fixed height, so it is built where its pane's is
        // known.
        let bar = iced::widget::responsive(move |size| {
            let height = (size.height - 2.0 * SEEK_PANE_PAD_Y).max(SEEK_BAR_MIN_HEIGHT);
            container(
                player_bar::seek_bar_panel(&data, height)
                    .map(Message::PlayerBar)
                    .boxed(),
            )
            .center_y(Length::Fill)
            .padding([0.0, SEEK_PANE_PAD_X])
            .boxed()
        });
        let surface = container(bar)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_theme| container::Style {
                background: Some(theme::bg0_hard().into()),
                ..Default::default()
            })
            .boxed();
        let entries = context_menu::join_panel_groups(self.pane_setting_menu(PanelKind::SeekBar));
        if entries.is_empty() {
            return surface;
        }
        let (is_open, position, on_change) = context_menu::panel_menu_open_state(
            ContextMenuId::LayoutPanel(PanelKind::SeekBar),
            self.open_menu.as_ref(),
            Message::SetOpenMenu,
        );
        context_menu::context_menu(
            surface,
            entries,
            |entry, _length| entry.view(),
            is_open,
            position,
            on_change,
        )
        .boxed()
    }

    /// A view's page inside a pane. The queue brings the browsing panel with
    /// it when that is open.
    fn view_panel(&self, view: View) -> Element<'_, Message> {
        if view == View::Queue && self.split_view_active() {
            self.split_view_content()
        } else {
            self.page_content(view, ArtworkBleed::NONE)
        }
    }

    /// `bar` under the handle the layout editor moves it by; `bar` alone
    /// while the editor is closed or for a bar the layout cannot move.
    pub(crate) fn chrome_with_handle<'a>(
        &self,
        chrome: Chrome,
        bar: Element<'a, Message>,
    ) -> Element<'a, Message> {
        if self.chrome_handle_height(chrome) <= 0.0 {
            return bar;
        }
        let carried = self.layout.carrying == Some(Carried::Bar(chrome));
        let moved = self.layout.chrome.of(chrome) != ChromeDock::Default;
        column![
            chrome_handle(chrome, carried, moved, self.chrome_handle_actions(chrome)),
            bar
        ]
        .boxed()
    }

    /// What the handle over `chrome` offers beside the drag: the docked
    /// player bar splits into a pane of its own, with room beside it or
    /// under it (while no pane holds the bar as its panel, whose title bar
    /// then does that); the navigation hides.
    fn chrome_handle_actions(&self, chrome: Chrome) -> Vec<HandleAction> {
        match chrome {
            Chrome::PlayerBar if self.layout.bar_panel().is_none() => vec![
                HandleAction {
                    icon: "assets/icons/panel-right-open.svg",
                    quarter_turn: false,
                    label: "Split right: the bar becomes a pane, with a new one beside it",
                    message: Message::Layout(LayoutMessage::SplitPlayerBar(SplitAxis::Row)),
                },
                HandleAction {
                    icon: "assets/icons/panel-right-open.svg",
                    quarter_turn: true,
                    label: "Split down: the bar becomes a pane, with a new one under it",
                    message: Message::Layout(LayoutMessage::SplitPlayerBar(SplitAxis::Column)),
                },
            ],
            Chrome::PlayerBar => Vec::new(),
            Chrome::NavBar => vec![HandleAction {
                icon: "assets/icons/eye-off.svg",
                quarter_turn: false,
                label: "Hide the navigation (the Layout bar's Navigation choices bring it back)",
                message: Self::nav_layout_message(NavLayout::None.as_label()),
            }],
        }
    }

    /// What picking `label` (one of the Navigation Layout row's choices)
    /// sends from the layout editor: the Settings row's own write.
    fn nav_layout_message(label: &'static str) -> Message {
        Message::Layout(LayoutMessage::SetPaneSetting(
            PaneSetting::NavLayout,
            PaneSettingValue::Choice(label),
        ))
    }

    /// The Navigation Layout setting as the editor's banner lists it: each
    /// of the Settings row's choices, whether it is the one in force, and
    /// what picking it sends. The navigation is hidden (None) and brought
    /// back here, so arranging the panes never needs the Settings view.
    /// Empty while a pane shows the Navigation panel: that pane is the
    /// navigation (`grid_nav_layout`), so no choice would move anything.
    pub(crate) fn editor_nav_choices(&self) -> Vec<(&'static str, bool, Message)> {
        if self.layout.has(PanelKind::Navigation) {
            return Vec::new();
        }
        let now = self.pane_setting_now(PaneSetting::NavLayout);
        Self::pane_setting_choices(PaneSetting::NavLayout)
            .iter()
            .map(|&label| {
                (
                    label,
                    now == PaneSettingValue::Choice(label),
                    Self::nav_layout_message(label),
                )
            })
            .collect()
    }

    /// The sidebar under the handle the layout editor moves it by; the
    /// sidebar alone while the editor is closed.
    pub(crate) fn side_nav_with_handle<'a>(
        &self,
        side_nav: Element<'a, Message>,
    ) -> Element<'a, Message> {
        if !self.chrome_handles_shown() {
            return side_nav;
        }
        let carried = self.layout.carrying == Some(Carried::SideNav);
        column![side_nav_handle(carried), side_nav]
            .width(Length::Shrink)
            .height(Length::Fill)
            .boxed()
    }

    /// What a pane held by its title bar looks like, as window-sized layers
    /// over the grid (which draws nothing for it): its place, marked and
    /// named where it was picked up, and, once it is carried past the
    /// deadband, a tag with its name at the cursor. Under them the grid
    /// still lights the region a drop would take. Empty with no pane held.
    pub(crate) fn pane_drag_layers(&self) -> Vec<Element<'_, Message>> {
        let Some(pane) = self.lifted_pane() else {
            return Vec::new();
        };
        let Some(kind) = self.layout.grid.get(pane).copied() else {
            return Vec::new();
        };
        let origin = self.layout_grid_origin();
        let Some(region) = self
            .layout
            .regions(self.layout_grid_size())
            .get(&pane)
            .copied()
        else {
            return Vec::new();
        };
        let name = || {
            row![
                tinted_icon(panel_icon(kind), 14.0, theme::fg1()),
                text(panel_title(kind))
                    .size(12.0)
                    .font(theme::weighted_ui_font(iced::font::Weight::Medium))
                    .color(theme::fg1()),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
        };

        // Where it was: a quiet slab, so the gap reads as "this one is in
        // your hand" and not as a pane that failed to draw.
        let fill = iced::Color {
            a: 0.12,
            ..theme::accent()
        };
        let edge = iced::Color {
            a: 0.55,
            ..theme::accent()
        };
        let place = container(
            container(
                column![
                    name(),
                    text("Drop on a pane's middle to swap, on an edge to split")
                        .size(11.0)
                        .font(theme::ui_font())
                        .color(theme::fg3()),
                ]
                .spacing(6)
                .align_x(Alignment::Center),
            )
            .width(Length::Fixed(region.width))
            .height(Length::Fixed(region.height))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .clip(true)
            .style(move |_theme| container::Style {
                background: Some(fill.into()),
                border: iced::Border {
                    color: edge,
                    width: 1.0,
                    radius: 0.0.into(),
                },
                ..Default::default()
            }),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(iced::Padding {
            top: origin.y + region.y,
            left: origin.x + region.x,
            ..iced::Padding::ZERO
        })
        .boxed();

        // At the cursor: the pane's name on a tag, below and right of the
        // pointer, kept inside the window.
        const TAG_WIDTH: f32 = 170.0;
        const TAG_HEIGHT: f32 = 30.0;
        let cursor = self.cross_pane_drag.last_cursor_position;
        let left = (cursor.x + 14.0).clamp(0.0, (self.window.width - TAG_WIDTH).max(0.0));
        let top = (cursor.y + 16.0).clamp(0.0, (self.window.height - TAG_HEIGHT).max(0.0));
        let tag = container(
            container(name())
                .height(Length::Fixed(TAG_HEIGHT))
                .padding([0, 12])
                .align_y(Alignment::Center)
                .style(|_theme| container::Style {
                    background: Some(theme::bg1().into()),
                    border: iced::Border {
                        color: theme::accent(),
                        width: 1.0,
                        radius: theme::ui_radius_sm(),
                    },
                    ..Default::default()
                }),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(iced::Padding {
            top,
            left,
            ..iced::Padding::ZERO
        })
        .boxed();

        if self.pane_carried() {
            vec![place, tag]
        } else {
            vec![place]
        }
    }

    /// The band showing where the bar carried in the layout editor would
    /// dock if it were let go now, as a window-sized layer. `None` when no
    /// bar is carried or the cursor is over no edge.
    pub(crate) fn chrome_drop_highlight(&self) -> Option<Element<'_, Message>> {
        let cursor = self.cross_pane_drag.last_cursor_position;
        let (name, band, onto) = match self.layout.carrying? {
            Carried::Bar(chrome) => {
                let dock = self.chrome_drop_target(cursor)?;
                let onto = match dock {
                    ChromeDock::Default => return None,
                    ChromeDock::Window(ChromeEdge::Top) => "the top of the window".to_string(),
                    ChromeDock::Window(ChromeEdge::Bottom) => {
                        "the bottom of the window".to_string()
                    }
                    ChromeDock::Pane(kind, edge) => format!(
                        "the {} of {}",
                        match edge {
                            ChromeEdge::Top => "top",
                            ChromeEdge::Bottom => "bottom",
                        },
                        panel_title(kind)
                    ),
                };
                (chrome.label(), self.chrome_drop_band(dock)?, onto)
            }
            Carried::SideNav => {
                let dock = self.side_nav_drop_target(cursor)?;
                let side = |edge| match edge {
                    SideEdge::Left => "left",
                    SideEdge::Right => "right",
                };
                let onto = match dock {
                    SideDock::Window(edge) => format!("the {} of the window", side(edge)),
                    SideDock::Pane(kind, edge) => {
                        format!("the {} of {}", side(edge), panel_title(kind))
                    }
                };
                ("Navigation", self.side_nav_drop_band(dock)?, onto)
            }
        };
        // A band down a side is too narrow for a line of text: the label
        // sits beside it, inside the area the sidebar would border.
        let upright = band.height > band.width;
        let fill = iced::Color {
            a: 0.5,
            ..theme::accent()
        };
        let label = container(
            text(format!("{name} to {onto}"))
                .size(12.0)
                .font(theme::weighted_ui_font(iced::font::Weight::Bold))
                .color(theme::fg0()),
        )
        .padding([3, 10])
        .style(|_theme| container::Style {
            background: Some(theme::bg0_hard().into()),
            border: iced::Border {
                radius: theme::ui_radius_sm(),
                ..Default::default()
            },
            ..Default::default()
        });
        let slab_style = move |_theme: &iced::Theme| container::Style {
            background: Some(fill.into()),
            border: iced::Border {
                color: theme::accent_bright(),
                width: 2.0,
                radius: 0.0.into(),
            },
            ..Default::default()
        };
        if !upright {
            let slab = container(label)
                .width(Length::Fixed(band.width))
                .height(Length::Fixed(band.height))
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(slab_style);
            return Some(
                container(slab)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .padding(iced::Padding {
                        top: band.y,
                        left: band.x,
                        ..iced::Padding::ZERO
                    })
                    .boxed(),
            );
        }
        let slab = container(Space::new())
            .width(Length::Fixed(band.width))
            .height(Length::Fixed(band.height))
            .style(slab_style);
        // On the window's (or a pane's) right side the label goes left of
        // the band, where there is room for it.
        let label_on_left = band.x + band.width / 2.0 > self.window.width / 2.0;
        let label = container(label)
            .height(Length::Fixed(band.height))
            .align_y(Alignment::Center)
            .padding([0, 8]);
        let (cells, left) = if label_on_left {
            // Right-align the pair against the band's right edge.
            (
                row![
                    container(label)
                        .width(Length::Fixed(band.x))
                        .align_x(Alignment::End),
                    slab
                ],
                0.0,
            )
        } else {
            (row![slab, label], band.x)
        };
        Some(
            container(cells)
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(iced::Padding {
                    top: band.y,
                    left,
                    ..iced::Padding::ZERO
                })
                .boxed(),
        )
    }

    /// A pane's title bar: the panel's name, and the editor's controls. The
    /// bar's empty stretch between the two is the handle a pane is dragged
    /// by. Zero-high while the editor is closed.
    fn pane_title_bar(
        &self,
        pane: pane_grid::Pane,
        kind: PanelKind,
    ) -> pane_grid::TitleBar<'_, Message, Element<'_, Message>> {
        if !self.layout.editing {
            return pane_grid::TitleBar::new(Space::new().width(0.0).height(0.0).boxed());
        }
        let label = panel_title(kind);
        let title = container(
            row![
                tinted_icon(panel_icon(kind), 14.0, theme::fg2()),
                text(label)
                    .size(12.0)
                    .font(theme::weighted_ui_font(iced::font::Weight::Medium))
                    .color(theme::fg1()),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .height(Length::Fixed(PANE_TITLE_HEIGHT))
        .padding([0, 10])
        .align_y(Alignment::Center)
        .boxed();

        let mut controls = row![
            bar_button(
                "assets/icons/panel-right-open.svg",
                false,
                "Split right",
                Message::Layout(LayoutMessage::Split(pane, SplitAxis::Row)),
            ),
            bar_button(
                "assets/icons/panel-right-open.svg",
                true,
                "Split down",
                Message::Layout(LayoutMessage::Split(pane, SplitAxis::Column)),
            ),
        ]
        .spacing(2)
        .align_y(Alignment::Center);
        // Keep Size: the pane's width beside its sibling, or its height
        // above or below it, in pixels whatever the window's size. The
        // only pane has no sibling to take the rest.
        if let Some((axis, kept)) = self.pane_fixed_state(pane) {
            let across = axis == pane_grid::Axis::Vertical;
            controls = controls.push(bar_button(
                if kept {
                    "assets/icons/lock.svg"
                } else {
                    "assets/icons/lock-open.svg"
                },
                false,
                match (kept, across) {
                    (true, true) => "Width kept: let it follow the window again",
                    (true, false) => "Height kept: let it follow the window again",
                    (false, true) => "Keep this width when the window resizes",
                    (false, false) => "Keep this height when the window resizes",
                },
                Message::Layout(LayoutMessage::ToggleFixed(pane)),
            ));
        }
        // Keep Square, on a pane that shows the cover: the pane takes the
        // cover's own shape from its split and steps aside where that
        // leaves its sibling too little room, like the views' artwork
        // column.
        if matches!(kind, PanelKind::NowPlaying | PanelKind::Artwork)
            && let Some(square) = self.pane_square_state(pane)
        {
            controls = controls.push(bar_button(
                if square {
                    "assets/icons/square.svg"
                } else {
                    "assets/icons/proportions.svg"
                },
                false,
                if square {
                    "Kept square: let it follow the window again"
                } else {
                    "Keep this pane square (it hides when there is no room)"
                },
                Message::Layout(LayoutMessage::ToggleSquare(pane)),
            ));
        }
        // What a pane can hold tabs of, or be swapped for: a named panel.
        // The main view is swapped like the rest and keeps a pane to
        // itself (no tabs); an empty pane has its picker.
        match kind {
            PanelKind::View(_)
            | PanelKind::NowPlaying
            | PanelKind::Visualizer
            | PanelKind::Lyrics
            | PanelKind::Artwork
            | PanelKind::TrackInfo
            | PanelKind::MetadataStrip
            | PanelKind::SeekBar
            | PanelKind::PlayerBar
            | PanelKind::NowPlayingCard
            | PanelKind::Navigation => {
                controls = controls
                    .push(bar_button(
                        "assets/icons/plus.svg",
                        false,
                        "Add a tab",
                        Message::Layout(LayoutMessage::PickTab(pane)),
                    ))
                    .push(bar_button(
                        "assets/icons/rotate-ccw.svg",
                        false,
                        "Choose another panel",
                        Message::Layout(LayoutMessage::PickPanel(pane)),
                    ));
            }
            PanelKind::Main => {
                controls = controls.push(bar_button(
                    "assets/icons/rotate-ccw.svg",
                    false,
                    "Choose another panel",
                    Message::Layout(LayoutMessage::PickPanel(pane)),
                ));
            }
            PanelKind::Empty => {}
        }
        // Every pane closes. Closing the main pane hands the nav tabs to a
        // pane showing a pinned view (`close_main_pane`), or leaves the
        // layout without a main pane when there is none.
        controls = controls.push(bar_button(
            "assets/icons/x.svg",
            false,
            "Close pane",
            Message::Layout(LayoutMessage::Close(pane)),
        ));
        let controls = container(controls)
            .height(Length::Fixed(PANE_TITLE_HEIGHT))
            .padding([0, 6])
            .align_y(Alignment::Center)
            .boxed();

        pane_grid::TitleBar::new(title)
            .controls(pane_grid::Controls::new(controls))
            .always_show_controls()
            .style(|_theme| container::Style {
                background: Some(theme::bg1().into()),
                ..Default::default()
            })
    }
}

/// The Player Bar panel: the bar across the pane, centred in its height on
/// the bar's own background, or the Now Playing card filling it. `None` (the
/// bar is drawn elsewhere this frame) leaves the background.
///
/// While the bar is lifted over a cover (Over the Cover) the pane has no bar
/// to draw: it steps aside outside the editor, and under it says where the
/// bar went (`lifted`), so it can be removed or kept for when the setting is
/// off. A Now Playing Card pane is never lifted from: the layout lifts
/// nothing while it holds one (`layout_lifts_bar`), so `lifted` is false
/// there.
fn player_bar_pane<'a>(bar: Option<Element<'a, Message>>, lifted: bool) -> Element<'a, Message> {
    let bar = bar.unwrap_or_else(|| {
        if lifted {
            container(
                text("Over the Cover: the player bar leaves this pane")
                    .size(12)
                    .font(theme::ui_font())
                    .color(theme::fg3()),
            )
            .width(Length::Fill)
            .center_x(Length::Fill)
            .boxed()
        } else {
            Space::new().width(Length::Fill).height(0.0).boxed()
        }
    });
    container(bar)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(Alignment::Center)
        .style(|_theme| container::Style {
            background: Some(theme::bg0_hard().into()),
            ..Default::default()
        })
        .boxed()
}

/// The rows of a song's Get Info that the Track Info panel's heading
/// already shows.
const TRACK_INFO_HEADING_ROWS: [&str; 3] = ["Title", "Artist", "Album"];

/// Width of the label column in the Track Info panel's table.
const TRACK_INFO_LABEL_WIDTH: f32 = 112.0;

/// The Track Info panel's heading: the playing song as three lines (title,
/// artist, album; a station's name and what it announces) over the
/// stream's format, centred, at `scale`.
fn track_info_heading<'a>(
    lines: &crate::update::layout::TrackInfoLines,
    scale: f32,
) -> Element<'a, Message> {
    let line = |value: &str, points: f32, weight, color: iced::Color| {
        text(value.to_string())
            .size(points * scale)
            .font(theme::weighted_ui_font(weight))
            .color(color)
            .width(Length::Fill)
            .align_x(Alignment::Center)
            .wrapping(iced::widget::text::Wrapping::None)
            .ellipsis(iced::widget::text::Ellipsis::End)
            .boxed()
    };
    let mut block = column![line(
        &lines.first,
        17.0,
        iced::font::Weight::Bold,
        theme::fg0()
    )]
    .spacing(4.0 * scale)
    .align_x(Alignment::Center);
    for (value, color) in [(&lines.second, theme::fg1()), (&lines.third, theme::fg3())] {
        if !value.is_empty() {
            block = block.push(line(value, 13.0, iced::font::Weight::Medium, color));
        }
    }
    if let Some(format) = &lines.format {
        block = block
            .push(Space::new().height(4.0 * scale).boxed())
            .push(line(format, 10.5, iced::font::Weight::Medium, theme::fg4()));
    }
    block.boxed()
}

/// A value as the Track Info table shows it: a long one (a comment, an
/// embedded lyric sheet) cut at a word, as Get Info shows it before "Show
/// more". The whole text is in Get Info.
fn track_info_value(value: &str) -> Cow<'_, str> {
    use crate::widgets::info_modal::{LONG_VALUE_THRESHOLD, truncate_to_word_boundary};
    let first_line = value.lines().next().unwrap_or_default();
    if value.len() > LONG_VALUE_THRESHOLD || first_line.len() < value.len() {
        let cut = truncate_to_word_boundary(first_line, LONG_VALUE_THRESHOLD);
        Cow::Owned(format!("{cut}\u{2026}"))
    } else {
        Cow::Borrowed(value)
    }
}

/// The Track Info panel's table: one row per detail, a dimmed label beside
/// its value, hairlines between rows, scrolling when the pane is shorter
/// than the list. The look of Get Info's table, read-only.
fn track_info_table<'a>(rows: Vec<(Cow<'a, str>, Cow<'a, str>)>) -> Element<'a, Message> {
    let count = rows.len();
    let mut table = iced::widget::Column::<Element<'_, Message>>::new().width(Length::Fill);
    for (index, (label, value)) in rows.into_iter().enumerate() {
        let label = text(label)
            .size(11.0)
            .font(theme::ui_font())
            .color(theme::fg4())
            .width(Length::Fixed(TRACK_INFO_LABEL_WIDTH));
        // The check and cross Get Info draws a yes or no with.
        let value = match value.as_ref() {
            "\u{2713}" => text(value)
                .size(14.0)
                .font(theme::weighted_ui_font(iced::font::Weight::Bold))
                .color(theme::success()),
            "\u{2717}" => text(value)
                .size(14.0)
                .font(theme::weighted_ui_font(iced::font::Weight::Bold))
                .color(theme::warning()),
            _ => text(value)
                .size(12.0)
                .font(theme::ui_font())
                .color(theme::fg1()),
        }
        .width(Length::Fill)
        .wrapping(iced::widget::text::Wrapping::WordOrGlyph);
        table = table.push(
            row![label, value]
                .spacing(8.0)
                .padding([5.0, 0.0])
                .align_y(Alignment::Start)
                .boxed(),
        );
        if index + 1 < count {
            table = table.push(theme::modal_row_separator());
        }
    }
    scrollable(container(table).padding(iced::Padding {
        top: 6.0,
        bottom: 10.0,
        left: 14.0,
        right: 18.0,
    }))
    .width(Length::Fill)
    .height(Length::Fill)
    .style(crate::widgets::info_modal::table_scrollable_style)
    .boxed()
}

/// The name a pane's title bar shows for its panel.
const fn panel_title(kind: PanelKind) -> &'static str {
    match kind {
        PanelKind::Main => "Main View",
        PanelKind::View(_)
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
        | PanelKind::Empty => kind.label(),
    }
}

/// A pane's panel between the bars docked on the pane, beside the sidebar
/// docked on it. Always the same shape: a row of three (a sidebar slot, the
/// column, a sidebar slot) whose column has six children (two slots above,
/// the strip of tabs, the panel, two below); an unused slot is a zero-size
/// spacer. So the
/// panel keeps its place in the tree, and with it its widgets' state, when
/// a bar docks on the pane or leaves it.
fn pane_with_bars<'a>(
    above: Vec<Element<'a, Message>>,
    tabs: Option<Element<'a, Message>>,
    body: Element<'a, Message>,
    below: Vec<Element<'a, Message>>,
    side_nav: Option<(SideEdge, Element<'a, Message>)>,
) -> Element<'a, Message> {
    fn slots<'a>(bars: Vec<Element<'a, Message>>) -> impl Iterator<Item = Element<'a, Message>> {
        let unused = BARS_PER_EDGE.saturating_sub(bars.len());
        bars.into_iter()
            .chain((0..unused).map(|_| Space::new().width(Length::Fill).height(0.0).boxed()))
    }
    // The strip of tabs sits on the panel, inside the bars docked on the
    // pane; its slot is there (zero-high) for a pane with one panel too.
    let tabs = tabs.unwrap_or_else(|| Space::new().width(Length::Fill).height(0.0).boxed());
    let column = iced::widget::Column::with_children(
        slots(above)
            .chain(std::iter::once(tabs))
            .chain(std::iter::once(
                // Clipped to the pane: a view header's text keeps its
                // natural width, and in a narrow pane it ran on over the
                // next pane's header (the album count over the queue's
                // "Unsorted" at 700 px). `clip` bounds text and images,
                // which is what overflows here.
                container(body)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .clip(true)
                    .boxed(),
            ))
            .chain(slots(below)),
    )
    .width(Length::Fill)
    .height(Length::Fill);
    let unused = || Space::new().width(0.0).height(Length::Fill).boxed();
    let (left, right) = match side_nav {
        Some((SideEdge::Left, nav)) => (nav, unused()),
        Some((SideEdge::Right, nav)) => (unused(), nav),
        None => (unused(), unused()),
    };
    row![left, column, right]
        .width(Length::Fill)
        .height(Length::Fill)
        .boxed()
}

/// The handle the sidebar carries above it in the layout editor: as wide as
/// the sidebar, so a grip and a tooltip.
fn side_nav_handle<'a>(carried: bool) -> Element<'a, Message> {
    let (fill, ink) = if carried {
        (theme::accent_fill(), theme::on_accent_fill())
    } else {
        (theme::bg1(), theme::fg1())
    };
    let width = crate::widgets::side_nav_bar::side_nav_total_width();
    let grip = mouse_area(
        container(
            tinted_icon("assets/icons/arrow-down-up.svg", 14.0, ink)
                .rotation(iced::Radians(std::f32::consts::FRAC_PI_2)),
        )
        .width(Length::Fixed(width))
        .height(Length::Fixed(PANE_TITLE_HEIGHT))
        .center(Length::Fixed(width))
        .style(move |_theme| container::Style {
            background: Some(fill.into()),
            ..Default::default()
        }),
    )
    .on_press(Message::Layout(LayoutMessage::SideNavGrabbed))
    .interaction(if carried {
        iced::mouse::Interaction::Grabbing
    } else {
        iced::mouse::Interaction::Grab
    })
    .boxed();
    hint(
        grip,
        "Navigation: drag to the left or right of a pane, or of the window",
    )
}

/// Gap between two tabs of a strip.
const TAB_GAP: f32 = 2.0;
/// Padding on each side of a tab's content.
const TAB_PAD: f32 = 10.0;
/// Side of a tab's icon.
const TAB_ICON: f32 = 13.0;
/// Gap between a tab's icon and its name.
const TAB_LABEL_GAP: f32 = 6.0;
/// Padding on each side of the strip.
const STRIP_PAD: f32 = 4.0;
/// Text size of a tab's name.
const TAB_TEXT_SIZE: f32 = 11.0;

/// Width of `kind`'s name in its tab, measured bold (the shown tab's weight,
/// the wider of the two a tab draws in) so a strip that fits keeps fitting
/// whichever tab is up.
fn tab_name_width(kind: PanelKind) -> f32 {
    use crate::widgets::text_measure::{TextFace, text_width};
    let face = TextFace::new(
        TAB_TEXT_SIZE,
        theme::weighted_ui_font(iced::font::Weight::Bold),
    );
    text_width(kind.label(), face)
}

/// How a strip of tabs draws in the width its pane has: named tabs while
/// they fit, icons (each with its name as a tooltip) in a narrower pane,
/// and in the editor a remove button on every tab, or on the shown one
/// alone where every tab's would not fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TabStripFit {
    labels: bool,
    remove: TabRemove,
}

/// Which tabs of a strip carry a remove button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TabRemove {
    /// None: the editor is closed.
    Hidden,
    /// The shown tab's only.
    Shown,
    All,
}

impl TabStripFit {
    /// The fullest strip of `tabs` that fits `width`: names before icons,
    /// then every remove button before the shown tab's alone.
    pub(crate) fn for_width(tabs: &[PanelKind], editing: bool, width: f32) -> Self {
        let count = tabs.len() as f32;
        let gaps = TAB_GAP * (count - 1.0).max(0.0) + 2.0 * STRIP_PAD;
        let icons = count * (TAB_ICON + 2.0 * TAB_PAD) + gaps;
        let names: f32 = tabs
            .iter()
            .map(|kind| TAB_LABEL_GAP + tab_name_width(*kind))
            .sum();
        let button = BAR_BUTTON_SIZE + TAB_GAP;
        let removes: &[TabRemove] = if editing {
            &[TabRemove::All, TabRemove::Shown]
        } else {
            &[TabRemove::Hidden]
        };
        let mut fallback = Self {
            labels: false,
            remove: TabRemove::Hidden,
        };
        for labels in [true, false] {
            for remove in removes {
                let buttons = match remove {
                    TabRemove::Hidden => 0.0,
                    TabRemove::Shown => button,
                    TabRemove::All => count * button,
                };
                let needed = icons + if labels { names } else { 0.0 } + buttons;
                let fit = Self {
                    labels,
                    remove: *remove,
                };
                if needed <= width {
                    return fit;
                }
                // Nothing fits a pane this narrow: the leanest strip, clipped.
                fallback = fit;
            }
        }
        fallback
    }
}

/// The strip of tabs over a pane that holds several panels: one tab per
/// panel, the shown one lit, drawn as `fit` says the pane has room for.
fn tab_strip<'a>(
    pane: pane_grid::Pane,
    tabs: &[PanelKind],
    shown: PanelKind,
    fit: TabStripFit,
) -> Element<'a, Message> {
    let labels = fit.labels;
    let mut strip = row![].spacing(TAB_GAP).align_y(Alignment::Center);
    for kind in tabs {
        let active = *kind == shown;
        // The nav bar's own look, so one window never shows two kinds of
        // "current" and a pane's tabs read as the nav's small kin.
        let state = TabState::current(active);
        let ink = tab_look(state).ink;
        let mut content = row![tinted_icon(panel_icon(*kind), TAB_ICON, ink).boxed()]
            .spacing(TAB_LABEL_GAP)
            .align_y(Alignment::Center);
        if labels {
            content = content.push(
                text(kind.label())
                    .size(TAB_TEXT_SIZE)
                    .font(theme::weighted_ui_font(if active {
                        iced::font::Weight::Bold
                    } else {
                        iced::font::Weight::Medium
                    }))
                    .color(ink)
                    .boxed(),
            );
        }
        let mut mark = TAB_ICON;
        if labels {
            mark += TAB_LABEL_GAP + tab_name_width(*kind);
        }
        let place = TabPlace::PaneTabs;
        let cell = container(content)
            .height(Length::Fixed(TAB_STRIP_HEIGHT - 6.0))
            .padding([0.0, TAB_PAD])
            .align_y(Alignment::Center);
        let face = tab_face(cell, state, place, mark);
        let tab = mouse_area(HoverOverlay::new(face).border_radius(place.radius()))
            .on_press(Message::Layout(LayoutMessage::ShowTab(pane, *kind)))
            .interaction(iced::mouse::Interaction::Pointer)
            .boxed();
        strip = strip.push(if labels { tab } else { hint(tab, kind.label()) });
        let removable = match fit.remove {
            TabRemove::Hidden => false,
            TabRemove::Shown => active,
            TabRemove::All => true,
        };
        if removable {
            strip = strip.push(bar_button(
                "assets/icons/x.svg",
                false,
                "Remove this tab",
                Message::Layout(LayoutMessage::RemoveTab(pane, *kind)),
            ));
        }
    }
    container(strip)
        .width(Length::Fill)
        .height(Length::Fixed(TAB_STRIP_HEIGHT))
        .padding([0.0, STRIP_PAD])
        .align_y(Alignment::Center)
        .clip(true)
        .style(|_theme| container::Style {
            background: Some(theme::bg0_hard().into()),
            ..Default::default()
        })
        .boxed()
}

/// A button on a bar's handle in the layout editor.
struct HandleAction {
    icon: &'static str,
    /// Draw the glyph rotated 90° clockwise ([`bar_button`]).
    quarter_turn: bool,
    label: &'static str,
    message: Message,
}

/// The handle a bar carries above it in the layout editor: its name, a
/// stretch to drag it by, and `actions` as buttons. `moved` adds the button
/// that puts it back.
fn chrome_handle<'a>(
    chrome: Chrome,
    carried: bool,
    moved: bool,
    actions: Vec<HandleAction>,
) -> Element<'a, Message> {
    let (fill, ink) = if carried {
        (theme::accent_fill(), theme::on_accent_fill())
    } else {
        (theme::bg1(), theme::fg1())
    };
    let grip = mouse_area(
        container(
            row![
                tinted_icon("assets/icons/arrow-down-up.svg", 14.0, ink),
                text(chrome.label())
                    .size(12.0)
                    .font(theme::weighted_ui_font(iced::font::Weight::Medium))
                    .color(ink),
                text("Drag to the top or bottom of a pane, or of the window")
                    .size(11.0)
                    .font(theme::ui_font())
                    .color(if carried { ink } else { theme::fg3() }),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fixed(PANE_TITLE_HEIGHT))
        .padding([0, 10])
        .align_y(Alignment::Center)
        .clip(true),
    )
    .on_press(Message::Layout(LayoutMessage::ChromeGrabbed(chrome)))
    .interaction(if carried {
        iced::mouse::Interaction::Grabbing
    } else {
        iced::mouse::Interaction::Grab
    });
    let mut buttons = row![].spacing(2).align_y(Alignment::Center);
    for action in actions {
        buttons = buttons.push(bar_button(
            action.icon,
            action.quarter_turn,
            action.label,
            action.message,
        ));
    }
    if moved {
        buttons = buttons.push(bar_button(
            "assets/icons/rotate-ccw.svg",
            false,
            "Put it back",
            Message::Layout(LayoutMessage::DockChrome(chrome, ChromeDock::Default)),
        ));
    }
    let bar =
        row![grip.boxed(), container(buttons).padding([0, 6]).boxed()].align_y(Alignment::Center);
    container(bar)
        .width(Length::Fill)
        .height(Length::Fixed(PANE_TITLE_HEIGHT))
        .style(move |_theme| container::Style {
            background: Some(fill.into()),
            ..Default::default()
        })
        .boxed()
}

/// The narrowest pane grid whose banner still spells out how to edit: the
/// width at which the line fits beside Save, every built-in layout's chip
/// and the Navigation choices (measured live, 2026-12-05: at 1587 px the
/// line pushed Stage and Blank out of the layouts' row). Under it the line
/// gives its room to the layouts.
const BANNER_HINT_MIN_WIDTH: f32 = 1880.0;

/// The banner the editor docks above the panes: the built-in layouts, the
/// user's saved ones behind a Save chip, a line on how to edit, where the
/// navigation is (`nav_choices`, [`Nokkvi::editor_nav_choices`]), and Done.
/// `spec` is the panes on screen, `active_saved` the saved layout they are.
fn layout_edit_banner<'a>(
    spec: &str,
    saved: &SavedLayouts,
    rules: &LayoutRules,
    active_saved: Option<&str>,
    nav_choices: Vec<(&'static str, bool, Message)>,
    roomy: bool,
) -> Element<'a, Message> {
    let mut presets = row![].spacing(6).align_y(Alignment::Center);
    // The user's own first: Save and the saved layouts stay in reach in a
    // narrow window, which is where a layout for that width gets its rule.
    presets = presets.push(hint(
        chip(
            Some("assets/icons/save.svg"),
            "Save",
            false,
            false,
            Message::Layout(LayoutMessage::SaveAs),
        ),
        "Save this layout under a name",
    ));
    for layout in saved.iter() {
        // A layout the window's width switches to says at what width.
        let limit = rules.width_limit(&layout.name);
        let label = match limit {
            Some(width) => format!("{}  \u{2264}{width}", layout.name),
            None => layout.name.clone(),
        };
        presets = presets.push(
            row![
                chip(
                    None,
                    label,
                    active_saved == Some(layout.name.as_str()),
                    false,
                    Message::Layout(LayoutMessage::ApplySaved(layout.name.clone())),
                ),
                bar_button(
                    "assets/icons/monitor.svg",
                    false,
                    if limit.is_some() {
                        "Stop switching to this layout by the window's width"
                    } else {
                        "Use this layout while the window is this narrow or narrower"
                    },
                    Message::Layout(LayoutMessage::ToggleAutoWidth(layout.name.clone())),
                ),
                bar_button(
                    "assets/icons/x.svg",
                    false,
                    "Delete this saved layout",
                    Message::Layout(LayoutMessage::DeleteSaved(layout.name.clone())),
                ),
            ]
            .spacing(1)
            .align_y(Alignment::Center)
            .boxed(),
        );
    }
    presets = presets.push(
        container(Space::new().width(1.0).height(16.0))
            .style(|_theme| container::Style {
                background: Some(theme::border().into()),
                ..Default::default()
            })
            .boxed(),
    );
    for preset in LAYOUT_PRESETS {
        presets = presets.push(chip(
            None,
            preset.label,
            preset.spec == spec,
            false,
            Message::Layout(LayoutMessage::ApplyPreset(preset.key)),
        ));
    }
    let title = row![
        tinted_icon("assets/icons/panels-top-left.svg", 16.0, theme::accent()),
        text("Layout")
            .size(13.0)
            .font(theme::weighted_ui_font(iced::font::Weight::Bold))
            .color(theme::fg0()),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    // Where the navigation is (the Settings row's choices): None hides it,
    // which a blank canvas wants. No choices, no group: a Navigation pane
    // is the navigation, and nothing is left to place.
    let navigation: Element<'a, Message> = if nav_choices.is_empty() {
        iced::widget::void().boxed()
    } else {
        let mut navigation = row![
            text("Navigation")
                .size(11.0)
                .font(theme::ui_font())
                .color(theme::fg3()),
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        for (label, active, message) in nav_choices {
            navigation = navigation.push(chip(None, label, active, false, message));
        }
        navigation.boxed()
    };
    // The line on how to edit makes way for the user's own layouts, and
    // for the layouts' chips in a window with little room for them.
    let how: Element<'a, Message> = if saved.is_empty() && roomy {
        text("Drag a title bar to move a pane or a bar, a gap to resize")
            .size(11.0)
            .font(theme::ui_font())
            .color(theme::fg3())
            .boxed()
    } else {
        iced::widget::void().boxed()
    };
    // The layouts scroll sideways where they run past the banner (a narrow
    // window, many saved ones): every chip stays in reach, and Done stays.
    let layouts = scrollable(presets)
        .direction(iced::widget::scrollable::Direction::Horizontal(
            iced::widget::scrollable::Scrollbar::new()
                .width(3)
                .scroller_width(3)
                .margin(0),
        ))
        .width(Length::Fill)
        .style(theme::settings_scrollable_style);
    let bar = row![
        title,
        layouts,
        how,
        navigation,
        chip(
            Some("assets/icons/check.svg"),
            "Done",
            true,
            false,
            Message::Layout(LayoutMessage::ToggleEdit),
        ),
    ]
    .spacing(14)
    .align_y(Alignment::Center);
    container(bar)
        .width(Length::Fill)
        .height(Length::Fixed(EDIT_BANNER_HEIGHT))
        .padding([0, 12])
        .align_y(Alignment::Center)
        .style(|_theme| container::Style {
            background: Some(theme::bg0_soft().into()),
            border: iced::Border {
                color: theme::accent(),
                width: 1.0,
                radius: 0.0.into(),
            },
            ..Default::default()
        })
        .boxed()
}

/// The ring over the pane the keyboard steers. Always a layer of the pane's
/// stack (transparent when off), drawing no fill and taking no pointer.
fn focus_ring<'a>(on: bool) -> Element<'a, Message> {
    let color = if on {
        theme::accent()
    } else {
        iced::Color::TRANSPARENT
    };
    container(Space::new().width(Length::Fill).height(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_theme| container::Style {
            border: iced::Border {
                color,
                width: FOCUS_RING_WIDTH,
                radius: 0.0.into(),
            },
            ..Default::default()
        })
        .boxed()
}

/// Width of one picker chip.
const PICKER_CHIP_WIDTH: f32 = 150.0;
/// Gap between two picker chips.
const PICKER_CHIP_GAP: f32 = 6.0;
/// The most chips the picker puts side by side.
const PICKER_COLUMNS: f32 = 3.0;
/// Room between a picker's groups.
const PICKER_GROUP_GAP: f32 = 12.0;
/// Room between a group's heading and its chips.
const PICKER_HEADING_GAP: f32 = 4.0;

/// What an empty pane draws: one chip per panel it may become
/// ([`pane_picker`]).
fn empty_pane_picker<'a>(pane: pane_grid::Pane, placeable: &[PanelKind]) -> Element<'a, Message> {
    pane_picker(
        "Empty pane",
        "Choose what goes here",
        placeable,
        |kind| Message::Layout(LayoutMessage::SetPanel(pane, kind)),
        None,
    )
}

/// A pane's picker: one chip per panel in `placeable`, under the heading of
/// its group ([`picker_sections`]: Views, Playing song, Controls; every
/// heading shows, a group with nothing to offer too), each group's chips
/// wrapped into as many columns as the pane has room for (three at most),
/// then Empty where it is offered and `cancel`, a chip that leaves the
/// picker, in a row under no heading. The whole scrolls when it is taller
/// than the pane.
fn pane_picker<'a>(
    title: &'static str,
    subtitle: &'static str,
    placeable: &[PanelKind],
    pick: impl Fn(PanelKind) -> Message,
    cancel: Option<Message>,
) -> Element<'a, Message> {
    let panel_chip = |kind: PanelKind| -> Element<'a, Message> {
        container(hint(
            chip(
                Some(panel_icon(kind)),
                kind.label(),
                false,
                true,
                pick(kind),
            ),
            panel_about(kind),
        ))
        .width(Length::Fixed(PICKER_CHIP_WIDTH))
        .boxed()
    };
    // Chips side by side, wrapping onto as many lines as the width needs.
    let chip_rows = |chips: Vec<Element<'a, Message>>| -> Element<'a, Message> {
        iced::widget::Row::with_children(chips)
            .spacing(PICKER_CHIP_GAP)
            .wrap()
            .vertical_spacing(PICKER_CHIP_GAP)
            .align_x(iced::alignment::Horizontal::Center)
            .boxed()
    };
    let (groups, rest) = picker_sections(placeable);
    let mut sections = column![]
        .spacing(PICKER_GROUP_GAP)
        .width(Length::Fill)
        .align_x(Alignment::Center);
    for (group, kinds) in groups {
        let mut section = column![picker_heading(group.heading())]
            .spacing(PICKER_HEADING_GAP)
            .width(Length::Fill)
            .align_x(Alignment::Center);
        if !kinds.is_empty() {
            section = section.push(chip_rows(kinds.into_iter().map(&panel_chip).collect()));
        }
        sections = sections.push(section.boxed());
    }
    let mut last: Vec<Element<'a, Message>> = rest.into_iter().map(&panel_chip).collect();
    if let Some(cancel) = cancel {
        last.push(
            container(chip(
                Some("assets/icons/x.svg"),
                "Cancel",
                false,
                true,
                cancel,
            ))
            .width(Length::Fixed(PICKER_CHIP_WIDTH))
            .boxed(),
        );
    }
    if !last.is_empty() {
        sections = sections.push(chip_rows(last));
    }
    let picker = column![
        text(title)
            .size(14.0)
            .font(theme::weighted_ui_font(iced::font::Weight::Bold))
            .color(theme::fg1()),
        text(subtitle)
            .size(11.0)
            .font(theme::ui_font())
            .color(theme::fg3()),
        Space::new().height(6.0),
        sections,
    ]
    .spacing(6)
    .width(
        Length::Fill
            .max(PICKER_COLUMNS * PICKER_CHIP_WIDTH + (PICKER_COLUMNS - 1.0) * PICKER_CHIP_GAP),
    )
    .align_x(Alignment::Center);
    container(
        scrollable(container(picker).padding(12).center_x(Length::Fill))
            .style(theme::settings_scrollable_style),
    )
    .center(Length::Fill)
    .style(|_theme| container::Style {
        background: Some(theme::bg0_soft().into()),
        ..Default::default()
    })
    .boxed()
}

/// A group's heading in a picker: small and dim, as a menu titles a group
/// (`context_menu::menu_group_title`), centred over its chips. It wraps in
/// a pane too narrow for it rather than run past the pane's edge.
fn picker_heading<'a>(heading: &'static str) -> Element<'a, Message> {
    text(heading)
        .size(11.0)
        .font(theme::weighted_ui_font(iced::font::Weight::Medium))
        .color(theme::fg3())
        .width(Length::Fill)
        .align_x(iced::alignment::Horizontal::Center)
        .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pickers list their chips under three headings, in this order:
    /// Views, Playing song, Controls. Empty goes after them, ungrouped.
    #[test]
    fn the_picker_groups_its_panels_under_three_headings() {
        let every: Vec<PanelKind> = picker_kinds().collect();
        let (groups, rest) = picker_sections(&every);
        let headings: Vec<&str> = groups.iter().map(|(group, _)| group.heading()).collect();
        assert_eq!(headings, ["Views", "Playing song", "Controls"]);
        let mut views = vec![PanelKind::Main];
        views.extend(PaneView::ALL.map(PanelKind::View));
        views.push(PanelKind::Artwork);
        assert_eq!(groups[0].1, views);
        assert_eq!(
            groups[1].1,
            [
                PanelKind::NowPlaying,
                PanelKind::Visualizer,
                PanelKind::Lyrics,
                PanelKind::TrackInfo
            ]
        );
        assert_eq!(
            groups[2].1,
            [
                PanelKind::MetadataStrip,
                PanelKind::SeekBar,
                PanelKind::PlayerBar,
                PanelKind::NowPlayingCard,
                PanelKind::Navigation
            ]
        );
        assert!(rest.is_empty());
        // The groups are runs of the one order every picker offers.
        let grouped: Vec<PanelKind> = groups
            .iter()
            .flat_map(|(_, kinds)| kinds.iter().copied())
            .collect();
        assert_eq!(grouped, every);

        // A picker offers what may be placed: a group with nothing offered
        // keeps its heading, and Empty comes after the groups.
        let (groups, rest) = picker_sections(&[
            PanelKind::Lyrics,
            PanelKind::View(PaneView::Albums),
            PanelKind::Empty,
        ]);
        assert_eq!(
            groups,
            [
                (PickerGroup::Views, vec![PanelKind::View(PaneView::Albums)]),
                (PickerGroup::PlayingSong, vec![PanelKind::Lyrics]),
                (PickerGroup::Controls, Vec::new()),
            ]
        );
        assert_eq!(rest, [PanelKind::Empty]);
    }

    const FOUR: [PanelKind; 4] = [
        PanelKind::Lyrics,
        PanelKind::View(PaneView::Queue),
        PanelKind::Visualizer,
        PanelKind::View(PaneView::Albums),
    ];

    fn fit(labels: bool, remove: TabRemove) -> TabStripFit {
        TabStripFit { labels, remove }
    }

    #[test]
    fn a_strip_names_its_tabs_while_the_pane_is_wide_enough() {
        // Tab names are measured in the UI font.
        let _font = crate::theme::THEME_MODE_LOCK.lock();
        assert_eq!(
            TabStripFit::for_width(&FOUR, false, 600.0),
            fit(true, TabRemove::Hidden)
        );
        // A pane at its minimum width has room for the icons.
        assert_eq!(
            TabStripFit::for_width(&FOUR, false, 160.0),
            fit(false, TabRemove::Hidden)
        );
        // Two short names fit where four do not.
        assert_eq!(
            TabStripFit::for_width(&FOUR[..2], false, 170.0),
            fit(true, TabRemove::Hidden)
        );
    }

    /// Names show exactly while their measured widths fit beside the icons.
    #[test]
    fn a_strip_names_its_tabs_by_their_measured_width() {
        let _font = crate::theme::THEME_MODE_LOCK.lock();
        let two = &FOUR[..2];
        let icons = 2.0 * (TAB_ICON + 2.0 * TAB_PAD) + TAB_GAP + 2.0 * STRIP_PAD;
        let names: f32 = two
            .iter()
            .map(|kind| TAB_LABEL_GAP + tab_name_width(*kind))
            .sum();
        assert!(TabStripFit::for_width(two, false, icons + names).labels);
        assert!(!TabStripFit::for_width(two, false, icons + names - 1.0).labels);
        // A longer name needs more room than a shorter one of its strip.
        assert!(
            tab_name_width(PanelKind::Visualizer)
                > tab_name_width(PanelKind::View(PaneView::Queue))
        );
    }

    #[test]
    fn the_editor_keeps_names_before_every_remove_button() {
        // Tab names are measured in the UI font.
        let _font = crate::theme::THEME_MODE_LOCK.lock();
        assert_eq!(
            TabStripFit::for_width(&FOUR, true, 600.0),
            fit(true, TabRemove::All)
        );
        // Names and one button fit where names and four buttons do not.
        let named = TabStripFit::for_width(&FOUR, true, 400.0);
        assert_eq!(named, fit(true, TabRemove::Shown));
        // Narrower: icons, with every button while those fit.
        assert_eq!(
            TabStripFit::for_width(&FOUR, true, 260.0),
            fit(false, TabRemove::All)
        );
        assert_eq!(
            TabStripFit::for_width(&FOUR, true, 180.0),
            fit(false, TabRemove::Shown)
        );
        // Too narrow for anything: the leanest strip.
        assert_eq!(
            TabStripFit::for_width(&FOUR, true, 40.0),
            fit(false, TabRemove::Shown)
        );
    }
}
