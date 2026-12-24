//! The navigation as a pane's panel (`PanelKind::Navigation`).
//!
//! The docked bars have one size each: the top bar is `nav_bar_height()`
//! tall, the sidebar an icon wide. A Navigation pane is whatever size the
//! user gives it, so it lays its items out from the pane's shape
//! ([`nav_pane_plan`]): a row of cells in a short, wide pane, a list of rows
//! (icon and label) in a taller one, with text and icons that grow with the
//! room up to a limit. It draws the items the bars draw (the shown tabs and
//! the Harbour button, in the user's order), in the bars' own look
//! (`nav_tab`), and they ride in the bars' `DragStrip`: a click opens one, a drag moves it.
//! Harbour is one of them here, at any place among the tabs; the app menu's
//! item stays at its end.

use iced::{
    Alignment, Element, Length, Widget as _,
    widget::{Column, Row, Space, container, mouse_area, row, scrollable, text, tooltip},
};
use nokkvi_data::types::player_settings::{NavDisplayMode, ScrollbarVisibility};

use crate::{
    theme,
    widgets::{
        NavView,
        app_logo::app_logo,
        context_menu::context_menu,
        drag_strip::{DragStrip, StripAxis},
        hover_overlay::HoverOverlay,
        menu_chrome::tooltip_unless_open,
        nav_bar::{NavButton, NavFocus, NavMenuEntry, colored_icon},
        nav_tab::{TabPlace, TabState, tab_face, tab_look},
        text_measure::{TextFace, text_width},
    },
};

/// A pane at most this tall is a bar: its items sit in one row.
const STRIP_MAX_HEIGHT: f32 = 96.0;
/// A list row is never shorter (more rows than fit scroll) or taller.
const ROW_MIN: f32 = 30.0;
const ROW_MAX: f32 = 64.0;
/// A cell of the row keeps this much around it inside the pane's height.
const STRIP_INSET: f32 = 4.0;
const CELL_MIN: f32 = 24.0;
const CELL_MAX: f32 = 56.0;
/// The least width one cell of the row needs to keep its label.
const CELL_LABEL_MIN_WIDTH: f32 = 84.0;
/// The least width a list needs to keep its labels beside the icons.
const LIST_LABEL_MIN_WIDTH: f32 = 110.0;
const GAP: f32 = 2.0;
const PAD: f32 = 4.0;
/// The widest label ("Playlists") in ems of the UI font, with a little air:
/// a list's text is sized so that label fits the row beside its icon.
const WIDEST_LABEL_EMS: f32 = 5.8;
const FONT_MIN: f32 = 11.0;
/// A scrolling list's bar: the rail's width, the handle's inside it, and the
/// air around the rail. The slot lists' bar has the same build.
const SCROLL_RAIL: f32 = 12.0;
const SCROLL_HANDLE: f32 = 8.0;
const SCROLL_MARGIN: f32 = 2.0;

/// How a Navigation pane lays out its items.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct NavPanePlan {
    /// A list of rows, top to bottom; else one row of cells.
    pub vertical: bool,
    /// The height of one item (a list row, or a cell of the row).
    pub item: f32,
    pub font: f32,
    pub icon: f32,
    pub labels: bool,
    pub icons: bool,
}

/// The layout for `items` items in a pane `width` by `height`.
///
/// A short pane is a bar: one row of equal cells, as tall as the pane
/// allows. Anything taller is a list whose rows share the height between
/// [`ROW_MIN`] and [`ROW_MAX`]. Labels and icons follow the Nav Display
/// setting while there is room for a label; where there is none (a narrow
/// list, a crowded row) the icons stand alone, so an item is never an empty
/// cell.
pub(crate) fn nav_pane_plan(
    width: f32,
    height: f32,
    items: usize,
    mode: NavDisplayMode,
) -> NavPanePlan {
    let count = items.max(1) as f32;
    let wants_labels = mode != NavDisplayMode::IconsOnly;
    let wants_icons = mode != NavDisplayMode::TextOnly;
    if height <= STRIP_MAX_HEIGHT {
        let item = (height - 2.0 * STRIP_INSET).clamp(CELL_MIN, CELL_MAX);
        let labels = wants_labels && width / count >= CELL_LABEL_MIN_WIDTH;
        NavPanePlan {
            vertical: false,
            item,
            font: (item * 0.34).clamp(11.0, 16.0),
            icon: (item * 0.45).clamp(14.0, 24.0),
            labels,
            icons: wants_icons || !labels,
        }
    } else {
        let item = (list_room(height, count) / count)
            .floor()
            .clamp(ROW_MIN, ROW_MAX);
        let labels = wants_labels && width >= LIST_LABEL_MIN_WIDTH;
        let icons = wants_icons || !labels;
        let icon = (item * 0.5).clamp(16.0, 28.0);
        // The text follows the row's height, and gives way where the pane
        // is too narrow for the widest label at that size.
        let beside = if icons {
            icon + list_icon_gap(icon)
        } else {
            0.0
        };
        let room = width - 2.0 * PAD - list_indent(item) - beside;
        let font = (item * 0.36)
            .clamp(FONT_MIN, 18.0)
            .min(room / WIDEST_LABEL_EMS)
            .max(FONT_MIN);
        NavPanePlan {
            vertical: true,
            item,
            font,
            icon,
            labels,
            icons,
        }
    }
}

