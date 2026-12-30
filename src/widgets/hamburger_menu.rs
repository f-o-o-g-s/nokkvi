//! Hamburger Menu Widget
//!
//! The application menu's button, which wears the app's longship
//! (`app_logo`), and the menu it opens as an overlay.
//!
//! Controlled by the parent: `is_open` and `on_open_change` are passed in, so
//! a single root-level `Option<OpenMenu>` enforces mutual exclusion with the
//! other overlay menus (player-bar kebab, checkbox dropdowns, context menus).

use iced::{
    Event, Length, Point, Radians, Rectangle, Size, Theme, Vector,
    advanced::{
        Shell,
        layout::{self, Layout},
        overlay, renderer,
        svg::{Handle, Svg as SvgData},
        widget::{self, Widget},
    },
    mouse, touch,
};

use crate::{
    theme,
    widgets::{
        app_logo,
        checkbox_dropdown::MenuEdge,
        menu_constants::{
            MENU_HAMBURGER_WIDTH as MENU_WIDTH, MENU_ITEM_HEIGHT, MENU_PADDING,
            MENU_SEPARATOR_HEIGHT, MENU_SEPARATOR_ROW_HEIGHT, MENU_SEPARATOR_VPAD, MENU_SHADOW,
            MENU_TEXT_SIZE, menu_layer_bounds,
        },
        menu_dismiss,
        nav_tab::{TabState, tab_look},
    },
};

// ============================================================================
// Menu Item Definitions
// ============================================================================

/// Actions that the menu can emit
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuAction {
    ToggleLightMode,
    /// Open the account switcher.
    SwitchAccount,
    /// Turn private mode on or off.
    TogglePrivateMode,
    OpenSettings,
    /// Open the layout editor (panes, pinned views, presets).
    EditLayout,
    About,
    /// Close the window to the tray (listed only while the tray icon is on).
    CloseToTray,
    Quit,
}

impl MenuAction {
    /// The row's label. The light-mode and private-mode rows name what a press
    /// does.
    fn label(self, is_light_mode: bool, private_mode: bool) -> &'static str {
        match self {
            Self::ToggleLightMode => {
                if is_light_mode {
                    "Dark Mode"
                } else {
                    "Light Mode"
                }
            }
            Self::SwitchAccount => "Switch Account…",
            Self::TogglePrivateMode => {
                if private_mode {
                    "Leave Private Mode"
                } else {
                    "Private Mode"
                }
            }
            Self::OpenSettings => "Settings",
            Self::EditLayout => "Edit Layout…",
            Self::About => "About",
            Self::CloseToTray => "Close to Tray",
            Self::Quit => "Quit",
        }
    }
}

// ============================================================================
// HamburgerMenu Widget
// ============================================================================

/// What the button wears in place of the longship while private mode is on.
pub(crate) const PRIVATE_MODE_ICON: &str = "assets/icons/hat-glasses.svg";

/// The application menu's button with its overlay dropdown.
///
/// Open/closed is owned by the parent (controlled component): the parent
/// passes `is_open` derived from `Nokkvi.open_menu`, and receives open/close
/// requests through `on_open_change(bool)`.
pub(crate) struct HamburgerMenu<Message> {
    /// Called with the selected menu action
    on_action: Box<dyn Fn(MenuAction) -> Message>,
    /// Emitted with `true` to request open, `false` to request close.
    on_open_change: Box<dyn Fn(bool) -> Message>,
    /// Whether the dropdown should currently render. Mirrors the parent's
    /// `Nokkvi.open_menu == Some(OpenMenu::Hamburger)`.
    is_open: bool,
    /// Current light mode state (for label text)
    is_light_mode: bool,
    /// Whether private mode is on: the trigger wears its icon, and the row
    /// offers the way out.
    private_mode: bool,
    /// Whether the menu lists Close to Tray (the tray icon is on).
    close_to_tray: bool,
    /// Whether the trigger draws nothing itself ([`Self::bare`]).
    bare: bool,
    /// Icon button chassis width
    button_width: f32,
    /// Icon button chassis height
    button_height: f32,
    /// When true, use 3D player bar button styling
    player_bar_style: bool,
    /// Whether the button is one of a navigation bar's ([`Self::on_nav`]).
    on_nav: bool,
    /// Which of the button's edges the menu lines up with.
    hangs: MenuEdge,
}

