use std::borrow::Cow;

use iced::{
    Alignment, Element, Length, Widget as _,
    font::Weight,
    widget::{container, mouse_area, pick_list, row, text},
};
// Re-export SortMode from data crate (canonical definition)
pub(crate) use nokkvi_data::types::sort_mode::SortMode;
use nokkvi_data::{types::player_settings::QueueLayout, utils::noun::Noun};

use super::{
    checkbox_dropdown::HeaderMenu,
    count_with_commas, format_count_with_commas,
    hover_overlay::HoverOverlay,
    library_filter_trigger::{LibraryCell, toolbar_library_trigger},
};
use crate::theme;

/// Wrapper used internally by `view_header` to splice action entries
/// ("Roulette", the view's own) into the sort dropdown without
/// polluting any per-view sort enum. The `current_view` is always `Mode(_)`;
/// an action only appears in the option list and is intercepted by the `pick_list` select handler so it
/// never becomes the persisted sort.
#[derive(Debug, Clone, PartialEq)]
enum SortPickerEntry<V> {
    Mode(V),
    Roulette,
    /// One of the view's own ([`ViewHeaderConfig::sort_actions`]).
    Action(&'static str),
}

impl<V: std::fmt::Display> std::fmt::Display for SortPickerEntry<V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Mode(v) => v.fmt(f),
            // Plain text — `pick_list` items render through `text(...)`
            // which has no inline SVG support; a dice icon would need a
            // separate header button rather than dropdown decoration.
            Self::Roulette => f.write_str("Roulette"),
            Self::Action(label) => f.write_str(label),
        }
    }
}

/// One optional toolbar button, rendered left-to-right in push order.
///
/// Callers push only the buttons they want — unused variants are invisible.
/// A button is data, not a finished element: [`Self::face`] says what it shows
/// to every place that draws or lists it. Adding a new button type requires
/// extending this enum and [`header_button_cells`]; views that don't want the
/// new button are completely untouched.
pub(crate) enum HeaderButton<'a, Message> {
    SortToggle(Message),
    Refresh(Message),
    CenterOnPlaying(Message),
    /// `(label, on_press)` — the plus-icon "add" button.
    Add(&'static str, Message),
    /// Anchor-icon button opening the Trawl mix builder.
    Trawl(Message),
    /// `(name, on_press)` — the pin opening the default-playlist picker, with
    /// the default playlist's name (empty when none is set).
    DefaultPlaylist(&'a str, Message),
    /// The layout the view is drawn in, stepping to the next one per press:
    /// Slots and List, and Albums in the Queue alone.
    Layout(QueueLayout, Message),
    /// A button that opens a menu of its own: the columns cog, the queue's
    /// server sync, the Playlists view's create menu.
    Menu(HeaderMenu<'a, Message>),
}

/// What a [`HeaderButton`] shows: its icon, its name, and what the name is
/// about when that changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ButtonFace<'a> {
    pub icon: &'static str,
    pub label: &'static str,
    pub detail: Option<&'a str>,
}

impl ButtonFace<'_> {
    fn tooltip(&self) -> Cow<'static, str> {
        match self.detail {
            Some(detail) => format!("{}: {detail}", self.label).into(),
            None => self.label.into(),
        }
    }
}

impl<'a, Message> HeaderButton<'a, Message> {
    /// `sort_ascending` is the toolbar's: the sort button shows the direction.
    pub(crate) fn face(&self, sort_ascending: bool) -> ButtonFace<'a> {
        let (icon, label, detail) = match self {
            Self::SortToggle(_) if sort_ascending => {
                ("assets/icons/arrow-up.svg", "Sort: Ascending", None)
            }
            Self::SortToggle(_) => ("assets/icons/arrow-down.svg", "Sort: Descending", None),
            Self::Refresh(_) => ("assets/icons/refresh-cw.svg", "Refresh Data", None),
            Self::CenterOnPlaying(_) => ("assets/icons/locate.svg", "Center on Playing", None),
            Self::Add(label, _) => ("assets/icons/plus.svg", *label, None),
            Self::Trawl(_) => ("assets/icons/anchor.svg", "Trawl — build a mix", None),
            Self::Layout(layout, _) => {
                let icon = match layout {
                    QueueLayout::Slots => "assets/icons/rows-3.svg",
                    QueueLayout::List => "assets/icons/list.svg",
                    QueueLayout::Albums => "assets/icons/disc-3.svg",
                };
                (icon, "Layout", Some(layout.as_label()))
            }
            Self::DefaultPlaylist(name, _) => {
                let detail = if name.is_empty() {
                    "(none) — click to set"
                } else {
                    *name
                };
                ("assets/icons/pin.svg", "Default Playlist", Some(detail))
            }
            Self::Menu(menu) => (menu.icon, menu.label, None),
        };
        ButtonFace {
            icon,
            label,
            detail,
        }
    }

    /// The button's row in the "more" menu: its face, but the sort row says
    /// what a click does, with the arrow it gives the list.
    fn row_face(&self, sort_ascending: bool) -> ButtonFace<'a> {
        match self {
            Self::SortToggle(_) => ButtonFace {
                icon: if sort_ascending {
                    "assets/icons/arrow-down.svg"
                } else {
                    "assets/icons/arrow-up.svg"
                },
                label: if sort_ascending {
                    "Sort Descending"
                } else {
                    "Sort Ascending"
                },
                detail: None,
            },
            Self::Refresh(_)
            | Self::CenterOnPlaying(_)
            | Self::Add(..)
            | Self::Trawl(_)
            | Self::DefaultPlaylist(..)
            | Self::Layout(..)
            | Self::Menu(_) => self.face(sort_ascending),
        }
    }

    /// Whether the Count strip shows its icon as a hint. The sort is already
    /// there as the `↓` text, and the pin and the menu buttons are left out to
    /// keep the strip short.
    fn hinted(&self) -> bool {
        match self {
            Self::Refresh(_) | Self::CenterOnPlaying(_) | Self::Add(..) | Self::Trawl(_) => true,
            Self::SortToggle(_) | Self::DefaultPlaylist(..) | Self::Layout(..) | Self::Menu(_) => {
                false
            }
        }
    }
}

/// What a toolbar's count is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counted {
    /// All there is.
    Whole,
    /// Part of it, and the count says so: the first load still runs.
    StillFilling,
    /// All that was read, while it is read again or other rows are on their way:
    /// these words stand in the count's place, in its room, so that no button
    /// moves under a pointer.
    Again(&'static str),
    /// Nothing: the list couldn't be loaded and says why in its place. "0 plays"
    /// beside that would be wrong, so there is no count.
    Failed,
    /// Nothing: the page is no list of rows to count (Stats).
    Uncounted,
    /// The same, with ListenBrainz's numbers on it: whose they are, and the day
    /// it counted them.
    ByListenBrainz(Option<nokkvi_data::types::history::Day>),
}

impl Counted {
    /// `count`, of `total` rows, as the toolbar shows it.
    fn label(self, total: usize, count: String) -> String {
        match self {
            Self::Whole | Self::Again(_) => count,
            // Before the first of its rows there is nothing to count.
            Self::StillFilling if total == 0 => "Loading...".to_owned(),
            Self::StillFilling => format!("Loading... {count}"),
            Self::Failed | Self::Uncounted => String::new(),
            Self::ByListenBrainz(counted_on) => {
                let today = nokkvi_data::types::history::Day::today();
                crate::state::counted_words(counted_on, today)
            }
        }
    }

    /// What is written over the count, in its room.
    fn over(self) -> Option<&'static str> {
        match self {
            Self::Again(words) => Some(words),
            Self::Whole
            | Self::StillFilling
            | Self::Failed
            | Self::Uncounted
            | Self::ByListenBrainz(_) => None,
        }
    }
}

/// `count` as `text` draws it, or the words `over` it at the end of its room.
fn count_or<'a, Message: 'a>(
    count: String,
    over: Option<&'static str>,
    text: impl Fn(String) -> iced::widget::Text<'a>,
) -> Element<'a, Message> {
    let Some(over) = over else {
        return text(count).boxed();
    };
    let words = text(over.to_owned())
        .wrapping(iced::widget::text::Wrapping::None)
        .ellipsis(iced::widget::text::Ellipsis::End);
    iced::widget::stack![
        text(count).color(iced::Color::TRANSPARENT),
        container(words).width(Length::Fill).align_x(Alignment::End),
    ]
    .boxed()
}

/// Configuration for [`view_header`].
///
/// `on_roulette` is NOT a button — it injects a "Roulette" entry into the
/// sort picker dropdown and is intercepted before reaching the standard
/// `on_view_selected` path. It must stay a separate field.
pub(crate) struct ViewHeaderConfig<'a, V, Message> {
    /// Where it is drawn, which sizes it.
    pub room: ToolbarRoom,
    pub current_view: V,
    pub view_options: &'a [V],
    pub sort_ascending: bool,
    pub search_query: &'a str,
    pub filtered_count: usize,
    pub total_count: usize,
    pub item_type: Noun,
    pub counted: Counted,
    /// Unique ID for this view's search input (must be `'static`).
    pub search_input_id: &'static str,
    pub on_view_selected: Box<dyn Fn(V) -> Message + 'a>,
    pub show_search: bool,
    pub on_search_change: Box<dyn Fn(String) -> Message + 'a>,
    /// Toolbar buttons, rendered in push order.
    pub buttons: Vec<HeaderButton<'a, Message>>,
    /// When `Some`, appends a "Roulette" action entry to the sort dropdown
    /// that emits this message on selection. The dropdown's persisted sort
    /// is left untouched.
    pub on_roulette: Option<Message>,
    /// The view's own actions at the end of the sort dropdown: label, message.
    pub sort_actions: Vec<(&'static str, Message)>,
    /// Auto-hide toolbar: hover-reveal callbacks. When both are `Some` the
    /// header (hairline or full) is wrapped in a `mouse_area` so entering it
    /// reveals the toolbar and leaving it collapses again. `None` (the
    /// default for non-participating headers, e.g. Similar's static label)
    /// leaves the header always-on with no hover wiring.
    pub on_hover_enter: Option<Message>,
    pub on_hover_exit: Option<Message>,
    /// Auto-hide toolbar: the sort dropdown's open/close hooks. When supplied
    /// (auto-hide on), opening the dropdown keeps the toolbar revealed while
    /// the cursor is in the open menu (off the header); `None` skips the wiring.
    pub on_dropdown_open: Option<Message>,
    pub on_dropdown_close: Option<Message>,
    /// Count strip only: total duration (seconds) of the shown items, appended
    /// to the count as e.g. "12 songs · 47m". `None` (or 0) shows no duration —
    /// used for views whose items carry no duration (Artists, Genres, Radios).
    pub total_duration_secs: Option<u64>,
    /// When `Some`, the sort dropdown shows this grayed placeholder text instead
    /// of `current_view`, and no entry is marked selected. Used by the Queue
    /// view to render "Unsorted" until the user applies a queue sort (the queue
    /// takes its order from whatever populated it, so a remembered mode would
    /// misrepresent the actual order). All other views pass `None`.
    pub sort_placeholder: Option<&'a str>,
    /// The library picker at the toolbar's right end, behind a divider, on
    /// the one toolbar that carries it (`Nokkvi::library_picker`). It is past
    /// the count and gives no room up: a filter that is on stays marked.
    pub library_picker: Option<LibraryCell<Message>>,
    /// The "more" button a toolbar on a line it shares with the tabs folds its
    /// buttons into where they have no room; `None` for a toolbar that is
    /// never on one (Similar's).
    pub more: Option<MoreMenu<'a, Message>>,
}

/// The "more" button of a toolbar on a shared line: what opens and closes it,
/// and its bounds while its menu is open.
pub(crate) struct MoreMenu<'a, Message> {
    pub on_open_change: Box<dyn Fn(Option<iced::Rectangle>) -> Message + 'a>,
    pub open_at: Option<iced::Rectangle>,
}

impl<'a, Message: 'a> MoreMenu<'a, Message> {
    /// `view`'s, through its page's `SetOpenMenu`.
    pub(crate) fn of(
        view: crate::View,
        on_set_open_menu: fn(Option<crate::app_message::OpenMenu>) -> Message,
        open_at: Option<iced::Rectangle>,
    ) -> Self {
        Self {
            on_open_change: Box::new(move |bounds| {
                on_set_open_menu(bounds.map(|trigger_bounds| {
                    crate::app_message::OpenMenu::ToolbarMore {
                        view,
                        trigger_bounds,
                    }
                }))
            }),
            open_at,
        }
    }
}