/// The height `count` rows of a list share in a pane `height` tall: what
/// the pane's padding and the gaps between the rows leave.
fn list_room(height: f32, count: f32) -> f32 {
    height - 2.0 * PAD - GAP * (count - 1.0).max(0.0)
}

/// Whether a list of `items` rows is taller than a pane `height` tall, so
/// it scrolls: only once the rows are down to [`ROW_MIN`].
fn list_scrolls(height: f32, items: usize) -> bool {
    let count = items.max(1) as f32;
    height > STRIP_MAX_HEIGHT && list_room(height, count) < ROW_MIN * count
}

/// The width a scrolling list gives up to its bar: the bar's column when the
/// Scrollbar setting keeps it on screen, nothing when the bar floats over
/// the rows (On Hover) or is off.
fn scroll_gutter(height: f32, items: usize, bar: ScrollbarVisibility) -> f32 {
    match bar {
        ScrollbarVisibility::Always if list_scrolls(height, items) => {
            SCROLL_RAIL + 2.0 * SCROLL_MARGIN
        }
        ScrollbarVisibility::Always
        | ScrollbarVisibility::OnHover
        | ScrollbarVisibility::Hidden => 0.0,
    }
}

/// A scrolling list's bar in the slot lists' colours: an accent handle with
/// a dark edge, deeper under the pointer, on a quiet rail. On Hover drops
/// the rail and shows the handle only while the pointer is over the list.
fn list_scroll_style(bar: ScrollbarVisibility, status: scrollable::Status) -> scrollable::Style {
    let (over_list, on_bar) = match status {
        scrollable::Status::Active { .. } => (false, false),
        scrollable::Status::Hovered {
            is_vertical_scrollbar_hovered,
            ..
        } => (true, is_vertical_scrollbar_hovered),
        scrollable::Status::Dragged {
            is_vertical_scrollbar_dragged,
            ..
        } => (true, is_vertical_scrollbar_dragged),
    };
    let always = bar == ScrollbarVisibility::Always;
    let opacity = if always {
        1.0
    } else if on_bar {
        0.6
    } else if over_list {
        0.3
    } else {
        0.0
    };
    let handle = if on_bar {
        theme::accent()
    } else {
        theme::accent_bright()
    };
    let radius = theme::ui_radius_pill();
    let rail = scrollable::Rail {
        background: always.then(|| {
            iced::Color {
                a: 0.5,
                ..theme::bg3()
            }
            .into()
        }),
        border: iced::Border {
            radius,
            ..Default::default()
        },
        scroller: scrollable::Scroller {
            background: iced::Color {
                a: opacity * if on_bar { 0.9 } else { 0.7 },
                ..handle
            }
            .into(),
            border: iced::Border {
                radius,
                width: 1.0,
                color: iced::Color {
                    a: opacity * 0.8,
                    ..theme::bg0_hard()
                },
            },
        },
    };
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: rail,
        horizontal_rail: rail,
        gap: None,
        auto_scroll: scrollable::AutoScroll {
            background: iced::Color::TRANSPARENT.into(),
            border: iced::Border::default(),
            shadow: iced::Shadow::default(),
            icon: iced::Color::TRANSPARENT,
        },
    }
}

/// The gap between an item's icon and its label.
fn list_icon_gap(icon: f32) -> f32 {
    (icon * 0.45).max(6.0)
}

/// How far a list row's content sits in from the row's left edge.
fn list_indent(item: f32) -> f32 {
    item * 0.3
}

