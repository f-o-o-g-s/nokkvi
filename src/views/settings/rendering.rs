//! Slot rendering functions for the settings slot list.
//!
//! All rendering of individual slot list slots is extracted here:
//! - Main settings slots (headers, items)
//! - Color sub-list slots (gradient editing)

use iced::{
    Alignment, Border, Color, Element, Length, Padding, Widget as _,
    font::{Font, Weight},
    widget::{Row, Space, button, column, container, mouse_area, row, svg, text, text::Wrapping},
};

use super::{
    HeldSlider, NumberBox, SettingsMessage, ThemeRow,
    items::{SettingItem, SettingValue},
};
use crate::{
    embedded_svg, theme,
    widgets::{
        pill_segmented_button::{PillOption, PillRowParams, PillVariant, pill_segmented_button},
        slot_list,
        text_field::text_field,
    },
};

// ============================================================================
// Shared Helpers
// ============================================================================

/// Fixed pixel width for the numeric value badge. Sized to fit the longest
/// expected value ("22050 Hz") with breathing room so 7 / 0.77 / 22050 Hz
/// all line up across rows regardless of their content width.
const NUMERIC_BADGE_WIDTH: f32 = 84.0;

/// Track length next to the value badge inside the numeric row. Matches the
/// seek-bar pattern: 6 px thick track + 14 px square handle, pinned wide
/// enough to give the drag a useful range.
const NUMERIC_TRACK_WIDTH: f32 = 132.0;

/// Whether a `SettingItem` should render the "Enter ↵" affordance when it is
/// the centered (selected) row.
///
/// Two activation patterns trigger the hint:
/// - **Always-interactive value types**: Hotkey / HexColor / ColorArray rows
///   always require Enter to activate edit / capture mode.
/// - **Opt-in dialog rows**: any item whose builder called
///   [`SettingsEntry::with_enter_hint`] — used by `Text` rows that open a
///   picker or text input dialog (font picker, local-music-path text input,
///   default playlist picker). Reading the flag here avoids stale
///   string-match drift between key strings declared in `items_*.rs` and a
///   hardcoded match arm in the renderer.
///
/// [`SettingsEntry::with_enter_hint`]: nokkvi_data::types::setting_item::SettingsEntry::with_enter_hint
pub(crate) fn item_needs_enter_hint(item: &SettingItem) -> bool {
    matches!(
        item.value,
        SettingValue::Hotkey(_) | SettingValue::HexColor(_) | SettingValue::ColorArray(_)
    ) || item.needs_enter_hint
}

/// Build the label element for a settings row, highlighting the
/// search-matched characters (`spans`, computed from the live query while a
/// search is active) in the accent color. With no spans this returns a single
/// `text` widget identical to normal browsing — so highlighting never affects
/// the unsearched detail pane.
fn highlighted_label<'a>(
    item: &SettingItem,
    spans: Option<&[(usize, usize)]>,
    size: f32,
    weight: Weight,
    base_color: Color,
) -> Element<'a, SettingsMessage> {
    let seg = |s: String, color: Color, w: Weight| {
        text(s)
            .size(size)
            .font(theme::weighted_ui_font(w))
            .color(color)
            .wrapping(Wrapping::None)
    };

    let label = &item.label;
    let spans = match spans {
        Some(spans) if !spans.is_empty() => spans,
        _ => return seg(label.clone(), base_color, weight).boxed(),
    };

    let highlight = theme::accent_bright();
    let mut segments: Vec<Element<'a, SettingsMessage>> = Vec::new();
    let mut cursor = 0usize;
    // `spans` are coalesced, sorted, non-overlapping byte ranges from the fuzzy
    // matcher; the boundary guards defend against any malformed input.
    for &(start, end) in spans {
        // `start < cursor` rejects an unsorted or overlapping span: without it
        // the slice below would re-emit already-rendered text, duplicating part
        // of the label on screen.
        if start >= end
            || start < cursor
            || end > label.len()
            || !label.is_char_boundary(start)
            || !label.is_char_boundary(end)
        {
            continue;
        }
        if cursor < start {
            segments.push(seg(label[cursor..start].to_string(), base_color, weight).boxed());
        }
        segments.push(seg(label[start..end].to_string(), highlight, Weight::Bold).boxed());
        cursor = end;
    }
    if cursor < label.len() {
        segments.push(seg(label[cursor..].to_string(), base_color, weight).boxed());
    }
    if segments.is_empty() {
        return seg(label.clone(), base_color, weight).boxed();
    }
    Row::with_children(segments)
        .spacing(0)
        .align_y(Alignment::Center)
        .boxed()
}

/// Transparent button style — no background, no border. Used for clickable
/// slots that should look like plain content, not raised buttons.
pub(crate) fn transparent_button_style(
    _theme: &iced::Theme,
    _status: button::Status,
) -> button::Style {
    button::Style {
        background: None,
        border: Border::default(),
        ..Default::default()
    }
}

/// Flat value badge — mono uppercase label inside a 1 px theme::border()
/// outlined chip with theme::bg0() fill and theme::ui_radius_sm() corners in
/// rounded mode. Used for Text rows and the numeric value display inside
/// `render_numeric_row` (which then layers arrow buttons + mini-slider
/// around it).
///
/// `fixed_width` pins the chip to an exact pixel width and centers the text
/// — used by `render_numeric_row` so values of varying widths (`7`,
/// `0.77`, `22050 Hz`) line up across rows. `None` keeps the legacy
/// shrink-to-content behavior used by `Text` rows.
fn render_badge<'a>(
    display_text: String,
    font_size: f32,
    is_center: bool,
    opacity: f32,
) -> Element<'a, SettingsMessage> {
    let eff_opacity = if is_center { 1.0 } else { opacity };
    let text_color = scale_alpha_local(theme::fg0(), eff_opacity);
    let badge_bg = scale_alpha_local(theme::bg0(), eff_opacity);
    let badge_border = scale_alpha_local(theme::border(), eff_opacity);
    let badge_size = font_size * 0.95;

    container(
        slot_list::slot_list_text(display_text, badge_size, text_color)
            .font(theme::weighted_ui_font(Weight::Medium)),
    )
    .padding(Padding::new(4.0).left(10.0).right(10.0))
    .style(move |_theme| container::Style {
        background: Some(badge_bg.into()),
        border: Border {
            color: badge_border,
            width: 1.0,
            radius: theme::ui_radius_sm(),
        },
        ..Default::default()
    })
    .boxed()
}

