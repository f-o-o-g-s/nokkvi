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

/// Between a [`tooltip_wrapped`] and the window's edge, at the least.
const TIP_MARGIN: f32 = 4.0;

/// [`tooltip_apart`] whose lines wrap at `width`, for a sentence. It keeps
/// [`TIP_MARGIN`] from the window's edge, where iced alone sets a tooltip
/// flush against it: the margin is clear air around the box, inside what iced
/// keeps in the window, and comes off the gap.
pub(crate) fn tooltip_wrapped<'a, Message: 'a>(
    button: Element<'a, Message>,
    label: impl text::IntoFragment<'a>,
    position: tooltip::Position,
    gap: f32,
    width: f32,
) -> Element<'a, Message> {
    let tip = container(text(label).size(11.0).font(theme::ui_font()))
        .padding(4)
        .width(iced::Length::Fit.max(width))
        .style(theme::container_tooltip);
    tooltip(button, container(tip).padding(TIP_MARGIN), position)
        .gap(gap - TIP_MARGIN)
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

#[cfg(test)]
mod tests {
    use iced::{
        Event, Length, Point, Rectangle, Size, Vector,
        advanced::{Layout, Renderer as _, Widget as _, renderer},
        mouse,
        widget::Space,
    };

    use super::*;
    use crate::test_helpers::{answer, mount, software_renderer};

    /// The box a tooltip draws over a 20 px button at `x` on the lower part of
    /// a 400 px window.
    fn tip_at(
        renderer: &mut iced::Renderer,
        mut tip: Element<'static, ()>,
        x: f32,
    ) -> Rectangle<u32> {
        let window = Size::new(400.0, 100.0);
        let view = Rectangle::with_size(window);
        let mut tree = mount(renderer, &mut tip, window);
        let layout = Layout::new(tree.size).move_to(Point::new(x, 70.0));
        let at = layout.bounds().center();
        let over = mouse::Cursor::Available(at);
        let moved = Event::Mouse(mouse::Event::CursorMoved { position: at });
        // The first move finds the button, the second opens its tooltip.
        for _ in 0..2 {
            answer(|shell| {
                tip.update(&mut tree, &moved, layout, over, renderer, shell, &view);
            });
        }
        renderer.reset(view);
        let overlays = tip.overlay(&mut tree, layout, renderer, &view, Vector::ZERO, window);
        let [open] = overlays.as_slice() else {
            panic!("one tooltip, not {}", overlays.len());
        };
        let style = renderer::Style {
            text_color: Color::WHITE,
        };
        open.as_overlay().draw(renderer, &Theme::Dark, &style, over);
        let size = Size::new(400, 100);
        let ground = Color::from_rgb8(255, 0, 255);
        let shot = renderer::Headless::screenshot(renderer, size, 1.0, ground);
        let drawn = |i: &usize| shot[4 * i..4 * i + 3] != [255, 0, 255];
        let (xs, ys): (Vec<_>, Vec<_>) = (0..shot.len() / 4)
            .filter(drawn)
            .map(|i| ((i % 400) as u32, (i / 400) as u32))
            .unzip();
        let span = |of: &[u32]| {
            (
                *of.iter().min().expect("a box"),
                *of.iter().max().expect("a box"),
            )
        };
        let ((left, right), (top, bottom)) = (span(&xs), span(&ys));
        Rectangle {
            x: left,
            y: top,
            width: right + 1 - left,
            height: bottom + 1 - top,
        }
    }

    /// A wrapped tooltip stands where the others do over its button, and
    /// keeps off the window's edge where they lie flush against it.
    #[tokio::test]
    async fn a_wrapped_tooltip_keeps_off_the_windows_edge() {
        let mut renderer = software_renderer().await;
        // A tooltip is as high as the theme's font.
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let button = || {
            Space::new()
                .width(Length::Fixed(20.0))
                .height(Length::Fixed(20.0))
                .boxed()
        };
        let label = "FLAC 44.1kHz · 1411kbps";
        for (x, width) in [
            (0.0, 232.0),
            (190.0, 232.0),
            (190.0, f32::INFINITY),
            (380.0, 232.0),
        ] {
            let top = tooltip::Position::Top;
            let plain = tip_at(&mut renderer, tooltip_on(button(), label, top), x);
            let wrapped = tooltip_wrapped(button(), label, top, 4.0, width);
            let kept = tip_at(&mut renderer, wrapped, x);
            let right = |tip: Rectangle<u32>| 400 - tip.x - tip.width;
            assert_eq!((kept.y, kept.height), (plain.y, plain.height), "{x}");
            if x == 190.0 {
                assert_eq!(kept, plain);
            } else {
                assert_eq!(plain.x.min(right(plain)), 0, "{x}");
                assert_eq!(kept.x.min(right(kept)), TIP_MARGIN as u32, "{x}");
            }
        }
    }
}