/// What an item's icon is drawn from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NavPaneIcon {
    /// An embedded icon, tinted with the item's ink.
    Path(&'static str),
    /// The app's longship in its own colours (the app menu's item).
    Logo,
}

/// What an item of a Navigation pane is: a tab, or one of the two buttons
/// (Harbour, the app menu). It names the item's right-click menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavPaneTarget {
    Tab(NavView),
    Button(NavButton),
}

impl NavPaneTarget {
    /// The item as a place in the navigation's order: a tab or Harbour.
    /// `None` for the app menu's item, which has no place in it (it sits at
    /// one end, and the pane's strip does not hold it).
    pub(crate) const fn ordered(self) -> Option<NavFocus> {
        match self {
            Self::Tab(view) => Some(NavFocus::Tab(view)),
            Self::Button(NavButton::Harbour) => Some(NavFocus::Harbour),
            Self::Button(NavButton::Menu) => None,
        }
    }

    /// The pane's item for a place in the order.
    pub(crate) const fn of(item: NavFocus) -> Self {
        match item {
            NavFocus::Tab(view) => Self::Tab(view),
            NavFocus::Harbour => Self::Button(NavButton::Harbour),
        }
    }

    /// The item's right-click menu: what its twin on a bar has.
    pub(crate) fn entries(self) -> Vec<NavMenuEntry> {
        match self {
            Self::Tab(view) => NavMenuEntry::for_tab(view),
            Self::Button(button) => NavMenuEntry::for_button(button),
        }
    }
}

/// The right-click menus of a Navigation pane's items.
#[derive(Debug)]
pub(crate) struct NavPaneMenus<Message> {
    /// The item whose menu is open, and where.
    pub open: Option<(NavPaneTarget, iced::Point)>,
    /// A right-click on an item (the point to open at) or its menu's
    /// dismissal (`None`).
    pub on_toggle: fn(NavPaneTarget, Option<iced::Point>) -> Message,
    /// A pick of one of a menu's entries.
    pub on_entry: fn(NavMenuEntry) -> Message,
}

// By hand: a derive would ask `Message: Copy`, and only fn pointers that
// return one are held.
impl<Message> Clone for NavPaneMenus<Message> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<Message> Copy for NavPaneMenus<Message> {}

/// What a Navigation pane's items do under the left button.
#[derive(Debug, Clone)]
pub(crate) struct NavPaneActions<Message> {
    /// A click on a tab or on the Harbour item. (The app menu's item opens
    /// through its trigger.)
    pub on_open: fn(NavPaneTarget) -> Message,
    /// A tab or Harbour dragged to index `to` among the items the pane's
    /// strip holds (every item but the app menu's).
    pub on_move: fn(NavFocus, usize) -> Message,
    /// The Escape being pressed dropped a dragged item back.
    pub on_drag_cancelled: Message,
}

/// One item of a Navigation pane.
#[derive(Debug, Clone)]
pub(crate) struct NavPaneItem {
    pub target: NavPaneTarget,
    pub label: &'static str,
    pub icon: NavPaneIcon,
    /// Whether this is the view the keyboard is on (the lit item).
    pub active: bool,
}

/// The application menu's item in a Navigation pane: a row like the views'
/// ("Menu"), lit while its menu is open.
#[derive(Debug, Clone, Copy)]
pub(crate) struct NavPaneMenu {
    /// The icon the item shows where the plan shows icons (the menu's, or
    /// private mode's).
    pub icon: NavPaneIcon,
    /// Whether the menu is open.
    pub open: bool,
    /// Whether the item sits after the views (the Navigation settings' own
    /// choice) or before them.
    pub at_end: bool,
}

/// Which half of the window a Navigation pane is in: an icon's tooltip hangs
/// towards the other, where there is room for it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct NavPaneSide {
    pub right: bool,
    pub lower: bool,
}

impl NavPaneSide {
    /// The side of a cell its tooltip hangs on, clear of the cells beside it.
    fn tip(self, plan: NavPanePlan) -> tooltip::Position {
        if plan.vertical {
            TabPlace::Sidebar {
                content_on_left: self.right,
            }
            .tip()
        } else {
            TabPlace::TopBar {
                at_bottom: self.lower,
            }
            .tip()
        }
    }
}