/// A number's value in the box it can be typed into, one click away on every
/// row. Open, it is framed in the accent and shows the value selected, or what
/// was typed over it with a caret at its end.
fn render_number_box<'a>(
    value: &SettingValue,
    open: Option<&NumberBox>,
    ctx: &SlotRenderContext<'_>,
    font_size: f32,
) -> Element<'a, SettingsMessage> {
    let badge_size = font_size * 0.95;
    let typed = open.and_then(|number_box| number_box.typed.clone());
    let selected = open.is_some() && typed.is_none();
    let label = container(
        slot_list::slot_list_text(
            typed.clone().unwrap_or_else(|| value.display()),
            badge_size,
            if selected {
                theme::on_accent_fill()
            } else {
                theme::fg0()
            },
        )
        .font(theme::weighted_ui_font(Weight::Medium)),
    )
    .style(move |_theme| container::Style {
        background: selected.then(|| theme::accent_fill().into()),
        ..Default::default()
    });
    // The caret's room is there on both sides at all times, so opening the box
    // moves no digit.
    let caret = |shown: bool| {
        container(Space::new())
            .width(Length::Fixed(1.0))
            .height(Length::Fixed(badge_size * 1.2))
            .style(move |_: &iced::Theme| container::Style {
                background: shown.then(|| theme::accent_bright().into()),
                ..Default::default()
            })
    };
    let border = if open.is_some() {
        theme::accent_bright()
    } else {
        theme::border()
    };
    let chip = container(
        row![caret(false), label, caret(typed.is_some())]
            .spacing(1)
            .align_y(Alignment::Center),
    )
    .padding(Padding::new(4.0).left(6.0).right(6.0))
    .width(Length::Fixed(NUMERIC_BADGE_WIDTH))
    .align_x(Alignment::Center)
    .style(move |_theme| container::Style {
        background: Some(theme::bg0().into()),
        border: Border {
            color: border,
            width: 1.0,
            radius: theme::ui_radius_sm(),
        },
        ..Default::default()
    });
    mouse_area(chip)
        .on_press(SettingsMessage::NumberBoxClicked(ctx.item_index))
        .interaction(iced::mouse::Interaction::Text)
        .boxed()
}

/// Render an inline hex color editor (text input + preview swatch).
/// Shared between the main slot list (HexColor items) and the color sub-list.
fn render_hex_editor<'a>(
    hex_input: &str,
    font_size: f32,
    swatch_size: f32,
) -> Element<'a, SettingsMessage> {
    let input = text_field(
        "e.g. #458588",
        hex_input.to_owned(),
        theme::weighted_ui_font(Weight::Medium),
        |input| {
            input
                .id(super::HEX_EDITOR_INPUT_ID)
                .on_input(SettingsMessage::HexInputChanged)
                .on_submit(SettingsMessage::HexInputSubmit)
                .size(font_size)
                .width(Length::Fill)
        },
    );

    let preview_color = crate::theme_config::parse_hex_color(hex_input).unwrap_or_else(theme::fg4);
    let preview_swatch = container(Space::new())
        .width(Length::Fixed(swatch_size))
        .height(Length::Fixed(swatch_size))
        .style(move |_theme| container::Style {
            background: Some(preview_color.into()),
            border: Border {
                color: Color {
                    a: 0.5,
                    ..theme::fg4()
                },
                width: 1.0,
                radius: theme::ui_border_radius(),
            },
            ..Default::default()
        });

    row![preview_swatch, input]
        .spacing(6)
        .align_y(Alignment::Center)
        .boxed()
}

// ============================================================================
// Slot Rendering
// ============================================================================

/// Shared context for all slot rendering functions
pub(crate) struct SlotRenderContext<'a> {
    pub item_index: usize,
    pub is_center: bool,
    pub opacity: f32,
    pub row_height: f32,
    /// Whether this slot's hotkey is in capture mode (center item only)
    pub is_capturing: bool,
    /// Conflict warning text to display instead of the combo badge
    pub conflict_text: Option<&'a str>,
    /// Index of the keyboard-cursored badge within a ToggleSet (center row only)
    pub toggle_cursor: Option<usize>,
}

// ============================================================================
// Row chrome helpers (cursor stripe + bottom separator)
// ============================================================================

/// Wrap a row's content in the cursor stripe + bg fill chrome. The cursor
/// row gets a 3 px [`theme::accent_bright()`] left stripe + [`theme::bg1()`]
/// fill matching the design's `.nk-set-row.cursor::before` + `.nk-set-row.cursor`
/// styling. Non-cursor rows render with transparent bg + transparent stripe.
fn with_cursor_stripe<'a>(
    content: Element<'a, SettingsMessage>,
    is_center: bool,
) -> Element<'a, SettingsMessage> {
    let row_bg = if is_center {
        theme::bg1()
    } else {
        Color::TRANSPARENT
    };
    let stripe_color = if is_center {
        theme::accent_bright()
    } else {
        Color::TRANSPARENT
    };

    let stripe = container(Space::new())
        .width(Length::Fixed(3.0))
        .height(Length::Fill)
        .style(move |_: &iced::Theme| container::Style {
            background: Some(stripe_color.into()),
            ..Default::default()
        });

    let row_body = row![stripe, container(content).width(Length::Fill)]
        .height(Length::Fill)
        .width(Length::Fill);

    container(row_body)
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .style(move |_: &iced::Theme| container::Style {
            background: Some(row_bg.into()),
            ..Default::default()
        })
        .boxed()
}

/// Pin a 1 px [`theme::border()`] separator under a row. `is_center` controls
/// whether the separator dims slightly to avoid clashing with the cursor
/// stripe (design keeps it crisp regardless, so this just routes color).
fn row_with_bottom_separator<'a>(
    content: Element<'a, SettingsMessage>,
    _is_center: bool,
) -> Element<'a, SettingsMessage> {
    let sep_color = theme::border();

    column![
        container(content).width(Length::Fill).height(Length::Fill),
        container(Space::new())
            .width(Length::Fill)
            .height(Length::Fixed(1.0))
            .style(move |_: &iced::Theme| container::Style {
                background: Some(sep_color.into()),
                ..Default::default()
            }),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .boxed()
}

/// Render the value display based on SettingValue type
fn render_value_display<'a>(
    value: &SettingValue,
    font_size: f32,
    style: &slot_list::SlotListSlotStyle,
    ctx: &SlotRenderContext<'_>,
    state: DetailRowState<'_>,
) -> Element<'a, SettingsMessage> {
    let is_center = ctx.is_center;
    let opacity = ctx.opacity;

    let value_widget: Element<'a, SettingsMessage> = match value {
        SettingValue::Bool(v) => {
            render_bool_pills(ctx.item_index, *v, font_size, is_center, opacity)
        }

        SettingValue::HexColor(hex) => {
            if state.is_editing {
                // Inline text input for hex editing in the main slot list. The
                // editor still uses its own (square) preview swatch; design
                // parity for the editor surface is handled in `render_hex_editor`.
                let swatch_size = (font_size * 1.2).clamp(12.0, 20.0);
                render_hex_editor(state.hex_input, font_size, swatch_size)
            } else {
                render_hex_value_chip(hex, font_size, is_center, opacity, style.subtext_color)
            }
        }

        SettingValue::ColorArray(colors) => {
            render_color_array_swatches(colors, font_size, is_center, opacity, style.subtext_color)
        }

        SettingValue::Enum { val, options } => {
            render_enum_pills(ctx.item_index, options, val, font_size, is_center, opacity)
        }

        SettingValue::ToggleSet(items) => render_toggle_set_pills(
            ctx.item_index,
            items,
            font_size,
            is_center,
            opacity,
            if is_center { ctx.toggle_cursor } else { None },
        ),

        SettingValue::Hotkey(combo) => {
            return render_hotkey_badge(combo, font_size, ctx);
        }

        _ => {
            // Float, Int, Text: badge with bg0_hard background.
            // Numeric rows pin the badge to a fixed width so 7 / 0.77 / 22050 Hz
            // line up across rows; Text rows keep shrink-to-content.
            if value.is_incrementable() {
                render_number_box(value, state.number_box, ctx, font_size)
            } else {
                render_badge(value.display(), font_size, is_center, opacity)
            }
        }
    };

    // Show chevron arrows + mini-slider for numeric values only.
    // Bool / Enum / ToggleSet use chip widgets instead.
    if value.is_incrementable() {
        render_numeric_row(
            value,
            value_widget,
            font_size,
            is_center,
            opacity,
            state.held_slider.is_some(),
        )
    } else {
        value_widget
    }
}

