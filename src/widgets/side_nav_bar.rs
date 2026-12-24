//! Side Navigation Bar — vertical nav tabs for Side layout mode
//!
//! Renders view tab buttons in a vertical column on the left edge of the
//! app. Each button uses a canvas widget with rotated text (-90°, reading
//! bottom-to-top). Styling mirrors the horizontal nav bar's flat redesign:
//!
//!   - Flat mode: 32 px wide chrome, edge-to-edge tab cells drawn by
//!     `nav_tab::tab_face` (the current cell raised, with a 3 px accent line
//!     on the edge facing the content) and 1 px `theme::border()` horizontal
//!     rules between cells.
//!   - Rounded mode: 40 px wide chrome with 4 px outer gutters around 32 px
//!     `ui_radius_md()` tab cards; rules inset 14 px on each side so they
//!     float between the rounded cards.
//!
//! Emits the same `NavBarMessage` variants as the horizontal nav bar.

use std::f32::consts::FRAC_PI_2;

use iced::{
    Color, Element, Length, Point, Rectangle, Vector, Widget as _,
    font::Weight,
    widget::{Space, canvas, column, container, mouse_area, row},
};
use nokkvi_data::types::player_settings::NavDisplayMode;

use super::{
    nav_bar::{NavBarMessage, NavFocus, NavView, ShownItems, colored_icon},
    nav_tab::{TabPlace, TabState, tab_face, tab_look},
    text_measure::{TextFace, text_width},
};
use crate::theme;

/// Side-nav width (px) by chrome mode.
/// - Flat mode: 32 px — edge-to-edge tab cells.
/// - Rounded mode: 40 px — 4 px outer gutters on each side of 32 px
///   `ui_radius_md()` tab cards so the rounded corners breathe.
///
/// Exposed as a function so callers always see the current mode's value.
const SIDE_NAV_WIDTH_FLAT: f32 = 32.0;
const SIDE_NAV_WIDTH_ROUNDED: f32 = 40.0;

#[inline]
pub(crate) fn side_nav_width() -> f32 {
    if theme::is_rounded_mode() {
        SIDE_NAV_WIDTH_ROUNDED
    } else {
        SIDE_NAV_WIDTH_FLAT
    }
}

/// Width of the side-nav right-edge separator (1 px `theme::border()`).
pub(crate) const SIDE_NAV_BORDER: f32 = 1.0;

/// Current side-nav total horizontal footprint (icons + right-edge
/// border) for the active chrome mode. After L6 migration this is the
/// only public symbol — the old `SIDE_NAV_TOTAL_WIDTH` worst-case const
/// was removed once `app_view::content_pane_width()` moved to the live
/// function.
#[inline]
pub(crate) fn side_nav_total_width() -> f32 {
    side_nav_width() + SIDE_NAV_BORDER
}

/// Height of the cluster cells (hamburger and library trigger at the top of
/// the column). Sized to match the icon-only tab profile so the cluster
/// reads as a uniform band with the tabs below, regardless of display mode.
const ICON_TAB_HEIGHT: f32 = 36.0;

/// Height of the icon slot within text+icon tabs (the only Fixed-height
/// component left in `side_nav_tab_content`; the rotated label below it
/// takes `Length::Fill` so the pair tracks the cell's `FillPortion(1)` lane).
const ICON_SLOT_HEIGHT: f32 = 22.0;

/// Icon size in the side nav bar
const ICON_SIZE: f32 = 14.0;
/// Text size of a tab's sideways label.
const LABEL_SIZE: f32 = 12.0;

/// Inner gutter (px) around rounded-mode tab cards. Matches the design
/// CSS `margin: 0 4px` on `.nk-side-tab` (rounded).
const SIDE_NAV_CARD_GUTTER: f32 = 4.0;

/// Vertical padding (px) at the top/bottom of the rounded-mode side
/// nav stack. Matches `padding: 8px 4px` on the rounded `.nk-sidenav`.
const SIDE_NAV_TRAY_PAD_V: f32 = 8.0;

