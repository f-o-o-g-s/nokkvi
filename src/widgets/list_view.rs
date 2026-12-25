//! Renderer for the queue's list layouts (List and Albums): the rows
//! [`ListViewport`] has on screen, clipped at a partial first and last row,
//! with the playing album's header held at the top. The slots' counterpart is
//! `slot_list::slot_list_view_with_drag`, whose hover, press and drag chrome
//! these rows share.

use iced::{
    Alignment, Element, Length, Widget as _,
    mouse::ScrollDelta,
    widget::{Space, Stack, container, mouse_area, row, stack},
};
use nokkvi_data::types::player_settings::{ListRowHeight, ListSpacing, QueueLayout};

use super::{
    HoveredSlot, SlotListPageMessage, SlotListView,
    drag_column::{DragColumn, DragEvent, HELD_SLOT},
    list_layout::{ListGroup, ListMetrics, ListRow, ListViewport},
    slot_list::{
        RowChrome, SlotHoverCallback, SlotListConfig, SlotListRowContext, SlotRows,
        drop_indicator_line, interactive_slot, slot_list_text,
    },
};
use crate::theme;

/// How far one notch of a mouse wheel scrolls, in pixels: the slots move one
/// row a notch, and a list of small rows wants a few.
const WHEEL_LINE_PIXELS: f32 = 90.0;

/// Row heights at the user's Row Density, List Row Height and List Spacing, in
/// a window drawn at `scale` screen pixels to one of its own. Each is a whole
/// number of screen pixels, so rows of a kind are all drawn the same height.
/// One Line changes the rows alone: headers, disc lines and letters stay. The
/// spacing adds the same few pixels at every density, and never to the letters:
/// a row under a header is one line and gains what those do, the header gains
/// what a row of two lines does, and nothing where there is none.
pub(crate) fn list_metrics(
    scale: f32,
    row_height: ListRowHeight,
    spacing: ListSpacing,
) -> ListMetrics {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let whole = |height: f32| (height * scale).round() / scale;
    let row = theme::slot_row_height();
    let one_line = row_height == ListRowHeight::OneLine;
    let one_more = f32::from(spacing.one_line_pixels());
    let header = (row * 0.9).clamp(56.0, 84.0);
    let (song, grouped_song, header) = if one_line {
        let song = f32::from(theme::slot_row_height_variant().one_line_pixels()) + one_more;
        (song, song, header)
    } else {
        let more = f32::from(spacing.two_line_pixels());
        let grouped_song = (row * 0.6).clamp(34.0, 56.0) + one_more;
        (row + more, grouped_song, header + more)
    };
    ListMetrics {
        song: whole(song),
        grouped_song: whole(grouped_song),
        header: whole(header),
        disc: whole(26.0),
        pixel: 1.0 / scale,
        letters: whole(row),
        one_line,
    }
}

/// Whether a layout puts albums under headers; `None` for the slots.
pub(crate) fn groups_albums(layout: QueueLayout) -> Option<bool> {
    match layout {
        QueueLayout::Slots => None,
        QueueLayout::List => Some(false),
        QueueLayout::Albums => Some(true),
    }
}

/// Pixels a wheel or touchpad movement scrolls the list, down positive.
fn wheel_pixels(delta: ScrollDelta) -> f32 {
    match delta {
        ScrollDelta::Lines { y, .. } => -y * WHEEL_LINE_PIXELS,
        ScrollDelta::Pixels { y, .. } => -y,
    }
}

/// Draws an album's header over the group it leads.
pub(crate) type HeaderBuilder<'b, 'a, Message> =
    dyn Fn(usize, &ListGroup, RowChrome) -> Element<'a, Message> + 'b;