/// Compose the numeric row chrome around a pre-rendered value badge:
/// `[ ‹ ] [ value ] [ slider track ] [ › ]` matching the design's `.nk-w-num`
/// layout. The track uses the shared
/// [`SettingsSlider`](crate::widgets::settings_slider) widget — 6 px track +
/// 14 px square handle, draggable on the focused row, render-only elsewhere.
fn render_numeric_row<'a>(
    value: &SettingValue,
    value_badge: Element<'a, SettingsMessage>,
    font_size: f32,
    is_center: bool,
    opacity: f32,
    held: bool,
) -> Element<'a, SettingsMessage> {
    let eff_opacity = if is_center { 1.0 } else { opacity };

    let left_arrow = arrow_button(
        "assets/icons/chevron-left.svg",
        font_size,
        is_center,
        eff_opacity,
        SettingsMessage::EditLeft,
    );
    let right_arrow = arrow_button(
        "assets/icons/chevron-right.svg",
        font_size,
        is_center,
        eff_opacity,
        SettingsMessage::EditRight,
    );

    let track: Option<Element<'a, SettingsMessage>> = numeric_normalized_fraction(value)
        .map(|frac| numeric_slider_track(frac, is_center, eff_opacity, held));

    let mut layout = row![
        left_arrow,
        Space::new().width(Length::Fixed(8.0)),
        value_badge,
    ]
    .align_y(Alignment::Center);
    if let Some(track_el) = track {
        layout = layout
            .push(Space::new().width(Length::Fixed(10.0)).boxed())
            .push(track_el);
    }

    // The last button stands on room kept free for it: in the row it would be
    // laid out last, and the slider left it none in a narrow window.
    iced::widget::stack![
        container(layout).padding(Padding::default().right(8.0 + ARROW_BUTTON)),
        container(right_arrow)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::End)
            .align_y(Alignment::Center),
    ]
    .boxed()
}

/// The step buttons' side.
const ARROW_BUTTON: f32 = 22.0;

/// 22×22 flat arrow button — 1 px [`theme::border()`] outline, [`theme::bg0()`]
/// fill, [`theme::fg2()`] chevron. Clickable only on the center row (same rule
/// as the legacy chevrons — `EditLeft` / `EditRight` act on the center item).
fn arrow_button<'a>(
    icon_path: &'static str,
    font_size: f32,
    is_center: bool,
    eff_opacity: f32,
    on_press: SettingsMessage,
) -> Element<'a, SettingsMessage> {
    let arrow_icon_size = (font_size * 0.85).clamp(10.0, 16.0);
    let icon_color = scale_alpha_local(theme::fg2(), eff_opacity);
    let border = scale_alpha_local(theme::border(), eff_opacity);
    let fill = scale_alpha_local(theme::bg0(), eff_opacity);

    let icon = embedded_svg::svg_widget(icon_path)
        .width(Length::Fixed(arrow_icon_size))
        .height(Length::Fixed(arrow_icon_size))
        .style(move |_, _| svg::Style {
            color: Some(icon_color),
        });

    let body = container(icon)
        .width(Length::Fixed(ARROW_BUTTON))
        .height(Length::Fixed(ARROW_BUTTON))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(move |_: &iced::Theme| container::Style {
            background: Some(fill.into()),
            border: Border {
                color: border,
                width: 1.0,
                radius: theme::ui_radius_pill(),
            },
            ..Default::default()
        });

    let mut btn = button(body).style(transparent_button_style).padding(0);
    if is_center {
        btn = btn.on_press(on_press);
    }
    btn.boxed()
}

/// Slider track sitting between the value badge and the right stepper.
/// Wraps the shared [`SettingsSlider`](crate::widgets::settings_slider)
/// widget at `NUMERIC_TRACK_WIDTH`, whatever the value, less what a narrow
/// window takes from it. Draggable only when the row is focused; non-focused rows
/// dim by `eff_opacity` and ignore pointer input so the row-button still
/// receives the click and focuses the row.
fn numeric_slider_track<'a>(
    fraction: f32,
    is_center: bool,
    eff_opacity: f32,
    held: bool,
) -> Element<'a, SettingsMessage> {
    crate::widgets::settings_slider::SettingsSlider::new(fraction, SettingsMessage::SliderDrag)
        .width(Length::Fixed(NUMERIC_TRACK_WIDTH))
        .enabled(is_center)
        .held(held)
        .opacity(eff_opacity)
        .boxed()
}

/// Compute the value's normalized 0..1 fraction within its `min..max` range,
/// or `None` if the range is degenerate (max == min) or the variant isn't
/// numeric. Used by the mini-slider track to position its handle.
fn numeric_normalized_fraction(value: &SettingValue) -> Option<f32> {
    match value {
        SettingValue::Float { val, min, max, .. } => {
            if (max - min).abs() < f64::EPSILON {
                return None;
            }
            Some(((val - min) / (max - min)) as f32)
        }
        SettingValue::Int { val, min, max, .. } => {
            if *max == *min {
                return None;
            }
            Some(((val - min) as f32) / ((max - min) as f32))
        }
        _ => None,
    }
}

// ============================================================================
// Pill-Segmented Widget Adapters (Bool / Enum / ToggleSet)
// ============================================================================
//
// These thin wrappers translate the legacy `SettingValue` shape into the
// shared `pill_segmented_button` widget. They produce 1px-bordered chips in
// flat mode and pill-rounded chips in rounded mode, with selected chips
// filling in `theme::accent_bright()`. A chip takes the first click on any
// row and names the row it is on; the rest of the row only takes the focus.

/// Render a Bool setting as a two-chip On/Off group.
fn render_bool_pills<'a>(
    row: usize,
    val: bool,
    font_size: f32,
    is_center: bool,
    opacity: f32,
) -> Element<'a, SettingsMessage> {
    let options = [
        PillOption {
            display: "On".to_string(),
            key: "On".to_string(),
            on: val,
        },
        PillOption {
            display: "Off".to_string(),
            key: "Off".to_string(),
            on: !val,
        },
    ];
    pill_segmented_button(
        &options,
        PillVariant::Single,
        PillRowParams {
            font_size: chip_label_size(font_size),
            opacity: if is_center { 1.0 } else { opacity },
        },
        move |value| SettingsMessage::EditSetValue(row, value),
    )
}