/// The size one item has in a pane `width` wide laid out as `plan` with
/// `count` items: a list row spans the pane, a row's cells share it.
fn item_size(plan: NavPanePlan, width: f32, count: usize) -> (f32, f32) {
    let inner = (width - 2.0 * PAD).max(0.0);
    let item_width = if plan.vertical {
        inner
    } else {
        let count = count.max(1) as f32;
        ((inner - GAP * (count - 1.0)) / count).max(0.0)
    };
    (item_width, plan.item)
}

/// A Navigation pane's content for a pane `width` by `height`: the items,
/// with the app menu's item before or after them when `menu` gives one.
/// `trigger` builds the menu's press target and anchor at the size it is
/// asked for: it draws nothing itself and lies over the item's face, so the
/// item looks like the rows around it. Every item sits under its
/// right-click menu (`menus`).
///
/// The tabs and Harbour ride in one `DragStrip`: a press and release opens
/// an item, a drag along the list (or the row) moves it. The app menu's item
/// stands outside it, at the end its setting names.
#[expect(
    clippy::too_many_arguments,
    reason = "the pane's items, its two menus, its actions and its size: each is one thing"
)]
pub(crate) fn nav_pane<'a, Message: Clone + 'a>(
    items: &[NavPaneItem],
    actions: NavPaneActions<Message>,
    menu: Option<NavPaneMenu>,
    trigger: impl Fn(f32, f32) -> Element<'a, Message>,
    menus: NavPaneMenus<Message>,
    width: f32,
    height: f32,
    mode: NavDisplayMode,
    side: NavPaneSide,
) -> Element<'a, Message> {
    // The menu takes one item's place in the plan, so the rows share the
    // height (or the cells the width) with it.
    let count = items.len() + usize::from(menu.is_some());
    // A list too long for the pane scrolls, and its rows are laid out in
    // the width its bar leaves them.
    let bar = theme::scrollbar_visibility();
    let width = width - scroll_gutter(height, count, bar);
    let plan = nav_pane_plan(width, height, count, mode);
    let (item_width, item_height) = item_size(plan, width, count);
    // An icon standing alone is named by a tooltip, none while a menu of the
    // item's own is open.
    let named = |cell, label, target, open: bool| {
        if plan.labels {
            return cell;
        }
        let open = open || menus.open.is_some_and(|(of, _)| of == target);
        tooltip_unless_open(cell, label, side.tip(plan), open)
    };
    let (first, last) = match menu {
        Some(menu) => {
            let face = nav_pane_face("Menu", menu.icon, TabState::open(menu.open), plan);
            let cell = iced::widget::stack![face, trigger(item_width, item_height)]
                .width(Length::Fill)
                .boxed();
            let target = NavPaneTarget::Button(NavButton::Menu);
            let cell = with_item_menu(target, named(cell, "Menu", target, menu.open), menus);
            // Beside the strip: a list's row spans the pane, a row's cell
            // takes one share of it (the strip takes the other items').
            let cell = if plan.vertical {
                cell
            } else {
                container(cell).width(Length::Fixed(item_width)).boxed()
            };
            if menu.at_end {
                (None, Some(cell))
            } else {
                (Some(cell), None)
            }
        }
        None => (None, None),
    };
    let NavPaneActions {
        on_open,
        on_move,
        on_drag_cancelled,
    } = actions;
    let mut strip = DragStrip::new(
        if plan.vertical {
            StripAxis::Vertical
        } else {
            StripAxis::Horizontal
        },
        move |item| on_open(NavPaneTarget::of(item)),
        on_move,
        on_drag_cancelled,
    )
    .spacing(GAP)
    .width(Length::Fill)
    .align(Alignment::Center);
    let mut held = 0;
    for item in items {
        // Every item with a place in the order; the app menu's is drawn
        // above, from `menu`.
        let Some(key) = item.target.ordered() else {
            continue;
        };
        // No press of its own: the strip owns its items' clicks.
        let cell = named(nav_pane_cell(item, plan), item.label, item.target, false);
        let cell = with_item_menu(item.target, cell, menus);
        strip = strip.push(key, cell);
        held += 1;
    }
    // With every item hidden there is no strip: an empty one would still
    // take a gap of the list (or the row).
    let strip = (held > 0).then(|| strip.boxed());
    let cells = first.into_iter().chain(strip).chain(last);
    let body: Element<'a, Message> = if plan.vertical {
        let list = Column::with_children(cells)
            .spacing(GAP)
            .width(Length::Fill);
        let scrollbar = match bar {
            ScrollbarVisibility::Always => scrollable::Scrollbar::new()
                .width(SCROLL_RAIL)
                .scroller_width(SCROLL_HANDLE)
                .margin(SCROLL_MARGIN)
                .spacing(0),
            ScrollbarVisibility::OnHover => scrollable::Scrollbar::new()
                .width(SCROLL_RAIL)
                .scroller_width(SCROLL_HANDLE)
                .margin(SCROLL_MARGIN),
            ScrollbarVisibility::Hidden => scrollable::Scrollbar::hidden(),
        };
        scrollable(container(list).padding(PAD).width(Length::Fill))
            .direction(scrollable::Direction::Vertical(scrollbar))
            .height(Length::Fill)
            .style(move |_theme, status| list_scroll_style(bar, status))
            .boxed()
    } else {
        container(
            Row::with_children(cells)
                .spacing(GAP)
                .align_y(Alignment::Center),
        )
        .padding([0.0, PAD])
        .center_y(Length::Fill)
        .width(Length::Fill)
        .boxed()
    };
    container(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_theme| container::Style {
            background: Some(theme::bg0_hard().into()),
            ..Default::default()
        })
        .boxed()
}

