//! Reusable UI widgets — player bar, visualizer, slot list, nav bar, 3D-styled controls
//!
//! Includes the slot list slot system (9-slot visible window with dynamic scaling),
//! GPU-accelerated visualizer (wgpu + RustFFT), responsive player/nav bars with
//! breakpoint culling, and 3D Gruvbox-styled buttons/sliders.

// Components
pub(crate) mod artwork_split_handle;
pub(crate) mod badge_pip;
pub(crate) mod base_slot_list_layout;
pub(crate) mod boat;
pub(crate) mod chart;
pub(crate) mod cover_card;
pub(crate) mod cover_edge_fill;
pub(crate) mod cover_frost;
pub(crate) mod day_squares;
pub(crate) mod drag_column;
pub(crate) mod drag_strip;
pub(crate) mod dropdown;
pub(crate) mod eq_autoeq;
pub(crate) mod eq_curve;
pub(crate) mod eq_parametric;
pub(crate) mod eq_slider;
pub(crate) mod fit_row;
pub(crate) mod format_info;
pub(crate) mod harbour_light;
pub(crate) mod harbour_runes;
pub(crate) mod harbour_sea;
pub(crate) mod hover_overlay;
pub(crate) mod hug_label;
pub(crate) mod library_filter_trigger;
pub(crate) mod link_text;
pub(crate) mod lyrics_viewport;
pub(crate) mod marquee_text;
pub(crate) mod menu_chrome;
pub(crate) mod menu_constants;
pub(crate) mod menu_dismiss;
pub(crate) mod metadata_pill;
pub(crate) mod milkdrop_picker;
pub(crate) mod modal_button;
pub(crate) mod month_grid;
pub(crate) mod month_menu;
pub(crate) mod nav_bar;
pub(crate) mod nav_pane;
pub(crate) mod nav_tab;
pub(crate) mod overflow_pin;
pub(crate) mod pane_lines;
pub(crate) mod picker_modal;
pub(crate) mod pill_segmented_button;
pub(crate) mod player_bar;
pub(crate) mod player_modes_menu;
pub(crate) mod pointer_gate;
pub(crate) mod press_first;
pub(crate) mod press_shield;
pub(crate) mod rating_stars;
pub(crate) mod scaled;
pub(crate) mod scroll_indicator;
pub(crate) mod scroll_into_view;
pub(crate) mod search_bar;
pub(crate) mod settings_slider;
pub(crate) mod side_nav_bar;
pub(crate) mod similar_artists_modal;
pub(crate) mod sizes;
pub(crate) mod slider_drag;
pub(crate) mod slot_list;
pub(crate) mod slot_list_page;
pub(crate) mod tail_row;
pub(crate) mod tall_target;
pub(crate) mod text_field;
pub(crate) mod text_measure;
pub(crate) mod theater_corner;
pub(crate) mod theater_light;
pub(crate) mod track_info_strip;
pub(crate) mod visualizer;

// UI widgets (from old ui/)
pub(crate) mod about_modal;
pub(crate) mod account_picker;
pub(crate) mod app_logo;
pub(crate) mod checkbox_dropdown;
pub(crate) mod checkbox_glyph;
pub(crate) mod context_menu;
pub(crate) mod default_playlist_picker;
pub(crate) mod eq_modal;
pub(crate) mod hamburger_menu;
pub(crate) mod info_modal;
pub(crate) mod list_layout;
pub(crate) mod list_view;
pub(crate) mod progress_bar;
pub(crate) mod slot_list_view;
pub(crate) mod text_input_dialog;
pub(crate) mod trawl_modal;
pub(crate) mod view_header;
pub(crate) mod volume_slider;