/// Render an Enum setting as a single-select chip group, one chip per option.
fn render_enum_pills<'a>(
    row: usize,
    options: &[&'a str],
    selected: &str,
    font_size: f32,
    is_center: bool,
    opacity: f32,
) -> Element<'a, SettingsMessage> {
    let chip_options: Vec<PillOption> = options
        .iter()
        .map(|&option| PillOption {
            display: super::words::choice_words(option).into_owned(),
            key: option.to_string(),
            on: option == selected,
        })
        .collect();
    pill_segmented_button(
        &chip_options,
        PillVariant::Single,
        PillRowParams {
            font_size: chip_label_size(font_size),
            opacity: if is_center { 1.0 } else { opacity },
        },
        move |value| SettingsMessage::EditSetValue(row, value),
    )
}

/// Render a ToggleSet as a multi-select chip group. The cursored chip (set by
/// keyboard arrow navigation within the toggle set) gets the accent outline
/// even when it isn't on, signaling which chip Enter will toggle.
fn render_toggle_set_pills<'a>(
    row: usize,
    items: &[(String, String, bool)],
    font_size: f32,
    is_center: bool,
    opacity: f32,
    cursor_index: Option<usize>,
) -> Element<'a, SettingsMessage> {
    let chip_options: Vec<PillOption> = items
        .iter()
        .map(|(label, key, enabled)| PillOption {
            display: label.clone(),
            key: key.clone(),
            on: *enabled,
        })
        .collect();
    pill_segmented_button(
        &chip_options,
        PillVariant::Multi { cursor_index },
        PillRowParams {
            font_size: chip_label_size(font_size),
            opacity: if is_center { 1.0 } else { opacity },
        },
        move |badge| SettingsMessage::ToggleSetToggle(row, badge),
    )
}

/// Chip label is rendered at ~80 % of the row's value font size so chips don't
/// dominate the row visually. Mirrors the CSS designs' `11 px` chip label vs
/// `13 px` row label ratio.
#[inline]
fn chip_label_size(font_size: f32) -> f32 {
    font_size * 0.80
}

// ============================================================================
// HexColor + ColorArray rendering
// ============================================================================
//
// Per the design (`.nk-w-hex`): mono hex on the left, then a 28×24 swatch on
// the right with a 1 px `theme::border()` outline in flat mode and
// `theme::ui_radius_xs()` corners in rounded mode. The CSS layout is `gap:
// 10px; min-width: 76px; text-align: right` on the hex label; we keep the
// 76 px min so the swatch column lines up across stacked color rows.

const HEX_VALUE_MIN_WIDTH: f32 = 76.0;
const HEX_SWATCH_WIDTH: f32 = 28.0;
const HEX_SWATCH_HEIGHT: f32 = 24.0;

/// Static (non-editing) hex value badge — uppercase mono hex + swatch chip.
fn render_hex_value_chip<'a>(
    hex: &str,
    font_size: f32,
    is_center: bool,
    opacity: f32,
    hex_label_color: Color,
) -> Element<'a, SettingsMessage> {
    let parsed_color = crate::theme_config::parse_hex_color(hex).unwrap_or_else(theme::fg4);
    let eff_opacity = if is_center { 1.0 } else { opacity };
    let fill = scale_alpha_local(parsed_color, eff_opacity);
    let border = scale_alpha_local(theme::border(), eff_opacity);

    let hex_label = container(slot_list::slot_list_text(
        hex.to_uppercase(),
        font_size * 0.95,
        hex_label_color,
    ))
    .width(Length::Fixed(HEX_VALUE_MIN_WIDTH))
    .align_x(Alignment::End);

    let swatch = container(Space::new())
        .width(Length::Fixed(HEX_SWATCH_WIDTH))
        .height(Length::Fixed(HEX_SWATCH_HEIGHT))
        .style(move |_: &iced::Theme| container::Style {
            background: Some(fill.into()),
            border: Border {
                color: border,
                width: 1.0,
                radius: theme::ui_radius_xs(),
            },
            ..Default::default()
        });

    row![hex_label, swatch]
        .spacing(10)
        .align_y(Alignment::Center)
        .boxed()
}

/// Small swatch strip for ColorArray rows — N tiny `theme::border()`-outlined
/// `theme::ui_radius_xs()` swatches followed by the count label. Capped at 8
/// previews to keep the row width bounded.
fn render_color_array_swatches<'a>(
    colors: &[String],
    font_size: f32,
    is_center: bool,
    opacity: f32,
    count_label_color: Color,
) -> Element<'a, SettingsMessage> {
    let eff_opacity = if is_center { 1.0 } else { opacity };
    let swatch_size = (font_size * 0.95).clamp(10.0, 16.0);
    let border = scale_alpha_local(theme::border(), eff_opacity);

    let mut r = iced::widget::Row::<Element<'_, _>>::new()
        .spacing(2)
        .align_y(Alignment::Center);
    for hex in colors.iter().take(8) {
        let parsed = crate::theme_config::parse_hex_color(hex).unwrap_or_else(theme::fg4);
        let fill = scale_alpha_local(parsed, eff_opacity);
        r = r.push(
            container(Space::new())
                .width(Length::Fixed(swatch_size))
                .height(Length::Fixed(swatch_size))
                .style(move |_: &iced::Theme| container::Style {
                    background: Some(fill.into()),
                    border: Border {
                        color: border,
                        width: 1.0,
                        radius: theme::ui_radius_xs(),
                    },
                    ..Default::default()
                })
                .boxed(),
        );
    }
    r = r.push(Space::new().width(Length::Fixed(8.0)).boxed());
    r = r.push(
        slot_list::slot_list_text(
            format!("{}", colors.len()),
            font_size * 0.85,
            count_label_color,
        )
        .boxed(),
    );
    r.boxed()
}

// ============================================================================
// Hotkey Badge States
// ============================================================================
//
// Per the design (nokkvi-settings.css `.nk-w-key`):
// - Idle:     `accent_bright()` fill + `bg0_hard()` text, 96 px wide key-cap.
// - Capture:  transparent fill + `warning_bright()` border + `warning_bright()`
//             text, with the "Esc cancel · Del reset" hint inline. (Pulse
//             animation noted in the design is omitted — iced has no
//             keyframes; would require a per-frame Tick subscription that
//             isn't worth wiring just for visual flourish.)
// - Conflict: transparent fill + `danger()` border + `danger()` text, showing
//             the conflict label that the capture handler emitted (which
//             names the colliding action).
//
// The design also lists a "disabled" state (`bg2()` border, `fg3()` text).
// It is still not rendered: `HotkeyConfig::get_binding()` always returns a
// `KeyCombo`, never `None`, so no row is literally unbound. The nearest thing
// is a row whose combo another action wins, which never fires —
// `HotkeyConfig::shadowed_by()` is the producer for that, and today it drives
// the row's SUBTITLE (`items_hotkeys::hotkey_subtitle`) rather than the badge.
// Drive the disabled state from it here when the badge should say it too.

