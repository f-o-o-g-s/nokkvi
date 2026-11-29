//! Hamburger Menu Widget
//!
//! A custom widget that renders a hamburger (☰) icon button in the nav bar.
//! When clicked, it opens a dropdown menu overlay with settings toggles.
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
        menu_constants::{
            MENU_HAMBURGER_WIDTH as MENU_WIDTH, MENU_ITEM_HEIGHT, MENU_PADDING, MENU_SHADOW,
            MENU_TEXT_SIZE, menu_layer_bounds,
        },
        menu_dismiss,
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
    OpenSettings,
    About,
    /// Close the window to the tray (listed only while the tray icon is on).
    CloseToTray,
    Quit,
}

impl MenuAction {
    /// The row's label. The light-mode row names the mode it switches to.
    fn label(self, is_light_mode: bool) -> &'static str {
        match self {
            Self::ToggleLightMode => {
                if is_light_mode {
                    "Dark Mode"
                } else {
                    "Light Mode"
                }
            }
            Self::SwitchAccount => "Switch Account…",
            Self::OpenSettings => "Settings",
            Self::About => "About",
            Self::CloseToTray => "Close to Tray",
            Self::Quit => "Quit",
        }
    }
}

// ============================================================================
// HamburgerMenu Widget
// ============================================================================

/// Custom hamburger menu widget with overlay dropdown.
///
/// Open/closed is owned by the parent (controlled component): the parent
/// passes `is_open` derived from `Nokkvi.open_menu`, and receives open/close
/// requests through `on_open_change(bool)`.
pub(crate) struct HamburgerMenu<Message> {
    icon_handle: Handle,
    /// Called with the selected menu action
    on_action: Box<dyn Fn(MenuAction) -> Message>,
    /// Emitted with `true` to request open, `false` to request close.
    on_open_change: Box<dyn Fn(bool) -> Message>,
    /// Whether the dropdown should currently render. Mirrors the parent's
    /// `Nokkvi.open_menu == Some(OpenMenu::Hamburger)`.
    is_open: bool,
    /// Current light mode state (for label text)
    is_light_mode: bool,
    /// Whether the menu lists Close to Tray (the tray icon is on).
    close_to_tray: bool,
    /// Icon button chassis width
    button_width: f32,
    /// Icon button chassis height
    button_height: f32,
    /// Icon size within the button
    icon_size: f32,
    /// When true, use 3D player bar button styling
    player_bar_style: bool,
}

impl<Message: Clone> HamburgerMenu<Message> {
    pub(crate) fn new(
        on_action: impl Fn(MenuAction) -> Message + 'static,
        on_open_change: impl Fn(bool) -> Message + 'static,
        is_open: bool,
        is_light_mode: bool,
    ) -> Self {
        let svg_content = crate::embedded_svg::get_svg("assets/icons/menu.svg");
        let icon_handle = Handle::from_memory(svg_content.as_bytes());

        Self {
            icon_handle,
            on_action: Box::new(on_action),
            on_open_change: Box::new(on_open_change),
            is_open,
            is_light_mode,
            close_to_tray: false,
            button_width: 28.0,
            button_height: 28.0,
            icon_size: 18.0,
            player_bar_style: false,
        }
    }

    /// Override the chassis dimensions (default 28 × 28). Nav-bar use cases
    /// size to match the adjacent nav-tab cell so hamburger, library
    /// trigger, and tabs share the same row/column band.
    pub(crate) fn chassis(mut self, width: f32, height: f32) -> Self {
        self.button_width = width;
        self.button_height = height;
        self
    }

    /// List Close to Tray above Quit. Pass whether the tray icon is on: the
    /// icon is the only way back to a closed window.
    pub(crate) fn close_to_tray(mut self, show: bool) -> Self {
        self.close_to_tray = show;
        self
    }