/// The "more" button's icon and name.
const MORE_ICON: &str = "assets/icons/ellipsis-vertical.svg";
const MORE_LABEL: &str = "More";
/// How much larger than the other buttons' glyphs the "more" dots are (px).
const MORE_ICON_GROWTH: f32 = 4.0;
/// The glyph the sort control shows in place of its name on a folded line:
/// the arrows of a sort, not the funnel of a filter (the design judge read
/// that one as a filter beside the search).
const SORT_GLYPH: &str = "assets/icons/arrow-down-up.svg";

impl<V, Message> ViewHeaderConfig<'_, V, Message> {
    /// Width the library picker takes with its divider; zero where this
    /// toolbar has none.
    pub(crate) fn library_picker_width(&self) -> f32 {
        self.library_picker
            .as_ref()
            .map_or(0.0, |cell| cell.width(self.room) + 1.0)
    }
}

/// View-header height — `bg0_hard()` strip with sided-border cells
/// (50 px matches the design's `.nk-controls` row). Rendered identically in
/// flat and rounded modes: the surrounding pill chrome looked out of place
/// stacked above the slot-list shell, so the header keeps its flat
/// treatment regardless of the global rounded-mode toggle.
///
/// Exposed to `slot_list::view_header_chrome()` so the slot-count math
/// derives from this single source of truth.
pub(crate) const HEADER_HEIGHT: f32 = 50.0;

/// Height of the 1 px `theme::border()` sibling separator rendered below the
/// header strip. Counted as part of the header's chrome footprint so callers
/// that stack additional bars below (queue edit-mode, playlist-context) can
/// add their own bars onto a chrome total that already accounts for the
/// separator under the view-header itself.
pub(crate) const HEADER_BOTTOM_SEPARATOR: f32 = 1.0;

/// Width of the centered accent "grip" bar drawn on the collapsed auto-hide
/// toolbar when `theme::is_autohide_toolbar_grip()` is set — a "hover here"
/// hint. The collapsed strip's height is user-configurable via
/// `theme::autohide_toolbar_height_px()` (chrome total derived in
/// `slot_list::collapsed_view_header_chrome()`).
const GRIP_WIDTH: f32 = 44.0;
/// Thickness of the grip bar. Stays within the smallest configurable collapsed
/// height (4 px) with margin to spare.
const GRIP_HEIGHT: f32 = 2.0;

/// Invisible top catch-zone height for the "Hidden" collapsed appearance —
/// visually nothing, but still a (thin) mouse hover target so a flick to the
/// top edge reveals the toolbar. Exposed for `slot_list::collapsed_view_header_chrome`.
pub(crate) const HIDDEN_CATCH_HEIGHT: f32 = 3.0;

/// Height of the "Count strip" collapsed appearance — a slim read-only strip
/// echoing the current sort + item count. Exposed for the chrome math.
pub(crate) const COUNT_STRIP_HEIGHT: f32 = 24.0;

/// Pixel-perfect cell width for header icon buttons. Mirrors
/// `.nk-ctrl-btn { width: 44px }` from the design CSS: the divider hairlines
/// on either side of the cell already separate it from its neighbors.
pub(crate) const ICON_CELL_WIDTH: f32 = 44.0;

/// Min-width of the sort-dropdown cell. Matches
/// `.nk-ctrl-sort { min-width: 130px }`.
pub(crate) const SORT_CELL_MIN_WIDTH: f32 = 130.0;

/// The space a toolbar is drawn in. Its cells, its fits and the place every
/// menu hangs from follow it, so one toolbar can be a page's own header or
/// share a taller line.
///
/// The Full toolbar is only ever a page's header: the room sizes its button
/// cells, and the rest of it is [`HEADER_HEIGHT`] by design.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToolbarRoom {
    /// The toolbar's width, which the queue's playlist name is fitted to.
    pub width: f32,
    /// The height of the toolbar and of the buttons on it. The Compact
    /// search field is centered in it at its own height.
    pub height: f32,
    /// The width of one button's cell.
    pub cell_width: f32,
    /// The Compact toolbar's layout, parts and inks, or the Full one's.
    pub compact: bool,
    /// The slim strip: the Compact toolbar always, and in the Full one's place
    /// while auto-hide has it out of the way (`CollapsedAppearance`). The
    /// page's chrome says so once a frame, because the list is sized for it.
    pub collapsed: bool,
    /// Whether the toolbar draws the hairline under itself.
    pub ruled: bool,
    /// The part of `width` a line lent a search in use: the icon form's name
    /// slot. The fold and the playlist's name at rest leave it out, so a
    /// focus never folds the tools or moves the name.
    pub lent: f32,
}

impl ToolbarRoom {
    /// A page's own header, `width` wide, in the toolbar style in use.
    /// `hidden` is the chrome's `toolbar_collapsed`.
    pub(crate) fn header(width: f32, hidden: bool) -> Self {
        let compact = theme::is_toolbar_compact();
        let (height, cell_width) = if compact {
            (COUNT_STRIP_HEIGHT, COMPACT_CELL_WIDTH)
        } else {
            (HEADER_HEIGHT, ICON_CELL_WIDTH)
        };
        Self {
            width,
            height,
            cell_width,
            compact,
            collapsed: compact || hidden,
            ruled: true,
            lent: 0.0,
        }
    }

    /// `width` of a line `height` tall that the toolbar shares with the
    /// navigation's tabs: Compact whatever the style in use, its cells a
    /// little wider for the height, and the line rules itself.
    pub(crate) const fn line(width: f32, height: f32) -> Self {
        Self {
            width,
            height,
            cell_width: LINE_CELL_WIDTH,
            compact: true,
            collapsed: true,
            ruled: false,
            lent: 0.0,
        }
    }

    /// The room with `lent` of its width lent to a search in use.
    pub(crate) const fn lending(self, lent: f32) -> Self {
        Self { lent, ..self }
    }

    /// The width the toolbar has at rest: without what a search borrowed.
    pub(crate) fn at_rest_width(self) -> f32 {
        (self.width - self.lent).max(0.0)
    }

    /// Whether the toolbar shares a line with the navigation's tabs: its parts
    /// then stand at the line's far end.
    pub(crate) const fn on_line(self) -> bool {
        !self.ruled
    }

    /// The side padding of a text cell of the Compact toolbar. On a shared
    /// line it is the tabs' own.
    const fn text_pad(self) -> f32 {
        if self.on_line() {
            LINE_TEXT_PAD as f32
        } else {
            14.0
        }
    }

    /// What the Compact sort control keeps before its own inset, for its name
    /// to start [`Self::text_pad`] from the cell's edge.
    const fn sort_lead(self) -> f32 {
        self.text_pad() - COMPACT_SORT_INSET
    }

    /// What it keeps after the name. On a shared line the direction arrow's
    /// wider cell has most of the gap in it already.
    const fn sort_trail(self) -> f32 {
        if self.on_line() {
            3.0
        } else {
            COMPACT_SORT_INSET
        }
    }

    /// Edge of a glyph on the Compact toolbar.
    pub(crate) const fn glyph(self) -> f32 {
        if self.on_line() { 14.0 } else { HINT_ICON_SIZE }
    }

    /// The open stretch before the tools, as `(wanted, least)`. The queue's
    /// playlist name is fitted to leave the first and gives way, the count
    /// after it, before there is less than the second.
    pub(crate) const fn open_stretch(self) -> (f32, f32) {
        if self.on_line() {
            (LINE_OPEN_STRETCH, LINE_OPEN_STRETCH_LEAST)
        } else {
            (0.0, 0.0)
        }
    }

    /// The rule between two groups of cells: the tone of the hairline under
    /// the toolbar, or on a shared line one raised from its ground. That line
    /// has too many groups to read without seeing where they part.
    fn divider(self) -> iced::Color {
        if self.on_line() {
            theme::bg2()
        } else {
            theme::border()
        }
    }

    /// The width the search field keeps while it rests here.
    pub(crate) const fn resting_search(self) -> f32 {
        if self.on_line() {
            LINE_SEARCH_IDLE_W
        } else {
            COMPACT_SEARCH_IDLE_W
        }
    }

    /// One button's cell in this room.
    pub(crate) fn icon_cell(self) -> IconCell {
        let look = if self.compact {
            IconCell {
                icon: self.glyph(),
                ink: theme::fg3(),
                ..IconCell::full()
            }
        } else {
            IconCell::full()
        };
        IconCell {
            width: self.cell_width,
            height: self.height,
            // On the line the tabs are above nothing but the window's edge:
            // a tip over a button would cover them.
            tip_below: self.on_line(),
            ..look
        }
    }
}

/// The size and ink of one icon button.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct IconCell {
    /// Edge of the glyph.
    pub icon: f32,
    pub width: f32,
    pub height: f32,
    pub ink: iced::Color,
    /// Whether the button's tooltip hangs under it rather than over it.
    pub tip_below: bool,
}

impl IconCell {
    /// Where the button's tooltip goes.
    pub(crate) fn tip(self) -> iced::widget::tooltip::Position {
        if self.tip_below {
            iced::widget::tooltip::Position::Bottom
        } else {
            iced::widget::tooltip::Position::Top
        }
    }
}

impl IconCell {
    /// The Full toolbar's cell, whatever the style in use: for a bar that is
    /// no view header (the rules editor's preview pane).
    pub(crate) fn full() -> Self {
        Self {
            icon: 18.0,
            width: ICON_CELL_WIDTH,
            height: HEADER_HEIGHT,
            ink: theme::fg0(),
            tip_below: false,
        }
    }
}

/// One action of a merged [`HeaderIdentity`]: a [`header_icon_cell`] beside
/// the identity while the Full toolbar is revealed.
pub(crate) struct HeaderAction<Message> {
    pub icon: &'static str,
    pub tooltip: &'static str,
    pub on_press: Message,
}

/// An identity merged into the toolbar: the Queue's "Playing From" playlist.
///
/// `cell` (cover + name, built by the caller for the current collapse state)
/// leads both the Count strip and the revealed toolbar, divided from the sort
/// control, at the same widget-tree path in each so its hover `mouse_area`
/// keeps its state across the reveal. `actions` follow it in the revealed
/// toolbar only; `below` (the hover detail block) renders under that toolbar.
/// The Hairline and Hidden appearances keep their own minimal look and show
/// no identity.
pub(crate) struct HeaderIdentity<'a, Message> {
    pub cell: Element<'a, Message>,
    /// The Full toolbar's cells for it. On the Compact toolbar the identity
    /// is a menu button that holds them (`views::queue::playlist_menu`), and
    /// the Count strip has none.
    pub actions: Vec<HeaderAction<Message>>,
    /// Drop the revealed toolbar's count cell to make room (narrow pane);
    /// the Count strip keeps its count.
    pub hide_count: bool,
    pub below: Option<Element<'a, Message>>,
    /// The cell's narrowest form (its cover alone), which a toolbar on a
    /// shared line keeps before it folds its buttons away.
    pub least_width: f32,
}

/// ViewHeader component - horizontal bar with view selector, sort, search, and count
/// Generic over sort mode V to support different view enums (Albums, Queue, etc.)
pub(crate) fn view_header<
    'a,
    Message: 'a + Clone,
    V: 'a + std::fmt::Display + Clone + PartialEq,
>(
    config: ViewHeaderConfig<'a, V, Message>,
) -> Element<'a, Message> {
    view_header_with_identity(config, None)
}

/// What a page draws in its header's place while its toolbar is on a line
/// outside the page: nothing, in the header's own slot, so the select-all bar
/// and the list under it keep their places in the widget tree (and their
/// state) when the toolbar moves.
pub(crate) fn header_left_out<'a, Message: 'a>() -> Element<'a, Message> {
    iced::widget::Space::new()
        .width(Length::Fill)
        .height(Length::Fixed(0.0))
        .boxed()
}

/// [`view_header`] with an optional [`HeaderIdentity`] merged into the bar.
pub(crate) fn view_header_with_identity<
    'a,
    Message: 'a + Clone,
    V: 'a + std::fmt::Display + Clone + PartialEq,
