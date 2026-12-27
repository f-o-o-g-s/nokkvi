//! Pill-segmented option chip group used by Settings Bool / Enum / ToggleSet widgets,
//! the EQ and Trawl switches and a dropdown menu's choice row.
//!
//! Renders a horizontal row of option chips, wrapped where it is too narrow, with the design's flat chip vocabulary:
//! - **Flat mode**: 1 px [`theme::border()`] outline, `theme::bg0()` fill,
//!   `theme::fg2()` label text, mono 11 px UPPERCASE with 0.1 em-equivalent
//!   letter-spacing approximation.
//! - **Rounded mode**: same look + [`theme::ui_radius_pill()`] corners.
//! - **Selected (single)**: full `theme::accent_fill()` fill, `theme::on_accent_fill()`
//!   label. ToggleSet variants light up multiple chips simultaneously.
//! - **Cursored (ToggleSet keyboard cursor)**: same fill as idle but the border
//!   switches to `theme::accent_bright()` and the label switches to
//!   `theme::accent_bright()` — signals which chip Enter will toggle.
//! - **Row without the focus**: alpha is scaled by `opacity`, so the chips
//!   match the fade of the row's text. They take clicks all the same: a chip
//!   that only answers on the focused row costs a click that seems to do nothing.
//!
//! The renderer is generic over the message type so the settings widget
//! callbacks (`EditSetValue` for single-select, `ToggleSetToggle` for
//! multi-select, each with its row) plug in directly without an intermediate Message enum.
//!
//! See `views/settings/rendering.rs` for the call sites and
//! `IMPLEMENTATION_PLAN.md` §5 (L5) for design rationale.

use iced::{
    Alignment, Border, Color, Element, Length, Padding, Widget as _,
    font::Weight,
    widget::{button, container, row, text, text::Wrapping},
};

use crate::theme;

/// One option entry in a pill-segmented group.
///
/// `display` is the human-readable chip label (rendered uppercase via the
/// runtime helper since iced's text widget has no CSS-equivalent
/// `text-transform: uppercase`). `key` is the value sent back to the message
/// builder on click — for Enum chips this is the option string identical to
/// `display`; for ToggleSet chips this is the toggle key string distinct from
/// the label.
#[derive(Debug, Clone)]
pub(crate) struct PillOption {
    pub display: String,
    pub key: String,
    pub on: bool,
}

/// Render mode for the chip group — controls multi-vs-single selection visual
/// and whether the cursor highlight applies.
#[derive(Debug, Clone, Copy)]
pub(crate) enum PillVariant {
    /// Single-select (Bool, Enum) — exactly one chip is `on`; cursor unused.
    Single,
    /// Multi-select (ToggleSet) — zero or more chips can be `on`; the cursored
    /// chip gets the accent border + label even when `on == false`.
    Multi { cursor_index: Option<usize> },
}

/// Visual + interaction parameters shared across one chip group render.
pub(crate) struct PillRowParams {
    /// Base chip text size in logical px.
    pub font_size: f32,
    /// Opacity scale applied to the chip colors: 1.0, or the fade of the row's
    /// text on a row without the focus.
    pub opacity: f32,
}

/// Gap between neighbouring chips: they touch in flat mode, and stand apart as
/// pills in rounded mode.
fn chip_gap() -> f32 {
    if theme::is_rounded_mode() { 4.0 } else { 0.0 }
}

/// Space beside a chip's label.
fn chip_side_padding() -> f32 {
    if theme::is_rounded_mode() { 14.0 } else { 12.0 }
}

/// Width that holds a chip per label on one line, for a caller that sizes
/// itself to them.
pub(crate) fn pill_row_width(labels: &[&str], font_size: f32) -> f32 {
    use super::text_measure::{TextFace, text_width};
    // The heavier of a chip's two faces, whichever chip is on.
    let face = TextFace::new(font_size, theme::weighted_ui_font(Weight::Medium));
    let chips: f32 = labels
        .iter()
        .map(|label| text_width(&label.to_uppercase(), face).ceil() + 2.0 * chip_side_padding())
        .sum();
    chips + chip_gap() * labels.len().saturating_sub(1) as f32
}