    /// Use player-bar button chassis (44 × 44 button, 20 px icon, `ui_radius_sm()`
    /// in rounded mode). Same flat chrome as the nav-bar use; only the
    /// size and corner radius differ.
    pub(crate) fn player_bar_style(mut self) -> Self {
        self.player_bar_style = true;
        self.button_width = 44.0;
        self.button_height = 44.0;
        self.icon_size = 20.0;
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

        let bounds = layout.bounds();

        // Open = `accent_fill()` filled chrome with `on_accent_fill()` icon
        // (matches the active-nav-tab visual); idle = `bg0_hard()` chrome
        // with `fg0()` icon. Hover comes from `HoverOverlay` at the call
        // site so this widget only renders open-vs-idle.
        let bg_color = if self.is_open {
            theme::accent_fill()
        } else {
            theme::bg0_hard()
        };
        let icon_color = if self.is_open {
            theme::on_accent_fill()
        } else {
            theme::fg0()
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

        // Draw centered SVG icon (shared across nav-bar and player-bar use)
        let icon_x = bounds.center_x() - self.icon_size / 2.0;
        let icon_y = bounds.center_y() - self.icon_size / 2.0;
        let icon_bounds = Rectangle {
            x: icon_x,
            y: icon_y,
            width: self.icon_size,
            height: self.icon_size,
        };

        renderer.draw_svg(
            SvgData {
                handle: self.icon_handle.clone(),
                color: Some(icon_color),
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

        let rows = menu_rows(self.close_to_tray);
        vec![overlay::Element::new(Box::new(MenuOverlay {
            bounds: menu_bounds(trigger, window, rows),
            rows,
            on_action: &self.on_action,
            on_open_change: &self.on_open_change,
            is_light_mode: self.is_light_mode,
        }))]
    }
}

// ============================================================================
// Menu Overlay
// ============================================================================

/// Menu overlay that appears below the hamburger icon
struct MenuOverlay<'a, Message> {
    /// The visible menu, in window coordinates.
    bounds: Rectangle,
    /// The rows it lists, top to bottom (see [`menu_rows`]).
    rows: &'static [MenuAction],
    on_action: &'a dyn Fn(MenuAction) -> Message,
    on_open_change: &'a dyn Fn(bool) -> Message,
    is_light_mode: bool,
}

// Hamburger menu rendering constants — geometry comes from the shared
// `menu_constants` module (see imports at top); only the inner text padding
// is hamburger-specific.
const MENU_TEXT_PADDING_LEFT: f32 = 10.0;

/// The menu's rows with the tray icon off, top to bottom: the draw order and
/// the hit test both walk the list [`menu_rows`] picks, so reordering these is
/// the only way to reorder the menu.
const ROWS: &[MenuAction] = &[
    MenuAction::ToggleLightMode,
    MenuAction::SwitchAccount,
    MenuAction::OpenSettings,
    MenuAction::About,
    MenuAction::Quit,
];

/// The rows with the tray icon on: Close to Tray joins Quit below the divider.
const ROWS_WITH_TRAY: &[MenuAction] = &[
    MenuAction::ToggleLightMode,
    MenuAction::SwitchAccount,
    MenuAction::OpenSettings,
    MenuAction::About,
    MenuAction::CloseToTray,
    MenuAction::Quit,
];

/// The rows the menu lists: Close to Tray only while the tray icon is on.
fn menu_rows(close_to_tray: bool) -> &'static [MenuAction] {
    if close_to_tray { ROWS_WITH_TRAY } else { ROWS }
}

/// The divider's height (px).
const SEPARATOR_HEIGHT: f32 = 1.0;

/// The row the divider is drawn above: the first of the rows that close the
/// window (Close to Tray, Quit).
fn separator_index(rows: &[MenuAction]) -> usize {
    rows.iter()
        .position(|a| matches!(a, MenuAction::CloseToTray | MenuAction::Quit))
        .unwrap_or(rows.len())
}

/// The menu's full height: every row, the padding above and below, and the
/// divider.
fn menu_height(rows: &[MenuAction]) -> f32 {
    MENU_ITEM_HEIGHT * rows.len() as f32 + MENU_PADDING * 2.0 + SEPARATOR_HEIGHT
}

/// The top edge of row `index` in a menu of `rows` whose top edge is
/// `menu_top`. Rows from the divider down sit one divider lower.
fn item_top(menu_top: f32, rows: &[MenuAction], index: usize) -> f32 {
    let divider = if index >= separator_index(rows) {
        SEPARATOR_HEIGHT
    } else {
        0.0
    };
    menu_top + MENU_PADDING + MENU_ITEM_HEIGHT * index as f32 + divider
}

/// The row under `point` in the menu of `rows` drawn at `bounds`: the inverse
/// of [`item_top`]. The divider line counts as the row above it; the padding
/// above and below the rows is no row.
fn item_at(bounds: Rectangle, rows: &[MenuAction], point: Point) -> Option<MenuAction> {
    if !bounds.contains(point) {
        return None;
    }
    let mut relative_y = point.y - bounds.y - MENU_PADDING;
    if relative_y < 0.0 {
        return None;
    }
    if relative_y >= MENU_ITEM_HEIGHT * separator_index(rows) as f32 {
        relative_y -= SEPARATOR_HEIGHT;
    }
    rows.get((relative_y / MENU_ITEM_HEIGHT) as usize).copied()
}

/// The gap (px) kept to the trigger when the menu opens above it, the same as
/// the player bar's kebab menu keeps.
const ABOVE_GAP: f32 = 4.0;

/// The visible rectangle of the menu of `rows`: right-aligned under the
/// `trigger`, held inside the `window`. Without room below (the player bar's
/// button) it opens above the trigger instead: pushed up over the trigger, it
/// would take the click meant to close it. Only a window too short for either
/// side makes the two overlap.
fn menu_bounds(trigger: Rectangle, window: Size, rows: &[MenuAction]) -> Rectangle {
    let height = menu_height(rows);
    let x = (trigger.x + trigger.width - MENU_WIDTH)
        .min(window.width - MENU_WIDTH)
        .max(0.0);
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
                if let Some(action) = item_at(bounds, self.rows, cursor_pos) {
                    shell.publish((self.on_action)(action));
                    shell.publish((self.on_open_change)(false));
                    shell.capture_event();
                    shell.request_redraw();
                }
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

            let separator = separator_index(self.rows);
            for (i, action) in self.rows.iter().enumerate() {
                // Draw the separator line above the window rows — 1 px `theme::border()`
                // rule matching the panel outline color so the row band reads
                // as a continuation of the chrome.
                if i == separator {
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds: Rectangle {
                                x: bounds.x + 4.0,
                                y: item_top(bounds.y, self.rows, i) - SEPARATOR_HEIGHT,
                                width: bounds.width - 8.0,
                                height: SEPARATOR_HEIGHT,
                            },
                            ..Default::default()
                        },
                        theme::border(),
                    );
                }