>(
    config: ViewHeaderConfig<'a, V, Message>,
    identity: Option<HeaderIdentity<'a, Message>>,
) -> Element<'a, Message> {
    let count_strip = CountStripParts::new(&config);
    let folded = line_folds(
        &config,
        identity
            .as_ref()
            .map_or(0.0, |identity| identity.least_width),
    );
    let ViewHeaderConfig {
        room,
        current_view,
        view_options,
        sort_ascending,
        search_query,
        filtered_count,
        total_count,
        item_type,
        counted,
        search_input_id,
        on_view_selected,
        show_search,
        on_search_change,
        buttons,
        on_roulette,
        sort_actions,
        on_hover_enter,
        on_hover_exit,
        on_dropdown_open,
        on_dropdown_close,
        total_duration_secs: _,
        sort_placeholder,
        library_picker,
        more,
    } = config;

    // Compact style: the one-line strip is the toolbar itself, at one height
    // whatever the pointer does, so the hover and dropdown reveal hooks don't
    // apply.
    if room.compact {
        return compact_toolbar(
            CompactParts {
                room,
                current_view,
                view_options,
                sort_ascending,
                search_query,
                search_input_id,
                on_view_selected,
                show_search,
                on_search_change,
                buttons,
                on_roulette,
                sort_actions,
                sort_placeholder,
                library_picker,
                count: count_strip.count,
                count_alone: count_strip.count_alone,
                over: count_strip.over,
                folded: folded.then_some(more).flatten(),
            },
            identity,
        );
    }

    // Auto-hide collapsed state: render only a thin `bg0_hard()` sliver (plus
    // the usual bottom separator) standing in for the full toolbar, wrapped in
    // the same hover zone so entering it reveals the toolbar. The chrome math
    // reserves only this configured height, so the slot list reclaims the
    // freed space while hidden. An optional centered accent grip bar hints
    // that the strip is interactive.
    if room.collapsed {
        use nokkvi_data::types::player_settings::CollapsedAppearance;
        let collapsed_el: Element<'a, Message> = match theme::autohide_collapsed_appearance() {
            // Hairline: a thin `bg0_hard` sliver (configurable height) with an
            // optional centered accent grip bar.
            CollapsedAppearance::Hairline => {
                let height = f32::from(theme::autohide_toolbar_height_px());
                let inner: Element<'a, Message> = if theme::is_autohide_toolbar_grip() {
                    container(
                        container(iced::widget::Space::new())
                            .width(Length::Fixed(GRIP_WIDTH))
                            .height(Length::Fixed(GRIP_HEIGHT))
                            .style(|_| container::Style {
                                background: Some(theme::accent_fill().into()),
                                border: iced::Border {
                                    radius: (GRIP_HEIGHT / 2.0).into(),
                                    ..Default::default()
                                },
                                ..Default::default()
                            }),
                    )
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center)
                    .boxed()
                } else {
                    iced::widget::Space::new().boxed()
                };
                let strip = container(inner)
                    .width(Length::Fill)
                    .height(Length::Fixed(height))
                    .style(|_| container::Style {
                        background: Some(theme::bg0_hard().into()),
                        ..Default::default()
                    });
                iced::widget::column![strip, collapsed_separator()].boxed()
            }
            // Hidden: visually nothing — but a thin transparent strip still
            // catches a mouse flick to the top edge (hotkeys reveal it too).
            // No separator, so the list reads as reclaiming the whole top.
            CollapsedAppearance::Hidden => iced::widget::Space::new()
                .width(Length::Fill)
                .height(Length::Fixed(HIDDEN_CATCH_HEIGHT))
                .boxed(),
            // Count strip: a slim read-only strip echoing the current sort +
            // direction (left) and the item count (right).
            CollapsedAppearance::CountStrip => {
                let CountStripParts {
                    label,
                    hints,
                    count,
                    // The read-only strip has no field to make room for.
                    count_alone: _,
                    over,
                } = count_strip;
                let strip_text = |s: String| {
                    container(
                        text(s)
                            .size(STRIP_TEXT_SIZE)
                            .font(theme::ui_font())
                            .color(theme::fg2())
                            .wrapping(iced::widget::text::Wrapping::None),
                    )
                    .padding([0, 14])
                    .align_y(Alignment::Center)
                    .height(Length::Fill)
                };
                let mut strip_row = iced::widget::Row::<Element<'_, _>>::new()
                    .align_y(Alignment::Center)
                    .height(Length::Fill);
                // A merged identity leads the strip in the same slot shape as in
                // the revealed toolbar (a row led by the divided cell), so its
                // hover `mouse_area` keeps its state across the reveal.
                if let Some(identity) = identity {
                    strip_row = strip_row.push(
                        iced::widget::Row::new()
                            .height(Length::Fill)
                            .push(wrap_header_cell(identity.cell, true))
                            .boxed(),
                    );
                }
                strip_row = strip_row
                    .push(strip_text(label).boxed())
                    .push(
                        row(hints.into_iter().map(hint_icon))
                            .spacing(HINT_SPACING)
                            .align_y(Alignment::Center)
                            .height(Length::Fill)
                            .boxed(),
                    )
                    .push(iced::widget::Space::new().width(Length::Fill).boxed())
                    .push(strip_text(over.map_or(count, str::to_owned)).boxed());
                let strip = container(strip_row)
                    .width(Length::Fill)
                    .height(Length::Fixed(COUNT_STRIP_HEIGHT))
                    .style(|_| container::Style {
                        background: Some(theme::bg0_hard().into()),
                        ..Default::default()
                    });
                iced::widget::column![strip, collapsed_separator()].boxed()
            }
        };
        return maybe_hover_wrap(collapsed_el, on_hover_enter, on_hover_exit);
    }

    // All header cells size to `HEADER_HEIGHT`; the previous `cell_height`
    // local was just a rename for the same value (see audit #M-P2-3).

    let view_selector: Element<'a, Message> = if view_options.is_empty() {
        // Static label cell — rendered when the view supplies no sort
        // options (e.g. Settings, Login).
        container(
            text(current_view.to_string())
                .size(12.0)
                .font(theme::weighted_ui_font(Weight::Medium))
                .color(theme::fg0())
                .wrapping(iced::widget::text::Wrapping::None)
                .ellipsis(iced::widget::text::Ellipsis::End),
        )
        .padding([0, 14])
        .width(Length::Fit.max(300.0))
        .align_y(Alignment::Center)
        .height(Length::Fixed(HEADER_HEIGHT))
        .boxed()
    } else {
        // Wrap V into SortPickerEntry so we can splice a trailing
        // "Roulette" action without polluting the per-view sort enum.
        let entries = sort_entries(view_options, on_roulette.is_some(), &sort_actions);
        let select_handler = sort_select_handler(on_view_selected, on_roulette, sort_actions);

        // The pick_list itself is transparent — the surrounding cell
        // wrapper supplies the divider hairline (flat) or capsule
        // (rounded). Hover/open accent shows on the dropdown's own
        // border so the affordance stays discoverable.
        //
        // When `sort_placeholder` is set (queue with no applied sort), no entry
        // is marked selected and iced renders the placeholder text grayed via
        // `placeholder_color` below.
        let selected = match sort_placeholder {
            Some(_) => None,
            None => Some(SortPickerEntry::Mode(current_view)),
        };
        let mut sort_picker = pick_list(
            selected,
            Cow::<'a, [SortPickerEntry<V>]>::Owned(entries),
            |entry: &SortPickerEntry<V>| entry.to_string(),
        )
        .placeholder(sort_placeholder.unwrap_or_default())
        .on_select(select_handler)
        .width(Length::Shrink)
        .text_size(12.0)
        .font(theme::weighted_ui_font(Weight::Medium))
        .padding([8, 12])
        .style(move |_theme, status| pick_list::Style {
            text_color: theme::fg0(),
            placeholder_color: theme::fg4(),
            handle_color: theme::fg4(),
            background: iced::Color::TRANSPARENT.into(),
            border: iced::Border {
                color: match status {
                    pick_list::Status::Active | pick_list::Status::Disabled => {
                        iced::Color::TRANSPARENT
                    }
                    pick_list::Status::Hovered | pick_list::Status::Opened { .. } => {
                        theme::accent_bright()
                    }
                },
                width: 1.0,
                radius: 0.0.into(),
            },
        })
        .menu_style(sort_menu_style);
        // Auto-hide: opening the dropdown keeps the toolbar revealed while the
        // cursor is in the menu (off the header); closing drops the lock.
        if let Some(msg) = on_dropdown_open {
            sort_picker = sort_picker.on_open(msg);
        }
        if let Some(msg) = on_dropdown_close {
            sort_picker = sort_picker.on_close(msg);
        }
        container(crate::widgets::dropdown::Dropdown::new(sort_picker).press_through())
            .height(Length::Fixed(HEADER_HEIGHT))
            .align_y(Alignment::Center)
            .padding([0, 6])
            .boxed()
    };

    let button_cells = header_button_cells(buttons, sort_ascending, room);

    let search_field: Option<Element<'a, Message>> = if show_search {
        let bar = crate::widgets::search_bar::search_bar(
            search_query,
            "Search...",
            search_input_id,
            on_search_change,
            None,
        );
        Some(
            container(bar)
                .width(Length::Fill)
                .height(Length::Fixed(HEADER_HEIGHT))
                .align_y(Alignment::Center)
                .padding(iced::Padding {
                    top: 0.0,
                    right: 8.0,
                    bottom: 0.0,
                    left: 8.0,
                })
                .boxed(),
        )
    } else {
        None
    };

    let count_text = counted.label(
        total_count,
        count_label(
            filtered_count,
            total_count,
            item_type,
            !search_query.is_empty(),
        ),
    );

    let count_cell: Element<'a, Message> =
        container(count_or(count_text, counted.over(), |words| {
            text(words)
                .size(12.0)
                .font(theme::weighted_ui_font(Weight::Medium))
                .color(theme::fg2())
                .width(Length::Shrink)
        }))
        .padding([0, 14])
        .height(Length::Fixed(HEADER_HEIGHT))
        .align_y(Alignment::Center)
        .boxed();

    // Wrap the sort-dropdown cell with a sided-border divider. Pinning to
    // a fixed `SORT_CELL_MIN_WIDTH` matches the design's
    // `.nk-ctrl-sort { min-width: 130px }` and keeps the rest of the row
    // aligned across views with different sort-mode labels. The static-label
    // branch (Similar's "similar to: …" / "top songs: …") instead shrinks to
    // content up to the inner container's `max_width(300)` — dynamic labels
    // are longer than the dropdown cells and would otherwise ellipsize to a
    // single letter inside the 130 px fixed cell.
    let view_selector_cell: Element<'a, Message> = wrap_header_cell(
        if view_options.is_empty() {
            view_selector
        } else {
            container(view_selector)
                .width(Length::Fixed(SORT_CELL_MIN_WIDTH))
                .boxed()
        },
        true,
    );

    // Build the row of cells. No inter-cell spacing — adjacent sided
    // borders touch to form the sided-divider rhythm.
    let mut header_row = row![].align_y(Alignment::Center).spacing(0.0);

    let (lead_slot, hide_count, below): (Element<'a, Message>, _, _) = match identity {
        // A merged identity leads the bar with its actions right after it,
        // all in one slot, so the search input's child index (and its
        // `text_input` state) holds when a playlist starts or stops.
        Some(identity) => {
            let mut slot = iced::widget::Row::new()
                .height(Length::Fill)
                .push(wrap_header_cell(identity.cell, true));
            for action in identity.actions {
                slot = slot.push(wrap_header_cell(
                    header_icon_cell(
                        room.icon_cell(),
                        action.icon,
                        action.tooltip,
                        action.on_press,
                    ),
                    true,
                ));
            }
            (slot.boxed(), identity.hide_count, identity.below)
        }
        None => (iced::widget::Space::new().boxed(), false, None),
    };
    let hide_count = hide_count || counted == Counted::Failed;
    header_row = header_row.push(lead_slot);
    header_row = header_row.push(view_selector_cell);
    for cell in button_cells {
        header_row = header_row.push(wrap_header_cell(cell, true));
    }
    // The cell before the count loses its divider when the count goes, which
    // a search can flip mid-type ("59 songs" → "12 of 59 songs" is wider), so
    // it keeps one tree shape either way and the search input keeps its focus.
    let has_library_picker = library_picker.is_some();
    let divide_search = !hide_count || has_library_picker;
    if let Some(search_element) = search_field {
        header_row = header_row.push(divided_header_cell(search_element, divide_search));
    } else {
        // No search bar — push a flex spacer so the count cell still ends
        // up flush-right. The spacer is wrapped to provide the divider
        // before the count.
        header_row = header_row.push(divided_header_cell(
            iced::widget::Space::new()
                .width(Length::Fill)
                .height(Length::Fixed(HEADER_HEIGHT))
                .boxed(),
            divide_search,
        ));
    }
    // The row ends with the count, or with the library picker after it: the
    // last cell has no trailing divider.
    if !hide_count {
        header_row = header_row.push(wrap_header_cell(count_cell, has_library_picker));
    }
    header_row = header_row.extend(library_picker.map(|cell| toolbar_library_trigger(cell, room)));
    // The identity's detail block sits under the toolbar on its surface,
    // split from it by a hairline.
    let below = below.map(|detail| {
        iced::widget::column![
            container(iced::widget::Space::new())
                .width(Length::Fill)
                .height(Length::Fixed(HEADER_BOTTOM_SEPARATOR))
                .style(|_| container::Style {
                    background: Some(theme::border().into()),
                    ..Default::default()
                }),
            container(detail)
                .width(Length::Fill)
                .style(|_| container::Style {
                    background: Some(theme::bg0_hard().into()),
                    ..Default::default()
                }),
        ]
    });

    // A bg0_hard() strip plus a 1 px theme::border() sibling separator
    // below it. Using a sibling line instead of the container's `border`
    // field avoids ringing the header with a 4-sided dark frame (Iced's
    // `Border` width applies uniformly to all sides).
    let full: Element<'a, Message> = iced::widget::column![
        container(
            header_row
                .width(Length::Fill)
                .height(Length::Fixed(HEADER_HEIGHT)),
        )
        .width(Length::Fill)
        .height(Length::Fixed(HEADER_HEIGHT))
        .style(|_| container::Style {
            background: Some(theme::bg0_hard().into()),
            ..Default::default()
        }),
    ]
    .push(below.boxed())
    .push(
        container(iced::widget::Space::new())
            .width(Length::Fill)
            .height(Length::Fixed(1.0))
            .style(|_| container::Style {
                background: Some(theme::border().into()),
                ..Default::default()
            })
            .boxed(),
    )
    .boxed();

    // When auto-hide is active (hover callbacks supplied), wrap the revealed
    // toolbar in the same hover zone so leaving it collapses again. Search
    // focus / an active query keep it revealed via `toolbar_revealed()`, so
    // the toolbar won't vanish mid-type even if the cursor wanders off.
    maybe_hover_wrap(full, on_hover_enter, on_hover_exit)
}

