//! Shared menu-panel chrome — the visual vocabulary used by every overlay
//! menu (hamburger, player-mode kebab, checkbox dropdown, context menu).
//!
//! Four sites previously open-coded the same recipe:
//!
//! - **`hamburger_menu`** and **`player_modes_menu`** paint directly with
//!   `renderer.fill_quad`, supplying an `iced::Border` + `iced::Shadow`.
//! - **`checkbox_dropdown`** and **`context_menu`** wrap their content in a
//!   styled `container` and rely on iced to draw the quad.
//!
//! The two shapes are byte-equivalent visually: `bg1()` fill, 1 px
//! `theme::border()` outline, `ui_radius_md()` corner, `MENU_SHADOW` halo.
//! Routing both shapes through this module's accessors makes it
//! impossible for one of the four sites to drift independently — a
//! future per-theme tweak to menu panels touches one body and lands
//! everywhere.

use iced::{
    Color, Element, Theme,
    widget::{Widget as _, container, text, tooltip},
};

use crate::{theme, widgets::menu_constants::MENU_SHADOW};

/// `button` with its tooltip, in the one look every toolbar cell, nav tab and
/// menu button shares: the UI font at 11 px, 4 px inside, 4 px off the button.
pub(crate) fn tooltip_on<'a, Message: 'a>(
    button: Element<'a, Message>,
    label: impl text::IntoFragment<'a>,
    position: tooltip::Position,
) -> Element<'a, Message> {
    tooltip_apart(button, label, position, 4.0)
}

/// [`tooltip_on`], `gap` px off the button: past what stands beside it.
pub(crate) fn tooltip_apart<'a, Message: 'a>(
    button: Element<'a, Message>,
    label: impl text::IntoFragment<'a>,
    position: tooltip::Position,
    gap: f32,
) -> Element<'a, Message> {
    let tip = container(text(label).size(11.0).font(theme::ui_font())).padding(4);
    tooltip(button, tip, position)
        .gap(gap)
        .style(theme::container_tooltip)
        .boxed()
}

/// [`tooltip_apart`] for a sentence: its lines wrap at `width`.
pub(crate) fn tooltip_wrapped<'a, Message: 'a>(
    button: Element<'a, Message>,
    label: impl text::IntoFragment<'a>,
    position: tooltip::Position,
    gap: f32,
    width: f32,
) -> Element<'a, Message> {
    let tip = container(text(label).size(11.0).font(theme::ui_font()))
        .padding(4)
        .width(iced::Length::Fit.max(width));
    tooltip(button, tip, position)
        .gap(gap)
        .style(theme::container_tooltip)
        .boxed()
}

/// A menu button with its tooltip ([`tooltip_on`]), left out while the
/// button's menu is open and the tooltip [`tip_shows`] would not.
pub(crate) fn menu_tooltip<'a, Message: 'a>(
    button: Element<'a, Message>,
    label: impl text::IntoFragment<'a>,
    position: tooltip::Position,
    menu_open: bool,
) -> Element<'a, Message> {
    if tip_shows(position, menu_open) {
        tooltip_on(button, label, position)
    } else {
        button
    }
}

/// A navigation button's or tab's tooltip ([`tooltip_on`]), left out
/// wherever it hangs while `menu_open`: any menu for a navigation's cells
/// (one opens over the content, where a neighbour's tooltip would cover it),
/// the button's own for the player bar's.
pub(crate) fn tooltip_unless_open<'a, Message: 'a>(
    button: Element<'a, Message>,
    label: impl text::IntoFragment<'a>,
    position: tooltip::Position,
    menu_open: bool,
) -> Element<'a, Message> {
    if menu_open {
        button
    } else {
        tooltip_on(button, label, position)
    }
}

/// Whether a menu button's tooltip shows: not while its menu is open under a
/// tooltip that hangs below the button. Every menu hangs from its button's
/// lower edge, so it would cover the tooltip (on the line the toolbar shares
/// with the tabs, all of it but its end) or sit under it. A tooltip above the
/// button stays clear of the menu.
pub(crate) fn tip_shows(position: tooltip::Position, menu_open: bool) -> bool {
    !(menu_open && position == tooltip::Position::Bottom)
}

/// Menu panel fill — the same `bg1()` swatch every overlay menu uses.
#[inline]
pub(crate) fn fill() -> Color {
    theme::bg1()
}

/// 1 px menu-panel border, themed via `theme::border()`.
#[inline]
pub(crate) fn border() -> iced::Border {
    iced::Border {
        width: 1.0,
        color: theme::border(),
        radius: theme::ui_radius_md(),
    }
}

/// `container::Style` for menu panels — drops straight into
/// `.style(menu_chrome::container_style)` call sites.
pub(crate) fn container_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(fill().into()),
        border: border(),
        shadow: MENU_SHADOW,
        ..Default::default()
    }
}