// Re-export commonly used items
pub(crate) use eq_modal::{EqModalMessage, EqModalViewData, PresetChoice, eq_modal_overlay};
use iced::Widget as _;
pub(crate) use nav_bar::{NavBarMessage, NavBarViewData, NavView, nav_bar};
pub(crate) use player_bar::{PlayerBarMessage, PlayerBarStrip, PlayerBarViewData, player_bar};
pub(crate) use side_nav_bar::{SideNavBarData, side_nav_bar};
pub(crate) use slot_list_page::{SlotListPageAction, SlotListPageMessage, SlotListPageState};
pub(crate) use slot_list_view::{HoveredSlot, SlotListView};
pub(crate) use volume_slider::{SliderVariant, volume_slider};

/// Focus the text input `id` with its caret at the end of its text.
///
/// iced 0.15's `operation::focus` only focuses: the caret stays where the
/// input's state has it, and an input the view rebuilt with text in it (after
/// a view switch, on a fresh login screen) has it at the front, so `/` and
/// then typing landed before the query. iced 0.13's focus moved the caret to
/// the end. Every text-input focus goes through here or
/// [`focus_adjacent_text_input`] (`text_inputs_take_focus_with_the_caret_at_the_end`
/// scans for strays).
pub(crate) fn focus_text_input<M: Send + 'static>(id: &'static str) -> iced::Task<M> {
    iced::widget::operation::focus(id)
        .chain(iced::widget::operation::text_input::move_cursor_to_end(id))
}

/// Tab (`forward`) or Shift+Tab to the next or previous focusable widget, with
/// the caret at the end of its text (see [`focus_text_input`]). The landing
/// input is found after the move, so it needs an id to get its caret moved.
pub(crate) fn focus_adjacent_text_input<M: Send + 'static>(forward: bool) -> iced::Task<M> {
    let step = if forward {
        iced::widget::operation::focus_next()
    } else {
        iced::widget::operation::focus_previous()
    };
    step.chain(
        iced::advanced::widget::operate(
            iced::advanced::widget::operation::focusable::find_focused(),
        )
        .then(iced::widget::operation::text_input::move_cursor_to_end),
    )
}

/// Focus the text input `id` with its caret at the end: [`focus_text_input`]
/// for an id built at runtime (the EQ band table's per-row fields).
pub(crate) fn focus_text_input_id<M: Send + 'static>(id: iced::widget::Id) -> iced::Task<M> {
    iced::widget::operation::focus(id.clone())
        .chain(iced::widget::operation::text_input::move_cursor_to_end(id))
}

/// The id of the widget that has keyboard focus, `None` when nothing with an
/// id has it. Unlike iced's `find_focused`, it always answers, so a caller
/// can act on "nothing focused" too (Tab into the EQ band table).
pub(crate) fn focused_widget_id() -> iced::Task<Option<iced::widget::Id>> {
    use iced::advanced::widget::{
        Id, Operation,
        operation::{Focusable, Outcome},
    };

    struct FocusedId(Option<Id>);

    impl Operation<Option<Id>> for FocusedId {
        fn focusable(
            &mut self,
            id: Option<&Id>,
            _bounds: iced::Rectangle,
            state: &mut dyn Focusable,
        ) {
            if state.is_focused() {
                self.0 = id.cloned();
            }
        }

        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Option<Id>>)) {
            operate(self);
        }

        fn finish(&self) -> Outcome<Option<Id>> {
            Outcome::Some(self.0.clone())
        }
    }

    iced::advanced::widget::operate(FocusedId(None))
}

/// Format an integer with comma thousands separators ("13627" → "13,627").
///
/// Used by the library selector popover for the dim right-column song
/// count. Manual implementation (vs `num-format` crate) keeps zero new
/// dependencies and locks the format to en-US grouping; locales aren't a
/// concern for nokkvi today.
pub(crate) fn format_count_with_commas(n: u32) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(*b as char);
    }
    out
}

/// A long log's count, with separators: "24,680 plays", "1 play".
pub(crate) fn count_with_commas(n: usize, noun: nokkvi_data::utils::noun::Noun) -> String {
    let figures = format_count_with_commas(u32::try_from(n).unwrap_or(u32::MAX));
    format!("{figures} {}", noun.word(n))
}