/// The rows on screen as a drag-reorderable list.
#[expect(
    clippy::too_many_arguments,
    reason = "mirrors slot_list_view_with_drag, its counterpart for the slots"
)]
pub(crate) fn list_view_with_drag<'a, T, Message: Clone + 'a>(
    sl: &SlotListView,
    view: &ListViewport,
    items: &(impl SlotRows<T> + ?Sized),
    config: &SlotListConfig,
    on_list: impl Fn(SlotListPageMessage) -> Message + Clone + 'a,
    on_drag_event: impl Fn(DragEvent) -> Message + 'a,
    on_hover: SlotHoverCallback<'a, Message>,
    drop_indicator_slot: Option<usize>,
    header: &HeaderBuilder<'_, 'a, Message>,
    mut render_item: impl FnMut(&T, SlotListRowContext) -> Element<'a, Message>,
) -> Element<'a, Message> {
    let layout = view.layout();
    let metrics = layout.metrics();
    let total_items = items.row_count();
    let visible = view.visible_rows();
    let sticky = view.sticky_header();

    let mut children = Vec::with_capacity(visible.len() + 1);
    for (slot_index, row_index) in visible.clone().enumerate() {
        let height = layout.row_height(row_index);
        let chrome = RowChrome::new(config, height);
        let item_index = layout.item_at_row(row_index);
        let (content, flash) = match layout.rows()[row_index] {
            // Behind the copy held at the top, which stands in for it.
            ListRow::Header(group) if sticky.is_some_and(|held| held.group == group) => {
                children.push(Space::new().height(Length::Fixed(height)).boxed());
                continue;
            }
            ListRow::Header(group) => (header(group, &layout.groups()[group], chrome), None),
            ListRow::Disc { disc, .. } => (disc_line(disc), None),
            ListRow::Song(_) => {
                // The layout is synced after every update, so it only names
                // rows there are; a frame that beat the sync draws a gap.
                let Some(item) = items.row(item_index) else {
                    children.push(Space::new().height(Length::Fixed(height)).boxed());
                    continue;
                };
                let mut ctx = chrome.context(sl, config, item_index, |sl| {
                    sl.viewport_offset == item_index
                });
                ctx.group = layout.group_of(item_index);
                // Smaller rows, the same type: the list reads as one.
                ctx.metrics = RowChrome::new(config, metrics.letters).metrics;
                let flash = ctx.is_center.then_some(sl.flash_center_at).flatten();
                (render_item(item, ctx), flash)
            }
        };
        let hovered = HoveredSlot::Item {
            slot_index,
            item_index,
            items_len: total_items,
        };
        let wash = matches!(layout.rows()[row_index], ListRow::Song(_));
        children.push(interactive_slot(
            content,
            chrome,
            flash,
            wash && config.hover_wash,
            Some((&on_hover, hovered)),
        ));
    }

    // The room under a short list takes a drop too: at the end.
    let left_over = view.height() - view.row_y(visible.end);
    if left_over > 0.0 {
        let chrome = RowChrome::new(config, left_over);
        let hovered = HoveredSlot::Empty {
            slot_index: visible.len(),
            items_len: total_items,
        };
        children.push(interactive_slot(
            Space::new()
                .width(Length::Fill)
                .height(Length::Fill)
                .boxed(),
            chrome,
            None,
            false,
            Some((&on_hover, hovered)),
        ));
    }

    // Always held, if only as nothing: the rows keep their places after it.
    let (held, held_y): (Element<'a, Message>, f32) = match sticky {
        Some(sticky) => {
            let chrome = RowChrome::new(config, metrics.header);
            let head = header(sticky.group, &layout.groups()[sticky.group], chrome);
            // Opaque behind a rounded card's corners and inset, and a pixel
            // past it: the half of a row's dividing line the row below brings,
            // which here is scrolled under. Cards have a gap there, and no line.
            let chrome = RowChrome {
                height: metrics.header + metrics.pixel * (1.0 / metrics.pixel).round().max(1.0),
                ..chrome
            };
            let ground = if chrome.card_padding == iced::Padding::ZERO {
                theme::border()
            } else {
                theme::bg0_hard()
            };
            let head = container(container(head).height(Length::Fixed(metrics.header)))
                .width(Length::Fill)
                .height(Length::Fixed(chrome.height))
                .style(move |_| container::Style {
                    background: Some(ground.into()),
                    ..Default::default()
                })
                .boxed();
            // A song dropped here, from the list or from another pane, lands
            // above the album, as on its header in its own place.
            let hovered = HoveredSlot::Held {
                slot_index: HELD_SLOT,
                item_index: layout.groups()[sticky.group].items.start,
                items_len: total_items,
            };
            let head = interactive_slot(head, chrome, None, false, Some((&on_hover, hovered)));
            (head, sticky.y)
        }
        None => (Space::new().boxed(), 0.0),
    };
    let rows = DragColumn::from_vec(children)
        .width(Length::Fill)
        .height(Length::Fill)
        .on_drag(on_drag_event)
        .scrolled(view.row_y(visible.start))
        .held(held, held_y);

    // Always a stack: a root that changed would drop the column's drag
    // (`slot_list_view_with_drag`).
    let mut content: Stack<Element<'a, Message>> = stack![rows.boxed()];
    if let Some(slot) = drop_indicator_slot {
        let y = if slot == HELD_SLOT {
            held_y
        } else {
            view.row_y((visible.start + slot).min(layout.rows().len()))
        };
        let y = y.clamp(0.0, (view.height() - 2.0).max(0.0));
        content = content.push(drop_indicator_line(y));
    }
    let inner = container(content.boxed())
        .width(Length::Fill)
        .height(Length::Fill)
        .boxed();

    let on_seek = on_list.clone();
    let indicated = super::scroll_indicator::wrap_with_scroll_indicator(
        inner,
        sl,
        total_items,
        metrics.song,
        move |fraction| on_seek(SlotListPageMessage::ScrollListTo(fraction)),
    );
    mouse_area(indicated)
        .on_scroll(move |delta| on_list(SlotListPageMessage::ScrollListBy(wheel_pixels(delta))))
        .boxed()
}