/// The sort dropdown's entries: the view's modes, then the actions the view
/// offers.
fn sort_entries<V: Clone, Message>(
    view_options: &[V],
    roulette: bool,
    actions: &[(&'static str, Message)],
) -> Vec<SortPickerEntry<V>> {
    let mut entries: Vec<SortPickerEntry<V>> = view_options
        .iter()
        .cloned()
        .map(SortPickerEntry::Mode)
        .collect();
    if roulette {
        entries.push(SortPickerEntry::Roulette);
    }
    entries.extend(
        actions
            .iter()
            .map(|(label, _)| SortPickerEntry::Action(label)),
    );
    entries
}

/// What a pick in the sort dropdown sends: the view's own message for a mode,
/// the action's own message for a spliced entry.
fn sort_select_handler<'a, V: 'a, Message: Clone + 'a>(
    on_view_selected: Box<dyn Fn(V) -> Message + 'a>,
    on_roulette: Option<Message>,
    sort_actions: Vec<(&'static str, Message)>,
) -> impl Fn(SortPickerEntry<V>) -> Message + 'a {
    move |entry| match entry {
        SortPickerEntry::Mode(v) => on_view_selected(v),
        SortPickerEntry::Roulette => on_roulette
            .clone()
            .expect("Roulette entry only present when on_roulette is Some"),
        SortPickerEntry::Action(picked) => sort_actions
            .iter()
            .find(|(label, _)| *label == picked)
            .map(|(_, message)| message.clone())
            .expect("an action entry comes from sort_actions"),
    }
}

/// The sort dropdown's menu, shared by the Full and Compact toolbars.
fn sort_menu_style(_theme: &iced::Theme) -> iced::widget::overlay::menu::Style {
    iced::widget::overlay::menu::Style {
        text_color: theme::fg0(),
        background: theme::bg1().into(),
        border: iced::Border {
            color: theme::border(),
            width: 1.0,
            radius: 0.0.into(),
        },
        selected_text_color: theme::on_accent_fill(),
        selected_background: theme::accent_fill().into(),
        shadow: iced::Shadow::default(),
    }
}

/// Render each requested toolbar button into a cell of `room`'s, in the
/// caller's push order.
fn header_button_cells<'a, Message: Clone + 'a>(
    buttons: Vec<HeaderButton<'a, Message>>,
    sort_ascending: bool,
    room: ToolbarRoom,
) -> Vec<Element<'a, Message>> {
    let cell = room.icon_cell();
    buttons
        .into_iter()
        .map(|button| {
            let face = button.face(sort_ascending);
            match button {
                HeaderButton::SortToggle(on_press)
                | HeaderButton::Refresh(on_press)
                | HeaderButton::CenterOnPlaying(on_press)
                | HeaderButton::Add(_, on_press)
                | HeaderButton::Trawl(on_press)
                | HeaderButton::Layout(_, on_press)
                | HeaderButton::DefaultPlaylist(_, on_press) => {
                    header_icon_cell(cell, face.icon, &face.tooltip(), on_press)
                }
                // Height-locked so the menu's own trigger lines up with the
                // row's cell rhythm.
                HeaderButton::Menu(menu) => container(menu.button(cell).boxed())
                    .height(Length::Fixed(cell.height))
                    .align_y(Alignment::Center)
                    .boxed(),
            }
        })
        .collect()
}

/// Width of one icon cell of the Compact toolbar (a 13 px glyph in a 24 px
/// tall press target).
const COMPACT_CELL_WIDTH: f32 = 24.0;
/// The same cell on a line the toolbar shares with the navigation's tabs,
/// and the icon tabs' cell there (`nav_bar`'s `LINE_ICON_PAD` is read off it).
pub(crate) const LINE_CELL_WIDTH: f32 = 28.0;
/// Narrowest the Compact toolbar's search field is counted at when a caller
/// fits other content beside it.
const COMPACT_SEARCH_MIN_W: f32 = 96.0;
/// The width the Compact toolbar's search field keeps while it is in use
/// (focused, or holding a query). On a strip that cannot give it that beside
/// the controls and the count, the controls step aside until the search ends.
const COMPACT_SEARCH_ROOMY_W: f32 = 160.0;
/// The width the Compact toolbar's search field keeps while it rests: its
/// magnifier, in the short box a pointer over it draws. The count stays beside
/// a resting field this narrow, because a click or `/` gives the field the
/// controls' room.
const COMPACT_SEARCH_IDLE_W: f32 =
    2.0 * crate::widgets::search_bar::COMPACT_SEARCH_INSET + 2.0 * COMPACT_SEARCH_PAD;
/// The same on a line the toolbar shares with the navigation's tabs, where the
/// tools stand together: the magnifier in a cell like a button's.
const LINE_SEARCH_IDLE_W: f32 = LINE_CELL_WIDTH + 2.0 * COMPACT_SEARCH_PAD;
/// The width a search in use takes on that line: the room before the tools is
/// the navigation's and the tools' to share, not one field's.
const LINE_SEARCH_USED_W: f32 = 240.0;
/// The open stretch that line keeps between the tabs and the tools: without it
/// a long playlist name runs up to the last tab and the line reads as one run.
const LINE_OPEN_STRETCH: f32 = 72.0;
/// The least of it, kept until only the tools themselves are left.
const LINE_OPEN_STRETCH_LEAST: f32 = 40.0;
/// Padding on each side of the Compact toolbar's search field.
const COMPACT_SEARCH_PAD: f32 = 4.0;
/// The sort dropdown's own padding on each side of the name.
const COMPACT_SORT_INSET: f32 = 8.0;

/// What [`compact_toolbar`] draws from, split off the header's config.
struct CompactParts<'a, V, Message> {
    room: ToolbarRoom,
    current_view: V,
    view_options: &'a [V],
    sort_ascending: bool,
    search_query: &'a str,
    search_input_id: &'static str,
    on_view_selected: Box<dyn Fn(V) -> Message + 'a>,
    show_search: bool,
    on_search_change: Box<dyn Fn(String) -> Message + 'a>,
    buttons: Vec<HeaderButton<'a, Message>>,
    on_roulette: Option<Message>,
    sort_actions: Vec<(&'static str, Message)>,
    sort_placeholder: Option<&'a str>,
    library_picker: Option<LibraryCell<Message>>,
    /// The item count, with the total duration when the view supplies one.
    count: String,
    /// The count without the duration, when `count` carries one.
    count_alone: Option<String>,
    /// The words in the count's place, in its room.
    over: Option<&'static str>,
    /// On a shared line with no room for the buttons: the "more" button they
    /// fold into, and the sort shows its glyph for its name.
    folded: Option<MoreMenu<'a, Message>>,
}

