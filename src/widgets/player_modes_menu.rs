//! Player Modes Menu Widget
//!
//! Kebab-style (vertical-ellipsis) dropdown anchored in the bottom player bar.
//! Holds the mode toggles that get culled out of the inline button row at
//! narrow widths. Distinct iconography (kebab vs hamburger) keeps it readable
//! even when the app's main hamburger menu is also rendered in the player bar
//! (Side / None nav layouts).
//!
//! Differences from [`super::hamburger_menu::HamburgerMenu`]:
//! - Generic over `Message`, with each row carrying its own action — no fixed
//!   `MenuAction` enum. Caller passes a `Vec<ModeMenuRow<Message>>`.
//! - Rows render a leading styled checkbox glyph (the shared
//!   `super::checkbox_glyph` recipe, drawn via `checkbox_glyph::draw`) so
//!   toggle state is visible on a single glance.
//! - When the trigger is closed, an accent dot is drawn in the icon's
//!   top-right when any item in `rows` is active. This is the at-a-glance
//!   "something is on" affordance for hidden mode state.
//! - Flat trigger chrome (1 px `theme::border()` outline, `theme::bg0_hard()`
//!   fill, inverted to `accent_bright` fill / `bg0_hard` glyph when open) —
//!   matches the post-redesign player bar buttons.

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
            MENU_ITEM_HEIGHT, MENU_PADDING, MENU_PLAYER_MODES_WIDTH as MENU_WIDTH,
            MENU_SEPARATOR_HEIGHT, MENU_SEPARATOR_ROW_HEIGHT, MENU_SEPARATOR_VPAD, MENU_SHADOW,
            MENU_TEXT_SIZE, menu_layer_bounds, row_gives_up,
        },
        menu_dismiss,
        sizes::TOOLBAR_BUTTON_SIZE as TRIGGER_BUTTON_SIZE,
    },
};

// ============================================================================
// Constants
// ============================================================================

const TRIGGER_ICON_SIZE: f32 = 20.0;
const TRIGGER_BORDER_WIDTH: f32 = 1.0;

// Badge pip geometry lives in `super::badge_pip` so the kebab trigger and the
// library-filter trigger render identical "something is on" dots. Use
// `super::badge_pip::draw_badge_pip()` to emit one in the top-right corner
// of any trigger.

/// The dot's size on a trigger the caller draws ([`PlayerModesMenu::bare`]).
const BARE_BADGE: f32 = 7.0;
/// How far that dot reaches right of the glyph's middle.
const BARE_BADGE_REACH: f32 = 9.0;

/// The menu keeps this far inside the window.
const WINDOW_INSET: f32 = 4.0;
/// The lowest an item gets in a window lower than the menu: its text and a
/// hair of air. The ten of the Now Playing card then fit a window 225 px high.
const LEAST_ITEM_HEIGHT: f32 = 20.0;

const MENU_ROW_INSET: f32 = 6.0;
const MENU_CHECK_GAP: f32 = 8.0;

// The leading checkbox glyph (geometry + colors) is the shared
// `super::checkbox_glyph` recipe — see `super::checkbox_glyph::draw`. This
// overlay hand-draws via low-level `renderer.fill_quad` + `draw_svg`, so it
// uses the imperative `draw` adapter rather than the `Element`-returning one
// that `checkbox_dropdown` consumes.

// ============================================================================
// Public API
// ============================================================================

/// One row in the menu — either a togglable item or a divider.
#[derive(Debug, Clone)]
pub(crate) enum ModeMenuRow<Message> {
    Item(ModeMenuItem<Message>),
    Separator,
}

/// A togglable menu row. `label` typically embeds the current state
/// (e.g. `"Shuffle: On"`) so the user can read mode status without relying
/// solely on the check icon.
#[derive(Debug, Clone)]
pub(crate) struct ModeMenuItem<Message> {
    pub label: String,
    pub is_active: bool,
    pub on_action: Message,
    /// `false` renders the row inert, like a disabled inline mode button:
    /// dimmed label, unchecked glyph, no hover wash, and a press does
    /// nothing.
    pub enabled: bool,
}

impl<Message> ModeMenuItem<Message> {
    /// Whether the row shows as on: checked glyph and a contribution to the
    /// trigger's badge dot. A disabled row never does, matching the inline
    /// buttons, which drop their accent fill while inert.
    fn shows_active(&self) -> bool {
        self.enabled && self.is_active
    }
}