/// The line that opens a disc of an album.
fn disc_line<'a, Message: 'a>(disc: u32) -> Element<'a, Message> {
    let rule = container(Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(|_| container::Style {
            background: Some(theme::border().into()),
            ..Default::default()
        });
    container(
        row![
            slot_list_text(format!("Disc {disc}"), 11.0, theme::fg4()),
            rule
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding([0.0, 12.0])
    .align_y(Alignment::Center)
    .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One Line's songs are one height, under a header or not, and follow Row
    /// Density; the header, the disc line and the letters are Two Lines' own.
    #[test]
    fn one_line_changes_the_songs_alone() {
        use nokkvi_data::types::player_settings::SlotRowHeight;
        let _sizes = theme::THEME_MODE_LOCK.lock();
        let prior = theme::slot_row_height_variant();
        for (density, song) in [
            (SlotRowHeight::Compact, 28.0),
            (SlotRowHeight::Default, 40.0),
            (SlotRowHeight::Comfortable, 50.0),
            (SlotRowHeight::Spacious, 56.0),
        ] {
            theme::set_slot_row_height(density);
            for scale in [0.8, 1.0, 1.25, 1.5, 2.0] {
                let two = list_metrics(scale, ListRowHeight::TwoLines, ListSpacing::Tight);
                let one = list_metrics(scale, ListRowHeight::OneLine, ListSpacing::Tight);
                assert!(
                    (one.song - song).abs() * scale <= 0.501,
                    "{density:?} {scale}"
                );
                let pixels = one.song * scale;
                assert!((pixels - pixels.round()).abs() < 1e-3, "whole pixels");
                assert_eq!(
                    one,
                    ListMetrics {
                        song: one.song,
                        grouped_song: one.song,
                        one_line: true,
                        ..two
                    }
                );
                assert_eq!(two.letters, two.song, "Two Lines draws as it always did");
            }
        }
        theme::set_slot_row_height(prior);
    }

    /// The spacing's steps, the same at every density: rows, rows under a
    /// header and the header gain their own, the letters nothing.
    #[test]
    fn the_spacing_adds_air_and_never_letters() {
        use nokkvi_data::types::player_settings::SlotRowHeight;
        let _sizes = theme::THEME_MODE_LOCK.lock();
        let prior = theme::slot_row_height_variant();
        for density in [
            SlotRowHeight::Compact,
            SlotRowHeight::Default,
            SlotRowHeight::Comfortable,
            SlotRowHeight::Spacious,
        ] {
            theme::set_slot_row_height(density);
            for (height, steps) in [
                (ListRowHeight::OneLine, [(6.0, 6.0, 0.0), (12.0, 12.0, 0.0)]),
                (
                    ListRowHeight::TwoLines,
                    [(10.0, 6.0, 10.0), (20.0, 12.0, 20.0)],
                ),
            ] {
                let tight = list_metrics(1.0, height, ListSpacing::Tight);
                let larger = [ListSpacing::Medium, ListSpacing::Roomy];
                for (spacing, (song, grouped_song, header)) in larger.into_iter().zip(steps) {
                    assert_eq!(
                        list_metrics(1.0, height, spacing),
                        ListMetrics {
                            song: tight.song + song,
                            grouped_song: tight.grouped_song + grouped_song,
                            header: tight.header + header,
                            ..tight
                        },
                        "{density:?} {height:?} {spacing:?}"
                    );
                }
            }
        }
        theme::set_slot_row_height(prior);
    }

    #[test]
    fn the_wheel_scrolls_down_when_turned_down_and_a_touchpad_moves_exactly() {
        assert_eq!(
            wheel_pixels(ScrollDelta::Lines { x: 0.0, y: -1.0 }),
            WHEEL_LINE_PIXELS
        );
        assert_eq!(wheel_pixels(ScrollDelta::Pixels { x: 0.0, y: 7.5 }), -7.5);
    }
}