/// Width (px) of an individual tab card inside the sidebar. Flat mode
/// fills the whole sidebar; rounded mode leaves a 4 px gutter on each
/// side so the rounded corners aren't clipped against the chrome edge.
/// Happens to be 32 px in both modes today (`40 - 2*4 = 32 = 32`).
#[inline]
fn side_nav_tab_width() -> f32 {
    if theme::is_rounded_mode() {
        side_nav_width() - 2.0 * SIDE_NAV_CARD_GUTTER
    } else {
        side_nav_width()
    }
}

/// The height of Harbour's cell beside word tabs, its gaps (`spacing` above
/// and below) and its rule included: an icon needs no more than the app menu's
/// cell has.
fn harbour_cell_height(spacing: f32) -> f32 {
    ICON_TAB_HEIGHT + 2.0 * spacing + 1.0
}

/// Data passed to the side nav bar for rendering
pub(crate) struct SideNavBarData {
    /// Whether the content the sidebar leads to is on its LEFT (the pane
    /// layout docked it on a right edge): the 1 px edge rule is drawn on
    /// that side.
    pub content_on_left: bool,
    pub current_view: NavView,
    /// The tabs and Harbour, in order (`nav_tab_order` less the hidden ones);
    /// dragging one changes the order.
    pub items: ShownItems,
    /// Whether the library picker shows (`nav_hidden_items`; it also hides
    /// itself on a server with one library).
    pub show_library_picker: bool,
    /// Whether the app menu button sits at the sidebar's bottom
    /// (`nav_menu_at_end`), in place of its top.
    pub menu_at_end: bool,
    /// Where the app menu button's right-click menu (Move to Other End) is
    /// open.
    pub menu_button_menu: Option<iced::Point>,
    /// The item whose right-click menu (hide it) is open, and where.
    pub tab_menu: Option<(NavFocus, iced::Point)>,
    /// The keyboard-highlighted item (Focus Navigation), drawn as an inverted
    /// chip (`nav_tab::tab_look`).
    pub nav_focus: Option<NavFocus>,
    pub settings_open: bool,
    /// A playlist-edit session is active — render the contextual editor cell.
    pub editor_session_active: bool,
    /// The editor view is the current destination — highlight that cell.
    pub editor_active: bool,
    /// Harbour is the current destination (`current_view` falls back to
    /// `Queue` for it).
    pub harbour_active: bool,
    /// Whether no nav item is the current one: the pane layout is up and no
    /// pane shows the view the keyboard is on (a layout without a main
    /// pane), so no tab is lit.
    pub no_view_shown: bool,
    /// Total libraries known to the client. `<= 1` hides the footer
    /// library trigger entirely (same suppression rule as the top-nav
    /// variant — see `libraries_imp_plan.md` §2).
    pub library_count: usize,
    /// Subset of `library_count` currently in the active selection.
    pub active_library_count: usize,
    /// Whether the library-filter popover is currently open.
    pub library_selector_open: bool,
    pub hamburger_open: bool,
    pub is_light_mode: bool,
    /// Whether the hamburger lists Close to Tray (the tray icon is on).
    pub show_close_to_tray: bool,
    /// Whether private mode is on (the app menu shows it).
    pub private_mode: bool,
}

/// Canvas program that draws the side-nav tab's rotated label.
///
/// The label alone: the cell around it draws its ground and the current tab's
/// line (`nav_tab`).
struct RotatedLabel {
    label: &'static str,
    color: Color,
}

impl<Message> canvas::Program<Message> for RotatedLabel {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &iced::Renderer,
        _theme: &iced::Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());

        // Translate to center, rotate -90°, draw text (reads bottom-to-top)
        let center = frame.center();
        frame.translate(Vector::new(center.x, center.y));
        frame.rotate(-FRAC_PI_2);

        frame.fill_text(canvas::Text {
            content: self.label.to_uppercase(),
            position: Point::new(0.0, 0.0),
            color: self.color,
            size: iced::Pixels(LABEL_SIZE),
            font: theme::weighted_ui_font(Weight::Bold),
            align_x: iced::alignment::Horizontal::Center.into(),
            align_y: iced::alignment::Vertical::Center,
            ..Default::default()
        });

        vec![frame.into_geometry()]
    }
}