/// The Compact toolbar: the Count strip's look with every control live in
/// place. The sort name opens the sort menu, the icons are the toolbar's
/// buttons, and the stretch between them and the count is the search field,
/// which draws no box until it is hovered, focused or holds a query. It is
/// one height always, so nothing a pointer or a key does to it moves a row.
fn compact_toolbar<'a, Message: 'a + Clone, V: 'a + std::fmt::Display + Clone + PartialEq>(
    parts: CompactParts<'a, V, Message>,
    identity: Option<HeaderIdentity<'a, Message>>,
) -> Element<'a, Message> {
    let CompactParts {
        room,
        current_view,
        view_options,
        sort_ascending,
        search_query,
        search_input_id,
        on_view_selected,
        show_search,
        on_search_change,
        buttons,
        on_roulette,
        sort_actions,
        sort_placeholder,
        library_picker,
        count,
        count_alone,
        over,
        folded,
    } = parts;

    let strip_words = |s: String| {
        text(s)
            .size(STRIP_TEXT_SIZE)
            .font(theme::ui_font())
            .color(theme::fg2())
            .wrapping(iced::widget::text::Wrapping::None)
            .ellipsis(iced::widget::text::Ellipsis::End)
    };
    let strip_cell = |words: Element<'a, Message>| {
        container(words)
            .padding([0.0, room.text_pad()])
            .align_y(Alignment::Center)
            .height(Length::Fill)
    };
    let strip_text = |s: String| strip_cell(strip_words(s).boxed());

    let glyph_only = folded.is_some();
    let sort: Element<'a, Message> = if view_options.is_empty() {
        // Static label (Similar's "similar to: …", Harbour), which a folded
        // line has no room for.
        if folded.is_some() {
            iced::widget::Space::new().boxed()
        } else {
            strip_text(current_view.to_string())
                .width(Length::Fit.max(300.0))
                .boxed()
        }
    } else {
        // The name the control shows, measured so the control can hug it.
        let shown = match sort_placeholder {
            Some(placeholder) => placeholder.to_string(),
            None => current_view.to_string(),
        };
        let measure = text(shown)
            .size(STRIP_TEXT_SIZE)
            .font(theme::ui_font())
            .wrapping(iced::widget::text::Wrapping::None);
        let selected = match sort_placeholder {
            Some(_) => None,
            None => Some(SortPickerEntry::Mode(current_view)),
        };
        let picker = pick_list(
            selected,
            Cow::<'a, [SortPickerEntry<V>]>::Owned(sort_entries(
                view_options,
                on_roulette.is_some(),
                &sort_actions,
            )),
            |entry: &SortPickerEntry<V>| entry.to_string(),
        )
        .placeholder(sort_placeholder.unwrap_or_default())
        .on_select(sort_select_handler(
            on_view_selected,
            on_roulette,
            sort_actions,
        ))
        .width(Length::Shrink)
        .text_size(STRIP_TEXT_SIZE)
        .font(theme::ui_font())
        // As tall as its place in the 24 px strip at every height: its menu
        // opens at its lower edge, which follows the toolbar's.
        .padding([
            3.0 + (room.height - COUNT_STRIP_HEIGHT) / 2.0,
            COMPACT_SORT_INSET,
        ])
        // The direction arrow beside it is the sort-order button; a second
        // glyph for "this opens" would crowd the strip.
        .handle(pick_list::Handle::None)
        .style(move |_theme, status| {
            let lit = matches!(
                status,
                pick_list::Status::Hovered | pick_list::Status::Opened { .. }
            );
            // Folded, the glyph drawn over the control is its face.
            let ink = if glyph_only {
                iced::Color::TRANSPARENT
            } else if lit {
                theme::fg0()
            } else {
                theme::fg2()
            };
            pick_list::Style {
                text_color: ink,
                placeholder_color: ink,
                handle_color: theme::fg4(),
                // No outline: the control is as wide as its widest mode, and
                // `HugLabel` shows only the part under the name, so a box
                // would lose its far side. The lit name and its backing say
                // it is live.
                background: if lit {
                    theme::bg1().into()
                } else {
                    iced::Color::TRANSPARENT.into()
                },
                border: iced::Border::default(),
            }
        })
        .menu_style(sort_menu_style);
        if glyph_only {
            // One button's cell, its glyph over the control: the menu still
            // opens under it, as wide as the widest mode.
            let cell = room.icon_cell();
            let glyph = container(
                crate::embedded_svg::svg_widget(SORT_GLYPH)
                    .width(Length::Fixed(cell.icon))
                    .height(Length::Fixed(cell.icon))
                    .style(move |_theme, _status| iced::widget::svg::Style {
                        color: Some(cell.ink),
                    }),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center);
            let control = crate::widgets::hug_label::HugLabel::new(
                iced::widget::Space::new()
                    .width(Length::Fixed(cell.width))
                    .height(Length::Fixed(0.0))
                    .boxed(),
                picker.boxed(),
                0.0,
                0.0,
            );
            let control = crate::widgets::dropdown::Dropdown::new(control).press_through();
            container(iced::widget::stack![control, glyph])
                .height(Length::Fill)
                .align_y(Alignment::Center)
                .boxed()
        } else {
            let control = crate::widgets::hug_label::HugLabel::new(
                measure.boxed(),
                picker.boxed(),
                COMPACT_SORT_INSET,
                room.sort_trail(),
            );
            container(crate::widgets::dropdown::Dropdown::new(control).press_through())
                .padding(iced::Padding {
                    left: room.sort_lead(),
                    ..iced::Padding::ZERO
                })
                .height(Length::Fill)
                .align_y(Alignment::Center)
                .boxed()
        }
    };

    // The controls, at their natural width.
    let mut controls = iced::widget::Row::<Element<'_, _>>::new()
        .align_y(Alignment::Center)
        .height(Length::Fill);
    // One lead slot whether or not a playlist plays, so the search input's
    // child index (and its `text_input` state) holds when one starts or stops.
    let (lead_slot, below): (Element<'a, Message>, _) = match identity {
        Some(identity) => {
            let slot = iced::widget::Row::new()
                .height(Length::Fill)
                .align_y(Alignment::Center)
                .push(divided_by(identity.cell, true, room.divider()));
            (slot.boxed(), identity.below)
        }
        None => (iced::widget::Space::new().boxed(), None),
    };
    controls = controls.push(lead_slot).push(sort);
    match folded {
        Some(more) => controls = controls.push(more_cell(more, buttons, sort_ascending, room)),
        None => {
            for cell in header_button_cells(buttons, sort_ascending, room) {
                controls = controls.push(cell);
            }
        }
    }
    // The search field takes what the controls leave. On a strip too narrow
    // for it and the count, the count is what goes (`TailRow`), its duration
    // first: a field a few pixels wide is no use, and the count is only
    // information.
    let (search, search_min): (Element<'a, Message>, f32) = if show_search {
        let field = crate::widgets::search_bar::compact_search_bar(
            search_query,
            search_input_id,
            on_search_change,
            room.glyph(),
            !room.on_line(),
        );
        (
            container(if room.on_line() {
                crate::widgets::tall_target::TallTarget::new(field).boxed()
            } else {
                field
            })
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .padding([0.0, COMPACT_SEARCH_PAD])
            .boxed(),
            COMPACT_SEARCH_MIN_W,
        )
    } else {
        (iced::widget::Space::new().width(Length::Fill).boxed(), 0.0)
    };
    // On a shared line a hairline parts the count from the tools before it,
    // and leaves with it.
    let tail = |count: String| -> Element<'a, Message> {
        let count = strip_cell(count_or(count, over, strip_words));
        if room.on_line() {
            row![cell_divider(room), count].height(Length::Fill).boxed()
        } else {
            count.boxed()
        }
    };
    // A line folded into "more" has lost its count already (it goes before
    // the tools do), so the room the fold frees never brings it back: what
    // leaves a narrowing line stays gone.
    let (count, count_alone) = if glyph_only || count.is_empty() {
        (None, None)
    } else {
        (Some(count), count_alone)
    };
    let mut strip_row = crate::widgets::tail_row::TailRow::new(
        controls.boxed(),
        search,
        count.map_or_else(|| iced::widget::Space::new().boxed(), tail),
        search_min,
    );
    if let Some(count_alone) = count_alone {
        strip_row = strip_row.short_tail(tail(count_alone));
    }
    if room.on_line() {
        strip_row = strip_row.at_end(LINE_SEARCH_USED_W, room.open_stretch().1);
    }
    if show_search {
        // A search in progress on a strip with little room takes the
        // controls' place and keeps the count: the query stays readable in a
        // narrow pane. A strip with room keeps every control where it is.
        // The resting field needs only its magnifier, so the count stays
        // beside it too and no focus makes one appear.
        strip_row = strip_row.lead_yields(
            COMPACT_SEARCH_ROOMY_W,
            room.resting_search(),
            !search_query.is_empty(),
        );
    }

    let below = below.map(|detail| {
        iced::widget::column![
            collapsed_separator(),
            container(detail)
                .width(Length::Fill)
                .style(|_| container::Style {
                    background: Some(theme::bg0_hard().into()),
                    ..Default::default()
                }),
        ]
    });
    // The library picker ends the strip, outside the row that makes room for
    // the search. Its slot is always there, so the search input's place in
    // the tree holds when a Navigation pane comes or goes.
    let library_slot: Element<'a, Message> = match library_picker {
        Some(cell) => row![cell_divider(room), toolbar_library_trigger(cell, room)]
            .height(Length::Fill)
            .boxed(),
        None => iced::widget::Space::new().boxed(),
    };
    let toolbar = iced::widget::column![
        container(row![strip_row, library_slot].height(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fixed(room.height))
            .clip(true)
            .style(|_| container::Style {
                background: Some(theme::bg0_hard().into()),
                ..Default::default()
            }),
    ]
    .push(below.boxed());
    if room.ruled {
        toolbar.push(collapsed_separator()).boxed()
    } else {
        toolbar.boxed()
    }
}

/// The 1 px rule between two groups of the Compact toolbar's cells, as tall as
/// the toolbar.
pub(crate) fn cell_divider<'a, Message: 'a>(room: ToolbarRoom) -> Element<'a, Message> {
    let tone = room.divider();
    container(iced::widget::Space::new())
        .width(Length::Fixed(1.0))
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(tone.into()),
            ..Default::default()
        })
        .boxed()
}

/// Edge of a Count strip control hint.
const HINT_ICON_SIZE: f32 = 13.0;
/// Gap between Count strip control hints.
const HINT_SPACING: f32 = 7.0;
/// Text size of the Count strip and the Compact toolbar, and of the tabs on
/// the line the toolbar shares with them.
pub(crate) const STRIP_TEXT_SIZE: f32 = 11.0;
/// The side padding of a text cell on that line: the toolbar's text cells'
/// and the tabs' (px, each side).
pub(crate) const LINE_TEXT_PAD: u16 = 11;

/// The most buttons any view's toolbar has (the Queue's seven), counted into
/// [`line_tools_reserve`]. `line_tool_cells_is_the_most_buttons_any_toolbar_has`
/// counts every page's own `toolbar_config`: an eighth button on a view fails
/// it until this holds it.
pub(crate) const LINE_TOOL_CELLS: usize = 7;

/// The room a line shared with the tabs keeps for the tools before the tabs
/// give up their labels: the widest sort name in the current font, the most
/// buttons any view has, a resting search, a five-digit count and the least
/// open stretch. Fixed, so nothing about a view, its list or the server moves
/// the tabs: the playlist's name and the count's duration give way first.
pub(crate) fn line_tools_reserve(room: ToolbarRoom) -> f32 {
    use nokkvi_data::types::queue_sort_mode::QueueSortMode;
    let sort = SortMode::all()
        .map(|mode| strip_text_width(&mode.to_string()))
        .chain(
            QueueSortMode::all()
                .iter()
                .map(|mode| strip_text_width(&mode.to_string())),
        )
        .chain([strip_text_width(QUEUE_UNSORTED)])
        .fold(0.0, f32::max);
    sort + sort_pad(room)
        + LINE_TOOL_CELLS as f32 * room.cell_width
        + room.resting_search()
        + strip_text_width("88888")
        + 2.0 * room.text_pad()
        + 1.0
        + room.open_stretch().1
}

/// The least room the tools keep on a line in the tabs' icon form, which the
/// name slot gives way for: the sort and the "more" button as a cell each, a
/// resting search and the least open stretch.
pub(crate) fn line_tools_least(room: ToolbarRoom) -> f32 {
    2.0 * room.cell_width + room.resting_search() + room.open_stretch().1
}

/// How much more than at rest a search in use needs on a line shared with the
/// tabs before the tools give way to it: a name fitted beside the tools gives
/// up that much while the search lasts, so the tools keep their places and
/// the field grows into the open stretch. Zero off the line.
pub(crate) fn line_search_growth(room: ToolbarRoom) -> f32 {
    if room.on_line() {
        COMPACT_SEARCH_ROOMY_W - room.resting_search()
    } else {
        0.0
    }
}

/// The queue's sort placeholder while no sort is applied.
pub(crate) const QUEUE_UNSORTED: &str = "Unsorted";

/// Width of `s` drawn in the strips' text face.
fn strip_text_width(s: &str) -> f32 {
    use crate::widgets::text_measure::{TextFace, text_width};
    text_width(s, TextFace::new(STRIP_TEXT_SIZE, theme::ui_font()))
}

/// The width a one-line strip's own cells take, in the parts a merged
/// identity's name is fitted around.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StripWidths {
    /// Everything but the count.
    pub cells: f32,
    /// The whole count, and its form without the duration when it has one
    /// and the strip can fall back to it.
    pub count: f32,
    pub count_alone: Option<f32>,
}

/// What the Count strip or the Compact toolbar needs for `config` besides a
/// merged identity, each text cell with its side padding.
pub(crate) fn strip_widths<V: std::fmt::Display, Message>(
    config: &ViewHeaderConfig<'_, V, Message>,
) -> StripWidths {
    strip_widths_beside(config, 0.0)
}

/// [`strip_widths`] beside a merged identity whose narrowest form is
/// `lead_least` wide: on a shared line too narrow for the buttons they fold
/// into "more" ([`line_folds`]), and the identity is fitted beside that.
pub(crate) fn strip_widths_beside<V: std::fmt::Display, Message>(
    config: &ViewHeaderConfig<'_, V, Message>,
    lead_least: f32,
) -> StripWidths {
    let parts = CountStripParts::new(config);
    let text_w = |s: &str| strip_text_width(s) + 2.0 * config.room.text_pad();
    let compact = config.room.compact;
    let cells = if compact {
        compact_cells_width(config, line_folds(config, lead_least))
    } else {
        let hints = parts.hints.len() as f32;
        let hints_w = (hints * HINT_ICON_SIZE + (hints - 1.0) * HINT_SPACING).max(0.0);
        text_w(&parts.label) + hints_w
    };
    StripWidths {
        cells,
        count: text_w(&parts.count),
        // The read-only strip always draws the whole count.
        count_alone: parts
            .count_alone
            .filter(|_| compact)
            .map(|count| text_w(&count)),
    }
}

/// Everything beside the name in the Compact sort control's width.
const fn sort_pad(room: ToolbarRoom) -> f32 {
    room.sort_lead() + COMPACT_SORT_INSET + room.sort_trail()
}

/// Width the Compact toolbar's own cells take for `config`: the sort name in
/// its dropdown, one cell per button, the search field at rest (its
/// magnifier: a search in use takes the controls' room), and the library
/// picker. `folded`: the sort's glyph and the "more" button in their place.
fn compact_cells_width<V: std::fmt::Display, Message>(
    config: &ViewHeaderConfig<'_, V, Message>,
    folded: bool,
) -> f32 {
    let room = config.room;
    let controls = if folded {
        let sort = if config.view_options.is_empty() {
            0.0
        } else {
            room.cell_width
        };
        sort + room.cell_width
    } else {
        let sort = match config.sort_placeholder {
            Some(placeholder) => strip_text_width(placeholder),
            None => strip_text_width(&config.current_view.to_string()),
        };
        sort + sort_pad(room) + config.buttons.len() as f32 * room.cell_width
    };
    let search = if config.show_search {
        room.resting_search()
    } else {
        0.0
    };
    controls + search + config.library_picker_width()
}

/// Whether a toolbar on a line it shares with the tabs folds its buttons into
/// the "more" button: they, the sort's name and a lead `lead_least` wide (the
/// playlist's cover alone) would leave less than the least open stretch. The
/// count does not enter it: it gave way before. A search in use does not
/// either (it takes the controls' room while it lasts, and the name slot the
/// line lent it is left out), so a focus never folds or unfolds them.
pub(crate) fn line_folds<V: std::fmt::Display, Message>(
    config: &ViewHeaderConfig<'_, V, Message>,
    lead_least: f32,
) -> bool {
    let room = config.room;
    room.on_line()
        && config.more.is_some()
        && !config.buttons.is_empty()
        && room.at_rest_width()
            < lead_least + compact_cells_width(config, false) + room.open_stretch().1
}