/// Build the centered empty-state message element that occupies the slot-list
/// slot area. Shared by the plain and hover-capable empty-state helpers.
pub(crate) fn base_slot_list_empty_content<'a, M: 'a>(
    message: impl iced::widget::text::IntoFragment<'a>,
) -> iced::Element<'a, M> {
    use iced::{
        Alignment, Length,
        widget::{container, text},
    };

    use crate::theme;

    container(
        text(message)
            .size(16)
            .font(theme::ui_font())
            .color(theme::fg2()),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .align_x(Alignment::Center)
    .align_y(Alignment::Center)
    .style(theme::container_bg0_hard)
    .boxed()
}

/// Empty state that routes through base_slot_list_layout to preserve widget tree
/// structure (and thus text_input focus) when transitioning between results/no-results.
/// Use this instead of empty_state_message for views that use base_slot_list_layout.
pub(crate) fn base_slot_list_empty_state<'a, M: 'a>(
    header: iced::Element<'a, M>,
    message: impl iced::widget::text::IntoFragment<'a>,
    layout_config: &crate::widgets::base_slot_list_layout::BaseSlotListLayoutConfig,
) -> iced::Element<'a, M> {
    use crate::widgets::base_slot_list_layout::{
        base_slot_list_empty_artwork, base_slot_list_layout,
    };

    // Build an empty-state content element that occupies the slot list slot
    let empty_content = base_slot_list_empty_content(message);

    // Use a placeholder artwork element to maintain the same root widget type
    // (Row when artwork is visible, Column when not) as the normal results path.
    // Passing None here would switch from Row→Column, destroying text_input focus.
    let artwork = base_slot_list_empty_artwork(layout_config);
    base_slot_list_layout(layout_config, header, empty_content, artwork)
}

/// Empty state whose message area is also a cross-pane-drag drop target.
///
/// Identical to [`base_slot_list_empty_state`] but wraps the centered message in
/// a `mouse_area` that republishes `on_enter` / `on_exit` (and `on_enter` again
/// on every `on_move`). A list that renders no per-row slot widgets — e.g. a
/// freshly-created, still-empty playlist editor — otherwise has nothing to
/// populate `hovered_slot`, so a cross-pane drop silently cancels. With this the
/// empty pane resolves a `HoveredSlot::Empty` drop target like a populated list's
/// trailing empty slots do. Requires `M: Clone` because the hover messages are
/// re-emitted across events.
pub(crate) fn base_slot_list_empty_state_with_hover<'a, M: Clone + 'a>(
    header: iced::Element<'a, M>,
    message: &'a str,
    layout_config: &crate::widgets::base_slot_list_layout::BaseSlotListLayoutConfig,
    on_enter: M,
    on_exit: M,
) -> iced::Element<'a, M> {
    use iced::widget::mouse_area;

    use crate::widgets::base_slot_list_layout::{
        base_slot_list_empty_artwork, base_slot_list_layout,
    };

    let move_msg = on_enter.clone();
    let empty_content = mouse_area(base_slot_list_empty_content(message))
        .on_enter(on_enter)
        .on_exit(on_exit)
        .on_move(move |_pt| move_msg.clone())
        .boxed();

    let artwork = base_slot_list_empty_artwork(layout_config);
    base_slot_list_layout(layout_config, header, empty_content, artwork)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_count_with_commas_small_numbers() {
        assert_eq!(format_count_with_commas(0), "0");
        assert_eq!(format_count_with_commas(47), "47");
        assert_eq!(format_count_with_commas(999), "999");
    }

    #[test]
    fn format_count_with_commas_inserts_thousands_separator() {
        assert_eq!(format_count_with_commas(1_000), "1,000");
        assert_eq!(format_count_with_commas(13_627), "13,627");
        assert_eq!(format_count_with_commas(8_221), "8,221");
    }

    #[test]
    fn format_count_with_commas_handles_millions() {
        assert_eq!(format_count_with_commas(1_234_567), "1,234,567");
        assert_eq!(format_count_with_commas(u32::MAX), "4,294,967,295");
    }
}