/// Build side nav tab content based on display mode.
///
/// Returns content whose height is `Length::Fill` so the inner glyph adapts
/// to the outer cell's `FillPortion(1)` lane. Mirrors the top-bar centering
/// fix: a Fixed-height inner overruns the cell at short window heights and
/// bleeds into neighbouring tabs, whereas a Fill inner inherits the cell's
/// vertical extent so the canvas always centers its rotated text against
/// the cell's actual bounds and clips cleanly at the cell boundary.
fn side_nav_tab_content(
    label: &'static str,
    icon_path: &'static str,
    display_mode: NavDisplayMode,
    text_color: Color,
) -> Element<'static, NavBarMessage> {
    let card_width = side_nav_tab_width();
    match display_mode {
        NavDisplayMode::TextOnly => canvas(RotatedLabel {
            label,
            color: text_color,
        })
        .width(Length::Fixed(card_width))
        .height(Length::Fill)
        .boxed(),
        NavDisplayMode::IconsOnly => container(colored_icon(icon_path, ICON_SIZE, text_color))
            .width(Length::Fixed(card_width))
            .height(Length::Fill)
            .align_x(iced::Alignment::Center)
            .align_y(iced::Alignment::Center)
            .boxed(),
        NavDisplayMode::TextAndIcons => {
            // Icon header stays at its `ICON_SLOT_HEIGHT` slot anchored to
            // the bottom of the slot (the design's `align_y(End)` rule
            // tucks the icon flush against the rotated label below). The
            // label canvas takes the remaining cell height via `Fill`, so
            // the pair tracks the cell's `FillPortion(1)` lane instead of
            // overflowing the cell at short windows.
            let icon_widget = container(colored_icon(icon_path, ICON_SIZE, text_color))
                .width(Length::Fixed(card_width))
                .height(Length::Fixed(ICON_SLOT_HEIGHT))
                .align_x(iced::Alignment::Center)
                .align_y(iced::Alignment::End);

            let label_canvas = canvas(RotatedLabel {
                label,
                color: text_color,
            })
            .width(Length::Fixed(card_width))
            .height(Length::Fill);

            column![icon_widget, label_canvas]
                .spacing(0)
                .width(Length::Fixed(card_width))
                .height(Length::Fill)
                .boxed()
        }
    }
}