/// Convenience builder for an item row.
pub(crate) fn mode_menu_item<Message>(
    label: impl Into<String>,
    is_active: bool,
    on_action: Message,
    enabled: bool,
) -> ModeMenuRow<Message> {
    ModeMenuRow::Item(ModeMenuItem {
        label: label.into(),
        is_active,
        on_action,
        enabled,
    })
}

/// Convenience builder for a separator row.
pub(crate) fn mode_menu_separator<Message>() -> ModeMenuRow<Message> {
    ModeMenuRow::Separator
}

// ============================================================================
// Widget
// ============================================================================

pub(crate) struct PlayerModesMenu<Message> {
    icon_handle: Handle,
    check_handle: Handle,
    rows: Vec<ModeMenuRow<Message>>,
    /// Whether the dropdown should currently render. Mirrors the parent's
    /// `Nokkvi.open_menu == Some(OpenMenu::PlayerModes)`.
    is_open: bool,
    /// Emitted with `true` to request open, `false` to request close.
    on_open_change: Box<dyn Fn(bool) -> Message>,
    /// The trigger's size when it draws nothing itself ([`Self::bare`]).
    bare: Option<Size>,
    /// Open below the trigger, above only where below has no room
    /// ([`Self::prefer_below`]).
    below: bool,
    /// Draw the badge dot on a trigger that draws nothing else
    /// ([`Self::bare_badge`]).
    bare_badge: bool,
}

impl<Message: Clone + 'static> PlayerModesMenu<Message> {
    pub(crate) fn new(
        rows: Vec<ModeMenuRow<Message>>,
        on_open_change: impl Fn(bool) -> Message + 'static,
        is_open: bool,
    ) -> Self {
        let icon_svg = crate::embedded_svg::get_svg("assets/icons/ellipsis-vertical.svg");
        let check_svg = crate::embedded_svg::get_svg(super::checkbox_glyph::CHECK_SVG_PATH);
        Self {
            icon_handle: Handle::from_memory(icon_svg.as_bytes()),
            check_handle: Handle::from_memory(check_svg.as_bytes()),
            rows,
            is_open,
            on_open_change: Box::new(on_open_change),
            bare: None,
            below: false,
            bare_badge: false,
        }
    }

    /// Open below the trigger while `below`, falling back above only where
    /// the window has no room below: the Now Playing card at the top of its
    /// cover sets it, or the menu would open up out of the cover over the
    /// tab strip, the pane above or the top navigation. The player bar
    /// leaves it off (it has no room below).
    pub(crate) fn prefer_below(mut self, below: bool) -> Self {
        self.below = below;
        self
    }

    /// Draw nothing for the trigger, `size` big: the caller draws its own
    /// face under it (the Now Playing card's ellipsis), and this widget is
    /// the press target and the menu's anchor over it.
    pub(crate) fn bare(mut self, size: Size) -> Self {
        self.bare = Some(size);
        self
    }

    /// The badge dot on a [`Self::bare`] trigger, while `shown`. The caller
    /// says when: its menu can list a lit mode that shows elsewhere too.
    pub(crate) fn bare_badge(mut self, shown: bool) -> Self {
        self.bare_badge = shown;
        self
    }

    /// The trigger's size.
    fn trigger_size(&self) -> Size {
        self.bare
            .unwrap_or(Size::new(TRIGGER_BUTTON_SIZE, TRIGGER_BUTTON_SIZE))
    }

    fn any_active(&self) -> bool {
        self.rows.iter().any(|row| match row {
            ModeMenuRow::Item(item) => item.shows_active(),
            ModeMenuRow::Separator => false,
        })
    }

    fn menu_inner_height(&self, item: f32) -> f32 {
        self.rows.iter().map(|row| row_height(row, item)).sum()
    }

    /// The height of an item in a menu for `window`: the menus' own, or as
    /// much less as it takes a window lower than the menu to hold every row.
    fn item_height(&self, window: Size) -> f32 {
        let items = self
            .rows
            .iter()
            .filter(|row| matches!(row, ModeMenuRow::Item(_)))
            .count();
        let whole = self.menu_inner_height(MENU_ITEM_HEIGHT) + 2.0 * MENU_PADDING;
        let over = whole - (window.height - 2.0 * WINDOW_INSET);
        MENU_ITEM_HEIGHT - row_gives_up(over, items, MENU_ITEM_HEIGHT - LEAST_ITEM_HEIGHT)
    }
}

