//! Renderer for a view shown as a list: the rows [`ListViewport`] has on
//! screen, clipped at a partial first and last row, with the header of the
//! album or the open parent they belong to held at the top. The slots'
//! counterpart is `slot_list::slot_list_view_with_drag`, whose hover, press and
//! drag chrome these rows share.

use iced::{
    Alignment, Element, Length, Widget as _,
    mouse::ScrollDelta,
    widget::{Space, Stack, container, mouse_area, row, stack},
};
use nokkvi_data::types::player_settings::{ListRowHeight, ListSpacing, QueueLayout};

use super::{
    HoveredSlot, SlotListPageMessage, SlotListView,
    drag_column::{DragColumn, DragEvent, HELD_SLOT},
    list_layout::{ListGroup, ListLayout, ListMetrics, ListRow, ListViewport},
    slot_list::{
        RowChrome, SLOT_LIST_SLOT_PADDING, SlotHoverCallback, SlotListConfig, SlotListRowContext,
        SlotRows, drop_indicator_line, interactive_slot, on_baseline, primary_slot_button,
        slot_list_index_column, slot_list_static_icon_color, slot_list_text,
    },
    text_measure::TextFace,
};
use crate::{theme, views::one_line_row::figures_width};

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

/// Draws the line over a disc of an open album, whose own rows it is among. An
/// album under a header has the list's own ([`disc_line`]).
pub(crate) type DiscBuilder<'b, 'a, Message> = dyn Fn(u32) -> Element<'a, Message> + 'b;

/// A drag within the list: its events, and the row its drop line is drawn at.
type Reorder<'a, Message> = (Box<dyn Fn(DragEvent) -> Message + 'a>, Option<usize>);