impl<Message: Clone> HamburgerMenu<Message> {
    pub(crate) fn new(
        on_action: impl Fn(MenuAction) -> Message + 'static,
        on_open_change: impl Fn(bool) -> Message + 'static,
        is_open: bool,
        is_light_mode: bool,
    ) -> Self {
        Self {
            on_action: Box::new(on_action),
            on_open_change: Box::new(on_open_change),
            is_open,
            is_light_mode,
            private_mode: false,
            close_to_tray: false,
            bare: false,
            button_width: 28.0,
            button_height: 28.0,
            player_bar_style: false,
            on_nav: false,
            hangs: MenuEdge::Right,
        }
    }

    /// Hang the menu from the button's left edge: a list's row is as wide as
    /// its pane, and its right end is far from the word that was clicked.
    pub(crate) fn hang_left(mut self, left: bool) -> Self {
        self.hangs = if left {
            MenuEdge::Left
        } else {
            MenuEdge::Right
        };
        self
    }

    /// The button sits on a navigation bar and looks like one of its tabs:
    /// idle in their ink, open raised as the current one is
    /// (`nav_tab::TabState::Open`). Elsewhere (the player bar) an open button
    /// is filled with the accent, as the kebab beside it is.
    pub(crate) fn on_nav(mut self) -> Self {
        self.on_nav = true;
        self
    }

    /// Override the chassis dimensions (default 28 × 28). Nav-bar use cases
    /// size to match the adjacent nav-tab cell so hamburger, library
    /// trigger, and tabs share the same row/column band.
    pub(crate) fn chassis(mut self, width: f32, height: f32) -> Self {
        self.button_width = width;
        self.button_height = height;
        self
    }

    /// Draw nothing for the trigger: the caller draws its own face under it
    /// (a Navigation pane's "Menu" row, laid out like the rows around it)
    /// and this widget is the press target and the menu's anchor over it.
    pub(crate) fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    /// List Close to Tray above Quit. Pass whether the tray icon is on: the
    /// icon is the only way back to a closed window.
    pub(crate) fn close_to_tray(mut self, show: bool) -> Self {
        self.close_to_tray = show;
        self
    }

    /// Pass whether private mode is on. The trigger then shows its icon in
    /// the accent, so a switch left on shows in every nav layout (the mini
    /// player keeps the menu for it, `mini_modes_row`).
    pub(crate) fn private_mode(mut self, on: bool) -> Self {
        self.private_mode = on;
        self
    }

    /// Use player-bar button chassis (44 × 44 button, `ui_radius_sm()`
    /// in rounded mode). Same flat chrome as the nav-bar use; only the
    /// size and corner radius differ.
    pub(crate) fn player_bar_style(mut self) -> Self {
        self.player_bar_style = true;
        self.button_width = 44.0;
        self.button_height = 44.0;
        self
    }
}

impl<Message> iced::advanced::widget::Meta for HamburgerMenu<Message> {}