/// Render the hotkey value badge in its current state.
fn render_hotkey_badge<'a>(
    combo: &str,
    font_size: f32,
    ctx: &SlotRenderContext<'_>,
) -> Element<'a, SettingsMessage> {
    let opacity = if ctx.is_center { 1.0 } else { ctx.opacity };

    // Capture mode (center-row only by construction in view.rs) — either a
    // "press a key" prompt or a conflict warning, both rendered as inverted
    // badges with the design's gold/red palette.
    if ctx.is_capturing && ctx.is_center {
        if let Some(conflict) = ctx.conflict_text {
            return hotkey_capture_badge(
                conflict,
                None,
                font_size,
                theme::danger(),
                theme::danger(),
            );
        }
        return hotkey_capture_badge(
            "Press a key...",
            Some("Esc cancel · Del reset"),
            font_size,
            theme::warning_bright(),
            theme::warning_bright(),
        );
    }

    // Idle / non-center: green key-cap badge.
    hotkey_idle_badge(combo, font_size, opacity)
}

/// Narrowest an idle key-cap badge draws, matching `nk-w-key` in the flat
/// CSS for typical short combos.
const HOTKEY_BADGE_MIN_WIDTH: f32 = 96.0;

/// Idle key-cap badge — full accent fill, dark text.
fn hotkey_idle_badge<'a>(
    combo: &str,
    font_size: f32,
    opacity: f32,
) -> Element<'a, SettingsMessage> {
    let badge_size = font_size * 0.92;
    let bg = scale_alpha_local(theme::accent_fill(), opacity);
    let text_color = scale_alpha_local(theme::on_accent_fill(), opacity);

    hotkey_key_cap(
        slot_list::slot_list_text(combo.to_string(), badge_size, text_color)
            .font(theme::weighted_ui_font(Weight::Medium)),
        bg,
    )
}

/// The idle badge's pill around its label. Sizes to the label (so long
/// combos like `Ctrl+Alt+Shift+F12` aren't clipped) and never draws
/// narrower than `HOTKEY_BADGE_MIN_WIDTH`. Generic over the renderer so
/// its layout can be pinned against iced's null renderer.
fn hotkey_key_cap<'a, Message, Renderer>(
    label: impl iced::Widget<Message, iced::Theme, Renderer> + 'a,
    bg: Color,
) -> Element<'a, Message, iced::Theme, Renderer>
where
    Message: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    container(label)
        .width(Length::Shrink.min(HOTKEY_BADGE_MIN_WIDTH))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .padding(Padding::new(5.0).left(14.0).right(14.0))
        .style(move |_: &iced::Theme| container::Style {
            background: Some(bg.into()),
            border: Border {
                color: bg,
                width: 1.0,
                radius: theme::ui_radius_pill(),
            },
            ..Default::default()
        })
        .boxed()
}

/// Capture / conflict badge — transparent fill, colored border + text, with
/// an optional inline hint suffix. Used for both the "Press a key..." prompt
/// (gold) and the conflict warning (red).
fn hotkey_capture_badge<'a>(
    label: &str,
    hint: Option<&str>,
    font_size: f32,
    border_color: Color,
    text_color: Color,
) -> Element<'a, SettingsMessage> {
    let badge_size = font_size * 0.92;
    let hint_size = font_size * 0.72;
    let hint_color = Color {
        a: 0.7,
        ..text_color
    };

    let mut body = row![
        slot_list::slot_list_text(label.to_string(), badge_size, text_color)
            .font(theme::weighted_ui_font(Weight::Medium)),
    ]
    .align_y(Alignment::Center);

    if let Some(h) = hint {
        body = body
            .push(Space::new().width(Length::Fixed(8.0)).boxed())
            .push(slot_list::slot_list_text(h.to_string(), hint_size, hint_color).boxed());
    }

    container(body)
        .padding(Padding::new(5.0).left(14.0).right(14.0))
        .style(move |_: &iced::Theme| container::Style {
            background: Some(Color::TRANSPARENT.into()),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: theme::ui_radius_pill(),
            },
            ..Default::default()
        })
        .boxed()
}

/// Local copy of the pill widget's alpha scaler (kept private to avoid
/// promoting a trivial helper to a shared API).
#[inline]
fn scale_alpha_local(c: Color, factor: f32) -> Color {
    Color {
        a: c.a * factor,
        ..c
    }
}

// ============================================================================
// Color Sub-List Slot Rendering
// ============================================================================

/// Render a single slot in the color sub-list (gradient editing). Uses the
/// same flat row chrome as the main settings slot list — theme::bg1() cursor
/// fill + 3 px theme::accent_bright() left stripe + theme::border() bottom
/// separator. The swatch picks up theme::border() outline and
/// theme::ui_radius_xs() corners in rounded mode for parity with the inline
/// HexColor row.
pub(crate) fn render_color_slot<'a>(
    ctx: &SlotRenderContext<'_>,
    hex_color: &str,
    parent_label: &str,
    total_colors: usize,
    is_editing: bool,
    hex_input: &str,
) -> Element<'a, SettingsMessage> {
    let label_size = nokkvi_data::utils::scale::calculate_font_size(14.0, ctx.row_height);
    let value_size = nokkvi_data::utils::scale::calculate_font_size(13.0, ctx.row_height);
    let position_size = nokkvi_data::utils::scale::calculate_font_size(10.0, ctx.row_height);

    let label_color = if ctx.is_center {
        theme::accent_bright()
    } else {
        scale_alpha_local(theme::fg0(), ctx.opacity)
    };
    let subtext_color = scale_alpha_local(theme::fg3(), ctx.opacity * 0.7);

    let eff_opacity = if ctx.is_center { 1.0 } else { ctx.opacity };

    // Color swatch — larger than the inline mini swatches (matches the design
    // intent of giving the gradient editor a more prominent preview chip).
    let parsed_color = crate::theme_config::parse_hex_color(hex_color).unwrap_or_else(theme::fg4);
    let swatch_size = (label_size * 2.0).clamp(20.0, 36.0);
    let swatch_fill = scale_alpha_local(parsed_color, eff_opacity);
    let swatch_border = scale_alpha_local(theme::border(), eff_opacity);

    let swatch = container(Space::new())
        .width(Length::Fixed(swatch_size))
        .height(Length::Fixed(swatch_size))
        .style(move |_: &iced::Theme| container::Style {
            background: Some(swatch_fill.into()),
            border: Border {
                color: swatch_border,
                width: 1.0,
                radius: theme::ui_radius_xs(),
            },
            ..Default::default()
        });

    // Label column (color position + parent label)
    let position_label = format!("Color {} of {}", ctx.item_index + 1, total_colors);
    let label_col = container(
        column![
            slot_list::slot_list_text(position_label, label_size, label_color)
                .font(theme::weighted_ui_font(Weight::Bold)),
            slot_list::slot_list_text(parent_label.to_string(), position_size, subtext_color),
        ]
        .spacing(2),
    )
    .height(Length::Fill)
    .clip(true)
    .align_y(Alignment::Center);

    // Value column — hex text input when editing, otherwise mono hex label.
    let value_display: Element<'a, SettingsMessage> = if is_editing {
        render_hex_editor(hex_input, value_size, 16.0)
    } else {
        slot_list::slot_list_text(hex_color.to_uppercase(), value_size, subtext_color).boxed()
    };

    let value_col = container(value_display)
        .height(Length::Fill)
        .clip(true)
        .align_y(Alignment::Center)
        .align_x(Alignment::End)
        .padding(Padding::new(0.0).right(12.0));

    let content = row![
        Space::new().width(Length::Fixed(12.0)),
        swatch,
        Space::new().width(Length::Fixed(12.0)),
        label_col,
        Space::new().width(Length::Fill),
        value_col,
    ]
    .spacing(0)
    .align_y(Alignment::Center)
    .height(Length::Fill);

    let body = with_cursor_stripe(content.boxed(), ctx.is_center);
    let with_separator = row_with_bottom_separator(body, ctx.is_center);

    button(with_separator)
        .on_press(if ctx.is_center {
            SettingsMessage::EditActivate
        } else {
            SettingsMessage::SlotListClickItem(ctx.item_index)
        })
        .style(transparent_button_style)
        .padding(0)
        .width(Length::Fill)
        .boxed()
}