impl<Message> iced::advanced::widget::Meta for PlayerModesMenu<Message> {}

impl<Message: Clone + 'static> Widget<Message, Theme, iced::Renderer> for PlayerModesMenu<Message> {
    fn size(&self) -> Size<Length> {
        let size = self.trigger_size();
        Size {
            width: Length::Fixed(size.width),
            height: Length::Fixed(size.height),
        }
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        _renderer: &iced::Renderer,
        _limits: &layout::Limits,
    ) {
        tree.size = self.trigger_size();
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
        if self.bare.is_some() {
            if self.bare_badge && !self.is_open {
                // At the glyph's upper right, however wide the trigger: it is
                // smaller than the corner pip's insets were made for.
                super::badge_pip::fill_pip(
                    renderer,
                    Rectangle {
                        x: bounds.center_x() + BARE_BADGE_REACH - BARE_BADGE,
                        y: bounds.center_y() - BARE_BADGE - 3.0,
                        width: BARE_BADGE,
                        height: BARE_BADGE,
                    },
                );
            }
            return;
        }

        // Flat trigger chrome — inverted accent fill / dark glyph when open,
        // dark fill / light glyph when closed. The 1 px `border()` outline
        // matches the surrounding player bar buttons after the flat redesign.
        let (bg_color, glyph_color, outline) = if self.is_open {
            (
                theme::accent_fill(),
                theme::on_accent_fill(),
                theme::accent_fill(),
            )
        } else {
            (theme::bg0(), theme::fg1(), theme::border())
        };

        renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: iced::Border {
                    color: outline,
                    width: TRIGGER_BORDER_WIDTH,
                    radius: theme::ui_radius_sm_player(),
                },
                ..Default::default()
            },
            bg_color,
        );

        // Centered kebab icon.
        let icon_x = bounds.center_x() - TRIGGER_ICON_SIZE / 2.0;
        let icon_y = bounds.center_y() - TRIGGER_ICON_SIZE / 2.0;
        let icon_bounds = Rectangle {
            x: icon_x,
            y: icon_y,
            width: TRIGGER_ICON_SIZE,
            height: TRIGGER_ICON_SIZE,
        };
        renderer.draw_svg(
            SvgData {
                handle: self.icon_handle.clone(),
                color: Some(glyph_color),
                rotation: Radians(0.0),
                opacity: 1.0,
            },
            icon_bounds,
            icon_bounds,
        );

        // Active-state badge dot — only when closed (open state shows the
        // checkmarks directly so the badge would be redundant).
        if !self.is_open && self.any_active() {
            super::badge_pip::draw_badge_pip(renderer, bounds);
        }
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

        // The trigger in window coordinates: the menu hangs above it (the
        // player bar has no room below), or below it where asked, right-
        // aligned to it.
        let trigger = layout.bounds() + translation;

        vec![overlay::Element::new(Box::new(MenuOverlay {
            on_open_change: &self.on_open_change,
            check_handle: &self.check_handle,
            rows: &self.rows,
            item: self.item_height(window),
            bounds: menu_bounds(
                trigger,
                self.menu_inner_height(self.item_height(window)),
                window,
                self.below,
            ),
        }))]
    }
}

// ============================================================================
// Menu Overlay
// ============================================================================

struct MenuOverlay<'a, Message> {
    on_open_change: &'a dyn Fn(bool) -> Message,
    check_handle: &'a Handle,
    rows: &'a [ModeMenuRow<Message>],
    /// How tall an item is ([`PlayerModesMenu::item_height`]).
    item: f32,
    /// The visible menu, in window coordinates (see [`menu_bounds`]).
    bounds: Rectangle,
}

impl<Message: Clone> MenuOverlay<'_, Message> {
    /// Y offset (relative to overlay bounds top) where each row begins.
    fn row_offsets(&self) -> Vec<f32> {
        let mut offsets = Vec::with_capacity(self.rows.len());
        let mut y = MENU_PADDING;
        for row in self.rows {
            offsets.push(y);
            y += row_height(row, self.item);
        }
        offsets
    }

    /// The enabled item under `local_y` (relative to the overlay bounds
    /// top), accounting for variable-height separator rows. Separators,
    /// padding and disabled items are `None`.
    fn enabled_item_at(&self, local_y: f32) -> Option<&ModeMenuItem<Message>> {
        let offsets = self.row_offsets();
        self.rows
            .iter()
            .zip(offsets)
            .find_map(|(row, row_y)| match row {
                ModeMenuRow::Item(item)
                    if item.enabled && local_y >= row_y && local_y < row_y + self.item =>
                {
                    Some(item)
                }
                ModeMenuRow::Item(_) | ModeMenuRow::Separator => None,
            })
    }
}

