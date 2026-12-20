use iced::{
    Alignment, Element, Length, Widget as _,
    font::Weight,
    widget::{container, mouse_area, stack, text_input},
};

use crate::{theme, widgets::text_field::text_field};

/// Default text-input style used by the view-header search bar (flat
/// redesign). Flat mode: 1 px `theme::border()` outline, `theme::bg0_soft()`
/// fill. Rounded mode: pill outline (`theme::ui_radius_pill()`) with
/// `theme::bg0()` fill so the input reads as an inset capsule against the
/// view header's pill chrome.
///
/// Kept inside `search_bar.rs` so the flat-redesign defaults stay
/// co-located with the call site; callers wanting a different look pass
/// `Some(style_fn)` via the `style` parameter.
pub(crate) fn flat_search_input_style(
    _theme: &iced::Theme,
    status: text_input::Status,
) -> text_input::Style {
    let bg = if theme::is_rounded_mode() {
        theme::bg0()
    } else {
        theme::bg0_soft()
    };
    text_input::Style {
        background: bg.into(),
        border: iced::Border {
            color: if matches!(status, text_input::Status::Focused { .. }) {
                theme::accent_bright()
            } else {
                theme::border()
            },
            width: 1.0,
            radius: theme::ui_radius_pill(),
        },
        placeholder: theme::fg4(),
        value: theme::fg0(),
        selection: theme::selection_color(),
    }
}

/// A reusable search bar widget that visually integrates a magnifying glass icon
/// on the left and a conditional clear button on the right inside the input bounds,
/// preserving native focus borders and styles.
pub(crate) fn search_bar<'a, Message: Clone + 'a>(
    query: &'a str,
    placeholder: &'a str,
    input_id: &'static str,
    on_change: impl Fn(String) -> Message + 'a,
    style: Option<
        fn(&iced::Theme, iced::widget::text_input::Status) -> iced::widget::text_input::Style,
    >,
) -> Element<'a, Message> {
    // Generate the "clear" message proactively since the closure will be moved
    let clear_msg = on_change(String::new());

    // We manually increase L and R padding to give the overlay icons breathing room.
    // Standard padding is 8px. 32px leaves 24px for the icon + spacing.
    let input = text_field(
        placeholder,
        query,
        theme::weighted_ui_font(Weight::Medium),
        |input| {
            input
                .id(input_id)
                .on_input(on_change)
                .width(Length::Fill)
                .padding(iced::Padding {
                    top: 8.0,
                    right: 32.0,
                    bottom: 8.0,
                    left: 32.0,
                })
                .size(12.0)
                .style(style.unwrap_or(flat_search_input_style))
        },
    );

    // Left magnifying glass icon
    let search_icon = crate::embedded_svg::svg_widget("assets/icons/search.svg")
        .width(Length::Fixed(16.0))
        .height(Length::Fixed(16.0))
        .style(|_, _| iced::widget::svg::Style {
            color: Some(theme::fg4()),
        });

    let search_icon_container = container(search_icon)
        .height(Length::Fill)
        .padding([0, 8]) // 8px from left edge
        .align_y(Alignment::Center)
        .align_x(Alignment::Start);

    // If query is present, show clear button, else just search icon
    if query.is_empty() {
        container(stack![
            input,
            container(search_icon_container)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Start)
        ])
        .width(Length::Fill)
        .boxed()
    } else {
        // Right clear icon button
        let clear_icon = crate::embedded_svg::svg_widget("assets/icons/x.svg")
            .width(Length::Fixed(16.0))
            .height(Length::Fixed(16.0))
            .style(|_, _| iced::widget::svg::Style {
                color: Some(theme::fg4()),
            });

        // The interactive button area
        let clear_button = mouse_area(clear_icon)
            .on_press(clear_msg)
            .interaction(iced::mouse::Interaction::Pointer);

        let clear_container = container(clear_button)
            .height(Length::Fill)
            .padding([0, 8]) // 8px from right edge
            .align_y(Alignment::Center)
            .align_x(Alignment::End);

        container(stack![
            input,
            container(search_icon_container)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Start),
            container(clear_container)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::End)
        ])
        .width(Length::Fill)
        .boxed()
    }
}

/// Room [`compact_search_bar`] keeps on each side of its text: the magnifier
/// on the left, the clear button on the right. A field with no room for text
/// is still twice this wide (its box under the pointer).
pub(crate) const COMPACT_SEARCH_INSET: f32 = 24.0;