// ============================================================================
// Font Sub-List Slot Rendering
// ============================================================================

/// Render a single slot in the font picker sub-list. Same flat row chrome as
/// the main slot list (cursor stripe + bottom border separator) so the font
/// modal feels like an extension of the settings panel rather than a separate
/// surface.
pub(crate) fn render_font_slot<'a>(
    ctx: &SlotRenderContext<'_>,
    row: &super::FontRow,
) -> Element<'a, SettingsMessage> {
    let label_size = nokkvi_data::utils::scale::calculate_font_size(14.0, ctx.row_height);
    let hint_size = nokkvi_data::utils::scale::calculate_font_size(10.0, ctx.row_height);

    let label_color = if ctx.is_center {
        theme::accent_bright()
    } else {
        scale_alpha_local(theme::fg0(), ctx.opacity)
    };
    let subtext_color = scale_alpha_local(theme::fg3(), ctx.opacity * 0.7);

    // Font name rendered in its own typeface for preview. The weight is
    // down-graded per-family so single-weight fonts (e.g. Departure Mono)
    // preview in their own face instead of falling back to a generic Bold.
    let name_font = match &row.preview {
        Some(family) => theme::weighted_font_for_family(family, Weight::Bold),
        None => Font {
            weight: Weight::Bold,
            ..Font::DEFAULT
        },
    };
    let name_widget =
        slot_list::slot_list_text(row.label.clone(), label_size, label_color).font(name_font);

    let hint_text = if ctx.is_center { "Enter ↵" } else { "" };
    let hint_widget = slot_list::slot_list_text(hint_text, hint_size, subtext_color);

    let subtitle_widget = slot_list::slot_list_text(row.note, hint_size, subtext_color);

    let label_col = container(column![name_widget, subtitle_widget].spacing(2))
        .width(Length::FillPortion(70))
        .height(Length::Fill)
        .clip(true)
        .align_y(Alignment::Center);

    let hint_col = container(hint_widget)
        .width(Length::FillPortion(30))
        .height(Length::Fill)
        .clip(true)
        .align_y(Alignment::Center)
        .align_x(Alignment::End)
        .padding(Padding::new(0.0).right(12.0));

    let content = row![Space::new().width(Length::Fixed(12.0)), label_col, hint_col,]
        .spacing(8)
        .align_y(Alignment::Center)
        .height(Length::Fill);

    let body = with_cursor_stripe(content.boxed(), ctx.is_center);
    let with_separator = row_with_bottom_separator(body, ctx.is_center);

    button(with_separator)
        .on_press(if ctx.is_center {
            SettingsMessage::EditActivate
        } else {
            SettingsMessage::SlotListClickItem(ctx.item_index)
        })
        .style(transparent_button_style)
        .padding(0)
        .width(Length::Fill)
        .boxed()
}

// ============================================================================
// Theme Sub-List Slot Rendering
// ============================================================================

/// Render a single row in the theme picker sub-list, painted in that theme's
/// OWN palette so the list reads as a live swatch preview (the color analog of
/// the font picker drawing each name in its own typeface). All colors come
/// pre-resolved on the [`ThemeRow`] — never loaded here.
pub(crate) fn render_theme_slot<'a>(
    ctx: &SlotRenderContext<'_>,
    row: &ThemeRow,
) -> Element<'a, SettingsMessage> {
    let label_size = nokkvi_data::utils::scale::calculate_font_size(14.0, ctx.row_height);
    let hint_size = nokkvi_data::utils::scale::calculate_font_size(10.0, ctx.row_height);

    let bg = row.preview.bg;
    let fg = row.preview.fg;
    let accent = row.preview.accent;

    // Theme name in its own foreground; the active theme gets a marker.
    let name = if row.is_active {
        format!("{} ● active", row.display_name)
    } else {
        row.display_name.clone()
    };
    let name_widget =
        slot_list::slot_list_text(name, label_size, fg).font(theme::weighted_ui_font(Weight::Bold));

    let subtitle = if row.is_builtin { "Built-in" } else { "Custom" };
    let subtitle_widget =
        slot_list::slot_list_text(subtitle.to_string(), hint_size, scale_alpha_local(fg, 0.6));

    // Accent swatch — always visible, so the accent reads independently of the
    // cursor. Thin fg-tinted border keeps it defined even when accent ≈ bg.
    let swatch = container(Space::new())
        .width(Length::Fixed(14.0))
        .height(Length::Fixed(14.0))
        .style(move |_: &iced::Theme| container::Style {
            background: Some(accent.into()),
            border: Border {
                color: scale_alpha_local(fg, 0.35),
                width: 1.0,
                radius: theme::ui_radius_xs(),
            },
            ..Default::default()
        });
    let swatch_col = container(swatch)
        .height(Length::Fill)
        .align_y(Alignment::Center);

    let hint_text = if ctx.is_center { "Enter ↵" } else { "" };
    // Muted foreground (matching the font picker), not raw accent — a raw-accent
    // hint vanishes on themes whose accent sits near the background (e.g. a
    // pale-gold light theme).
    let hint_widget = slot_list::slot_list_text(hint_text, hint_size, scale_alpha_local(fg, 0.6));

    let label_col = container(column![name_widget, subtitle_widget].spacing(2))
        .width(Length::FillPortion(70))
        .height(Length::Fill)
        .clip(true)
        .align_y(Alignment::Center);

    let hint_col = container(hint_widget)
        .width(Length::FillPortion(30))
        .height(Length::Fill)
        .clip(true)
        .align_y(Alignment::Center)
        .align_x(Alignment::End)
        .padding(Padding::new(0.0).right(12.0));

    let content = row![
        Space::new().width(Length::Fixed(12.0)),
        swatch_col,
        label_col,
        hint_col,
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .height(Length::Fill);

    // The interior is ALWAYS the theme's pure bg — no highlight FILL that would
    // muddy the swatch (the previous accent/fg tint, plus the slot list's
    // active-theme hover wash, clashed with each row's own palette). Selection
    // is an accent RING around the row — the canonical "selected color"
    // affordance in a swatch grid. The center-anchored list also pins the
    // selected row to the middle and the "Enter ↵" hint reinforces it, so the
    // ring is reinforcement, not the sole cue (the hover wash is disabled for
    // this list via `SlotListConfig::without_hover_wash`).
    let border = if ctx.is_center {
        Border {
            color: accent,
            width: 2.0,
            radius: theme::ui_radius_xs(),
        }
    } else {
        Border::default()
    };
    let body = container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .style(move |_: &iced::Theme| container::Style {
            background: Some(bg.into()),
            border,
            ..Default::default()
        });

    let with_separator = row_with_bottom_separator(body.boxed(), ctx.is_center);

    button(with_separator)
        .on_press(if ctx.is_center {
            SettingsMessage::EditActivate
        } else {
            SettingsMessage::SlotListClickItem(ctx.item_index)
        })
        .style(transparent_button_style)
        .padding(0)
        .width(Length::Fill)
        .boxed()
}