/// Build a pill-segmented option group.
///
/// `on_click` is invoked with the clicked option's `key` — typically wrapped
/// in `SettingsMessage::EditSetValue` (Bool/Enum) or
/// `SettingsMessage::ToggleSetToggle` (ToggleSet) at the call site.
pub(crate) fn pill_segmented_button<'a, Message, F>(
    options: &[PillOption],
    variant: PillVariant,
    params: PillRowParams,
    on_click: F,
) -> Element<'a, Message>
where
    Message: Clone + 'a,
    F: Fn(String) -> Message,
{
    let mut chip_row = row![].spacing(chip_gap()).align_y(Alignment::Center);
    // Chips that don't fit wrap onto the next line, against the row's end.
    const LINE_GAP: f32 = 4.0;

    let cursor_index = match variant {
        PillVariant::Multi { cursor_index } => cursor_index,
        PillVariant::Single => None,
    };

    for (i, option) in options.iter().enumerate() {
        let chip = build_chip(option, i, cursor_index, &params, &on_click);
        chip_row = chip_row.push(chip);
    }

    container(
        chip_row
            .wrap()
            .vertical_spacing(LINE_GAP)
            .align_x(Alignment::End),
    )
    .height(Length::Shrink)
    .align_y(Alignment::Center)
    .boxed()
}

/// Single chip — sized for ~11 px label text, 5 px vertical / 14 px horizontal
/// padding (flat) or 6 px / 14–16 px (rounded). The label is uppercased at
/// render time; mono is implied by `theme::ui_font()` when the user's title
/// font is left at default (the design assumes JetBrains Mono).
fn build_chip<'a, Message, F>(
    option: &PillOption,
    index: usize,
    cursor_index: Option<usize>,
    params: &PillRowParams,
    on_click: &F,
) -> Element<'a, Message>
where
    Message: Clone + 'a,
    F: Fn(String) -> Message,
{
    let is_on = option.on;
    let is_cursored = cursor_index == Some(index);
    let opacity = params.opacity;

    // Color resolution — selected wins over cursored on label color (cursored
    // border still signals which chip Enter targets, but the green fill is the
    // primary "this is on" affordance).
    let (bg_color, border_color, label_color) = if is_on {
        // Selected: full accent fill, its own ink for contrast.
        (
            theme::accent_fill(),
            theme::accent_fill(),
            theme::on_accent_fill(),
        )
    } else if is_cursored {
        // Cursored but off: transparent body with accent outline + label.
        (theme::bg0(), theme::accent_bright(), theme::accent_bright())
    } else {
        // Idle: subtle outlined chip.
        (theme::bg0(), theme::border(), theme::fg2())
    };

    // The row's fade, so the chip's visual weight matches the text around it.
    let bg_color = scale_alpha(bg_color, opacity);
    let border_color = scale_alpha(border_color, opacity);
    let label_color = scale_alpha(label_color, opacity);

    // Chip label — uppercased manually since iced has no text-transform.
    // Mono comes from `ui_font()`; weight bumps to Medium when on so the chip
    // pops a bit visually without changing layout width significantly.
    let label_weight = if is_on {
        Weight::Medium
    } else {
        Weight::Normal
    };
    let label = text(option.display.to_uppercase())
        .size(params.font_size)
        .font(theme::weighted_ui_font(label_weight))
        .color(label_color)
        .wrapping(Wrapping::None);

    let chip_padding = Padding::new(if theme::is_rounded_mode() { 6.0 } else { 5.0 })
        .left(chip_side_padding())
        .right(chip_side_padding());

    // Paint the chip via the wrapping button's `Style` so
    // `button::Status::Hovered` / `::Pressed` can adjust the fill +
    // border in lockstep. The label is the only child; the body's
    // bg/border come from the button. Active variant (`is_on`) keeps
    // dimming its own bright fill on press so the user sees feedback;
    // idle variant brightens its bg toward `bg1` on hover so the chip
    // reads as targetable.
    let chip_body = container(label)
        .padding(chip_padding)
        .align_y(Alignment::Center)
        .align_x(Alignment::Center);
    let radius = theme::ui_radius_pill();
    let click_key = option.key.clone();
    button(chip_body)
        .on_press(on_click(click_key))
        .padding(0)
        .style(move |_theme: &iced::Theme, status| {
            let (fill, outline) = match status {
                button::Status::Hovered => {
                    if is_on {
                        (
                            scale_alpha(theme::accent_fill_calm(), opacity),
                            border_color,
                        )
                    } else {
                        (scale_alpha(theme::bg1(), opacity), theme::accent())
                    }
                }
                button::Status::Pressed => {
                    let press_bg = if is_on {
                        theme::accent_fill_calm()
                    } else {
                        theme::bg2()
                    };
                    (
                        scale_alpha(press_bg, opacity),
                        scale_alpha(theme::accent_bright(), opacity),
                    )
                }
                button::Status::Active | button::Status::Disabled => (bg_color, border_color),
            };
            button::Style {
                background: Some(fill.into()),
                border: Border {
                    color: outline,
                    width: 1.0,
                    radius,
                },
                ..Default::default()
            }
        })
        .boxed()
}

