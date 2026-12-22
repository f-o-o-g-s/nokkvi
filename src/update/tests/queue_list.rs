//! The queue's list layouts (Queue Layout: List and Albums): one freely
//! scrolled list whose cursor and scroll position are apart, with an album's
//! songs under one header.

use iced::keyboard::Modifiers;
use nokkvi_data::{backend::queue::QueueSongUIViewData, types::player_settings::QueueLayout};

use crate::{
    Nokkvi, View,
    app_message::Message,
    test_helpers::*,
    views::{QueueMessage, queue::QueueContextEntry},
    widgets::{
        SlotListPageMessage, drag_column::DragEvent, list_layout::ListRow, slot_list_view::ListMode,
    },
};

/// Albums of ten songs in the queue, `a0` to `a9`, entry ids in queue order.
const ALBUMS: usize = 10;
const PER_ALBUM: usize = 10;
const TOTAL: usize = ALBUMS * PER_ALBUM;

fn rows() -> Vec<QueueSongUIViewData> {
    (0..TOTAL)
        .map(|i| {
            let album = i / PER_ALBUM;
            let mut song = make_queue_song(
                &format!("s{i}"),
                &format!("Song {i}"),
                "Artist",
                &format!("Album {album}"),
            );
            song.album_id = format!("a{album}");
            song.entry_id = 1000 + i as u64;
            song
        })
        .collect()
}

fn app_with(layout: QueueLayout) -> Nokkvi {
    let mut app = home_app();
    app.current_view = View::Queue;
    app.window.width = 1000.0;
    app.window.height = 800.0;
    app.settings.queue_layout = layout;
    app.library.queue_songs = rows().into();
    app.resync_slot_counts();
    app
}

fn list(app: &Nokkvi) -> &ListMode {
    app.queue_page.common.slot_list.list().expect("list layout")
}

fn scroll(app: &Nokkvi) -> f64 {
    list(app).viewport().scroll()
}

fn page(app: &mut Nokkvi, message: SlotListPageMessage) {
    let _ = app.update(Message::Queue(QueueMessage::SlotList(message)));
}

fn focused(app: &Nokkvi) -> Option<usize> {
    app.queue_page.common.get_center_item_index(TOTAL)
}

fn order(app: &Nokkvi) -> Vec<u64> {
    app.library.queue_songs.iter().map(|s| s.entry_id).collect()
}

#[test]
fn the_setting_picks_slots_a_list_or_albums() {
    let mut app = app_with(QueueLayout::Slots);
    assert!(app.queue_page.common.slot_list.list().is_none());

    for (layout, headers) in [(QueueLayout::List, 0), (QueueLayout::Albums, ALBUMS)] {
        app.settings.queue_layout = layout;
        app.resync_slot_counts();
        assert_eq!(list(&app).viewport().layout().rows().len(), TOTAL + headers);
    }

    app.settings.queue_layout = QueueLayout::Slots;
    app.resync_slot_counts();
    assert!(app.queue_page.common.slot_list.list().is_none());
}

/// Switching the layout keeps the row the user is on, and shows it.
#[test]
fn switching_the_layout_keeps_the_focused_row() {
    let mut app = app_with(QueueLayout::Slots);
    page(
        &mut app,
        SlotListPageMessage::SetOffset(57, Modifiers::empty()),
    );
    assert_eq!(focused(&app), Some(57));
    for layout in [QueueLayout::List, QueueLayout::Albums, QueueLayout::Slots] {
        app.settings.queue_layout = layout;
        app.resync_slot_counts();
        assert_eq!(focused(&app), Some(57), "{layout:?}");
        assert!(
            app.queue_page.common.slot_list.shows_item(57, TOTAL),
            "{layout:?}"
        );
    }
}

#[test]
fn the_wheel_scrolls_and_leaves_the_cursor() {
    let mut app = app_with(QueueLayout::Albums);
    let cursor = focused(&app);
    page(&mut app, SlotListPageMessage::ScrollListBy(1234.0));
    assert_eq!(scroll(&app), 1234.0);
    assert_eq!(focused(&app), cursor);

    // A key steps from the cursor and brings it back into view.
    page(&mut app, SlotListPageMessage::NavigateDown);
    assert_eq!(focused(&app), cursor.map(|row| row + 1));
    assert!(app.queue_page.common.slot_list.shows_item(1, TOTAL));
}

/// A step moves the list only as far as it takes to show the row, so the
/// cursor walks down the screen first.
#[test]
fn a_key_step_scrolls_only_at_the_edge() {
    let mut app = app_with(QueueLayout::List);
    page(&mut app, SlotListPageMessage::NavigateDown);
    page(&mut app, SlotListPageMessage::NavigateDown);
    assert_eq!(focused(&app), Some(2));
    assert_eq!(scroll(&app), 0.0);

    for _ in 0..TOTAL {
        page(&mut app, SlotListPageMessage::NavigateDown);
    }
    assert_eq!(focused(&app), Some(TOTAL - 1), "the end holds");
    let viewport = list(&app).viewport();
    assert_eq!(viewport.scroll(), viewport.max_scroll());
}

#[test]
fn the_scrollbar_seeks_the_list_without_moving_the_cursor() {
    let mut app = app_with(QueueLayout::Albums);
    page(&mut app, SlotListPageMessage::ScrollListTo(1.0));
    let viewport = list(&app).viewport();
    assert_eq!(viewport.scroll(), viewport.max_scroll());
    assert_eq!(focused(&app), Some(0));
}