/// What a toolbar's tools come to on a line ([`LineTools::of`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LineTools {
    /// Whether its buttons fold into "more" ([`line_folds`]).
    pub folds: bool,
    /// How many buttons it has, folded or not.
    pub buttons: usize,
}

impl LineTools {
    /// `config`'s tools beside a lead `lead_least` wide.
    pub(crate) fn of<V: std::fmt::Display, Message>(
        config: &ViewHeaderConfig<'_, V, Message>,
        lead_least: f32,
    ) -> Self {
        Self {
            folds: line_folds(config, lead_least),
            buttons: config.buttons.len(),
        }
    }
}

/// The "more" button's cell: three dots are the lightest glyph on the line,
/// and the button holds several tools, so they are drawn larger and in the
/// text's ink rather than the other buttons' dimmer one.
fn more_cell_look(cell: IconCell) -> IconCell {
    IconCell {
        icon: cell.icon + MORE_ICON_GROWTH,
        ink: theme::fg1(),
        ..cell
    }
}

/// The "more" button with `buttons` as its rows, in their order. A button that
/// opens a menu of its own is a row that opens that menu at the "more"
/// button, and its menu is mounted here with no button of its own.
fn more_cell<'a, Message: Clone + 'a>(
    more: MoreMenu<'a, Message>,
    buttons: Vec<HeaderButton<'a, Message>>,
    sort_ascending: bool,
    room: ToolbarRoom,
) -> Element<'a, Message> {
    let MoreMenu {
        on_open_change,
        open_at,
    } = more;
    // A row's message is built now; the bounds a menu row opens its menu at
    // are this button's, known while this menu is open.
    let at = open_at.unwrap_or_default();
    let mut rows = Vec::with_capacity(buttons.len());
    let mut menus = Vec::new();
    for button in buttons {
        let face = button.row_face(sort_ascending);
        let message = match button {
            HeaderButton::SortToggle(message)
            | HeaderButton::Refresh(message)
            | HeaderButton::CenterOnPlaying(message)
            | HeaderButton::Add(_, message)
            | HeaderButton::Trawl(message)
            | HeaderButton::Layout(_, message)
            | HeaderButton::DefaultPlaylist(_, message) => message,
            HeaderButton::Menu(menu) => {
                let message = (menu.on_open_change)(Some(at));
                menus.push(menu.unbuttoned().boxed());
                message
            }
        };
        rows.push((message, face.icon, face.label, ""));
    }
    let more = HeaderMenu {
        icon: MORE_ICON,
        label: MORE_LABEL,
        rows: super::checkbox_dropdown::MenuRows::Actions(rows),
        on_open_change,
        open_at,
    }
    .button(more_cell_look(room.icon_cell()));
    iced::widget::Row::<Element<'a, Message>>::new()
        .push(more.boxed())
        .extend(menus)
        .height(Length::Fill)
        .align_y(Alignment::Center)
        .boxed()
}

/// The Count strip's text and hints, read from the config before
/// [`view_header_with_identity`] destructures it.
struct CountStripParts {
    /// The sort mode and direction, or the view's unsorted placeholder.
    label: String,
    /// The control hints: each icon's path, and whether it is lit.
    hints: Vec<(&'static str, bool)>,
    /// The item count, with the total duration when the view supplies one.
    count: String,
    /// The count without the duration, when `count` carries one.
    count_alone: Option<String>,
    /// The words in the count's place, in its room.
    over: Option<&'static str>,
}

impl CountStripParts {
    fn new<V: std::fmt::Display, Message>(config: &ViewHeaderConfig<'_, V, Message>) -> Self {
        let arrow = if config.sort_ascending { "↑" } else { "↓" };
        // When the view supplies an unsorted placeholder (queue with no
        // applied sort), echo it plainly — no mode, no direction arrow.
        let label = match config.sort_placeholder {
            Some(ph) => ph.to_string(),
            None => format!("{} {arrow}", config.current_view),
        };
        let duration = config.total_duration_secs.filter(|secs| *secs > 0);
        // The count keeps its noun everywhere, on the line shared with the
        // tabs too: "500 of 1703 · 19d 1h" read as two unclear numbers.
        let count = config.counted.label(
            config.total_count,
            count_label(
                config.filtered_count,
                config.total_count,
                config.item_type,
                !config.search_query.is_empty(),
            ),
        );
        // Append a total-duration stat ("12 songs · 47m") when the view
        // supplies one (song / album / playlist lists).
        let (count, count_alone) = match duration {
            Some(secs) => (
                format!("{count} · {}", format_total_duration(secs)),
                Some(count),
            ),
            None => (count, None),
        };
        // Dimmed, non-interactive icon hints echoing the toolbar's controls —
        // search + the view's action buttons — in the same left-to-right
        // order. Hovering the strip reveals the real, interactive toolbar;
        // these are purely a "controls live here" affordance.
        let mut hints: Vec<(&'static str, bool)> = config
            .buttons
            .iter()
            .filter(|button| button.hinted())
            .map(|button| (button.face(config.sort_ascending).icon, false))
            .collect();
        if config.show_search {
            hints.push(("assets/icons/search.svg", false));
        }
        // Lit while a library filter is on: with the toolbar hidden, nothing
        // else on screen says the lists are not whole.
        if let Some(cell) = &config.library_picker {
            hints.push(("assets/icons/library.svg", cell.is_filtered()));
        }
        Self {
            label,
            hints,
            count,
            count_alone,
            over: config.counted.over(),
        }
    }
}

/// Wrap `el` in a hover-reporting `mouse_area` when both reveal callbacks are
/// supplied (auto-hide enabled); otherwise return it untouched. `on_enter` /
/// `on_exit` are passive (they never capture clicks), so the wrapped toolbar's
/// dropdown, buttons, and search input keep working.
fn maybe_hover_wrap<'a, Message: 'a + Clone>(
    el: Element<'a, Message>,
    on_enter: Option<Message>,
    on_exit: Option<Message>,
) -> Element<'a, Message> {
    match (on_enter, on_exit) {
        (Some(enter), Some(exit)) => mouse_area(el).on_enter(enter).on_exit(exit).boxed(),
        _ => el,
    }
}

/// The 1 px `theme::border()` sibling separator drawn beneath a collapsed
/// strip (Hairline / Count strip), matching the full header's bottom rule.
fn collapsed_separator<'a, Message: 'a>() -> Element<'a, Message> {
    container(iced::widget::Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(HEADER_BOTTOM_SEPARATOR))
        .style(|_| container::Style {
            background: Some(theme::border().into()),
            ..Default::default()
        })
        .boxed()
}

/// Item-count label shared by the full header and the CountStrip collapsed
/// appearance: `"{filtered} of {total} {noun}"` while a search narrows
/// the list, plain `"{total} {noun}"` otherwise. The noun agrees with the total.
/// A `searching` list that matches nothing counts `0 of {total}`: it read as
/// the whole list beside "No radio stations found".
/// Plays alone have thousands separators: a play log runs to six figures.
pub(crate) fn count_label(
    filtered: usize,
    total: usize,
    item_type: Noun,
    searching: bool,
) -> String {
    // Nothing shown and no search is a list still loading.
    let narrowed = (filtered > 0 || searching) && filtered < total;
    if item_type.runs_to_thousands() {
        let all = count_with_commas(total, item_type);
        return if narrowed {
            let some = u32::try_from(filtered).unwrap_or(u32::MAX);
            format!("{} of {all}", format_count_with_commas(some))
        } else {
            all
        };
    }
    if narrowed {
        format!("{filtered} of {}", item_type.count(total))
    } else {
        item_type.count(total)
    }
}

/// Compact total-duration label for the count strip: `47m`, `4h 53m`, or
/// `3d 4h` for very large sets (whole-library song views).
fn format_total_duration(secs: u64) -> String {
    let mins = secs / 60;
    let (hours, mins) = (mins / 60, mins % 60);
    let (days, hours) = (hours / 24, hours % 24);
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {mins}m")
    } else {
        format!("{mins}m")
    }
}

/// A small, dimmed, non-interactive SVG used as a "this control lives here"
/// hint in the Count-strip collapsed appearance. Sized (13 px) to sit inside
/// the slim strip; tinted `fg4()` so it reads as an affordance, not a button.
/// A lit one says its control is on, in the accent that marks the control.
fn hint_icon<'a, Message: 'a>((path, lit): (&'static str, bool)) -> Element<'a, Message> {
    crate::embedded_svg::svg_widget(path)
        .width(Length::Fixed(HINT_ICON_SIZE))
        .height(Length::Fixed(HINT_ICON_SIZE))
        .style(move |_theme, _status| iced::widget::svg::Style {
            color: Some(if lit {
                theme::accent_fill()
            } else {
                theme::fg4()
            }),
        })
        .boxed()
}

/// Wrap a header cell with the redesign's sided-border divider treatment.
///
/// Appends a 1 px right border (`theme::border()`) so adjacent cells form
/// a sided-divider rhythm matching the design's
/// `border-right: 1px solid #1a2024` cells. Setting `trailing_divider` to
/// `false` suppresses the right border on the row's final cell.
fn wrap_header_cell<'a, Message: 'a>(
    inner: Element<'a, Message>,
    trailing_divider: bool,
) -> Element<'a, Message> {
    if !trailing_divider {
        return inner;
    }
    divided_header_cell(inner, true)
}

/// [`wrap_header_cell`] for a cell whose divider comes and goes between
/// renders: the cell keeps one widget-tree shape either way (the divider
/// collapses to zero width), so state inside it, like a `text_input`'s focus,
/// survives the flip.
fn divided_header_cell<'a, Message: 'a>(
    inner: Element<'a, Message>,
    divider: bool,
) -> Element<'a, Message> {
    divided_by(inner, divider, theme::border())
}

/// [`divided_header_cell`] with its divider in `tone`.
fn divided_by<'a, Message: 'a>(
    inner: Element<'a, Message>,
    divider: bool,
    tone: iced::Color,
) -> Element<'a, Message> {
    // Use a right-side 1 px sibling stripe rather than the container's
    // `border` field — iced's Border draws all 4 sides with uniform width.
    // A sibling stripe gives us a clean right-only divider without
    // affecting the cell's top/bottom/left edges.
    row![
        container(inner).height(Length::Fill),
        container(iced::widget::Space::new())
            .width(Length::Fixed(if divider { 1.0 } else { 0.0 }))
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(tone.into()),
                ..Default::default()
            }),
    ]
    .align_y(Alignment::Center)
    .height(Length::Fill)
    .boxed()
}

/// Reusable header icon button, `cell` in size and ink: transparent
/// background, square hover. Hover overlay handles the press feedback;
/// surrounding chrome (`wrap_header_cell` or a sibling stripe) supplies the
/// dividers.
fn header_icon_cell<'a, Message: Clone + 'a>(
    cell: IconCell,
    icon_path: &str,
    tooltip_text: &str,
    on_press: Message,
) -> Element<'a, Message> {
    use iced::widget::svg;

    let icon_svg = crate::embedded_svg::svg_widget(icon_path)
        .width(Length::Fixed(cell.icon))
        .height(Length::Fixed(cell.icon))
        .style(move |_theme, _status| svg::Style {
            color: Some(cell.ink),
        });

    super::menu_chrome::tooltip_on(
        mouse_area(
            HoverOverlay::new(
                container(icon_svg)
                    .width(Length::Fixed(cell.width))
                    .height(Length::Fixed(cell.height))
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
            )
            .border_radius(0.0.into()),
        )
        .on_press(on_press)
        .interaction(iced::mouse::Interaction::Pointer)
        .boxed(),
        tooltip_text.to_string(),
        cell.tip(),
    )
}

#[cfg(test)]
mod tests {
    use iced::advanced::widget::Tree;

    use super::*;

    #[test]
    fn count_label_formats() {
        // No search active: plain total.
        assert_eq!(count_label(0, 100, Noun::ALBUM, false), "100 albums");
        // Search matches everything: still the plain total.
        assert_eq!(count_label(100, 100, Noun::ALBUM, true), "100 albums");
        // Search narrows the list: "M of N".
        assert_eq!(count_label(12, 100, Noun::ALBUM, true), "12 of 100 albums");
        // One item reads singular, alone or under a search.
        assert_eq!(count_label(0, 1, Noun::ALBUM, false), "1 album");
        assert_eq!(count_label(1, 3, Noun::SONG, true), "1 of 3 songs");
        // A search that finds nothing counts nothing, beside the list's
        // "nothing found" ("21 stations" over an empty list before).
        assert_eq!(count_label(0, 21, Noun::STATION, true), "0 of 21 stations");
        // A play log's thousands are set apart, other lists' are not.
        for (filtered, says) in [(1_204, "1,204 of 24,680 plays"), (24_680, "24,680 plays")] {
            assert_eq!(count_label(filtered, 24_680, Noun::PLAY, true), says);
        }
        assert_eq!(count_label(0, 4_210, Noun::SONG, false), "4210 songs");
    }