/// Build the vertical side navigation bar
pub(crate) fn side_nav_bar(data: SideNavBarData) -> Element<'static, NavBarMessage> {
    let content_on_left = data.content_on_left;
    let settings_open = data.settings_open;
    let editor_active = data.editor_active;
    // See the top-nav note: suppress the (fallback-Queue) tab highlight while
    // Harbour is the active destination — its own cell carries it.
    let harbour_active = data.harbour_active;
    let current = data.current_view;
    let is_rounded = theme::is_rounded_mode();

    let nav_focus = data.nav_focus;
    let place = TabPlace::Sidebar { content_on_left };
    // A cell's face: its label and icon on the ground its state gives, with
    // the current one's line. Rounded mode rounds it to a pill
    // (`ui_radius_pill()` is zero in flat mode, whose cells are
    // 1-px-`border()`-separated).
    //
    // Each cell claims `FillPortion(1)` of the column's remaining vertical
    // space so the stack distributes evenly down the full sidebar instead of
    // leaving a trailing dead zone below the last cell. `align_y` keeps the
    // centered glyph (icon / rotated label / stacked pair) anchored in the
    // middle of the now-taller cell.
    let nav_face =
        |label: &'static str, icon_path: &'static str, display: NavDisplayMode, state: TabState| {
            let ink = tab_look(state).ink;
            let content = side_nav_tab_content(label, icon_path, display, ink);
            let cell = container(content)
                .padding(0)
                .width(Length::Fixed(side_nav_tab_width()))
                .height(Length::FillPortion(1))
                .align_y(iced::Alignment::Center);
            let mark = match display {
                NavDisplayMode::IconsOnly => ICON_SIZE,
                NavDisplayMode::TextOnly | NavDisplayMode::TextAndIcons => {
                    let face = TextFace::new(LABEL_SIZE, theme::weighted_ui_font(Weight::Bold));
                    text_width(&label.to_uppercase(), face)
                }
            };
            tab_face(cell, state, place, mark)
        };
    // An icon standing alone names itself.
    let named = |cell: Element<'static, NavBarMessage>,
                 label: &'static str,
                 display: NavDisplayMode,
                 menu_open: bool|
     -> Element<'static, NavBarMessage> {
        if display == NavDisplayMode::IconsOnly {
            super::menu_chrome::tooltip_unless_open(cell, label, place.tip(), menu_open)
        } else {
            cell
        }
    };
    let nav_tab = |(label, icon_path): (&'static str, &'static str),
                   display: NavDisplayMode,
                   is_active: bool,
                   is_focused: bool,
                   menu_open: bool,
                   on_press: Option<NavBarMessage>|
     -> Element<'static, NavBarMessage> {
        let state = TabState::new(is_active, is_focused);
        let face = nav_face(label, icon_path, display, state);
        let tab = mouse_area(
            super::hover_overlay::HoverOverlay::new(face).border_radius(theme::ui_radius_pill()),
        )
        .interaction(iced::mouse::Interaction::Pointer);
        // The regular tabs pass `None`: their `DragStrip` owns the click.
        let tab = match on_press {
            Some(message) => tab.on_press(message).boxed(),
            None => tab.boxed(),
        };
        named(tab, label, display, menu_open)
    };

    // Separator line between tabs (horizontal rule in the vertical layout).
    // Flat mode: 1 px `theme::border()` rule running the full sidebar
    // width, mirroring the design's `border-bottom: 1px solid #1a2024`
    // on `.nk-side-tab`. Rounded mode: same rule but inset 14 px on
    // each side so it floats inside the gap between the rounded cards
    // (matches the design's `margin: 6px 14px` on `.nk-side-divider`).
    let side_inset = if is_rounded { 14.0_f32 } else { 0.0 };
    let separator = move || -> Element<'_, NavBarMessage> {
        let rule = container(iced::widget::Space::new())
            .width(Length::Fill)
            .height(Length::Fixed(1.0))
            .style(|_| container::Style {
                background: Some(theme::border().into()),
                ..Default::default()
            });
        if side_inset > 0.0 {
            row![
                iced::widget::Space::new().width(Length::Fixed(side_inset)),
                rule,
                iced::widget::Space::new().width(Length::Fixed(side_inset)),
            ]
            .height(Length::Fixed(1.0))
            .boxed()
        } else {
            rule.boxed()
        }
    };

    // Settings' cell while Settings is open: the current one, and not a button.
    let display = theme::nav_display_mode();
    let settings_indicator: Option<Element<'_, NavBarMessage>> = settings_open.then(|| {
        let icon = "assets/icons/settings.svg";
        let face = nav_face("Settings", icon, display, TabState::Current).boxed();
        named(face, "Settings", display, false)
    });

    // -------------------------------------------------------------------------
    // Library-filter trigger (rendered ABOVE the Queue tab; its popover is the
    // root's: `library_popover`)
    // -------------------------------------------------------------------------
    //
    // The trigger renders compact: icon-only 28 × 28 in the neutral
    // state, icon + pip + `N/M` text stacked vertically in 28 × 44
    // when filtered. Mounting at the top of the column (rather than
    // the footer) keeps the button visible on short windows and
    // matches the top-nav layout that puts the trigger before the
    // Queue tab.
    //
    // Trigger self-suppresses to `Space::new()` when
    // `library_count <= 1`, so the slot collapses naturally on
    // single-library servers.
    // Hidden by the user (`nav_hidden_items`): the trigger suppresses itself
    // as on a one-library server, and its popover stays shut.
    let library_count = if data.show_library_picker {
        data.library_count
    } else {
        0
    };
    let active_library_count = data.active_library_count;
    let library_selector_open = data.library_selector_open && data.show_library_picker;

    // Chassis matches the icon-only side-nav tab cell (56 wide × 36
    // tall) so the hamburger, library trigger, and nav tabs share the
    // same column band — uniform width with the tab cards above them,
    // pill-shaped in rounded mode to match the tabs' active-state pill.
    let nav_width = side_nav_width();
    let cluster_cell_width = side_nav_tab_width();
    let cluster_cell_height = ICON_TAB_HEIGHT;
    // `ui_radius_pill()` returns `0.0.into()` in flat mode.
    let cluster_radius = theme::ui_radius_pill();

    let hamburger_inner: Element<'static, NavBarMessage> = super::hover_overlay::HoverOverlay::new(
        crate::widgets::hamburger_menu::HamburgerMenu::new(
            NavBarMessage::from_menu_action,
            |open| {
                NavBarMessage::SetOpenMenu(open.then_some(crate::app_message::OpenMenu::Hamburger))
            },
            data.hamburger_open,
            data.is_light_mode,
        )
        .close_to_tray(data.show_close_to_tray)
        .private_mode(data.private_mode)
        .on_nav()
        .chassis(cluster_cell_width, cluster_cell_height),
    )
    .border_radius(cluster_radius)
    .boxed();
    let hamburger: Element<'static, NavBarMessage> = container(hamburger_inner)
        .width(Length::Fixed(nav_width))
        .center_x(Length::Fixed(nav_width))
        .boxed();

    let library_chassis = iced::Size::new(cluster_cell_width, cluster_cell_height);
    let library_trigger_inner = super::hover_overlay::HoverOverlay::new(
        container(super::library_filter_trigger::library_filter_trigger(
            library_count,
            active_library_count,
            library_selector_open,
            library_chassis,
            library_chassis,
            |open, trigger_bounds| NavBarMessage::LibraryOpenChange {
                open,
                trigger_bounds,
            },
        ))
        .align_x(iced::Alignment::Center),
    )
    .border_radius(cluster_radius);
    let library_trigger: Element<'_, NavBarMessage> = container(library_trigger_inner)
        .width(Length::Fixed(nav_width))
        .center_x(Length::Fixed(nav_width))
        .boxed();

    // Wrap each tab card in a 4-px-gutter row in rounded mode so the
    // cards float inside the 64-px sidebar with even left/right
    // margins; flat mode renders the card edge-to-edge (no wrap).
    // `height(Length::Fill)` is required so the wrapping container
    // doesn't compress its `FillPortion(1)` child to its content's
    // intrinsic height — the wrap inherits the column's leftover
    // vertical space and forwards it intact to the tab cell inside.
    fn wrap_in_gutter<'a>(
        elem: Element<'a, NavBarMessage>,
        is_rounded: bool,
        nav_width: f32,
    ) -> Element<'a, NavBarMessage> {
        if is_rounded {
            container(elem)
                .width(Length::Fixed(nav_width))
                .height(Length::Fill)
                .center_x(Length::Fixed(nav_width))
                .boxed()
        } else {
            elem
        }
    }

    // Inter-tab spacing in rounded mode (so the cards don't touch top
    // to bottom).
    let stack_spacing: f32 = if is_rounded {
        SIDE_NAV_CARD_GUTTER
    } else {
        0.0
    };

    // Build vertical column: hamburger + library cluster on top, then
    // a divider, then the tabs. Mirrors the top-nav layout but
    // rotated 90°.
    //
    // `height(Length::Fill)` is required so the column's `FillPortion(1)`
    // tab children get pass-3 layout (split remaining space) instead of
    // being compressed to their intrinsic height. The parent
    // `container(tabs).height(Length::Fill)` already gives `main_compress
    // = false`; the column must declare Fill height itself for that to
    // propagate to its own children.
    //
    // Every tab sits in a cell holding its own gaps and its trailing rule
    // (which travel with a dragged tab), so the cells pack with no spacing and
    // the strip's tabs and the Settings / Editing cells split the height
    // evenly.
    // The app menu sits at one end of the sidebar: it leads the cluster at the
    // top, or stands after the tabs, which push it to the bottom.
    let menu_open = data.hamburger_open || data.menu_button_menu.is_some();
    let hamburger =
        super::menu_chrome::tooltip_unless_open(hamburger, "Menu", place.tip(), menu_open);
    let hamburger = super::nav_bar::menu_button_with_menu(hamburger, data.menu_button_menu);
    let (start_menu, end_menu) = if data.menu_at_end {
        (None, Some(hamburger))
    } else {
        (Some(hamburger), None)
    };
    // The cluster's rule closes it off from the tabs; with nothing in the
    // cluster there is nothing to close off.
    let library_shows =
        data.show_library_picker && super::library_filter_trigger::has_picker(data.library_count);
    let cluster_has_items = start_menu.is_some() || library_shows;
    let cluster = iced::widget::Column::<Element<'static, NavBarMessage>>::new()
        .extend(start_menu)
        .push(library_trigger)
        .extend(cluster_has_items.then(separator))
        .spacing(stack_spacing)
        .width(Length::Fixed(nav_width));
    let tab_cell =
        |tab: Element<'static, NavBarMessage>, height: Length| -> Element<'static, NavBarMessage> {
            column![
                container(wrap_in_gutter(tab, is_rounded, nav_width))
                    .padding([stack_spacing, 0.0])
                    .height(Length::Fill),
                separator(),
            ]
            .width(Length::Fixed(nav_width))
            .height(height)
            .boxed()
        };
    let share = Length::FillPortion(1);

    // The tabs ride in a vertical `DragStrip`: press and drag one up or down
    // to move it (`MoveItem`), a click (press and release) switches the view.
    //
    // With no cell sharing the height the strip stays in the column (the tree
    // keeps its shape): it takes only its own height beside a Settings /
    // Editing cell, and otherwise fills the column so an app menu at the end
    // stays at the bottom.
    let other_cells = settings_open || data.editor_session_active;
    let strip_height = super::nav_bar::strip_portion(&data.items).unwrap_or(if other_cells {
        Length::Shrink
    } else {
        Length::Fill
    });
    let mut strip = super::nav_bar::tab_strip(super::drag_strip::StripAxis::Vertical)
        .width(Length::Fixed(nav_width))
        .height(strip_height);
    for &item in data.items.iter() {
        // No regular tab is active while editing — the editor cell carries the
        // active state (current_view falls back to Queue for the editor view).
        let is_active = match item {
            NavFocus::Tab(view) => {
                !settings_open
                    && !editor_active
                    && !harbour_active
                    && !data.no_view_shown
                    && current == view
            }
            NavFocus::Harbour => harbour_active,
        };
        // Beside the sideways words Harbour is its icon alone, in a cell as
        // tall as the app menu's; under Icons Only it is a cell like theirs.
        let (display, height) = if item == NavFocus::Harbour && display != NavDisplayMode::IconsOnly
        {
            (
                NavDisplayMode::IconsOnly,
                Length::Fixed(harbour_cell_height(stack_spacing)),
            )
        } else {
            (display, share)
        };
        let tab = nav_tab(
            item.tab(),
            display,
            is_active,
            nav_focus == Some(item),
            super::nav_bar::tab_menu_open(item, data.tab_menu),
            None,
        );
        let tab = super::nav_bar::tab_with_menu(item, tab, data.tab_menu);
        strip = strip.push(item, tab_cell(tab, height));
    }
    let mut tabs = column![cluster.boxed(), strip.boxed()]
        .width(Length::Fixed(nav_width))
        .height(Length::Fill);

    if let Some(indicator) = settings_indicator {
        tabs = tabs.push(tab_cell(indicator, share));
    }

    // Contextual editor cell — present only while an edit session is active.
    if data.editor_session_active {
        let editing = nav_tab(
            ("Editing", "assets/icons/pencil.svg"),
            display,
            editor_active,
            false,
            false,
            Some(NavBarMessage::SwitchToEditor),
        );
        tabs = tabs.push(tab_cell(editing, share));
    }

    // What sits at the bottom: a FIXED-height group appended after the
    // `FillPortion(1)` tabs, so the tabs expand and push it to the bottom
    // edge (the mirror of the cluster pinned at the top). Left out while the
    // app menu is at the top: the last child, so nothing before it moves in
    // the tree.
    if end_menu.is_some() {
        tabs = tabs.push(
            iced::widget::Column::<Element<'static, NavBarMessage>>::new()
                .push(separator())
                .extend(end_menu)
                .spacing(stack_spacing)
                .padding(iced::Padding::ZERO.top(stack_spacing))
                .width(Length::Fixed(nav_width))
                .boxed(),
        );
    }

    // Apply top/bottom tray padding in rounded mode (matches the design's
    // `padding: 8px 4px` on the rounded `.nk-sidenav`).
    let tray_padding = if is_rounded {
        iced::Padding {
            top: SIDE_NAV_TRAY_PAD_V,
            bottom: SIDE_NAV_TRAY_PAD_V,
            left: 0.0,
            right: 0.0,
        }
    } else {
        iced::Padding::ZERO
    };

    // No trailing Fill spacer — each tab cell already declares
    // `FillPortion(1)` height, so the tab stack itself consumes any
    // leftover vertical space. A trailing `Space::Fill` here would
    // claim a 1/(N+1) share of the lane and shave a slice off every
    // tab cell.

    // The edge separator (1 px `theme::border()` vertical rule).
    let right_edge: Element<'_, NavBarMessage> = container(Space::new())
        .width(Length::Fixed(SIDE_NAV_BORDER))
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(theme::border().into()),
            ..Default::default()
        })
        .boxed();

    let tray: Element<'_, NavBarMessage> = container(tabs)
        .width(Length::Fixed(nav_width))
        .height(Length::Fill)
        .padding(tray_padding)
        .style(theme::container_bg0_hard)
        .boxed();
    // The rule sits between the sidebar and its content.
    let cells = if content_on_left {
        row![right_edge, tray]
    } else {
        row![tray, right_edge]
    };
    container(cells.spacing(0).height(Length::Fill))
        .width(Length::Fixed(side_nav_total_width()))
        .height(Length::Fill)
        .boxed()
}