/// Nothing re-lays the list out while its rows, search and sizes hold.
#[test]
fn the_layout_follows_the_rows_and_is_kept_between_changes() {
    let mut app = app_with(QueueLayout::Albums);
    let before = list(&app).viewport().layout().clone();
    page(&mut app, SlotListPageMessage::ScrollListBy(50.0));
    page(&mut app, SlotListPageMessage::NavigateDown);
    assert!(std::sync::Arc::ptr_eq(
        &before,
        list(&app).viewport().layout()
    ));

    app.library.queue_songs.truncate(25);
    app.resync_slot_counts();
    assert_eq!(list(&app).viewport().layout().item_count(), 25);

    let _ = app.update(Message::Queue(QueueMessage::SlotList(
        SlotListPageMessage::SearchQueryChanged("Song 1".into()),
    )));
    // Song 1 and Song 10 to 19.
    assert_eq!(list(&app).viewport().layout().item_count(), 11);
}

/// A row dropped above the view (a consume advance) leaves the picture where
/// it was and the cursor on its song.
#[test]
fn a_reload_holds_the_view_and_the_cursor_on_its_song() {
    let mut app = app_with(QueueLayout::List);
    page(
        &mut app,
        SlotListPageMessage::SetOffset(3, Modifiers::empty()),
    );
    page(&mut app, SlotListPageMessage::ScrollListBy(2000.0));
    let first = list(&app).viewport().visible_items().start;
    let song = list(&app).viewport().layout().metrics().song;
    let before = scroll(&app);

    let _ = app.handle_queue_loaded(Ok(rows().split_off(1)));
    app.resync_slot_counts();
    assert_eq!(focused(&app), Some(2));
    assert_eq!(list(&app).viewport().visible_items().start, first - 1);
    assert!((scroll(&app) - (before - f64::from(song))).abs() < 0.01);
}

/// Auto-Follow brings a row into view once, when it starts to play. An edit
/// around it changes its place in the queue but not the song, so the list
/// stays where the user scrolled it; the slots centre on it as always.
#[test]
fn auto_follow_shows_a_playing_row_once_in_a_list() {
    let mut app = app_with(QueueLayout::Albums);
    let playing = 1050;
    app.queue_current.entry_id = Some(playing);
    assert!(app.queue_page.follow_due(playing));
    let _ = app.update(Message::Queue(QueueMessage::FocusCurrentPlaying(
        playing, false,
    )));
    assert!(app.queue_page.common.slot_list.shows_item(50, TOTAL));
    assert!(!app.queue_page.follow_due(playing));
    assert!(app.queue_page.follow_due(playing + 1), "the next song");

    // A queue the row was not in takes it as new.
    let _ = app.handle_queue_loaded(Ok(rows().split_off(80)));
    let _ = app.handle_queue_loaded(Ok(rows()));
    assert!(app.queue_page.follow_due(playing));

    app.settings.queue_layout = QueueLayout::Slots;
    app.resync_slot_counts();
    app.queue_page.followed_entry = Some(playing);
    assert!(app.queue_page.follow_due(playing), "slots always centre");
}

#[test]
fn a_header_click_selects_its_album() {
    let mut app = app_with(QueueLayout::Albums);
    let selected = |app: &Nokkvi| -> Vec<usize> {
        let list = &app.queue_page.common.slot_list;
        list.selected_indices.iter().copied().collect()
    };
    page(
        &mut app,
        SlotListPageMessage::SelectRange(10..20, Modifiers::empty()),
    );
    assert_eq!(selected(&app), (10..20).collect::<Vec<_>>());
    assert_eq!(focused(&app), Some(10));

    page(
        &mut app,
        SlotListPageMessage::SelectRange(30..40, Modifiers::CTRL),
    );
    assert_eq!(selected(&app), (10..20).chain(30..40).collect::<Vec<_>>());
    page(
        &mut app,
        SlotListPageMessage::SelectRange(10..20, Modifiers::CTRL),
    );
    assert_eq!(selected(&app), (30..40).collect::<Vec<_>>());

    page(
        &mut app,
        SlotListPageMessage::SelectRange(50..60, Modifiers::SHIFT),
    );
    assert_eq!(selected(&app), (30..60).collect::<Vec<_>>());

    page(
        &mut app,
        SlotListPageMessage::SelectRange(95..105, Modifiers::empty()),
    );
    assert_eq!(selected(&app).len(), 30, "a range past the end is stale");
}

/// Row 11 of the Albums layout at the top is the second album's header.
#[test]
fn dragging_a_header_moves_its_album() {
    let mut app = app_with(QueueLayout::Albums);
    let viewport = list(&app).viewport();
    let header = viewport
        .layout()
        .rows()
        .iter()
        .position(|row| *row == ListRow::Header(1))
        .expect("the second album's header");
    assert!(viewport.visible_rows().contains(&header));

    let drag = |app: &mut Nokkvi, event| {
        let _ = app.update(Message::Queue(QueueMessage::DragReorder(event)));
    };
    drag(&mut app, DragEvent::Picked { index: header });
    // Onto the first album's header: ahead of the whole queue.
    drag(
        &mut app,
        DragEvent::Dropped {
            index: header,
            target_index: 0,
        },
    );
    let expected: Vec<u64> = (1010..1020).chain(1000..1010).chain(1020..1100).collect();
    assert_eq!(order(&app), expected);
    assert_eq!(list(&app).viewport().layout().groups().len(), ALBUMS);
}

#[test]
fn removing_an_album_from_its_header_menu_takes_only_its_rows() {
    let mut app = app_with(QueueLayout::Albums);
    page(
        &mut app,
        SlotListPageMessage::SetOffset(45, Modifiers::empty()),
    );
    let _ = app.update(Message::Queue(QueueMessage::AlbumMenuAction(
        10..20,
        QueueContextEntry::RemoveFromQueue,
    )));
    let expected: Vec<u64> = (1000..1010).chain(1020..1100).collect();
    assert_eq!(order(&app), expected);
}