    #[test]
    fn a_list_that_is_still_filling_says_so() {
        assert_eq!(
            Counted::StillFilling.label(435, "435 plays".into()),
            "Loading... 435 plays"
        );
        // Nothing is there yet to count.
        assert_eq!(
            Counted::StillFilling.label(0, count_label(0, 0, Noun::PLAY, false)),
            "Loading..."
        );
        assert_eq!(
            Counted::StillFilling.label(484, count_label(0, 484, Noun::PLAY, true)),
            "Loading... 0 of 484 plays"
        );
        assert_eq!(Counted::Whole.label(435, "435 plays".into()), "435 plays");
    }

    #[test]
    fn format_total_duration_tiers() {
        assert_eq!(format_total_duration(0), "0m");
        assert_eq!(format_total_duration(47 * 60), "47m");
        assert_eq!(format_total_duration(4 * 3600 + 53 * 60), "4h 53m");
        assert_eq!(format_total_duration(3 * 86400 + 4 * 3600), "3d 4h");
    }

    /// A toolbar button sends its message, wears the hand, and says what it
    /// does under a pointer that rests on it.
    #[tokio::test]
    async fn a_toolbar_icon_takes_a_press_and_names_itself() {
        use iced::{
            Point, Rectangle,
            advanced::{Layout, Widget as _},
            mouse,
        };

        use crate::{
            test_helpers::{Hand, answer, mount, software_renderer},
            views::header_row::shown::Texts,
        };

        let renderer = software_renderer().await;
        let cell = || {
            let icon = "assets/icons/locate.svg";
            header_icon_cell(IconCell::full(), icon, "Center on Playing", "center")
        };
        let room = iced::Size::new(200.0, 200.0);
        assert_eq!(Hand::new(&renderer, cell(), room).click(), ["center"]);

        let mut cell = cell();
        let mut tree = mount(&renderer, &mut cell, room);
        let laid_out = Layout::new(tree.size);
        let window = Rectangle::with_size(room);
        let position = laid_out.bounds().center();
        let over = mouse::Cursor::Available(position);
        let shown = cell.mouse_interaction(&tree, laid_out, over, &window, &renderer);
        assert_eq!(shown, mouse::Interaction::Pointer);

        let moved = iced::Event::Mouse(mouse::Event::CursorMoved { position });
        answer(|shell| {
            cell.update(&mut tree, &moved, laid_out, over, &renderer, shell, &window);
        });
        let from = Point::ORIGIN - Point::ORIGIN;
        let mut tips = cell.overlay(&mut tree, laid_out, &renderer, &window, from, room);
        let mut texts = Texts::default();
        for tip in &mut tips {
            tip.as_overlay_mut().operate(&renderer, &mut texts);
        }
        let said: Vec<_> = texts.0.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(said, ["Center on Playing"]);
    }

    /// A 1 px line after a cell, none after the last one.
    #[tokio::test]
    async fn a_divider_stands_after_every_toolbar_cell_but_the_last() {
        let renderer = crate::test_helpers::software_renderer().await;
        let width = |divided| {
            let cell = iced::widget::Space::new().width(20.0).height(10.0).boxed();
            let cell = wrap_header_cell::<()>(cell, divided);
            crate::test_helpers::laid_out(&renderer, cell, iced::Size::new(100.0, 50.0)).width
        };
        assert_eq!([width(true), width(false)], [21.0, 20.0]);
    }