#[cfg(test)]
mod tests {
    use iced::Size;

    use super::*;
    use crate::{
        View,
        test_helpers::{home_app, mount, software_renderer},
    };

    /// Harbour's cell is as wide as the tabs'. Beside sideways words it is an
    /// icon of the app menu's height; under Icons Only it takes a share of the
    /// height as every tab does.
    #[tokio::test]
    async fn harbours_cell_is_as_wide_as_the_tabs() {
        use nokkvi_data::types::player_settings::RoundedMode;
        let renderer = software_renderer().await;
        let _guard = theme::THEME_MODE_LOCK.lock();
        let (display, rounded) = (theme::nav_display_mode(), theme::rounded_mode());
        for mode in [RoundedMode::Off, RoundedMode::On] {
            theme::set_rounded_mode(mode);
            let spacing = if theme::is_rounded_mode() {
                SIDE_NAV_CARD_GUTTER
            } else {
                0.0
            };
            for shown in [
                NavDisplayMode::TextOnly,
                NavDisplayMode::TextAndIcons,
                NavDisplayMode::IconsOnly,
            ] {
                theme::set_nav_display_mode(shown);
                let mut app = home_app();
                app.current_view = View::Albums;
                app.settings.nav_tab_order = vec!["queue".into(), "harbour".into()];
                let mut bar = side_nav_bar(app.side_nav_view_data(false));
                let size = Size::new(side_nav_total_width(), 900.0);
                let tree = mount(&renderer, &mut bar, size);
                // container > row > tray > column > [cluster, strip]
                let strip = &tree.children[0].children[0].children[0].children[1];
                assert_eq!(strip.children.len(), 8, "{mode:?} {shown:?}");
                let (queue, harbour) = (&strip.children[0].size, &strip.children[1].size);
                assert_eq!(harbour.width, queue.width, "{mode:?} {shown:?}");
                assert_eq!(harbour.width, side_nav_width(), "{mode:?} {shown:?}");
                if shown == NavDisplayMode::IconsOnly {
                    assert!((harbour.height - queue.height).abs() < 1.01, "{mode:?}");
                } else {
                    assert_eq!(harbour.height, harbour_cell_height(spacing), "{mode:?}");
                    assert!(queue.height > harbour.height, "{mode:?} {shown:?}");
                }
            }
        }
        theme::set_nav_display_mode(display);
        theme::set_rounded_mode(rounded);
    }
}