/// The height of `row` in a menu whose items are `item` tall.
fn row_height<Message>(row: &ModeMenuRow<Message>, item: f32) -> f32 {
    match row {
        ModeMenuRow::Item(_) => item,
        ModeMenuRow::Separator => MENU_SEPARATOR_ROW_HEIGHT,
    }
}

/// The visible menu rectangle. `trigger` is the trigger's bounds in window
/// coordinates: the menu hangs its bottom-right from the trigger's top-right
/// corner so it floats above the player bar with the kebab as the visual
/// hinge, clamped into the `window`. With `below` it hangs its top-right
/// from the trigger's bottom-right instead, and goes above only where the
/// window has no room below.
fn menu_bounds(trigger: Rectangle, menu_inner_height: f32, window: Size, below: bool) -> Rectangle {
    let menu_height = menu_inner_height + MENU_PADDING * 2.0;
    let anchor = Point::new(trigger.x + trigger.width, trigger.y);

    // Right-align: anchor.x is the trigger's right edge.
    let mut x = anchor.x - MENU_WIDTH;
    // Float above the player bar — anchor.y is the trigger's top edge,
    // so subtract the menu height (plus a 4px gap).
    let above = anchor.y - menu_height - 4.0;
    let under = anchor.y + trigger.height + 4.0;

    // Clamp to viewport with a small inset.
    let padding = WINDOW_INSET;
    if x < padding {
        x = padding;
    }
    if x + MENU_WIDTH > window.width - padding {
        x = (window.width - padding - MENU_WIDTH).max(padding);
    }
    let y = if below {
        if under + menu_height <= window.height - padding {
            under
        } else {
            // No room below: above, as the bar's, or pinned to the top.
            above.max(padding)
        }
    } else if above < padding {
        // Fall back to anchoring below the trigger if the window is so
        // short that opening upward clips off the top.
        under
            .min(window.height - menu_height - padding)
            .max(padding)
    } else {
        above
    };

    Rectangle::new(Point::new(x, y), Size::new(MENU_WIDTH, menu_height))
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
            // Item-clicks fire on left/touch press only.
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. }) => {
                let Some(cursor_pos) = cursor.position() else {
                    return;
                };
                // Defensive: outside presses already returned above.
                if !bounds.contains(cursor_pos) {
                    return;
                }

                if let Some(item) = self.enabled_item_at(cursor_pos.y - bounds.y) {
                    shell.publish(item.on_action.clone());
                    shell.publish((self.on_open_change)(false));
                    shell.request_redraw();
                }
                // A press on a disabled row, a separator or the padding does
                // nothing, but it still lands on the menu: capture it so it
                // isn't delivered to the widget tree underneath.
                shell.capture_event();
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        _theme: &Theme,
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

        // The menu draws in its own layer (above the widgets under it), grown
        // so the drop shadow isn't scissored.
        renderer.with_layer(menu_layer_bounds(bounds), |renderer| {
            // Flat menu chrome — `bg1()` fill with a 1 px `border()` outline.
            // `md` radius keeps the popover reading as a major surface in rounded
            // mode without competing with the modal-frame scale.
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
            let offsets = self.row_offsets();

            for (i, row) in self.rows.iter().enumerate() {
                let row_y = bounds.y + offsets[i];
                match row {
                    ModeMenuRow::Separator => {
                        let sep_y = row_y + MENU_SEPARATOR_VPAD;
                        renderer.fill_quad(
                            renderer::Quad {
                                bounds: Rectangle {
                                    x: bounds.x + MENU_ROW_INSET,
                                    y: sep_y,
                                    width: bounds.width - MENU_ROW_INSET * 2.0,
                                    height: MENU_SEPARATOR_HEIGHT,
                                },
                                ..Default::default()
                            },
                            theme::border(),
                        );
                    }
                    ModeMenuRow::Item(item) => {
                        let inset = MENU_ROW_INSET;
                        let item_bounds = Rectangle {
                            x: bounds.x + inset,
                            y: row_y,
                            width: bounds.width - inset * 2.0,
                            height: self.item,
                        };

                        let is_hovered =
                            item.enabled && cursor_pos.is_some_and(|p| item_bounds.contains(p));
                        if is_hovered {
                            renderer.fill_quad(
                                renderer::Quad {
                                    bounds: item_bounds,
                                    border: iced::Border {
                                        radius: theme::ui_radius_sm_player(),
                                        ..Default::default()
                                    },
                                    ..Default::default()
                                },
                                theme::bg2(),
                            );
                        }

                        // Leading styled checkbox glyph — the shared
                        // `checkbox_glyph` recipe, identical to the library popover
                        // and the view-header column dropdown. Always rendered
                        // (filled when active, outlined when inactive) so labels
                        // stay aligned and the checkbox state reads at a glance.
                        let check_x = item_bounds.x + 6.0;
                        let check_y =
                            item_bounds.y + (self.item - super::checkbox_glyph::GLYPH_SIZE) / 2.0;
                        super::checkbox_glyph::draw(
                            renderer,
                            Point::new(check_x, check_y),
                            self.check_handle,
                            item.shows_active(),
                        );

                        let text_x = check_x + super::checkbox_glyph::GLYPH_SIZE + MENU_CHECK_GAP;
                        let text_color = if !item.enabled {
                            theme::fg4()
                        } else if is_hovered {
                            theme::fg0()
                        } else {
                            theme::fg1()
                        };
                        let text_bounds_size = Size::new(
                            item_bounds.x + item_bounds.width - text_x,
                            item_bounds.height,
                        );
                        renderer.fill_text(
                            Text {
                                content: item.label.clone(),
                                bounds: text_bounds_size,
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
                            Point::new(text_x, item_bounds.center_y()),
                            text_color,
                            item_bounds,
                        );
                    }
                }
            }
        });
    }

    fn mouse_interaction(
        &self,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let bounds = self.bounds;
        match cursor.position() {
            Some(p) if bounds.contains(p) => {
                if self.enabled_item_at(p.y - bounds.y).is_some() {
                    mouse::Interaction::Pointer
                } else {
                    // Anything but `None` over the menu: iced hides the
                    // cursor from the widgets underneath only while the
                    // overlay reports an interaction, so `None` here would
                    // let their hover show through a disabled row.
                    mouse::Interaction::Idle
                }
            }
            _ => mouse::Interaction::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestMessage = String;

    fn make_item(label: &str, active: bool) -> ModeMenuRow<TestMessage> {
        mode_menu_item(label, active, label.to_string(), true)
    }

    fn make_menu(rows: Vec<ModeMenuRow<TestMessage>>) -> PlayerModesMenu<TestMessage> {
        PlayerModesMenu::new(rows, |_| String::new(), false)
    }

    /// The bar's menu opens above its trigger; the card at the top of its
    /// cover asks for below, and gets above only where below has no room.
    #[test]
    fn the_menu_opens_above_unless_asked_below_and_below_has_room() {
        let window = Size::new(1600.0, 900.0);
        let trigger = Rectangle::new(Point::new(800.0, 400.0), Size::new(18.0, 28.0));
        let up = menu_bounds(trigger, 200.0, window, false);
        assert!(up.y + up.height <= trigger.y, "{up:?}");
        let down = menu_bounds(trigger, 200.0, window, true);
        assert!(down.y >= trigger.y + trigger.height, "{down:?}");
        assert_eq!(down.x, up.x);
        // Near the window's bottom, below has no room.
        let low = Rectangle::new(Point::new(800.0, 800.0), Size::new(18.0, 28.0));
        let up = menu_bounds(low, 200.0, window, true);
        assert!(up.y + up.height <= low.y, "{up:?}");
        // Near the top, the bar's opens below as before.
        let high = Rectangle::new(Point::new(800.0, 20.0), Size::new(18.0, 28.0));
        let down = menu_bounds(high, 200.0, window, false);
        assert!(down.y >= high.y + high.height, "{down:?}");
    }

    /// In a window lower than the menu every row is there, inside it; in any
    /// other an item keeps its height.
    #[test]
    fn a_low_window_holds_every_row() {
        let mut rows: Vec<_> = (0..10).map(|n| make_item(&n.to_string(), false)).collect();
        rows.insert(4, mode_menu_separator());
        let menu = make_menu(rows);
        for height in 240..900_u16 {
            let window = Size::new(564.0, f32::from(height));
            let trigger = Rectangle::new(
                Point::new(460.0, window.height - 63.0),
                Size::new(28.0, 28.0),
            );
            let item = menu.item_height(window);
            let at = menu_bounds(trigger, menu.menu_inner_height(item), window, false);
            assert!(at.y >= WINDOW_INSET, "{height}: {at:?}");
            assert!(
                at.y + at.height <= window.height - WINDOW_INSET + 0.01,
                "{height}: {at:?}"
            );
            assert_eq!(item == MENU_ITEM_HEIGHT, height >= 305, "{height}: {item}");
        }
    }

    #[test]
    fn any_active_returns_false_for_all_inactive() {
        let menu = make_menu(vec![make_item("a", false), make_item("b", false)]);
        assert!(!menu.any_active());
    }

    #[test]
    fn any_active_returns_true_when_at_least_one_is_active() {
        let menu = make_menu(vec![
            make_item("a", false),
            make_item("b", true),
            make_item("c", false),
        ]);
        assert!(menu.any_active());
    }

    #[test]
    fn any_active_ignores_separators() {
        let menu = make_menu(vec![
            make_item("a", false),
            mode_menu_separator(),
            make_item("b", false),
        ]);
        assert!(!menu.any_active());
    }

    #[test]
    fn menu_inner_height_sums_rows_correctly() {
        let menu = make_menu(vec![
            make_item("a", false),
            make_item("b", true),
            mode_menu_separator(),
            make_item("c", false),
        ]);
        let expected = MENU_ITEM_HEIGHT * 3.0 + MENU_SEPARATOR_ROW_HEIGHT;
        assert_eq!(menu.menu_inner_height(MENU_ITEM_HEIGHT), expected);
    }

    #[test]
    fn empty_rows_produce_zero_inner_height() {
        let menu = make_menu(Vec::new());
        assert_eq!(menu.menu_inner_height(MENU_ITEM_HEIGHT), 0.0);
        assert!(!menu.any_active());
    }

    /// An inert row (e.g. Shuffle during radio) keeps its "On" label but
    /// must not light the trigger's badge dot, like the inline button that
    /// drops its accent fill while disabled.
    #[test]
    fn disabled_active_item_does_not_light_the_badge() {
        let menu = make_menu(vec![mode_menu_item("a", true, "a".to_string(), false)]);
        assert!(!menu.any_active());
    }

    /// A press resolves to an action only over an enabled item: never over
    /// a disabled row, a separator, or the menu padding.
    #[test]
    fn presses_resolve_only_to_enabled_items() {
        let rows = vec![
            make_item("a", false),
            mode_menu_separator(),
            mode_menu_item("b", true, "b".to_string(), false),
            make_item("c", false),
        ];
        let on_open_change = |_: bool| String::new();
        let check_handle = Handle::from_memory(Vec::new());
        let overlay = MenuOverlay {
            on_open_change: &on_open_change,
            check_handle: &check_handle,
            rows: &rows,
            item: MENU_ITEM_HEIGHT,
            bounds: Rectangle::default(),
        };
        let label_at = |y: f32| overlay.enabled_item_at(y).map(|item| item.label.clone());

        let a_top = MENU_PADDING;
        let separator_top = a_top + MENU_ITEM_HEIGHT;
        let b_top = separator_top + MENU_SEPARATOR_ROW_HEIGHT;
        let c_top = b_top + MENU_ITEM_HEIGHT;
        let middle = MENU_ITEM_HEIGHT / 2.0;

        assert_eq!(label_at(a_top + middle).as_deref(), Some("a"));
        assert_eq!(label_at(separator_top + 1.0), None, "separator");
        assert_eq!(label_at(b_top + middle), None, "disabled row");
        assert_eq!(label_at(c_top + middle).as_deref(), Some("c"));
        assert_eq!(label_at(MENU_PADDING / 2.0), None, "top padding");
    }

    #[tokio::test]
    async fn a_click_on_a_row_toggles_its_mode_and_closes_the_menu() {
        let renderer = crate::test_helpers::software_renderer().await;
        let rows = vec![make_item("a", false), make_item("b", true)];
        let menu =
            PlayerModesMenu::new(rows, |open| format!("open {open}"), true).prefer_below(true);
        let mut hand = crate::test_helpers::Hand::new(&renderer, menu, (300.0, 300.0));
        let sent = hand.down(None).join(", ");
        assert!(sent.contains("a, open false, b, open false"), "{sent}");
    }
}