// ============================================================================
// Variable-height detail-pane renderers (persistent-sidebar layout)
// ============================================================================
//
// The detail pane on the right of the persistent sidebar uses
// variable-height rows so each row can grow to fit inline help text
// (from `SettingItem.subtitle`) and wrap pill groups without clipping.
// Headers also grow to their content. These renderers share the value
// widgets (`render_value_display`) with the legacy slot-list path but
// drop the `Length::Fill` height requirement.

/// Render a section header for the variable-height detail pane.
///
/// `count` appends ` (N)` after the label so the eye gets a size cue
/// for the section without having to scroll through it.
pub(crate) fn render_detail_header<'a>(
    label: &str,
    icon_path: &str,
    count: usize,
) -> Element<'a, SettingsMessage> {
    let font_size = 13.0;
    let icon_size = 14.0;

    let label_text = format!("{} ({})", label.to_uppercase(), count);
    let icon_owned = icon_path.to_string();

    let section_icon = embedded_svg::svg_widget(&icon_owned)
        .width(Length::Fixed(icon_size))
        .height(Length::Fixed(icon_size))
        .style(move |_, _| svg::Style {
            color: Some(theme::fg1()),
        });

    let label_widget = text(label_text)
        .size(font_size)
        .font(theme::weighted_ui_font(Weight::Bold))
        .color(theme::fg1())
        .wrapping(Wrapping::None);

    // 1 px horizontal rule that starts as `accent_bright` at the label
    // seam and dissipates linearly into the pane background by ~80% of
    // its width. Reads as a "label flag" trailing off into negative
    // space, not as a divider in its own right.
    let accent_rule = container(Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(|_: &iced::Theme| {
            let gradient = iced::gradient::Linear::new(iced::Radians(std::f32::consts::FRAC_PI_2))
                .add_stop(0.0, theme::accent_bright())
                .add_stop(0.8, theme::bg0())
                .add_stop(1.0, theme::bg0());
            container::Style {
                background: Some(gradient.into()),
                ..Default::default()
            }
        });

    let content_row = row![
        Space::new().width(Length::Fixed(4.0)),
        section_icon,
        label_widget,
        accent_rule,
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    container(content_row)
        .width(Length::Fill)
        .padding(
            Padding::new(0.0)
                .top(18.0)
                .bottom(10.0)
                .left(24.0)
                .right(28.0),
        )
        .boxed()
}

/// One settings detail row's display state, by name: `is_focused`,
/// `is_editing` and `is_capturing` are all `bool`, so positional arguments
/// could trade places and still compile.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DetailRowState<'s> {
    /// The keyboard-cursored row: drives the 2 px accent left stripe + `bg1`
    /// fill, the bold label, the "Enter ↵" affordance, and the hotkey-capture
    /// / toggle-cursor indicators. Equivalent to `ctx.is_center` in the legacy
    /// slot list.
    pub(crate) is_focused: bool,
    /// The row is the one being edited (a hex color row shows its inline
    /// editor; the Enter hint hides).
    pub(crate) is_editing: bool,
    /// The row is capturing a new hotkey.
    pub(crate) is_capturing: bool,
    /// The hex input buffer while editing, else empty.
    pub(crate) hex_input: &'s str,
    /// The row's number box while it is open.
    pub(crate) number_box: Option<&'s NumberBox>,
    /// The row's slider while the pointer holds it.
    pub(crate) held_slider: Option<&'s HeldSlider>,
    pub(crate) toggle_cursor: Option<usize>,
    pub(crate) conflict_text: Option<&'s str>,
    /// Search-match ranges to highlight in the label.
    pub(crate) match_spans: Option<&'s [(usize, usize)]>,
}

