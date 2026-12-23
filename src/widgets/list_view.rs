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
use nokkvi_data::types::player_settings::QueueLayout;

use super::{
    HoveredSlot, SlotListPageMessage, SlotListView,
    drag_column::{DragColumn, DragEvent},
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

/// Row heights at the user's Row Height setting, in a window drawn at `scale`
/// screen pixels to one of its own. Each is a whole number of screen pixels, so
/// rows of a kind are all drawn the same height.
pub(crate) fn list_metrics(scale: f32) -> ListMetrics {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let whole = |height: f32| (height * scale).round() / scale;
    let song = theme::slot_row_height();
    ListMetrics {
        song: whole(song),
        grouped_song: whole((song * 0.6).clamp(34.0, 56.0)),
        header: whole((song * 0.9).clamp(56.0, 84.0)),
        disc: whole(26.0),
        pixel: 1.0 / scale,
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
                ctx.metrics = RowChrome::new(config, metrics.song).metrics;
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
    let (held, held_y, drop_slot): (Element<'a, Message>, f32, usize) = match sticky {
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
            // ahead of the first row clear of it. A row a key step put right
            // under it can miss its edge by a rounding remainder.
            let bottom = sticky.y + metrics.header - metrics.pixel / 2.0;
            let below = visible
                .clone()
                .find(|&row| view.row_y(row) >= bottom)
                .unwrap_or(visible.end);
            let slot_index = below - visible.start;
            let item_index = layout.item_at_row(below);
            let hovered = if item_index < total_items {
                HoveredSlot::Held {
                    slot_index,
                    item_index,
                    items_len: total_items,
                }
            } else {
                HoveredSlot::Empty {
                    slot_index,
                    items_len: total_items,
                }
            };
            let head = interactive_slot(head, chrome, None, false, Some((&on_hover, hovered)));
            (head, sticky.y, slot_index)
        }
        None => (Space::new().boxed(), 0.0, 0),
    };
    let rows = DragColumn::from_vec(children)
        .width(Length::Fill)
        .height(Length::Fill)
        .on_drag(on_drag_event)
        .scrolled(view.row_y(visible.start))
        .held(held, held_y, drop_slot);

    // Always a stack: a root that changed would drop the column's drag
    // (`slot_list_view_with_drag`).
    let mut content: Stack<Element<'a, Message>> = stack![rows.boxed()];
    if let Some(slot) = drop_indicator_slot {
        let row = (visible.start + slot).min(layout.rows().len());
        let y = view.row_y(row).clamp(0.0, (view.height() - 2.0).max(0.0));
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

    #[test]
    fn the_wheel_scrolls_down_when_turned_down_and_a_touchpad_moves_exactly() {
        assert_eq!(
            wheel_pixels(ScrollDelta::Lines { x: 0.0, y: -1.0 }),
            WHEEL_LINE_PIXELS
        );
        assert_eq!(wheel_pixels(ScrollDelta::Pixels { x: 0.0, y: 7.5 }), -7.5);
    }
}