impl<Message: Clone + 'static> Widget<Message, Theme, iced::Renderer> for HamburgerMenu<Message> {
    fn size(&self) -> Size<Length> {
        Size {
            width: Length::Fixed(self.button_width),
            height: Length::Fixed(self.button_height),
        }
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        _renderer: &iced::Renderer,
        _limits: &layout::Limits,
    ) {
        tree.size = Size::new(self.button_width, self.button_height);
    }

    fn update(
        &mut self,
        _tree: &mut widget::Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. })
                if cursor.is_over(bounds) =>
            {
                shell.publish((self.on_open_change)(!self.is_open));
                shell.capture_event();
                shell.request_redraw();
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        _tree: &widget::Tree,
        renderer: &mut iced::Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        use iced::advanced::{Renderer, svg::Renderer as SvgRenderer};

        // A bare trigger is drawn by its caller.
        if self.bare {
            return;
        }
        let bounds = layout.bounds();

        // On a nav the button has the tabs' own two looks. Elsewhere: idle =
        // `bg0_hard()` chrome, open = the accent. Hover comes from
        // `HoverOverlay` at the call site so this widget only renders
        // open-vs-idle. The hat is drawn in `hat_color`, the longship in its
        // own colours.
        let cell = tab_look(TabState::open(self.is_open));
        let (bg_color, hat_color) = match (self.is_open, self.on_nav) {
            (true, false) => (theme::accent_fill(), theme::on_accent_fill()),
            // Private mode keeps its accent on the raised ground.
            (true, true) => (cell.fill, theme::selection_ring_on(cell.fill)),
            (false, _) => (theme::bg0_hard(), theme::accent_bright()),
        };

        // Corner radius: pill in nav-bar use (matches `.nk-nav-btn`
        // pill), `ui_radius_sm()` in the player-bar use so the larger
        // chrome doesn't look like a stretched circle. Both modes
        // resolve to 0 in flat mode.
        let radius = if self.player_bar_style {
            theme::ui_radius_sm()
        } else {
            theme::ui_radius_pill()
        };

        // Background quad — flat in both modes (no 3D bevel).
        renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: iced::Border {
                    radius,
                    ..Default::default()
                },
                ..Default::default()
            },
            bg_color,
        );

        // The centred icon: private mode's hat, or the longship.
        let (handle, color, size) = if self.private_mode {
            let hat = crate::embedded_svg::get_svg(PRIVATE_MODE_ICON);
            let size = if self.player_bar_style { 20.0 } else { 18.0 };
            (Handle::from_memory(hat.as_bytes()), Some(hat_color), size)
        } else {
            let size = app_logo::size_in(bounds.width.min(bounds.height));
            (app_logo::handle(), None, size)
        };
        let icon_bounds = Rectangle {
            x: bounds.center_x() - size / 2.0,
            y: bounds.center_y() - size / 2.0,
            width: size,
            height: size,
        };

        renderer.draw_svg(
            SvgData {
                handle,
                color,
                rotation: Radians(0.0),
                opacity: 1.0,
            },
            icon_bounds,
            icon_bounds,
        );
    }

    fn mouse_interaction(
        &self,
        _tree: &widget::Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }

    fn overlay<'b>(
        &'b mut self,
        _tree: &'b mut widget::Tree,
        layout: Layout,
        _renderer: &iced::Renderer,
        _viewport: &Rectangle,
        translation: Vector,
        window: Size,
    ) -> Vec<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        if !self.is_open {
            return Vec::new();
        }

        let bounds = layout.bounds();
        let trigger = bounds + translation;

        let groups = menu_groups(self.close_to_tray);
        vec![overlay::Element::new(Box::new(MenuOverlay {
            bounds: menu_bounds(trigger, self.hangs, window, groups),
            groups,
            on_action: &self.on_action,
            on_open_change: &self.on_open_change,
            is_light_mode: self.is_light_mode,
            private_mode: self.private_mode,
        }))]
    }
}

// ============================================================================
// Menu Overlay
// ============================================================================

/// The open menu, below its button.
struct MenuOverlay<'a, Message> {
    /// The visible menu, in window coordinates.
    bounds: Rectangle,
    /// The rows it lists (see [`menu_groups`]).
    groups: Groups,
    on_action: &'a dyn Fn(MenuAction) -> Message,
    on_open_change: &'a dyn Fn(bool) -> Message,
    is_light_mode: bool,
    private_mode: bool,
}

// Hamburger menu rendering constants — geometry comes from the shared
// `menu_constants` module (see imports at top); only the inner text padding
// is hamburger-specific.
const MENU_TEXT_PADDING_LEFT: f32 = 10.0;

/// The menu's rows, top to bottom, in groups with a divider between them. The
/// drawing, the height and the hit test all walk the groups [`menu_groups`]
/// picks, so these lists are the only place the order is written.
type Groups = &'static [&'static [MenuAction]];

/// The groups with the tray icon off.
const GROUPS: Groups = &[
    &[
        MenuAction::ToggleLightMode,
        MenuAction::SwitchAccount,
        MenuAction::TogglePrivateMode,
    ],
    &[
        MenuAction::OpenSettings,
        MenuAction::EditLayout,
        MenuAction::About,
    ],
    &[MenuAction::Quit],
];

/// The groups with the tray icon on: Close to Tray joins Quit.
const GROUPS_WITH_TRAY: Groups = &[
    &[
        MenuAction::ToggleLightMode,
        MenuAction::SwitchAccount,
        MenuAction::TogglePrivateMode,
    ],
    &[
        MenuAction::OpenSettings,
        MenuAction::EditLayout,
        MenuAction::About,
    ],
    &[MenuAction::CloseToTray, MenuAction::Quit],
];