                let item_y = item_top(bounds.y, self.rows, i);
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
                        content: action.label(self.is_light_mode).to_string(),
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

    /// In the player bar there is no room below the button. The menu used to
    /// be pushed up over it, so the click meant to close the menu picked the
    /// row under the pointer (Close to Tray, or Quit on the lower half).
    #[test]
    fn a_trigger_at_the_bottom_opens_the_menu_above_itself() {
        for rows in [menu_rows(false), menu_rows(true)] {
            let menu = menu_bounds(PLAYER_BAR_TRIGGER, WINDOW, rows);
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
        for rows in [menu_rows(false), menu_rows(true)] {
            let menu = menu_bounds(TOP_TRIGGER, WINDOW, rows);
            assert_eq!(menu.y, TOP_TRIGGER.y + TOP_TRIGGER.height);
            assert_eq!(menu.x, 0.0, "held inside the window's left edge");
        }
    }

    /// Too short to hold the menu on either side of the button: it stays
    /// inside the window rather than running off an edge.
    #[test]
    fn a_window_too_short_for_either_side_still_holds_the_menu() {
        let rows = menu_rows(true);
        let window = Size::new(1280.0, menu_height(rows) + 20.0);
        let trigger = Rectangle {
            y: window.height - 58.0,
            ..PLAYER_BAR_TRIGGER
        };
        let menu = menu_bounds(trigger, window, rows);
        assert!(menu.y >= 0.0 && menu.y + menu.height <= window.height);
    }

    /// The menu of `rows` drawn at a fixed place.
    fn menu(rows: &[MenuAction]) -> Rectangle {
        Rectangle {
            x: 100.0,
            y: 40.0,
            width: MENU_WIDTH,
            height: menu_height(rows),
        }
    }

    /// The point halfway down row `index` of the menu of `rows`, as drawn.
    fn row_middle(rows: &[MenuAction], index: usize) -> Point {
        let menu = menu(rows);
        Point::new(
            menu.x + menu.width / 2.0,
            item_top(menu.y, rows, index) + MENU_ITEM_HEIGHT / 2.0,
        )
    }

    #[test]
    fn switch_account_sits_right_above_settings() {
        for rows in [menu_rows(false), menu_rows(true)] {
            let switch = rows
                .iter()
                .position(|&a| a == MenuAction::SwitchAccount)
                .expect("the menu lists Switch Account");
            assert_eq!(rows[switch + 1], MenuAction::OpenSettings);
        }
        assert_eq!(MenuAction::SwitchAccount.label(false), "Switch Account…");
    }

    /// With the tray icon on, Close to Tray opens the rows under the divider,
    /// right above Quit; with it off the menu doesn't list it.
    #[test]
    fn close_to_tray_is_listed_above_quit_only_with_the_tray_icon_on() {
        let rows = menu_rows(true);
        let close = rows
            .iter()
            .position(|&a| a == MenuAction::CloseToTray)
            .expect("the tray menu lists Close to Tray");
        assert_eq!(rows[close + 1], MenuAction::Quit);
        assert_eq!(rows.last(), Some(&MenuAction::Quit));
        assert_eq!(separator_index(rows), close, "the divider sits above it");
        assert_eq!(MenuAction::CloseToTray.label(false), "Close to Tray");

        let rows = menu_rows(false);
        assert!(!rows.contains(&MenuAction::CloseToTray));
        assert_eq!(rows.last(), Some(&MenuAction::Quit));
        assert_eq!(
            separator_index(rows),
            rows.len() - 1,
            "the divider sits above Quit"
        );
    }

    /// Every row the menu draws is the row a click there picks, on both sides
    /// of the divider, with the tray icon on and off.
    #[test]
    fn a_click_on_a_drawn_row_picks_that_row() {
        for rows in [menu_rows(false), menu_rows(true)] {
            for (index, &action) in rows.iter().enumerate() {
                assert_eq!(
                    item_at(menu(rows), rows, row_middle(rows, index)),
                    Some(action),
                    "row {index} of {rows:?}"
                );
            }
        }
    }

    #[test]
    fn the_padding_and_the_outside_pick_nothing() {
        for rows in [menu_rows(false), menu_rows(true)] {
            let menu = menu(rows);
            let x = menu.x + 10.0;
            assert_eq!(
                item_at(menu, rows, Point::new(x, menu.y + 1.0)),
                None,
                "top padding"
            );
            assert_eq!(
                item_at(menu, rows, Point::new(x, menu.y + menu.height - 1.0)),
                None,
                "bottom padding"
            );
            assert_eq!(
                item_at(menu, rows, Point::new(menu.x - 1.0, row_middle(rows, 0).y)),
                None
            );
        }
    }

    /// The last row ends where the bottom padding starts: the height holds
    /// every row and the divider.
    #[test]
    fn the_height_fits_every_row_and_the_divider() {
        for rows in [menu_rows(false), menu_rows(true)] {
            let menu = menu(rows);
            let last_bottom = item_top(menu.y, rows, rows.len() - 1) + MENU_ITEM_HEIGHT;
            assert_eq!(last_bottom + MENU_PADDING, menu.y + menu.height);
            assert_eq!(menu_bounds(TOP_TRIGGER, WINDOW, rows).height, menu.height);
        }
    }
}