/// An item's cell under its right-click menu, open while `menus.open`
/// names the item.
fn with_item_menu<'a, Message: Clone + 'a>(
    target: NavPaneTarget,
    cell: Element<'a, Message>,
    menus: NavPaneMenus<Message>,
) -> Element<'a, Message> {
    let position = menus
        .open
        .filter(|(open, _)| *open == target)
        .map(|(_, position)| position);
    let NavPaneMenus {
        on_toggle,
        on_entry,
        ..
    } = menus;
    context_menu(
        cell,
        target.entries(),
        move |entry, _length| entry.row(on_entry(entry)),
        position.is_some(),
        position,
        move |position| on_toggle(target, position),
    )
    .boxed()
}

/// An item's cell. It has no press of its own: the `DragStrip` it rides in
/// owns its click (a press there cannot tell a click from a drag yet), and
/// takes a press by the pointer cursor the cell shows.
fn nav_pane_cell<'a, Message: Clone + 'a>(
    item: &NavPaneItem,
    plan: NavPanePlan,
) -> Element<'a, Message> {
    mouse_area(
        HoverOverlay::new(nav_pane_face(
            item.label,
            item.icon,
            TabState::current(item.active),
            plan,
        ))
        .border_radius(theme::ui_radius_sm()),
    )
    .interaction(iced::mouse::Interaction::Pointer)
    .boxed()
}