/// The Compact toolbar's search field: one line, the strip's text size, and
/// no box of its own while it rests empty, so the strip reads as before (a
/// magnifier and open space). The box shows once the field is hovered or
/// focused, and stays while it holds a query, which marks the list as
/// filtered. It is mounted the whole time, so `/` and a click focus it with
/// nothing to reveal first.
///
/// `outlined_on_hover` is false on the line the toolbar shares with the tabs:
/// there the resting field is a magnifier in a button's cell, narrower than
/// the least box the field draws (its two insets), and the box a pointer drew
/// ran over the divider into the count.
pub(crate) fn compact_search_bar<'a, Message: Clone + 'a>(
    query: &'a str,
    input_id: &'static str,
    on_change: impl Fn(String) -> Message + 'a,
    icon: f32,
    outlined_on_hover: bool,
) -> Element<'a, Message> {
    let clear_msg = on_change(String::new());
    let filtering = !query.is_empty();

    let input = text_field("Search", query, theme::ui_font(), |input| {
        input
            .id(input_id)
            .on_input(on_change)
            .width(Length::Fill)
            .padding(iced::Padding {
                top: 3.0,
                right: COMPACT_SEARCH_INSET,
                bottom: 3.0,
                left: COMPACT_SEARCH_INSET,
            })
            .size(11.0)
            .style(move |_theme, status| {
                compact_search_input_style(status, filtering, outlined_on_hover)
            })
    });

    let glyph = |path: &'static str| {
        crate::embedded_svg::svg_widget(path)
            .width(Length::Fixed(icon))
            .height(Length::Fixed(icon))
            .style(|_, _| iced::widget::svg::Style {
                color: Some(theme::fg3()),
            })
    };
    let search_icon = container(glyph("assets/icons/search.svg"))
        .width(Length::Fill)
        .height(Length::Fill)
        .padding([0, 6])
        .align_y(Alignment::Center)
        .align_x(Alignment::Start);

    if filtering {
        let clear = container(
            mouse_area(glyph("assets/icons/x.svg"))
                .on_press(clear_msg)
                .interaction(iced::mouse::Interaction::Pointer),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding([0, 6])
        .align_y(Alignment::Center)
        .align_x(Alignment::End);
        container(stack![input, search_icon, clear])
            .width(Length::Fill)
            .boxed()
    } else {
        container(stack![input, search_icon])
            .width(Length::Fill)
            .boxed()
    }
}

/// [`compact_search_bar`]'s input: boxed while focused or `filtering`, a faint
/// outline under the pointer (`outlined_on_hover`), and nothing but the
/// caller's magnifier at rest.
fn compact_search_input_style(
    status: text_input::Status,
    filtering: bool,
    outlined_on_hover: bool,
) -> text_input::Style {
    let focused = matches!(status, text_input::Status::Focused { .. });
    let hovered = outlined_on_hover && matches!(status, text_input::Status::Hovered);
    let boxed = focused || filtering;
    let fill = if theme::is_rounded_mode() {
        theme::bg0()
    } else {
        theme::bg0_soft()
    };
    let outline = if focused {
        theme::accent_bright()
    } else if boxed || hovered {
        iced::Color {
            a: 0.45,
            ..theme::fg4()
        }
    } else {
        iced::Color::TRANSPARENT
    };
    text_input::Style {
        background: if boxed {
            fill.into()
        } else {
            iced::Color::TRANSPARENT.into()
        },
        border: iced::Border {
            color: outline,
            width: 1.0,
            radius: theme::ui_radius_pill(),
        },
        // The word only shows where the field has made itself known.
        placeholder: if focused || hovered {
            theme::fg4()
        } else {
            iced::Color::TRANSPARENT
        },
        value: theme::fg0(),
        selection: theme::selection_color(),
    }
}

#[cfg(test)]
mod tests {
    use iced::widget::text_input::Status;

    use super::compact_search_input_style;

    /// On the line the resting field is a magnifier in a button's cell,
    /// narrower than the least box it draws: a pointer over it drew that box
    /// across the divider into the count. There it outlines only in use.
    #[test]
    fn the_lines_resting_search_draws_no_box_under_the_pointer() {
        let outline = |outlined_on_hover, status, filtering| {
            compact_search_input_style(status, filtering, outlined_on_hover)
                .border
                .color
                .a
        };
        assert!(outline(true, Status::Hovered, false) > 0.0);
        assert!(outline(false, Status::Hovered, false).abs() < f32::EPSILON);
        // In use it is boxed either way.
        let focused = Status::Focused { is_hovered: true };
        assert!(outline(false, focused, false) > 0.0);
        assert!(outline(false, Status::Hovered, true) > 0.0);
    }
}