    /// A revealed header with a merged identity whose count cell is shown or
    /// hidden; everything else held equal.
    fn identity_header(hide_count: bool) -> Element<'static, String> {
        identity_header_with(hide_count, None)
    }

    fn identity_header_with(
        hide_count: bool,
        library_picker: Option<LibraryCell<String>>,
    ) -> Element<'static, String> {
        let config = ViewHeaderConfig {
            room: ToolbarRoom::header(900.0, false),
            current_view: "Album",
            view_options: &["Album", "Artist"],
            sort_ascending: true,
            search_query: "a",
            filtered_count: 12,
            total_count: 59,
            item_type: Noun::SONG,
            counted: Counted::Whole,
            search_input_id: "view_header_test_search",
            on_view_selected: Box::new(str::to_string),
            show_search: true,
            on_search_change: Box::new(|q| q),
            buttons: vec![HeaderButton::SortToggle("sort".to_string())],
            on_roulette: None,
            sort_actions: Vec::new(),
            on_hover_enter: None,
            on_hover_exit: None,
            on_dropdown_open: None,
            on_dropdown_close: None,
            total_duration_secs: None,
            sort_placeholder: None,
            library_picker,
            more: None,
        };
        let identity = HeaderIdentity {
            cell: iced::widget::text("Best Phonk").boxed(),
            actions: vec![HeaderAction {
                icon: "assets/icons/save.svg",
                tooltip: "Save",
                on_press: "save".to_string(),
            }],
            hide_count,
            below: None,
            least_width: 0.0,
        };
        view_header_with_identity(config, Some(identity))
    }

    /// The first `text_input` node in `tree`, depth-first.
    fn text_input_node(
        tree: &mut Tree,
        tag: iced::advanced::widget::tree::Tag,
    ) -> Option<&mut Tree> {
        if tree.tag == tag {
            return Some(tree);
        }
        tree.children
            .iter_mut()
            .find_map(|child| text_input_node(child, tag))
    }

    /// Stands in for a `text_input`'s state, so a diff that keeps the node
    /// keeps the marker and a diff that rebuilds it loses it.
    struct KeptMarker;

    /// Mark the header's search input, re-render it as `next`, and report
    /// whether the input kept its state (and so its focus) across the diff.
    fn search_state_survives(
        tree: &mut Tree,
        mut next: Element<'static, String>,
        tag: iced::advanced::widget::tree::Tag,
    ) -> bool {
        use iced::advanced::widget::tree::State;
        text_input_node(tree, tag)
            .expect("search input in the header")
            .state = State::new(KeptMarker);
        tree.diff(&mut next);
        matches!(
            &text_input_node(tree, tag).expect("search input in the header").state,
            State::Some(state) if state.is::<KeptMarker>()
        )
    }

    /// A page header 900 px wide under the Compact toolbar, whatever the style
    /// another test has set.
    fn compact_room() -> ToolbarRoom {
        ToolbarRoom {
            width: 900.0,
            height: COUNT_STRIP_HEIGHT,
            cell_width: COMPACT_CELL_WIDTH,
            compact: true,
            collapsed: true,
            ruled: true,
            lent: 0.0,
        }
    }

    fn columns_menu() -> HeaderMenu<'static, String> {
        HeaderMenu::view_columns(
            crate::View::Queue,
            vec![("stars", "Stars", true), ("album", "Album", false)],
            |column: &str| format!("toggle {column}"),
            |menu| format!("{menu:?}"),
            None,
        )
    }

    /// The button shows the sort's direction now; its row in the "more"
    /// menu says what a click does, with the arrow the list will get
    /// ("Sort: Descending" in a menu read as a state).
    #[test]
    fn the_more_menus_sort_row_names_what_a_click_does() {
        let m = || "press".to_string();
        let row = |ascending| {
            let face = HeaderButton::SortToggle(m()).row_face(ascending);
            (face.icon, face.label)
        };
        assert_eq!(row(false), ("assets/icons/arrow-up.svg", "Sort Ascending"));
        assert_eq!(
            row(true),
            ("assets/icons/arrow-down.svg", "Sort Descending")
        );
        // Every other row is the button's own face.
        for button in [
            HeaderButton::Refresh(m()),
            HeaderButton::CenterOnPlaying(m()),
            HeaderButton::Trawl(m()),
            HeaderButton::DefaultPlaylist("Workout", m()),
        ] {
            assert_eq!(button.row_face(true), button.face(true));
        }
    }

    /// Everything a list of the toolbar's buttons shows is in the button:
    /// its icon, its own name, what the pin is set to, and a menu's rows.
    #[test]
    fn every_button_can_be_listed_without_drawing_it() {
        let m = || "press".to_string();
        let buttons = [
            HeaderButton::SortToggle(m()),
            HeaderButton::Refresh(m()),
            HeaderButton::CenterOnPlaying(m()),
            HeaderButton::Add("New Playlist", m()),
            HeaderButton::Trawl(m()),
            HeaderButton::DefaultPlaylist("Workout", m()),
            HeaderButton::Menu(columns_menu()),
        ];
        let faces: Vec<_> = buttons.iter().map(|button| button.face(true)).collect();
        for (index, face) in faces.iter().enumerate() {
            assert!(
                faces[..index].iter().all(|other| other.label != face.label),
                "{face:?} shares its name"
            );
        }
        assert_eq!(faces[5].tooltip(), "Default Playlist: Workout");
        assert_eq!(
            HeaderButton::DefaultPlaylist("", m()).face(true).tooltip(),
            "Default Playlist: (none) — click to set"
        );
        assert_eq!(
            HeaderButton::SortToggle(m()).face(false).tooltip(),
            "Sort: Descending"
        );

        // The Queue's tab beside it wears `list-video`.
        for layout in [QueueLayout::Slots, QueueLayout::List, QueueLayout::Albums] {
            let icon = HeaderButton::Layout(layout, m()).face(true).icon;
            assert_ne!(icon, "assets/icons/list-video.svg", "{layout:?}");
        }

        let HeaderButton::Menu(menu) = &buttons[6] else {
            panic!("the columns cog is a menu");
        };
        let crate::widgets::checkbox_dropdown::MenuRows::Checks(rows) = &menu.rows else {
            panic!("its rows are toggles");
        };
        assert_eq!(
            rows[1],
            ("toggle album".to_string(), "Album", false),
            "a row carries the message it sends"
        );
        assert!((menu.on_open_change)(None).contains("None"));
    }

    /// A server with two libraries, `active` of them shown.
    fn library_cell(active: usize) -> LibraryCell<String> {
        super::super::library_filter_trigger::LibraryPicker::new(
            crate::View::Albums,
            2,
            active,
            false,
        )
        .expect("two libraries have a picker")
        .opening(|menu| format!("{menu:?}"))
    }

    /// The Compact toolbar with `query` in its search field, with or without
    /// a playlist identity leading it.
    fn compact_header(query: &'static str, identity: bool) -> Element<'static, String> {
        compact_header_with(query, identity, None)
    }

    fn compact_header_with(
        query: &'static str,
        identity: bool,
        library_picker: Option<LibraryCell<String>>,
    ) -> Element<'static, String> {
        let parts = CompactParts {
            room: compact_room(),
            current_view: "Album",
            view_options: &["Album", "Artist"],
            sort_ascending: true,
            search_query: query,
            search_input_id: "view_header_test_search",
            on_view_selected: Box::new(str::to_string),
            show_search: true,
            on_search_change: Box::new(|q| q),
            buttons: vec![
                HeaderButton::SortToggle("sort".to_string()),
                HeaderButton::Refresh("refresh".to_string()),
            ],
            on_roulette: None,
            sort_actions: Vec::new(),
            sort_placeholder: None,
            library_picker,
            count: "59 songs".to_string(),
            count_alone: None,
            over: None,
            folded: None,
        };
        let identity = identity.then(|| HeaderIdentity {
            cell: iced::widget::text("Best Phonk").boxed(),
            actions: Vec::new(),
            hide_count: false,
            below: None,
            least_width: 0.0,
        });
        compact_toolbar(parts, identity)
    }

    #[test]
    fn the_compact_toolbar_keeps_its_search_input_through_every_change() {
        // The field is mounted while it rests empty (a click or `/` focuses
        // it with nothing to reveal), and typing the first character, clearing
        // it, and a playlist starting or stopping all keep its state.
        let tag =
            Tree::new::<String, iced::Theme, iced::Renderer>(&iced::widget::text_input("", "")).tag;
        let mut resting = compact_header("", false);
        let mut tree = Tree::new(&resting);
        tree.diff(&mut resting);
        assert!(
            text_input_node(&mut tree, tag).is_some(),
            "the resting Compact toolbar has no search input to focus"
        );

        for (what, next) in [
            ("a first character", compact_header("a", false)),
            ("a playlist starting", compact_header("a", true)),
            (
                "a Navigation pane's library picker",
                compact_header_with("a", true, Some(library_cell(1))),
            ),
            ("the query cleared", compact_header("", true)),
            ("the playlist stopping", compact_header("", false)),
        ] {
            assert!(
                search_state_survives(&mut tree, next, tag),
                "{what} rebuilt the Compact toolbar's search input"
            );
        }
    }

    /// The toolbar fills the height it is given: each button is as tall as the
    /// toolbar, so a menu hangs from the toolbar's lower edge at any height,
    /// and the cells stand where the fits count them.
    #[tokio::test]
    async fn a_toolbar_follows_the_room_it_is_drawn_in() {
        let renderer = crate::test_helpers::software_renderer().await;
        // The sort control's width is measured in the font in use.
        let _font = crate::theme::THEME_MODE_LOCK.lock();
        let line = ToolbarRoom::line(900.0, 38.0);
        for (room, drawn) in [(compact_room(), 25.0), (line, 38.0)] {
            let config = || ViewHeaderConfig {
                room,
                library_picker: Some(library_cell(1)),
                ..song_config(
                    vec![
                        HeaderButton::SortToggle("sort".to_string()),
                        HeaderButton::Menu(columns_menu()),
                    ],
                    true,
                )
            };
            let max = iced::Size::new(room.width, 200.0);
            let press = |x: f32, y: f32| {
                crate::test_helpers::press(&renderer, view_header(config()), max, (x, y))
            };
            assert_eq!(
                crate::test_helpers::laid_out(&renderer, view_header(config()), max),
                iced::Size::new(900.0, drawn),
                "its height, and its own rule only where it has one"
            );

            let low = room.height - 2.5;
            // On a shared line the parts stand at its end, the count with its
            // own hairline.
            let start = if room.on_line() {
                let widths = strip_widths(&config());
                room.width - widths.cells - widths.count - 1.0
            } else {
                0.0
            };
            let press = |x: f32, y: f32| press(start + x, y);
            let cells = strip_text_width("Album") + sort_pad(room);
            assert!(press(cells / 2.0, low).captured, "the sort control");
            assert_eq!(
                press(cells + room.cell_width * 0.5, low).sent,
                ["sort".to_string()]
            );
            let cog = press(cells + room.cell_width * 1.5, low).sent;
            let hangs_from = format!("width: {:?}, height: {:?}", room.cell_width, room.height);
            assert!(
                cog.len() == 1 && cog[0].contains("y: 0.0") && cog[0].contains(&hangs_from),
                "the columns menu hangs from {cog:?}, not {hangs_from}"
            );
            let picker = press(room.width - start - 10.0, low).sent;
            assert!(
                picker.len() == 1 && picker[0].contains(&format!("height: {:?}", room.height)),
                "the library popover hangs from {picker:?}"
            );
        }
        let cells = |room| {
            let buttons = vec![HeaderButton::SortToggle("sort".to_string())];
            compact_cells_width(
                &ViewHeaderConfig {
                    room,
                    ..song_config(buttons, true)
                },
                false,
            )
        };
        let around = |room: ToolbarRoom| sort_pad(room) + room.cell_width + room.resting_search();
        let wider = around(line) - around(compact_room());
        assert!((cells(line) - cells(compact_room()) - wider).abs() < 0.01);
    }

    /// A header over 59 songs with `buttons`, with or without a search field.
    fn song_config(
        buttons: Vec<HeaderButton<'static, String>>,
        show_search: bool,
    ) -> ViewHeaderConfig<'static, &'static str, String> {
        ViewHeaderConfig {
            room: compact_room(),
            current_view: "Album",
            view_options: &["Album", "Artist"],
            sort_ascending: true,
            search_query: "",
            filtered_count: 59,
            total_count: 59,
            item_type: Noun::SONG,
            counted: Counted::Whole,
            search_input_id: "view_header_test_search",
            on_view_selected: Box::new(str::to_string),
            show_search,
            on_search_change: Box::new(|q| q),
            buttons,
            on_roulette: None,
            sort_actions: Vec::new(),
            on_hover_enter: None,
            on_hover_exit: None,
            on_dropdown_open: None,
            on_dropdown_close: None,
            total_duration_secs: None,
            sort_placeholder: None,
            library_picker: None,
            more: None,
        }
    }

    /// The room a search in use borrows on a line (the icon form's name slot)
    /// is left out of the fold: a focus never folds or unfolds the tools.
    #[test]
    fn a_search_in_use_folds_the_tools_as_at_rest() {
        let folds = |width: f32, lent: f32| {
            line_folds(
                &ViewHeaderConfig {
                    room: ToolbarRoom::line(width, 37.0).lending(lent),
                    more: Some(MoreMenu {
                        on_open_change: Box::new(|_| "more".to_string()),
                        open_at: None,
                    }),
                    ..song_config(
                        vec![
                            HeaderButton::SortToggle("sort".to_string()),
                            HeaderButton::Refresh("refresh".to_string()),
                            HeaderButton::CenterOnPlaying("center".to_string()),
                        ],
                        true,
                    )
                },
                0.0,
            )
        };
        // The width where the tools stop folding at rest.
        let unfolds = (0..2000)
            .map(|w| w as f32)
            .find(|&w| !folds(w, 0.0))
            .expect("a line wide enough holds every tool");
        let slot = 80.0;
        assert!(folds(unfolds - 1.0, 0.0));
        assert!(
            folds(unfolds - 1.0 + slot, slot),
            "the name slot lent to a search unfolds nothing"
        );
        assert!(!folds(unfolds + slot, slot));
    }

    #[test]
    fn a_count_with_a_duration_has_a_form_without_it() {
        // The form a narrow Compact strip falls back to before it drops the
        // count (`TailRow::short_tail`).
        let timed = CountStripParts::new(&ViewHeaderConfig {
            total_duration_secs: Some(47 * 60),
            ..song_config(Vec::new(), true)
        });
        assert_eq!(timed.count, "59 songs · 47m");
        assert_eq!(timed.count_alone.as_deref(), Some("59 songs"));

        let untimed = CountStripParts::new(&song_config(Vec::new(), true));
        assert_eq!(untimed.count, "59 songs");
        assert_eq!(untimed.count_alone, None);

        // On the line shared with the tabs the count keeps its noun beside
        // the duration as well: "500 of 1703 · 19d 1h" read as two unclear
        // numbers to both fresh readers. Its fallback keeps it too.
        let on_line = |total_duration_secs, filtered_count| {
            let parts = CountStripParts::new(&ViewHeaderConfig {
                room: ToolbarRoom::line(900.0, 37.0),
                total_duration_secs,
                filtered_count,
                ..song_config(Vec::new(), true)
            });
            (parts.count, parts.count_alone)
        };
        let timed = Some(47 * 60);
        assert_eq!(
            on_line(timed, 59),
            ("59 songs · 47m".to_string(), Some("59 songs".to_string()))
        );
        assert_eq!(
            on_line(timed, 12),
            (
                "12 of 59 songs · 47m".to_string(),
                Some("12 of 59 songs".to_string())
            )
        );
        assert_eq!(on_line(None, 59), ("59 songs".to_string(), None));
    }

    #[test]
    fn the_compact_toolbar_counts_every_button_and_the_search_field() {
        let config = song_config;
        let bare = compact_cells_width(&config(Vec::new(), false), false);
        let two = compact_cells_width(
            &config(
                vec![
                    HeaderButton::SortToggle("sort".to_string()),
                    HeaderButton::Menu(columns_menu()),
                ],
                false,
            ),
            false,
        );
        assert!((two - bare - 2.0 * COMPACT_CELL_WIDTH).abs() < 0.01);
        // At rest the field is its magnifier; in use it takes the controls'
        // room, so nothing is fitted around a wider one.
        let searching = compact_cells_width(&config(Vec::new(), true), false);
        assert!((searching - bare - COMPACT_SEARCH_IDLE_W).abs() < 0.01);
    }

    #[test]
    fn the_library_picker_takes_room_and_marks_a_filter() {
        let with_picker = |active: usize| {
            let mut config = song_config(Vec::new(), false);
            config.library_picker = Some(library_cell(active));
            config
        };
        let bare = compact_cells_width(&song_config(Vec::new(), false), false);
        let all = compact_cells_width(&with_picker(2), false);
        let one = compact_cells_width(&with_picker(1), false);
        assert!(all > bare + COMPACT_CELL_WIDTH, "its cell and its divider");
        assert!(one > all, "the count of a filter widens it");

        // Collapsed, the strip hints at the picker and lights it.
        let hint = |config: &ViewHeaderConfig<'_, _, _>| {
            CountStripParts::new(config)
                .hints
                .into_iter()
                .find(|(icon, _)| icon.contains("library"))
                .map(|(_, lit)| lit)
        };
        assert_eq!(hint(&song_config(Vec::new(), false)), None);
        assert_eq!(hint(&with_picker(2)), Some(false));
        assert_eq!(hint(&with_picker(1)), Some(true));
    }

    #[test]
    fn the_strips_measure_their_text_in_the_strip_face() {
        // Same length, different glyphs: a char count can't tell them apart.
        let _font = crate::theme::THEME_MODE_LOCK.lock();
        let _full = crate::test_helpers::FullToolbar::under_held_lock();
        let wide = ViewHeaderConfig {
            room: ToolbarRoom::header(900.0, false),
            current_view: "WWWWW",
            ..song_config(Vec::new(), true)
        };
        let narrow = ViewHeaderConfig {
            room: ToolbarRoom::header(900.0, false),
            current_view: "iiiii",
            ..song_config(Vec::new(), true)
        };
        assert!(compact_cells_width(&wide, false) > compact_cells_width(&narrow, false));
        // The Count strip (Full style) reads the same face.
        assert!(!theme::is_toolbar_compact(), "the Full style is up");
        assert!(strip_widths(&wide).cells > strip_widths(&narrow).cells);
        // Its count is always whole: nothing on it makes room.
        let timed = ViewHeaderConfig {
            room: ToolbarRoom::header(900.0, false),
            total_duration_secs: Some(47 * 60),
            ..song_config(Vec::new(), true)
        };
        assert_eq!(strip_widths(&timed).count_alone, None);
        assert!(strip_widths(&timed).count > strip_widths(&wide).count);
    }

    /// The rows start under what `view_header_chrome` says the toolbar takes,
    /// so it is the height the toolbar is drawn at, in either style.
    #[tokio::test]
    async fn view_header_chrome_matches_rendered_widget_height() {
        let renderer = crate::test_helpers::software_renderer().await;
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let drawn_and_counted = || {
            let config = ViewHeaderConfig {
                room: ToolbarRoom::header(900.0, false),
                ..song_config(vec![HeaderButton::SortToggle("sort".to_string())], true)
            };
            let room = iced::Size::new(900.0, 200.0);
            let drawn = crate::test_helpers::laid_out(&renderer, view_header(config), room);
            (
                drawn.height,
                crate::widgets::slot_list::view_header_chrome(),
            )
        };
        let (drawn, counted) = drawn_and_counted();
        assert_eq!(drawn, counted, "Compact");
        let _full = crate::test_helpers::FullToolbar::under_held_lock();
        let (drawn, counted) = drawn_and_counted();
        assert_eq!(drawn, counted, "Full");
    }

    #[test]
    fn search_input_survives_the_count_cell_hiding() {
        // Typing into the Queue's search turns "59 songs" into "12 of 59
        // songs"; on a narrow pane the wider label makes the playlist identity
        // drop the count cell. The search input's state (its focus) must
        // survive that re-render, or the field blurs after one keystroke.
        let _mode = crate::theme::THEME_MODE_LOCK.lock();
        let tag =
            Tree::new::<String, iced::Theme, iced::Renderer>(&iced::widget::text_input("", "")).tag;
        let keeps_the_search = |style: &str| {
            assert_eq!(theme::is_toolbar_compact(), style == "Compact");
            let mut shown = identity_header(false);
            let mut tree = Tree::new(&shown);
            tree.diff(&mut shown);
            assert!(
                search_state_survives(&mut tree, identity_header(true), tag),
                "{style}: hiding the count cell rebuilt the search input"
            );
            // And back, when clearing the search brings the count cell back.
            assert!(
                search_state_survives(&mut tree, identity_header(false), tag),
                "{style}: showing the count cell rebuilt the search input"
            );
            // The library picker comes and goes with a Navigation pane.
            assert!(
                search_state_survives(
                    &mut tree,
                    identity_header_with(false, Some(library_cell(1))),
                    tag
                ),
                "{style}: the library picker rebuilt the search input"
            );
        };
        keeps_the_search("Compact");
        // Only the Full toolbar's search sits in a cell that changes shape,
        // where the bug was.
        let _full = crate::test_helpers::FullToolbar::under_held_lock();
        keeps_the_search("Full");
    }
}