/// What an item in `state` looks like: its icon and label as `plan` says, on
/// the ground and with the line a bar's tab has. No press of its own.
fn nav_pane_face<'a, Message: 'a>(
    label: &'static str,
    icon: NavPaneIcon,
    state: TabState,
    plan: NavPanePlan,
) -> Element<'a, Message> {
    let ink = tab_look(state).ink;
    let mut content = Row::<Element<'a, Message>>::new()
        .spacing(list_icon_gap(plan.icon))
        .align_y(Alignment::Center);
    if plan.icons {
        content = content.push(match icon {
            NavPaneIcon::Path(path) => colored_icon(path, plan.icon, ink).boxed(),
            NavPaneIcon::Logo => app_logo(plan.icon).boxed(),
        });
    }
    if plan.labels {
        content = content.push(
            text(label)
                .size(plan.font)
                .font(theme::weighted_ui_font(if state != TabState::Idle {
                    iced::font::Weight::Bold
                } else {
                    iced::font::Weight::Medium
                }))
                .color(ink)
                .wrapping(iced::widget::text::Wrapping::None)
                .boxed(),
        );
    }
    // A list row reads from its left edge, like a menu; a cell of the row
    // and an icon standing alone are centred.
    let centred = !plan.vertical || !plan.labels;
    let content: Element<'a, Message> = if centred {
        container(content).center_x(Length::Fill).boxed()
    } else {
        row![Space::new().width(list_indent(plan.item)), content].boxed()
    };
    let cell = container(content)
        .width(Length::Fill)
        .height(Length::Fixed(plan.item))
        .align_y(Alignment::Center)
        .clip(true);
    // Along a list row's left edge the label is a line of text high.
    let (place, mark) = if plan.vertical {
        (TabPlace::PaneList, plan.font.max(plan.icon))
    } else {
        let face = TextFace::new(plan.font, theme::weighted_ui_font(iced::font::Weight::Bold));
        let icon = if plan.icons { plan.icon } else { 0.0 };
        let label = if plan.labels {
            text_width(label, face)
        } else {
            0.0
        };
        let gap = if plan.icons && plan.labels {
            list_icon_gap(plan.icon)
        } else {
            0.0
        };
        (TabPlace::PaneRow, icon + gap + label)
    };
    tab_face(cell, state, place, mark).boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: NavDisplayMode = NavDisplayMode::TextAndIcons;

    #[test]
    fn a_short_wide_pane_is_a_row_and_a_taller_one_a_list() {
        assert!(!nav_pane_plan(1400.0, 44.0, 8, BOTH).vertical);
        assert!(!nav_pane_plan(1400.0, STRIP_MAX_HEIGHT, 8, BOTH).vertical);
        assert!(nav_pane_plan(1400.0, STRIP_MAX_HEIGHT + 1.0, 8, BOTH).vertical);
        assert!(nav_pane_plan(260.0, 800.0, 8, BOTH).vertical);
    }

    #[test]
    fn items_grow_with_the_pane_up_to_a_limit() {
        // A list's rows share the height, between the two bounds.
        assert_eq!(nav_pane_plan(260.0, 160.0, 8, BOTH).item, ROW_MIN);
        assert_eq!(nav_pane_plan(260.0, 400.0, 8, BOTH).item, 47.0);
        assert_eq!(nav_pane_plan(260.0, 2000.0, 8, BOTH).item, ROW_MAX);
        // And the text and icons follow the rows, within their own.
        let small = nav_pane_plan(260.0, 240.0, 8, BOTH);
        let large = nav_pane_plan(260.0, 2000.0, 8, BOTH);
        assert!(small.font < large.font && small.icon < large.icon);
        assert_eq!((large.font, large.icon), (18.0, 28.0));
        // A bar's cells keep an inset inside the pane's height.
        assert_eq!(nav_pane_plan(1400.0, 44.0, 8, BOTH).item, 36.0);
        assert_eq!(nav_pane_plan(1400.0, 20.0, 8, BOTH).item, CELL_MIN);
        assert_eq!(nav_pane_plan(1400.0, 96.0, 8, BOTH).item, CELL_MAX);
    }

    #[test]
    fn labels_and_icons_follow_nav_display_while_a_label_fits() {
        let text = nav_pane_plan(300.0, 600.0, 8, NavDisplayMode::TextOnly);
        assert!(text.labels && !text.icons);
        let both = nav_pane_plan(300.0, 600.0, 8, BOTH);
        assert!(both.labels && both.icons);
        let icons = nav_pane_plan(300.0, 600.0, 8, NavDisplayMode::IconsOnly);
        assert!(!icons.labels && icons.icons);
    }

    #[test]
    fn where_no_label_fits_the_icons_stand_alone_in_every_mode() {
        for mode in [NavDisplayMode::TextOnly, BOTH, NavDisplayMode::IconsOnly] {
            // A narrow list, and a row with too many cells for its width.
            for plan in [
                nav_pane_plan(60.0, 600.0, 8, mode),
                nav_pane_plan(400.0, 44.0, 8, mode),
            ] {
                assert!(!plan.labels && plan.icons, "{mode:?} {plan:?}");
            }
        }
        // Fewer cells in the same row keep their labels.
        assert!(nav_pane_plan(400.0, 44.0, 4, BOTH).labels);
    }

    #[test]
    fn a_narrow_lists_text_shrinks_so_the_widest_label_fits() {
        // Tall rows in a pane at the panes' minimum width: the text gives
        // way before the label would be cut.
        let narrow = nav_pane_plan(160.0, 640.0, 8, BOTH);
        let wide = nav_pane_plan(320.0, 640.0, 8, BOTH);
        assert_eq!(narrow.item, wide.item);
        assert!(narrow.labels && narrow.font < wide.font);
        let room =
            160.0 - 2.0 * PAD - list_indent(narrow.item) - narrow.icon - list_icon_gap(narrow.icon);
        assert!(narrow.font * WIDEST_LABEL_EMS <= room + 0.01);
        assert_eq!(wide.font, 18.0);
        // Never under the smallest text the bars use.
        assert_eq!(nav_pane_plan(112.0, 640.0, 8, BOTH).font, FONT_MIN);
    }

    #[test]
    fn an_item_spans_a_list_and_shares_a_row() {
        let list = nav_pane_plan(300.0, 600.0, 9, BOTH);
        assert_eq!(item_size(list, 300.0, 9), (300.0 - 2.0 * PAD, list.item));
        let strip = nav_pane_plan(908.0, 44.0, 9, BOTH);
        let (cell, height) = item_size(strip, 908.0, 9);
        assert_eq!(height, strip.item);
        // Nine cells and the gaps between them fill the pane's inside.
        assert!((cell * 9.0 + GAP * 8.0 - (908.0 - 2.0 * PAD)).abs() < 0.01);
    }

    /// The height a list's rows, the gaps between them and the pane's
    /// padding take.
    fn list_height(plan: NavPanePlan, count: usize) -> f32 {
        plan.item * count as f32 + GAP * (count as f32 - 1.0) + 2.0 * PAD
    }

    #[test]
    fn a_lists_rows_fit_the_pane_with_their_gaps_until_they_are_at_their_smallest() {
        // Nine rows in the owner's 588 px pane: the rows are sized to what
        // the gaps and the padding leave, so nothing scrolls.
        for height in [300.0, 400.0, 588.0, 599.0, 601.0, 2000.0] {
            let plan = nav_pane_plan(160.0, height, 9, BOTH);
            assert!(list_height(plan, 9) <= height, "{height} {plan:?}");
            assert!(!list_scrolls(height, 9), "{height}");
        }
        // Rows at their smallest in a pane too short for them all scroll.
        let short = nav_pane_plan(160.0, 200.0, 9, BOTH);
        assert_eq!(short.item, ROW_MIN);
        assert!(list_height(short, 9) > 200.0 && list_scrolls(200.0, 9));
        // The edge: the last height nine smallest rows fit in.
        let fits = ROW_MIN * 9.0 + GAP * 8.0 + 2.0 * PAD;
        assert!(!list_scrolls(fits, 9) && list_scrolls(fits - 1.0, 9));
        // A bar never scrolls.
        assert!(!list_scrolls(44.0, 9));
    }

    #[test]
    fn a_scrolling_list_gives_its_bar_a_column_only_when_the_bar_stays_on_screen() {
        use ScrollbarVisibility::{Always, Hidden, OnHover};
        assert_eq!(scroll_gutter(200.0, 9, Always), 16.0);
        assert_eq!(scroll_gutter(200.0, 9, OnHover), 0.0);
        assert_eq!(scroll_gutter(200.0, 9, Hidden), 0.0);
        assert_eq!(scroll_gutter(588.0, 9, Always), 0.0);
    }

    #[test]
    fn the_lists_bar_wears_the_slot_lists_colours() {
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let idle = scrollable::Status::Active {
            is_horizontal_scrollbar_disabled: true,
            is_vertical_scrollbar_disabled: false,
        };
        let on_bar = scrollable::Status::Hovered {
            is_horizontal_scrollbar_hovered: false,
            is_vertical_scrollbar_hovered: true,
            is_horizontal_scrollbar_disabled: true,
            is_vertical_scrollbar_disabled: false,
        };
        let ink = |style: scrollable::Style| match style.vertical_rail.scroller.background {
            iced::Background::Color(color) => color,
            other @ iced::Background::Gradient(_) => panic!("a flat handle, got {other:?}"),
        };
        let always = list_scroll_style(ScrollbarVisibility::Always, idle);
        assert_eq!(
            ink(always),
            iced::Color {
                a: 0.7,
                ..theme::accent_bright()
            }
        );
        assert!(always.vertical_rail.background.is_some());
        assert_eq!(
            ink(list_scroll_style(ScrollbarVisibility::Always, on_bar)),
            iced::Color {
                a: 0.9,
                ..theme::accent()
            }
        );
        // On Hover: no rail, and no handle until the pointer is over the list.
        let hover = list_scroll_style(ScrollbarVisibility::OnHover, idle);
        assert_eq!(ink(hover).a, 0.0);
        assert!(hover.vertical_rail.background.is_none());
        assert!(ink(list_scroll_style(ScrollbarVisibility::OnHover, on_bar)).a > 0.0);
    }

    #[test]
    fn an_empty_pane_still_has_a_plan() {
        let plan = nav_pane_plan(300.0, 600.0, 0, BOTH);
        assert!(plan.vertical && plan.item.is_finite());
    }
}