/// The groups the menu lists: Close to Tray only while the tray icon is on.
fn menu_groups(close_to_tray: bool) -> Groups {
    if close_to_tray {
        GROUPS_WITH_TRAY
    } else {
        GROUPS
    }
}

/// Every row with its top edge, measured from the menu's.
fn rows(groups: Groups) -> impl Iterator<Item = (MenuAction, f32)> {
    groups
        .iter()
        .enumerate()
        .flat_map(|(group, actions)| actions.iter().map(move |&action| (group, action)))
        .enumerate()
        .map(|(row, (group, action))| {
            let top = MENU_PADDING
                + MENU_ITEM_HEIGHT * row as f32
                + MENU_SEPARATOR_ROW_HEIGHT * group as f32;
            (action, top)
        })
}

/// The top edge of every divider line, measured from the menu's: one between
/// each two groups, centred in the space the rows leave for it.
fn dividers(groups: Groups) -> impl Iterator<Item = f32> {
    let mut rows_above = 0;
    let last = groups.len().saturating_sub(1);
    groups[..last]
        .iter()
        .enumerate()
        .map(move |(divider, actions)| {
            rows_above += actions.len();
            MENU_PADDING
                + MENU_ITEM_HEIGHT * rows_above as f32
                + MENU_SEPARATOR_ROW_HEIGHT * divider as f32
                + MENU_SEPARATOR_VPAD
        })
}

/// The menu's full height: every row, the dividers, and the padding above and
/// below.
fn menu_height(groups: Groups) -> f32 {
    let row_count: usize = groups.iter().map(|actions| actions.len()).sum();
    MENU_ITEM_HEIGHT * row_count as f32
        + MENU_SEPARATOR_ROW_HEIGHT * groups.len().saturating_sub(1) as f32
        + MENU_PADDING * 2.0
}

/// The row under `point` in the menu of `groups` drawn at `bounds`. The
/// dividers and the padding are no row.
fn item_at(bounds: Rectangle, groups: Groups, point: Point) -> Option<MenuAction> {
    if !bounds.contains(point) {
        return None;
    }
    let y = point.y - bounds.y;
    rows(groups)
        .find_map(|(action, top)| (y >= top && y < top + MENU_ITEM_HEIGHT).then_some(action))
}

/// The gap (px) kept to the trigger when the menu opens above it, the same as
/// the player bar's kebab menu keeps.
const ABOVE_GAP: f32 = 4.0;

/// The visible rectangle of the menu of `groups`: right-aligned under the
/// `trigger`, held inside the `window`. Without room below (the player bar's
/// button) it opens above the trigger instead: pushed up over the trigger, it
/// would take the click meant to close it. Only a window too short for either
/// side makes the two overlap.
fn menu_bounds(trigger: Rectangle, hangs: MenuEdge, window: Size, groups: Groups) -> Rectangle {
    let height = menu_height(groups);
    let x = match hangs {
        MenuEdge::Left => trigger.x,
        MenuEdge::Right => trigger.x + trigger.width - MENU_WIDTH,
    };
    let x = x.min(window.width - MENU_WIDTH).max(0.0);
    let below = trigger.y + trigger.height;
    let above = trigger.y - ABOVE_GAP - height;
    let y = if below + height <= window.height {
        below
    } else if above >= 0.0 {
        above
    } else {
        (window.height - height).max(0.0)
    };
    Rectangle::new(Point::new(x, y), Size::new(MENU_WIDTH, height))
}