/// The rows on screen as a list whose order is not the user's to change: the
/// library views, whose rows are dragged to another pane instead
/// (`cross_pane_drag`). `header` draws the album headers a layout was asked
/// for (`ListShape::albums`); an open parent is drawn by `render_item`, in its
/// place and held at the top alike, and `open_disc` draws the line over a disc
/// of it. `beside` is the room the view puts beside a row (its Select column),
/// kept free beside one that is not loaded yet.
#[expect(
    clippy::too_many_arguments,
    reason = "mirrors slot_list_view_with_scroll, its counterpart for the slots"
)]
pub(crate) fn list_view<'a, T, Message: Clone + 'a>(
    sl: &SlotListView,
    view: &ListViewport,
    items: &(impl SlotRows<T> + ?Sized),
    config: &SlotListConfig,
    beside: f32,
    on_list: impl Fn(SlotListPageMessage) -> Message + Clone + 'a,
    on_hover: SlotHoverCallback<'a, Message>,
    header: Option<&HeaderBuilder<'_, 'a, Message>>,
    open_disc: &DiscBuilder<'_, 'a, Message>,
    render_item: impl FnMut(&T, SlotListRowContext) -> Element<'a, Message>,
) -> Element<'a, Message> {
    list_body(
        sl,
        view,
        items,
        config,
        beside,
        on_list,
        on_hover,
        header,
        Some(open_disc),
        None,
        render_item,
    )
}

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
    render_item: impl FnMut(&T, SlotListRowContext) -> Element<'a, Message>,
) -> Element<'a, Message> {
    list_body(
        sl,
        view,
        items,
        config,
        0.0,
        on_list,
        on_hover,
        Some(header),
        None,
        Some((Box::new(on_drag_event), drop_indicator_slot)),
        render_item,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "the lists above in one, told apart by what they pass"
)]
fn list_body<'a, T, Message: Clone + 'a>(
    sl: &SlotListView,
    view: &ListViewport,
    items: &(impl SlotRows<T> + ?Sized),
    config: &SlotListConfig,
    beside: f32,
    on_list: impl Fn(SlotListPageMessage) -> Message + Clone + 'a,
    on_hover: SlotHoverCallback<'a, Message>,
    header: Option<&HeaderBuilder<'_, 'a, Message>>,
    open_disc: Option<&DiscBuilder<'_, 'a, Message>>,
    reorder: Option<Reorder<'a, Message>>,
    mut render_item: impl FnMut(&T, SlotListRowContext) -> Element<'a, Message>,
) -> Element<'a, Message> {
    let album_header = |group: usize, over: &ListGroup, chrome| {
        header.map_or_else(
            || Space::new().boxed(),
            |header| header(group, over, chrome),
        )
    };
    let layout = view.layout();
    let metrics = layout.metrics();
    let total_items = items.row_count();
    let visible = view.visible_rows();
    let sticky = view.sticky_header();

    // An item's row, in its place or held at the top.
    let mut item_row = |item_index: usize, chrome: RowChrome| {
        // The layout is synced after every update, so it only names rows
        // there are; a frame that beat the sync draws a gap.
        let item = items.row(item_index)?;
        let mut ctx = chrome.context(sl, config, item_index, |sl| {
            sl.viewport_offset == item_index
        });
        // The rows of an open parent are rows like any other: a click on the
        // parent puts the cursor on it, not on the first of them.
        ctx.group = layout
            .group_of(item_index)
            .filter(|group| layout.groups()[*group].lead.is_none());
        // Smaller rows, the same type: the list reads as one.
        ctx.metrics = RowChrome::new(config, metrics.letters).metrics;
        let flash = ctx.is_center.then_some(sl.flash_center_at).flatten();
        Some((render_item(item, ctx), flash))
    };

    let held_row = sticky.map(|held| layout.groups()[held.group].header_row);
    let mut children = Vec::with_capacity(visible.len() + 1);
    for (slot_index, row_index) in visible.clone().enumerate() {
        let height = layout.row_height(row_index);
        let chrome = RowChrome::new(config, height);
        let item_index = layout.item_at_row(row_index);
        let gap = || Space::new().height(Length::Fixed(height)).boxed();
        if held_row == Some(row_index) {
            // Behind the copy held at the top, which stands in for it.
            children.push(gap());
            continue;
        }
        let (content, flash, wash) = match layout.rows()[row_index] {
            ListRow::Header(group) => {
                let head = album_header(group, &layout.groups()[group], chrome);
                (head, None, false)
            }
            ListRow::Disc { disc, item } => {
                let group = layout.group_of(item).map(|group| &layout.groups()[group]);
                let opened = group.is_some_and(|group| group.lead.is_some());
                let line = open_disc
                    .filter(|_| opened)
                    .map_or_else(|| disc_line(disc), |line| line(disc));
                (line, None, false)
            }
            ListRow::Missing(item) => {
                let mut ctx = chrome.context(sl, config, item, |sl| sl.viewport_offset == item);
                ctx.metrics = RowChrome::new(config, metrics.letters).metrics;
                let press = on_list.clone();
                let row = missing_row(layout, &ctx, press);
                let row = container(row).padding(iced::Padding::ZERO.left(beside));
                (row.boxed(), None, config.hover_wash)
            }
            ListRow::Song(_) => {
                let Some((row, flash)) = item_row(item_index, chrome) else {
                    children.push(gap());
                    continue;
                };
                let wash = config.hover_wash && !layout.has_own_height(item_index);
                (row, flash, wash)
            }
        };
        let hovered = HoveredSlot::Item {
            slot_index,
            item_index,
            items_len: total_items,
        };
        children.push(interactive_slot(
            content,
            chrome,
            flash,
            wash,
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
            let group = &layout.groups()[sticky.group];
            let height = layout.row_height(group.header_row);
            let chrome = RowChrome::new(config, height);
            let (head, flash, wash) = match group.lead {
                None => (album_header(sticky.group, group, chrome), None, false),
                Some(lead) => item_row(lead, chrome).map_or_else(
                    || (Space::new().boxed(), None, false),
                    |(row, flash)| (row, flash, config.hover_wash),
                ),
            };
            // Opaque behind a rounded card's corners and inset, and a pixel
            // past it: the half of a row's dividing line the row below brings,
            // which here is scrolled under. Cards have a gap there, and no line.
            let chrome = RowChrome {
                height: height + metrics.pixel * (1.0 / metrics.pixel).round().max(1.0),
                ..chrome
            };
            let ground = if chrome.card_padding == iced::Padding::ZERO {
                theme::border()
            } else {
                theme::bg0_hard()
            };
            let head = container(container(head).height(Length::Fixed(height)))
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
                item_index: group.head_item(),
                items_len: total_items,
            };
            let head = interactive_slot(head, chrome, flash, wash, Some((&on_hover, hovered)));
            (head, sticky.y)
        }
        None => (Space::new().boxed(), 0.0),
    };
    // Without a drag of its own it is a plain column that scrolls.
    let mut rows = DragColumn::from_vec(children)
        .width(Length::Fill)
        .height(Length::Fill)
        .scrolled(view.row_y(visible.start))
        .held(held, held_y);
    let mut drop_line = None;
    if let Some((on_drag, at)) = reorder {
        rows = rows.on_drag(on_drag);
        drop_line = at;
    }

    // Always a stack: a root that changed would drop the column's drag
    // (`slot_list_view_with_drag`).
    let mut content: Stack<Element<'a, Message>> = stack![rows.boxed()];
    if let Some(slot) = drop_line {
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

/// A row that is not loaded yet: its number, where and as the index column
/// has it, whatever is ticked. It takes a click as any row does, and what the
/// click does to it waits for the row (`Nokkvi::await_missing_row`).
fn missing_row<'a, Message: Clone + 'a>(
    layout: &ListLayout,
    ctx: &SlotListRowContext,
    on_list: impl Fn(SlotListPageMessage) -> Message,
) -> Element<'a, Message> {
    let style = ctx.slot_style(false, false, 0);
    let letters = ctx.metrics;
    let place = layout.own_row(ctx.item_index);
    let number = if layout.metrics().one_line {
        let small = letters.metadata_size;
        let widest = layout.item_count().max(10).to_string();
        let width = figures_width(&widest, TextFace::new(small, theme::ui_font()));
        let ink = slot_list_static_icon_color(style, theme::fg4(), ctx.opacity * 0.7);
        let text = slot_list_text((place + 1).to_string(), small, ink);
        container(on_baseline(text, small, letters.title_size_lg))
            .width(Length::Fixed(width))
            .align_x(Alignment::End)
            .boxed()
    } else {
        slot_list_index_column(place, letters.metadata_size, style, ctx.opacity)
    };
    let row = container(number)
        .width(Length::Fill)
        .height(Length::Fixed(ctx.row_height))
        .padding(iced::Padding {
            left: SLOT_LIST_SLOT_PADDING,
            ..iced::Padding::ZERO
        })
        .align_y(Alignment::Center)
        .style(move |_| style.to_container_style());
    primary_slot_button(row, ctx, true, on_list)
}

/// The letters of a line that names what comes under it: a disc, and in Artists
/// a release type.
pub(crate) const DISC_LINE_TEXT: f32 = 11.0;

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
            slot_list_text(format!("Disc {disc}"), DISC_LINE_TEXT, theme::fg4()),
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