/// Render a variable-height detail row: `[label + help text below]
/// [value widget] [Default: X label]`. Pill groups inside the value
/// widget wrap; rows grow to fit.
pub(crate) fn render_detail_row<'a>(
    item: &SettingItem,
    item_index: usize,
    state: DetailRowState<'_>,
) -> Element<'a, SettingsMessage> {
    let DetailRowState {
        is_focused,
        is_editing,
        is_capturing,
        held_slider,
        toggle_cursor,
        conflict_text,
        match_spans,
        ..
    } = state;
    let label_size = 13.0;
    let help_size = 11.0;
    let value_size = 13.0;
    let hint_size = 10.0;

    let label_color = if is_focused {
        theme::accent_bright()
    } else {
        theme::fg0()
    };
    let label_weight = if is_focused {
        Weight::Bold
    } else {
        Weight::Medium
    };

    // SlotRenderContext built from this row's perspective so the shared
    // value-widget producers light up the right indicators.
    let ctx = SlotRenderContext {
        item_index,
        is_center: is_focused,
        opacity: 1.0,
        row_height: 60.0,
        is_capturing,
        conflict_text,
        toggle_cursor: if is_focused { toggle_cursor } else { None },
    };
    let style = slot_list::SlotListSlotStyle {
        text_color: label_color,
        subtext_color: theme::fg3(),
        bg_color: Color::TRANSPARENT,
        border_color: Color::TRANSPARENT,
        border_width: 0.0,
        border_radius: 0.0.into(),
        hover_text_color: theme::accent_bright(),
        forces_legible_text: false,
        glow_seed: None,
    };

    let label_text = highlighted_label(item, match_spans, label_size, label_weight, label_color);

    let label_row: Element<'a, SettingsMessage> = if let Some(icon_path) = item.label_icon {
        let icon_color = label_color;
        let inline_icon = embedded_svg::svg_widget(icon_path)
            .width(Length::Fixed(label_size))
            .height(Length::Fixed(label_size))
            .style(move |_, _| svg::Style {
                color: Some(icon_color),
            });
        row![label_text, inline_icon]
            .spacing(5)
            .align_y(Alignment::Center)
            .boxed()
    } else {
        label_text
    };

    let mut label_col = column![label_row].spacing(2);
    if let Some(help) = item.subtitle.as_ref() {
        let help = super::words::help_words(help, super::words::choices_of(&item.value));
        label_col = label_col.push(
            text(help.into_owned())
                .size(help_size)
                .color(theme::fg3())
                .font(theme::ui_font())
                .boxed(),
        );
    }

    let label_container = container(label_col)
        .width(Length::Fixed(260.0))
        .align_y(Alignment::Center);

    let show_hint = item_needs_enter_hint(item) && is_focused && !is_editing && !is_capturing;
    let shown = held_slider
        .and_then(HeldSlider::shown)
        .unwrap_or(&item.value);
    let value_widget = render_value_display(shown, value_size, &style, &ctx, state);
    let value_block: Element<'a, SettingsMessage> = if show_hint {
        row![
            value_widget,
            Space::new().width(Length::Fixed(8.0)),
            text("Enter ↵")
                .size(hint_size)
                .color(theme::fg3())
                .font(theme::ui_font()),
        ]
        .align_y(Alignment::Center)
        .boxed()
    } else {
        value_widget
    };

    let value_col = container(value_block)
        .width(Length::Fill)
        .align_x(Alignment::End)
        .align_y(Alignment::Center)
        .padding(Padding::new(0.0).left(12.0).right(12.0));

    let content_row = row![label_container, value_col]
        .spacing(0)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    // 2 px accent left stripe + bg1 fill when focused.
    let stripe_color = if is_focused {
        theme::accent_bright()
    } else {
        Color::TRANSPARENT
    };
    let row_bg = if is_focused {
        theme::bg1()
    } else {
        Color::TRANSPARENT
    };
    let stripe = container(Space::new())
        .width(Length::Fixed(2.0))
        .height(Length::Fill)
        .style(move |_: &iced::Theme| container::Style {
            background: Some(stripe_color.into()),
            ..Default::default()
        });

    let stripe_row = row![
        stripe,
        container(content_row).width(Length::Fill).padding(
            Padding::new(0.0)
                .top(14.0)
                .bottom(14.0)
                .left(22.0)
                .right(28.0)
        ),
    ]
    .align_y(Alignment::Center);

    let mut body = container(stripe_row)
        .width(Length::Fill)
        .style(move |_: &iced::Theme| container::Style {
            background: Some(row_bg.into()),
            ..Default::default()
        });
    // Tag the focused row so the measured auto-scroll can read its real
    // laid-out bounds and center it (replaces estimated pixel heights). Only
    // the focused row carries the Id, so the scroll operation matches exactly
    // one container.
    if is_focused {
        body = body.id(iced::widget::Id::new(super::DETAIL_FOCUSED_ROW_ID));
    }

    let sep = container(Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_: &iced::Theme| container::Style {
            background: Some(theme::border().into()),
            ..Default::default()
        });

    let stacked = column![body, sep].width(Length::Fill);

    // A click on a number's row only focuses it, however often: Enter's turn at
    // the box is for the keyboard, and the box takes clicks of its own.
    button(stacked)
        .on_press(if is_focused && !item.value.is_incrementable() {
            SettingsMessage::EditActivate
        } else {
            SettingsMessage::SlotListClickItem(item_index)
        })
        .style(transparent_button_style)
        .padding(0)
        .width(Length::Fill)
        .boxed()
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use iced::{
        Size,
        advanced::{
            layout::Limits,
            widget::{Tree, Widget},
        },
    };

    use super::*;

    /// Lay out a key cap around a fixed-size stand-in label against iced's
    /// null renderer and return the cap's size.
    fn key_cap_size(label_width: f32, label_height: f32) -> Size {
        let mut cap: Element<'static, (), iced::Theme, ()> = hotkey_key_cap(
            Space::new()
                .width(Length::Fixed(label_width))
                .height(Length::Fixed(label_height)),
            Color::BLACK,
        );
        let mut tree = Tree::new::<(), iced::Theme, ()>(&cap);
        tree.diff::<(), iced::Theme, ()>(&mut cap);
        Widget::<(), iced::Theme, ()>::layout(
            &mut cap,
            &mut tree,
            &(),
            &Limits::new(Size::ZERO, Size::new(1000.0, 100.0)),
        );
        tree.size
    }

    #[test]
    fn key_cap_widens_a_short_label_to_the_floor() {
        // 40 px label + 28 px horizontal padding is under the floor; the
        // 16 px label + 10 px vertical padding keeps its height.
        assert_eq!(
            key_cap_size(40.0, 16.0),
            Size::new(HOTKEY_BADGE_MIN_WIDTH, 26.0)
        );
    }

    #[test]
    fn key_cap_grows_past_the_floor_for_a_long_label() {
        assert_eq!(key_cap_size(200.0, 16.0), Size::new(228.0, 26.0));
    }

    /// Construct a bare `SettingItem` for predicate tests, with all defaults
    /// (`needs_enter_hint = false`, `is_theme_key = false`, `on_activate = None`,
    /// no subtitle, no icon). Callers tweak whichever fields the test asserts
    /// against.
    fn bare_item(key: &'static str, value: SettingValue) -> SettingItem {
        let default = value.clone();
        SettingItem {
            key: Cow::Borrowed(key),
            label: key.to_string(),
            category: "Test",
            value,
            default,
            label_icon: None,
            subtitle: None,
            is_theme_key: false,
            needs_enter_hint: false,
            on_activate: None,
            applies_on_release: false,
        }
    }

    #[test]
    fn enter_hint_unconditional_for_hotkey_hexcolor_colorarray() {
        let hotkey = bare_item("k.hotkey", SettingValue::Hotkey("Ctrl+P".to_string()));
        let hex = bare_item("k.hex", SettingValue::HexColor("#abcdef".to_string()));
        let arr = bare_item(
            "k.arr",
            SettingValue::ColorArray(vec!["#000000".to_string()]),
        );
        assert!(item_needs_enter_hint(&hotkey));
        assert!(item_needs_enter_hint(&hex));
        assert!(item_needs_enter_hint(&arr));
    }

    #[test]
    fn enter_hint_off_by_default_for_plain_text_and_scalars() {
        let bool_item = bare_item("k.bool", SettingValue::Bool(true));
        let text_item = bare_item("k.text", SettingValue::Text("hi".to_string()));
        let float_item = bare_item(
            "k.float",
            SettingValue::Float {
                val: 0.0,
                min: 0.0,
                max: 1.0,
                step: 0.1,
                unit: "",
            },
        );
        assert!(!item_needs_enter_hint(&bool_item));
        assert!(!item_needs_enter_hint(&text_item));
        assert!(!item_needs_enter_hint(&float_item));
    }

    /// Regression guard for tier-0 defect #0.3 — a `Text` row marked with
    /// `needs_enter_hint = true` (via `SettingsEntry::with_enter_hint`) must
    /// trigger the affordance regardless of its key. Replaces the previous
    /// `matches!(key, "theme.font.family" | ...)` string match which silently
    /// dropped `font_family` and `general.default_playlist_name`.
    #[test]
    fn enter_hint_opts_in_via_needs_enter_hint_flag() {
        let mut text_item = bare_item("font_family", SettingValue::Text("Sans".to_string()));
        assert!(
            !item_needs_enter_hint(&text_item),
            "default Text item must not show hint"
        );
        text_item.needs_enter_hint = true;
        assert!(
            item_needs_enter_hint(&text_item),
            "Text item opted in via flag must show hint"
        );
    }
}