impl<Message: Clone> overlay::Overlay<Message, Theme, iced::Renderer> for MenuOverlay<'_, Message> {
    fn update(
        &mut self,
        event: &Event,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        shell: &mut Shell<'_, Message>,
    ) {
        let bounds = self.bounds;

        // Escape / outside-press dismissal — see `widgets::menu_dismiss` for
        // the capture semantics (outside presses deliberately stay
        // uncaptured). A press with no cursor position is a no-op here.
        if menu_dismiss::handle_dismiss(
            event,
            shell,
            || {
                menu_dismiss::press_began(event)
                    && cursor.position().is_some_and(|p| !bounds.contains(p))
            },
            || (self.on_open_change)(false),
        ) {
            return;
        }
        menu_dismiss::keep_wheel(event, cursor.is_over(bounds), shell);

        match event {
            // Determine which menu item was clicked. Item-clicks fire on
            // left/touch press; ignore right/middle inside the menu so they
            // don't act like selections.
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. }) => {
                let Some(cursor_pos) = cursor.position() else {
                    return;
                };
                // Outside presses already returned above.
                if let Some(action) = item_at(bounds, self.groups, cursor_pos) {
                    shell.publish((self.on_action)(action));
                    shell.publish((self.on_open_change)(false));
                    shell.request_redraw();
                }
                // A press on a divider or the padding does nothing, but it
                // still lands on the menu: capture it so it isn't delivered
                // to the widget tree underneath.
                shell.capture_event();
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _defaults: &renderer::Style,
        cursor: mouse::Cursor,
    ) {
        use iced::{
            advanced::{
                Renderer,
                text::{Renderer as TextRenderer, Text},
            },
            alignment,
        };

        let bounds = self.bounds;
        let _ = theme; // We use our own theme functions

        // The menu draws in its own layer (above the widgets under it), grown
        // so the drop shadow isn't scissored.
        renderer.with_layer(menu_layer_bounds(bounds), |renderer| {
            // Menu chrome: `bg1()` fill with a 1 px `theme::border()` outline
            // and a `ui_radius_md()` corner in rounded mode (flat = 0). The
            // accent-bright outline of the old design read as "selected"; the
            // new flat language reserves accent for active-state surfaces
            // (tabs, buttons), not panel borders.
            // Shared menu-panel chrome — see `widgets::menu_chrome`.
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    border: super::menu_chrome::border(),
                    shadow: MENU_SHADOW,
                    ..Default::default()
                },
                super::menu_chrome::fill(),
            );

            let cursor_pos = cursor.position();

            // 1 px `theme::border()` rules matching the panel outline color, so
            // the groups read as a continuation of the chrome.
            for top in dividers(self.groups) {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: Rectangle {
                            x: bounds.x + 4.0,
                            y: bounds.y + top,
                            width: bounds.width - 8.0,
                            height: MENU_SEPARATOR_HEIGHT,
                        },
                        ..Default::default()
                    },
                    theme::border(),
                );
            }

            for (action, top) in rows(self.groups) {
                let item_y = bounds.y + top;
                let inset = 1.0 + MENU_PADDING; // border + padding
                let item_bounds = Rectangle {
                    x: bounds.x + inset,
                    y: item_y,
                    width: bounds.width - inset * 2.0,
                    height: MENU_ITEM_HEIGHT,
                };

                // Hover highlight
                let is_hovered = cursor_pos.is_some_and(|p| item_bounds.contains(p));

                // Hover highlight — `bg2()` fill with `ui_radius_xs()` corners
                // so the highlight nests neatly inside a `ui_radius_md()`
                // panel without sharing the larger outer curve.
                if is_hovered {
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds: item_bounds,
                            border: iced::Border {
                                radius: theme::ui_radius_xs(),
                                ..Default::default()
                            },
                            ..Default::default()
                        },
                        theme::bg2(),
                    );
                }

                let text_color = if is_hovered {
                    theme::fg0()
                } else {
                    theme::fg1()
                };

                renderer.fill_text(
                    Text {
                        content: action
                            .label(self.is_light_mode, self.private_mode)
                            .to_string(),
                        bounds: Size::new(item_bounds.width, item_bounds.height),
                        size: MENU_TEXT_SIZE.into(),
                        line_height: crate::theme::UI_LINE_HEIGHT,
                        font: theme::weighted_ui_font(iced::font::Weight::Medium),
                        align_x: alignment::Horizontal::Left.into(),
                        align_y: alignment::Vertical::Center,
                        shaping: iced::advanced::text::Shaping::default(),
                        wrapping: iced::advanced::text::Wrapping::None,
                        ellipsis: iced::advanced::text::Ellipsis::default(),
                        hint_factor: Some(1.0),
                    },
                    Point::new(
                        item_bounds.x + MENU_TEXT_PADDING_LEFT,
                        item_bounds.center_y(),
                    ),
                    text_color,
                    item_bounds,
                );
            }
        });
    }

    fn mouse_interaction(
        &self,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(self.bounds) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Size = Size::new(1280.0, 720.0);

    /// The button at the head of the top nav bar.
    const TOP_TRIGGER: Rectangle = Rectangle {
        x: 4.0,
        y: 4.0,
        width: 32.0,
        height: 28.0,
    };

    /// The button in the player bar, along the window's bottom edge.
    const PLAYER_BAR_TRIGGER: Rectangle = Rectangle {
        x: 1220.0,
        y: 662.0,
        width: 44.0,
        height: 44.0,
    };

    /// Private mode shows on the trigger, in a navigation and in the player
    /// bar: the switch is easy to forget.
    #[tokio::test]
    async fn private_mode_changes_the_triggers_icon() {
        use iced::Widget as _;

        use crate::test_helpers::{picture, software_renderer};
        let mut renderer = software_renderer().await;
        let _guard = theme::THEME_MODE_LOCK.lock();
        for player_bar in [false, true] {
            let mut drawn = |private| {
                let trigger =
                    HamburgerMenu::new(|_| (), |_| (), false, false).private_mode(private);
                let trigger = if player_bar {
                    trigger.player_bar_style()
                } else {
                    trigger
                };
                picture(&mut renderer, trigger.boxed(), Size::new(44, 44))
            };
            assert!(drawn(true) != drawn(false), "player bar {player_bar}");
        }
    }

    /// In the player bar there is no room below the button. The menu used to
    /// be pushed up over it, so the click meant to close the menu picked the
    /// row under the pointer (Close to Tray, or Quit on the lower half).
    #[test]
    fn a_trigger_at_the_bottom_opens_the_menu_above_itself() {
        for groups in [menu_groups(false), menu_groups(true)] {
            let menu = menu_bounds(PLAYER_BAR_TRIGGER, MenuEdge::Right, WINDOW, groups);
            assert_eq!(menu.y + menu.height, PLAYER_BAR_TRIGGER.y - 4.0);
            assert_eq!(
                menu.x + menu.width,
                PLAYER_BAR_TRIGGER.x + PLAYER_BAR_TRIGGER.width
            );
            assert!(menu.intersection(&PLAYER_BAR_TRIGGER).is_none());
        }
    }

    #[test]
    fn a_trigger_at_the_top_drops_the_menu_below_itself() {
        for groups in [menu_groups(false), menu_groups(true)] {
            let menu = menu_bounds(TOP_TRIGGER, MenuEdge::Right, WINDOW, groups);
            assert_eq!(menu.y, TOP_TRIGGER.y + TOP_TRIGGER.height);
            assert_eq!(menu.x, 0.0, "held inside the window's left edge");
        }
    }

    /// Too short to hold the menu on either side of the button: it stays
    /// inside the window rather than running off an edge.
    #[test]
    fn a_window_too_short_for_either_side_still_holds_the_menu() {
        let groups = menu_groups(true);
        let window = Size::new(1280.0, menu_height(groups) + 20.0);
        let trigger = Rectangle {
            y: window.height - 58.0,
            ..PLAYER_BAR_TRIGGER
        };
        let menu = menu_bounds(trigger, MenuEdge::Right, window, groups);
        assert!(menu.y >= 0.0 && menu.y + menu.height <= window.height);
    }

    /// The menu of `groups` drawn at a fixed place.
    fn menu(groups: Groups) -> Rectangle {
        Rectangle {
            x: 100.0,
            y: 40.0,
            width: MENU_WIDTH,
            height: menu_height(groups),
        }
    }

    /// The open menu: its rows from the top, and its own button.
    #[tokio::test]
    async fn a_click_on_a_row_sends_its_action_and_one_on_the_button_closes_the_menu() {
        #[derive(Debug, Clone, PartialEq)]
        enum Sent {
            Action(MenuAction),
            Open(bool),
        }
        let renderer = crate::test_helpers::software_renderer().await;
        let menu = HamburgerMenu::new(Sent::Action, Sent::Open, true, false);
        let mut hand = crate::test_helpers::Hand::new(&renderer, menu, (400.0, 600.0));
        let mut sent = hand.down(None);
        sent.retain(|sent| matches!(sent, Sent::Action(_)));
        let listed = menu_groups(false).concat().into_iter().map(Sent::Action);
        assert_eq!(sent, listed.collect::<Vec<_>>());
        assert_eq!(hand.click().last(), Some(&Sent::Open(false)));
    }

    /// What the app does, then its settings and about, then the ways out of
    /// the window. Close to Tray is listed only with the tray icon on, since
    /// the icon is the only way back.
    #[test]
    fn the_rows_come_in_three_groups() {
        use MenuAction::{
            About, CloseToTray, EditLayout, OpenSettings, Quit, SwitchAccount, ToggleLightMode,
            TogglePrivateMode,
        };
        let expected: [&[MenuAction]; 3] = [
            &[ToggleLightMode, SwitchAccount, TogglePrivateMode],
            &[OpenSettings, EditLayout, About],
            &[Quit],
        ];
        assert_eq!(menu_groups(false), expected);
        let expected: [&[MenuAction]; 3] = [
            &[ToggleLightMode, SwitchAccount, TogglePrivateMode],
            &[OpenSettings, EditLayout, About],
            &[CloseToTray, Quit],
        ];
        assert_eq!(menu_groups(true), expected);
        assert_eq!(SwitchAccount.label(false, false), "Switch Account…");
        assert_eq!(CloseToTray.label(false, false), "Close to Tray");
        assert_eq!(EditLayout.label(false, false), "Edit Layout…");
        assert_eq!(TogglePrivateMode.label(false, false), "Private Mode");
        assert_eq!(TogglePrivateMode.label(false, true), "Leave Private Mode");
    }

    /// Every row the menu draws is the row a click there picks, across its
    /// whole height, in every group.
    #[test]
    fn a_click_on_a_drawn_row_picks_that_row() {
        for groups in [menu_groups(false), menu_groups(true)] {
            let menu = menu(groups);
            for (action, top) in rows(groups) {
                for dy in [0.5, MENU_ITEM_HEIGHT / 2.0, MENU_ITEM_HEIGHT - 0.5] {
                    let point = Point::new(menu.center_x(), menu.y + top + dy);
                    assert_eq!(item_at(menu, groups, point), Some(action));
                }
            }
        }
    }

    /// Each divider sits between two groups with the same space above and
    /// below, and a press in that space picks nothing, so a slip off a row
    /// doesn't reach Close to Tray or Quit.
    #[test]
    fn a_press_around_a_divider_picks_nothing() {
        for groups in [menu_groups(false), menu_groups(true)] {
            let menu = menu(groups);
            let tops: Vec<_> = rows(groups).collect();
            let lines: Vec<_> = dividers(groups).collect();
            assert_eq!(lines.len(), groups.len() - 1);
            let mut first_of_group = 0;
            for (actions, line) in groups.iter().zip(lines) {
                first_of_group += actions.len();
                let above = tops[first_of_group - 1].1 + MENU_ITEM_HEIGHT;
                assert_eq!(line - above, MENU_SEPARATOR_VPAD);
                assert_eq!(
                    tops[first_of_group].1 - (line + MENU_SEPARATOR_HEIGHT),
                    MENU_SEPARATOR_VPAD
                );
                for dy in [0.5, MENU_SEPARATOR_ROW_HEIGHT - 0.5] {
                    let point = Point::new(menu.center_x(), menu.y + above + dy);
                    assert_eq!(item_at(menu, groups, point), None);
                }
            }
        }
    }

    #[test]
    fn the_padding_and_the_outside_pick_nothing() {
        for groups in [menu_groups(false), menu_groups(true)] {
            let menu = menu(groups);
            let x = menu.x + 10.0;
            for (point, place) in [
                (Point::new(x, menu.y + 1.0), "top padding"),
                (Point::new(x, menu.y + menu.height - 1.0), "bottom padding"),
                (Point::new(menu.x - 1.0, menu.y + 20.0), "left of the menu"),
            ] {
                assert_eq!(item_at(menu, groups, point), None, "{place}");
            }
        }
    }

    /// The last row ends where the bottom padding starts: the height holds
    /// every row and divider.
    #[test]
    fn the_height_fits_every_row_and_divider() {
        for groups in [menu_groups(false), menu_groups(true)] {
            let (_, last_top) = rows(groups).last().expect("the menu has rows");
            assert_eq!(
                last_top + MENU_ITEM_HEIGHT + MENU_PADDING,
                menu_height(groups)
            );
            assert_eq!(
                menu_bounds(TOP_TRIGGER, MenuEdge::Right, WINDOW, groups).height,
                menu_height(groups)
            );
        }
    }
}