/// Scale a color's alpha by the given factor.
#[inline]
fn scale_alpha(c: Color, factor: f32) -> Color {
    Color {
        a: c.a * factor,
        ..c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dimmed_chip_fades_and_keeps_its_colour() {
        let c = Color::from_rgba(0.25, 0.5, 0.75, 0.8);
        let scaled = scale_alpha(c, 0.5);
        assert_eq!(scaled.r, 0.25);
        assert_eq!(scaled.g, 0.5);
        assert_eq!(scaled.b, 0.75);
        assert_eq!(scaled.a, 0.4);
        assert_eq!(scale_alpha(c, 1.0), c);
    }

    fn chips(variant: PillVariant) -> Element<'static, String> {
        let options = [("Title", "title"), ("Album", "album"), ("Year", "year")];
        let options = options.map(|(display, key)| PillOption {
            display: display.to_string(),
            key: key.to_string(),
            on: key == "title",
        });
        let params = PillRowParams {
            font_size: 11.0,
            opacity: 1.0,
        };
        pill_segmented_button(&options, variant, params, |key| key)
    }

    #[tokio::test]
    async fn a_press_on_a_chip_sends_that_chips_key() {
        let renderer = crate::test_helpers::software_renderer().await;
        let _guard = theme::THEME_MODE_LOCK.lock();
        let sent = crate::test_helpers::Hand::new(
            &renderer,
            chips(PillVariant::Single),
            iced::Size::new(300.0, 40.0),
        )
        .across(None);
        assert_eq!(sent, ["title", "album", "year"]);
    }

    /// The chip the keys are on is marked, which only a group with several on
    /// has.
    #[tokio::test]
    async fn the_chip_under_the_keys_is_marked() {
        let mut renderer = crate::test_helpers::software_renderer().await;
        let _guard = theme::THEME_MODE_LOCK.lock();
        let mut drawn = |variant| {
            let size = iced::Size::new(300, 40);
            crate::test_helpers::picture(&mut renderer, chips(variant), size)
        };
        let at = |cursor_index| PillVariant::Multi { cursor_index };
        let unmarked = drawn(PillVariant::Single);
        assert!(drawn(at(None)) == unmarked);
        let (second, third) = (drawn(at(Some(1))), drawn(at(Some(2))));
        assert!(second != unmarked && third != unmarked && second != third);
    }
}
