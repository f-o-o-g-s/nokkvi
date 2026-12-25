//! The queue's list layouts (Queue Layout: List and Albums): one freely
//! scrolled list whose cursor and scroll position are apart, with an album's
//! songs under one header.

use iced::{
    Event, Point, Rectangle, Size,
    advanced::{
        Layout, Shell, Widget as _,
        layout::Limits,
        shell::{Bus, Waker},
        widget::Tree,
    },
    keyboard::Modifiers,
    mouse, window,
};
use nokkvi_data::{
    backend::queue::QueueSongUIViewData,
    types::{
        list_columns::QueueListColumn,
        name_set::Named as _,
        player_settings::{ListRowHeight, QueueLayout},
        queue_sort_mode::QueueSortMode,
    },
};

use crate::{
    Nokkvi, View,
    app_message::{HotkeyMessage, Message, QueueLoaderMessage},
    test_helpers::*,
    views::{QueueMessage, queue::QueueContextEntry},
    widgets::{
        HoveredSlot, SlotListPageMessage,
        drag_column::{DragEvent, EdgeZone, HELD_SLOT},
        list_layout::ListRow,
        slot_list_view::ListMode,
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
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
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
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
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
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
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
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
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
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with(QueueLayout::Albums);
    page(&mut app, SlotListPageMessage::ScrollListTo(1.0));
    let viewport = list(&app).viewport();
    assert_eq!(viewport.scroll(), viewport.max_scroll());
    assert_eq!(focused(&app), Some(0));
}

/// Nothing re-lays the list out while its rows, search and sizes hold.
#[test]
fn the_layout_follows_the_rows_and_is_kept_between_changes() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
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
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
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
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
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

/// A click on a header whose songs are all out of sight brings them in, so the
/// selection shows; taking an album out of the selection moves nothing.
#[test]
fn a_header_click_shows_the_album_it_selects() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with(QueueLayout::Albums);
    // The second album's header at the top, less 20 px: the first's is held,
    // pushed out over its songs.
    let second = {
        let view = list(&app).viewport();
        let rows = view.layout().rows();
        let row = rows.iter().position(|row| *row == ListRow::Header(1));
        f64::from(view.row_y(row.expect("a second album")))
    };
    page(
        &mut app,
        SlotListPageMessage::ScrollListBy(second as f32 - 20.0),
    );
    app.resync_slot_counts();
    assert_eq!(scroll(&app), second - 20.0);

    page(
        &mut app,
        SlotListPageMessage::SelectRange(PER_ALBUM..2 * PER_ALBUM, Modifiers::empty()),
    );
    assert_eq!(scroll(&app), second - 20.0, "its songs show already");
    page(
        &mut app,
        SlotListPageMessage::SelectRange(0..PER_ALBUM, Modifiers::empty()),
    );
    assert_eq!(scroll(&app), 0.0);

    page(
        &mut app,
        SlotListPageMessage::ScrollListBy(second as f32 - 20.0),
    );
    page(
        &mut app,
        SlotListPageMessage::SelectRange(0..PER_ALBUM, Modifiers::CTRL),
    );
    assert_eq!(scroll(&app), second - 20.0);
}

/// Row 11 of the Albums layout at the top is the second album's header.
#[test]
fn dragging_a_header_moves_its_album() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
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

/// The whole window with a pointer in it, so a test meets the list through the
/// widgets that draw it.
struct Ui {
    app: Nokkvi,
    tree: Option<Tree>,
    renderer: iced::Renderer,
    id: window::Id,
    /// Bars and rows are measured across several events, and other tests change
    /// their process-wide sizes.
    _sizes: parking_lot::MutexGuard<'static, ()>,
}

impl Ui {
    async fn new(mut app: Nokkvi) -> Self {
        let renderer = software_renderer().await;
        let sizes = crate::theme::THEME_MODE_LOCK.lock();
        // The bars take their form as the app settles, which moves the list.
        settle(&mut app);
        Self {
            app,
            tree: None,
            renderer,
            id: window::Id::unique(),
            _sizes: sizes,
        }
    }

    fn send(&mut self, event: Event, at: Point) -> Vec<String> {
        let messages = self.sent_by(&event, at);
        let sent = messages.iter().map(|m| format!("{m:?}")).collect();
        for message in messages {
            let _ = self.app.update(message);
        }
        sent
    }

    /// What the window sends for `event`, without acting on it.
    fn sent_by(&mut self, event: &Event, at: Point) -> Vec<Message> {
        static HEADLESS: window::Headless = window::Headless;
        let size = Size::new(self.app.window.width, self.app.window.height);
        let mut root = self.app.view(self.id);
        let mut tree = self.tree.take().unwrap_or_else(|| Tree::new(&root));
        tree.diff(&mut root);
        root.layout(&mut tree, &self.renderer, &Limits::new(Size::ZERO, size));
        let mut bus = Bus::new();
        let mut shell = Shell::new(&HEADLESS, Waker::noop(), &mut bus);
        let layout = Layout::new(tree.size);
        root.update(
            &mut tree,
            event,
            layout,
            mouse::Cursor::Available(at),
            &self.renderer,
            &mut shell,
            &Rectangle::with_size(size),
        );
        drop(root);
        self.tree = Some(tree);
        bus.drain().map(|(message, _)| message).collect()
    }

    fn move_to(&mut self, y: f32) {
        let position = Point::new(150.0, y);
        self.send(
            Event::Mouse(mouse::Event::CursorMoved { position }),
            position,
        );
    }

    fn press(&mut self, y: f32) {
        self.move_to(y);
        let press = mouse::Event::ButtonPressed(mouse::Button::Left);
        self.send(Event::Mouse(press), Point::new(150.0, y));
    }

    fn release(&mut self, y: f32) -> Vec<String> {
        let release = mouse::Event::ButtonReleased(mouse::Button::Left);
        self.send(Event::Mouse(release), Point::new(150.0, y))
    }

    fn redraw(&mut self, y: f32) {
        let now = std::time::Instant::now();
        self.send(
            Event::Window(window::Event::RedrawRequested(now)),
            Point::new(150.0, y),
        );
    }

    fn hovered(&self) -> Option<HoveredSlot> {
        self.app.queue_page.common.slot_list.hovered_slot
    }

    /// The list's top edge in the window: the first height with a row under it.
    fn top(&mut self) -> f32 {
        (0..700)
            .map(|y| y as f32)
            .find(|y| {
                self.move_to(y + 0.5);
                self.hovered().is_some()
            })
            .expect("a list on screen")
    }
}

/// The marker goes with the removed row; the cursor stays where it was, so a
/// second Ctrl+D takes the next song and not one far off screen.
#[test]
fn a_second_removal_takes_the_next_song() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for layout in [QueueLayout::List, QueueLayout::Albums] {
        let mut app = app_with(layout);
        page(&mut app, SlotListPageMessage::ScrollListBy(2600.0));
        page(
            &mut app,
            SlotListPageMessage::SetOffset(57, Modifiers::empty()),
        );
        for _ in 0..2 {
            let _ = app.handle_remove_from_queue();
            app.resync_slot_counts();
        }
        let left = order(&app);
        assert!(left.contains(&1000), "{layout:?}");
        assert!(!left.contains(&1057) && !left.contains(&1058), "{layout:?}");
    }
}

/// A header dragged with its album takes the cursor along.
#[test]
fn the_cursor_goes_with_a_dragged_album() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with(QueueLayout::Albums);
    let header = list(&app)
        .viewport()
        .layout()
        .rows()
        .iter()
        .position(|row| *row == ListRow::Header(1))
        .expect("a second album");
    for event in [
        DragEvent::Picked { index: header },
        DragEvent::Dropped {
            index: header,
            target_index: 0,
        },
    ] {
        let _ = app.update(Message::Queue(QueueMessage::DragReorder(event)));
    }
    let cursor = focused(&app).expect("a cursor");
    assert!((1010..1020).contains(&order(&app)[cursor]));
}

/// Playing a song that shows whole under a half-hidden header moves nothing
/// far: at most the pixels the held header covers.
#[test]
fn playing_a_song_on_screen_does_not_jump() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with(QueueLayout::Albums);
    let y = {
        let view = list(&app).viewport();
        let rows = view.layout().rows();
        let row = rows.iter().position(|row| *row == ListRow::Header(3));
        view.row_y(row.expect("a fourth album"))
    };
    page(&mut app, SlotListPageMessage::ScrollListBy(y + 1.0));
    let before = scroll(&app);
    let play = QueueMessage::ContextMenuAction(30, QueueContextEntry::Play);
    let _ = app.update(Message::Queue(play));
    assert!((scroll(&app) - before).abs() <= 1.5);
}

/// Shift+C centres the playing song even when it already shows.
#[test]
fn center_on_playing_centres_a_song_on_screen() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with(QueueLayout::List);
    app.scrobble.tracked_song_id = Some("s2".to_string());
    app.queue_current.entry_id = Some(1002);
    page(&mut app, SlotListPageMessage::ScrollListBy(100.0));
    let _ = app.center_on_playing_in(Some(View::Queue));
    app.resync_slot_counts();
    assert_eq!(scroll(&app), 0.0);

    app.scrobble.tracked_song_id = Some("s20".to_string());
    app.queue_current.entry_id = Some(1020);
    let _ = app.center_on_playing_in(Some(View::Queue));
    app.resync_slot_counts();
    let centred = scroll(&app);
    page(&mut app, SlotListPageMessage::ScrollListBy(120.0));
    let _ = app.center_on_playing_in(Some(View::Queue));
    app.resync_slot_counts();
    assert_eq!(scroll(&app), centred);
}

/// The rows' covers are asked for by what shows after the update, once.
#[test]
fn new_rows_are_noticed_once() {
    let mut app = app_with(QueueLayout::List);
    let _ = app.cover_new_queue_rows();
    assert!(app.cover_new_queue_rows().is_none());
    app.queue_page.common.slot_list.scroll_list_by(900.0);
    assert!(app.cover_new_queue_rows().is_some());
    assert!(app.cover_new_queue_rows().is_none());
}

/// The header held at the top is a header like any other: it drags its album,
/// though its own row is off screen.
#[tokio::test]
async fn the_held_header_drags_its_album() {
    let top = Ui::new(app_with(QueueLayout::Albums)).await.top();
    let mut ui = Ui::new(app_with(QueueLayout::Albums)).await;
    page(&mut ui.app, SlotListPageMessage::ScrollListBy(900.0));
    let viewport = list(&ui.app).viewport();
    let held = viewport.sticky_header().expect("held").group as u64;
    ui.press(top + 10.0);
    ui.move_to(top + 60.0);
    ui.move_to(top + 200.0);
    let album: Vec<u64> = (0..10).map(|song| 1000 + held * 10 + song).collect();
    assert_eq!(ui.app.queue_page.drag_source.as_ref(), Some(&album));
}

/// A song from another pane dropped on the held header lands above its album,
/// where one on the header in its own place does.
#[tokio::test]
async fn the_held_header_is_a_drop_target() {
    let top = Ui::new(app_with(QueueLayout::Albums)).await.top();
    let mut ui = Ui::new(app_with(QueueLayout::Albums)).await;
    page(&mut ui.app, SlotListPageMessage::ScrollListBy(900.0));
    let first = held_album(&ui.app).start;
    let header = list(&ui.app).viewport().layout().metrics().header;
    for y in [10.0, header - 10.0] {
        ui.move_to(top + y);
        assert_eq!(ui.app.compute_queue_drop_slot(), Some(first), "{y}");
        assert_eq!(ui.hovered().expect("it").slot_index(), HELD_SLOT, "{y}");
    }
}

/// Dragging up onto the held header keeps the drag live, so the list scrolls.
#[tokio::test]
async fn a_drag_onto_the_held_header_scrolls_up() {
    let top = Ui::new(app_with(QueueLayout::Albums)).await.top();
    let mut ui = Ui::new(app_with(QueueLayout::Albums)).await;
    page(&mut ui.app, SlotListPageMessage::ScrollListBy(2000.0));
    ui.press(top + 300.0);
    ui.move_to(top + 280.0);
    ui.move_to(top + 20.0);
    assert_eq!(ui.app.queue_page.drag_edge, EdgeZone::Top);
    let before = scroll(&ui.app);
    let _ = ui.app.tick_within_list_autoscroll();
    assert!(scroll(&ui.app) < before);
}

/// Rows of two heights scroll under a pointer at rest: the line still marks
/// the gap a release drops into.
#[tokio::test]
async fn the_drop_line_follows_the_auto_scroll() {
    let mut ui = Ui::new(app_with(QueueLayout::Albums)).await;
    let top = ui.top();
    let y = top + list(&ui.app).viewport().height() - 20.0;
    ui.press(top + 200.0);
    ui.move_to(top + 220.0);
    ui.move_to(y);
    assert_eq!(ui.app.queue_page.drag_edge, EdgeZone::Bottom);
    for _ in 0..20 {
        let _ = ui.app.tick_within_list_autoscroll();
        ui.app.resync_slot_counts();
        ui.redraw(y);
        let shown = ui.app.queue_page.drag_target_slot;
        ui.move_to(y);
        assert_eq!(shown, ui.app.queue_page.drag_target_slot);
    }
}

/// A click on a header selects its album; one on its first song after that
/// takes the song, and does not play it.
#[tokio::test]
async fn a_click_after_the_header_selects_the_song() {
    let mut ui = Ui::new(app_with(QueueLayout::Albums)).await;
    let top = ui.top();
    page(
        &mut ui.app,
        SlotListPageMessage::SelectRange(0..10, Modifiers::empty()),
    );
    let y = {
        let view = list(&ui.app).viewport();
        let rows = view.layout().rows();
        let row = rows.iter().position(|row| *row == ListRow::Song(0));
        top + view.row_y(row.expect("a first song")) + 10.0
    };
    ui.press(y);
    ui.release(y);
    let selected = &ui.app.queue_page.common.slot_list.selected_indices;
    assert_eq!(selected.iter().copied().collect::<Vec<_>>(), [0]);
}

/// A second click on the song a click highlighted plays it, under an album
/// header as in the slots.
#[tokio::test]
async fn a_second_click_on_a_song_plays_it() {
    for layout in [QueueLayout::List, QueueLayout::Albums] {
        let mut ui = Ui::new(app_with(layout)).await;
        let top = ui.top();
        let y = {
            let view = list(&ui.app).viewport();
            let rows = view.layout().rows();
            let row = rows.iter().position(|row| *row == ListRow::Song(3));
            top + view.row_y(row.expect("a fourth song")) + 10.0
        };
        ui.press(y);
        assert!(ui.release(y).iter().any(|m| m.contains("SetOffset(3")));
        assert_eq!(focused(&ui.app), Some(3));
        ui.press(y);
        let second = ui.release(y);
        assert!(
            second.iter().any(|m| m.contains("ActivateCenter")),
            "{layout:?}: {second:?}"
        );
    }
}

/// A drag that ends where it began is a drop, not a click: the highlighted
/// song, let go on itself, would play. So would the row an auto-scroll brought
/// under the pointer.
#[tokio::test]
async fn a_drop_is_no_click_on_the_row_under_it() {
    for layout in [QueueLayout::Slots, QueueLayout::List, QueueLayout::Albums] {
        let mut ui = Ui::new(app_with(layout)).await;
        let y = ui.top() + 150.0;
        ui.press(y);
        ui.release(y);
        for scrolled in [0.0, 300.0] {
            ui.press(y);
            ui.move_to(y + 40.0);
            assert!(ui.app.queue_page.drag_source.is_some(), "{layout:?}");
            page(&mut ui.app, SlotListPageMessage::ScrollListBy(scrolled));
            ui.move_to(y);
            let sent = ui.release(y);
            assert!(
                sent.iter()
                    .all(|m| m.contains("DragReorder(Dropped") || m.contains("SlotList(Hover")),
                "{layout:?}: {sent:?}"
            );
        }
        // The row is let go of too: the next click is one.
        ui.press(y);
        assert!(!ui.release(y).is_empty(), "{layout:?}");
    }
}

/// The drop line marks the gap nearest the pointer, over the row the drag
/// began on as over any other, so the drag's label, hung half a row away, never
/// covers it. Let go there, in either half, the song stays where it was and
/// takes the highlight.
#[tokio::test]
async fn the_drop_line_is_nearest_the_pointer_over_the_dragged_row_too() {
    for layout in QueueLayout::ALL {
        let mut ui = Ui::new(app_with(layout)).await;
        let top = ui.top();
        let before = order(&ui.app);
        ui.move_to(top + 200.0);
        let row = ui.hovered().expect("a row").slot_index();
        // The row's own edges, off the hover.
        let mut own = (0..700).map(|y| y as f32).filter(|y| {
            ui.move_to(*y);
            ui.hovered().is_some_and(|slot| slot.slot_index() == row)
        });
        let first = own.next().expect("its top");
        let last = own.last().expect("its foot");
        for (y, target) in [(first + 3.0, row), (last - 3.0, row + 1)] {
            ui.app.queue_page.common.slot_list.selected_offset = None;
            ui.press(y);
            ui.move_to(f32::midpoint(first, last) + 100.0);
            ui.move_to(y);
            assert_eq!(
                ui.app.queue_page.drag_target_slot,
                Some(target),
                "{layout:?}"
            );
            let picked = ui.app.queue_page.drag_source.clone().expect("a drag");
            ui.release(y);
            assert_eq!(order(&ui.app), before, "{layout:?}: moved");
            let at = before.iter().position(|entry| *entry == picked[0]);
            let marked = ui.app.queue_page.common.slot_list.selected_offset;
            assert_eq!(marked, at, "{layout:?}: not highlighted at {target}");
        }
    }
}

/// A window that loses the focus never hears the button go up: the drag ends
/// there, and the next click is a click.
#[tokio::test]
async fn a_drag_the_window_lost_leaves_no_row_pressed() {
    for layout in QueueLayout::ALL {
        let mut ui = Ui::new(app_with(layout)).await;
        let y = ui.top() + 100.0;
        ui.press(y);
        ui.move_to(y + 40.0);
        assert!(ui.app.queue_page.drag_source.is_some(), "{layout:?}");
        let sent = ui.send(
            Event::Window(window::Event::Unfocused),
            Point::new(150.0, y),
        );
        assert!(!sent.iter().any(|m| m.contains("SetOffset")), "{sent:?}");
        let _ = ui.app.update(Message::WindowUnfocused);
        assert!(ui.app.queue_page.drag_source.is_none(), "{layout:?}");
        ui.move_to(y + 200.0);
        ui.press(y + 200.0);
        let sent = ui.release(y + 200.0);
        assert!(
            sent.iter().any(|m| m.contains("SetOffset")),
            "{layout:?}: {sent:?}"
        );
    }
}

fn one_line(app: &mut Nokkvi) {
    app.settings.list_row_height = ListRowHeight::OneLine;
    app.resync_slot_counts();
}

/// One Line makes every song one height, under a header or not, and leaves the
/// header and the top song where they were. Two Lines comes back as it was.
#[test]
fn one_line_shortens_the_songs_and_keeps_the_place() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for layout in [QueueLayout::List, QueueLayout::Albums] {
        let mut app = app_with(layout);
        page(&mut app, SlotListPageMessage::ScrollListBy(1500.0));
        let two = list(&app).viewport().layout().metrics();
        let top = list(&app).viewport().visible_items().start;
        one_line(&mut app);
        let one = list(&app).viewport().layout().metrics();
        assert!(one.song < two.song, "{layout:?}");
        assert_eq!(one.song, one.grouped_song);
        assert_eq!((one.header, one.disc), (two.header, two.disc));
        assert_eq!(list(&app).viewport().visible_items().start, top);
        app.settings.list_row_height = ListRowHeight::TwoLines;
        app.resync_slot_counts();
        assert_eq!(list(&app).viewport().layout().metrics(), two);
    }
}

/// Along a one-line row with links on: the title opens the song's info, the
/// artist right after it the artist's page, the stars and the heart do their
/// own, and a press anywhere else is the row's.
#[tokio::test]
async fn a_one_line_row_takes_each_click_where_it_is_drawn() {
    let links = crate::theme::is_slot_text_links();
    for layout in [QueueLayout::List, QueueLayout::Albums] {
        let mut app = app_with(layout);
        // In Albums the songs name an artist who is not the header's.
        let mut songs = rows();
        for song in &mut songs {
            song.album_artist = Some("The Band".to_string());
        }
        app.library.queue_songs = songs.into();
        one_line(&mut app);
        let mut ui = Ui::new(app).await;
        crate::theme::set_slot_text_links(true);
        let top = ui.top();
        let y = {
            let view = list(&ui.app).viewport();
            let rows = view.layout().rows();
            let row = rows.iter().position(|row| *row == ListRow::Song(3));
            top + view.row_y(row.expect("a fourth song")) + 14.0
        };
        let mut along: Vec<&str> = Vec::new();
        for x in (0..995).step_by(3) {
            let at = Point::new(x as f32, y);
            let left = mouse::Button::Left;
            let mut sent = ui.sent_by(&Event::Mouse(mouse::Event::ButtonPressed(left)), at);
            sent.extend(ui.sent_by(&Event::Mouse(mouse::Event::ButtonReleased(left)), at));
            let text = format!("{sent:?}");
            let kind = [
                ("GetInfo", "title"),
                ("NavigateAndExpandArtist", "artist"),
                ("ClickSetRating", "stars"),
                ("ClickToggleStar", "heart"),
                ("SetOffset(3", "row"),
            ]
            .into_iter()
            .find_map(|(part, kind)| text.contains(part).then_some(kind));
            if let Some(kind) = kind
                && along.last() != Some(&kind)
            {
                along.push(kind);
            }
        }
        crate::theme::set_slot_text_links(links);
        // The gaps between the stars are the row's.
        along.retain({
            let mut stars = 0;
            move |kind| {
                stars += usize::from(*kind == "stars");
                stars == 0 || *kind != "row"
            }
        });
        along.dedup();
        assert_eq!(
            along,
            ["row", "title", "row", "artist", "row", "stars", "heart"],
            "{layout:?}"
        );
    }
}

/// A song let go over the held header lands above its album and shows there:
/// on either half of the header, past the list's top edge, and on a header
/// the next album is pushing out.
#[tokio::test]
async fn a_drop_on_the_held_header_lands_above_its_album() {
    let mut ui = Ui::new(app_with(QueueLayout::Albums)).await;
    let top = ui.top();
    let (header, song) = {
        let metrics = list(&ui.app).viewport().layout().metrics();
        (metrics.header, metrics.grouped_song)
    };
    let album = header + song * PER_ALBUM as f32;
    // Two rows into the third album, and its last row half gone.
    for scrolled in [album * 2.0 + song * 2.25, album * 3.0 - header * 0.6] {
        for y in [2.0, header * 0.5, 0.0] {
            let case = format!("{y} px at {scrolled}");
            ui.app.library.queue_songs = rows().into();
            page(&mut ui.app, SlotListPageMessage::ScrollListTo(0.0));
            page(&mut ui.app, SlotListPageMessage::ScrollListBy(scrolled));
            let held = held_album(&ui.app);
            assert_eq!(held, 20..30, "{case}");
            let from = top + header + song * 5.0;
            ui.press(from);
            ui.move_to(from - 30.0);
            ui.move_to(top + y);
            let target = ui.app.queue_page.drag_target_slot;
            assert_eq!(target, Some(HELD_SLOT), "{case}");
            let moved = ui.app.queue_page.drag_source.clone().expect("a drag");
            let _ = ui.release(top + y);
            let at = order(&ui.app).iter().position(|e| *e == moved[0]);
            assert_eq!(at, Some(20), "{case}");
            assert!(list(&ui.app).viewport().shows_song(20), "{case}");
        }
    }
}

/// The album whose header is held at the top.
fn held_album(app: &Nokkvi) -> std::ops::Range<usize> {
    let view = list(app).viewport();
    let group = view.sticky_header().expect("a held header").group;
    view.layout().groups()[group].items.clone()
}

/// A song dropped from another pane comes with a later reload, which shows it:
/// above the held header, or on the gap at the edge, it lands out of sight.
#[test]
fn a_song_dropped_from_another_pane_shows_once_it_is_loaded() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let lists = [QueueLayout::List, QueueLayout::Albums];
    // Below the window, then above it.
    for (layout, at) in lists
        .into_iter()
        .flat_map(|list| [(list, 9.0), (list, 1500.0)])
    {
        let mut app = app_with(layout);
        page(&mut app, SlotListPageMessage::ScrollListBy(at));
        app.cross_pane_drag.pending_queue_insert_position = Some(20);
        let nothing = nokkvi_data::types::batch::BatchPayload::new();
        let _ = app.add_or_insert_batch_to_queue_task(nothing);
        // A reload of another cause comes first.
        load(&mut app, rows());
        assert!(!list(&app).viewport().shows_song(20), "{layout:?}");
        let mut songs = rows();
        let add = |songs: &mut Vec<QueueSongUIViewData>, entry| {
            let mut new = songs[0].clone();
            (new.entry_id, new.album_id) = (entry, "new".into());
            songs.insert(20, new);
        };
        for entry in [5002, 5001, 5000] {
            add(&mut songs, entry);
        }
        load(&mut app, songs.clone());
        let view = list(&app).viewport();
        assert!((20..23).all(|song| view.shows_song(song)), "{layout:?}");
        // Once: later songs added there leave the view alone.
        page(&mut app, SlotListPageMessage::ScrollListBy(1500.0));
        add(&mut songs, 5003);
        load(&mut app, songs);
        assert!(!list(&app).viewport().shows_song(20), "{layout:?}");
    }
}

/// An emptied queue starts over at its top: the old cursor would come back on
/// a later song of what is queued next, out of sight, and Enter would play it.
#[test]
fn an_emptied_queue_forgets_the_cursor() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for layout in [QueueLayout::Slots, QueueLayout::List, QueueLayout::Albums] {
        let mut app = app_with(layout);
        page(
            &mut app,
            SlotListPageMessage::SetOffset(57, Modifiers::empty()),
        );
        let _ = app.handle_queue_loaded(Ok(Vec::new()));
        app.resync_slot_counts();
        let _ = app.handle_queue_loaded(Ok(rows()));
        app.resync_slot_counts();
        assert_eq!(focused(&app), Some(0), "{layout:?}");
    }
}

/// A window made smaller keeps the cursor's row in view, as the slots do. A
/// list scrolled away from its cursor stays where the user put it.
#[test]
fn a_smaller_window_keeps_the_cursor_in_view() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for layout in [QueueLayout::List, QueueLayout::Albums] {
        let mut app = app_with(layout);
        for row in [57, 98] {
            app.queue_page.common.slot_list.centre_offset(row, TOTAL);
            app.resync_slot_counts();
            // A dragged edge sends many sizes on the way, up and back too.
            for height in [1100.0, 800.0, 650.0, 500.0, 420.0] {
                let _ = app.handle_window_resized(1000.0, height);
                app.resync_slot_counts();
                let view = list(&app).viewport();
                let rows = view.layout().rows();
                let at = rows.iter().position(|r| *r == ListRow::Song(row));
                let at = at.expect("the cursor's row");
                let bottom = view.row_y(at) + view.layout().row_height(at);
                assert!(
                    view.row_y(at) >= 0.0 && bottom <= view.height() + 1.0,
                    "{layout:?}, song {row}, {height} tall"
                );
            }
            let _ = app.handle_window_resized(1000.0, 800.0);
            app.resync_slot_counts();
        }

        page(&mut app, SlotListPageMessage::ScrollListTo(0.3));
        let before = scroll(&app);
        let _ = app.handle_window_resized(1000.0, 500.0);
        app.resync_slot_counts();
        assert_eq!(scroll(&app), before, "{layout:?}");
    }
}

/// Enter plays the cursor's song, which the wheel can have left out of sight:
/// the list goes to it. One on screen stays where it was clicked.
#[test]
fn a_song_played_out_of_sight_is_shown() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for (scrolled, followed) in [(0.0, false), (2000.0, true)] {
        let mut app = app_with(QueueLayout::Albums);
        app.settings.auto_follow_playing = true;
        page(&mut app, SlotListPageMessage::ScrollListBy(scrolled));
        app.suppress_next_auto_center = true;
        let mut tick = super::playback::make_playback_update();
        tick.song_id = Some("s4".to_string());
        tick.current_index = Some(4);
        tick.current_entry_id = Some(1004);
        let _ = app.handle_playback_state_updated(tick);
        assert!(!app.suppress_next_auto_center);
        assert_eq!(app.queue_page.follow_due(1004), followed);
    }
}

/// The Random sort arrives as a reload in a new order. Like the other sorts it
/// is shown around the playing song, not where that song was before.
#[test]
fn a_random_sort_centres_the_playing_song() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for layout in [QueueLayout::List, QueueLayout::Albums] {
        let mut app = app_with(layout);
        app.scrobble.tracked_song_id = Some("s10".to_string());
        app.queue_current.entry_id = Some(1010);
        app.queue_page.followed_entry = Some(1010);
        page(&mut app, SlotListPageMessage::ScrollListBy(300.0));

        let mut shuffled = rows();
        shuffled.reverse();
        let shuffled = crate::app_message::QueueLoaderMessage::Shuffled(shuffled);
        let _ = app.update(Message::QueueLoader(shuffled));
        assert_eq!(focused(&app), Some(89), "{layout:?}");
        assert!(
            app.queue_page.common.slot_list.shows_item(89, TOTAL),
            "{layout:?}"
        );
    }
}

/// Ctrl+D on a row the wheel left out of sight shows it first.
#[test]
fn ctrl_d_shows_a_row_out_of_sight_before_removing_it() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let key = || Message::Hotkey(crate::app_message::HotkeyMessage::RemoveFromQueue);
    for layout in [QueueLayout::List, QueueLayout::Albums] {
        let mut app = app_with(layout);
        page(
            &mut app,
            SlotListPageMessage::SetOffset(3, Modifiers::empty()),
        );
        page(&mut app, SlotListPageMessage::ScrollListBy(2000.0));
        let _ = app.update(key());
        assert_eq!(order(&app).len(), TOTAL, "{layout:?}");
        assert!(app.queue_page.common.slot_list.shows_item(3, TOTAL));
        let _ = app.update(key());
        assert!(!order(&app).contains(&1003), "{layout:?}");
        assert_eq!(order(&app).len(), TOTAL - 1, "{layout:?}");
    }
}

/// With Consume on, the played song leaves and the next one takes its index:
/// a tick that sees only the end of that still follows the new song.
#[test]
fn auto_follow_sees_a_new_song_on_the_same_index() {
    for layout in [QueueLayout::Slots, QueueLayout::Albums] {
        let mut app = app_with(layout);
        app.settings.auto_follow_playing = true;
        let mut tick = super::playback::make_playback_update();
        tick.current_index = Some(3);
        tick.current_entry_id = Some(1003);
        let _ = app.handle_playback_state_updated(tick);

        // A click-play waits for the change to its song, then lets it be.
        app.suppress_next_auto_center = true;
        let mut tick = super::playback::make_playback_update();
        tick.song_id = Some("s4".to_string());
        tick.current_index = Some(3);
        tick.current_entry_id = Some(1004);
        let _ = app.handle_playback_state_updated(tick);
        assert!(!app.suppress_next_auto_center, "{layout:?}");
        assert_eq!(app.queue_page.followed_entry, Some(1004), "{layout:?}");
    }
}

/// The slot list's guards against per-motion work, held for the list layouts:
/// the covers of the rows on show are asked for once, then a pointer moving
/// over them or dragging a row asks for nothing.
#[tokio::test]
async fn pointer_motion_fetches_no_covers() {
    for layout in [QueueLayout::List, QueueLayout::Albums] {
        let (mut app, db_path) = super::library::test_app_with_shell().await;
        app.screen = crate::Screen::Home;
        app.current_view = View::Queue;
        app.window.width = 1000.0;
        app.window.height = 800.0;
        app.settings.queue_layout = layout;
        let mut songs = rows();
        for song in &mut songs {
            song.artwork_url = "http://localhost/cover".to_string();
        }
        app.library.queue_songs = songs.into();
        app.resync_slot_counts();

        let hover = |slot_index| {
            Message::Queue(QueueMessage::SlotList(SlotListPageMessage::HoverEnterSlot(
                HoveredSlot::Item {
                    slot_index,
                    item_index: slot_index,
                    items_len: TOTAL,
                },
            )))
        };
        let first = app.update(hover(1));
        assert!(first.units() >= 1, "{layout:?}: the rows on show, once");
        for slot in 2..6 {
            assert_eq!(app.update(hover(slot)).units(), 0, "{layout:?} hover");
        }

        app.queue_page.drag_source = Some(vec![1003]);
        for y in [300.0, 310.0, 320.0] {
            let task = app.update(Message::Queue(QueueMessage::DragReorder(
                DragEvent::Dragged {
                    cursor: Point::new(120.0, y),
                    edge: EdgeZone::None,
                    target_slot: 4,
                },
            )));
            assert_eq!(task.units(), 0, "{layout:?} drag");
        }
        let _ = std::fs::remove_file(db_path);
    }
}

/// Holding a dragged row at an edge scrolls the list; away from the edges,
/// and once the drag is over, it stays put.
#[test]
fn only_a_drag_held_at_an_edge_scrolls_the_list() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for layout in [QueueLayout::List, QueueLayout::Albums] {
        let mut app = app_with(layout);
        app.queue_page.drag_source = Some(vec![1003]);
        let _ = app.tick_within_list_autoscroll();
        assert_eq!(scroll(&app), 0.0, "{layout:?}: no edge");

        app.queue_page.drag_edge = EdgeZone::Bottom;
        let _ = app.tick_within_list_autoscroll();
        let down = scroll(&app);
        assert!(down > 0.0, "{layout:?}: bottom edge");

        app.queue_page.drag_edge = EdgeZone::Top;
        let _ = app.tick_within_list_autoscroll();
        assert!(scroll(&app) < down, "{layout:?}: top edge");

        app.queue_page.drag_edge = EdgeZone::Bottom;
        app.queue_page.drag_source = None;
        let before = scroll(&app);
        let _ = app.tick_within_list_autoscroll();
        assert_eq!(scroll(&app), before, "{layout:?}: drag over");
    }
}

/// Every song change reloads the queue. The ticks stay on their songs, a song
/// that left takes its tick along, and Ctrl+D takes the ticked songs, never
/// the playing one under the highlight.
#[test]
fn ticks_stay_on_their_songs_through_a_song_change() {
    for layout in [QueueLayout::Slots, QueueLayout::List, QueueLayout::Albums] {
        let mut app = app_with(layout);
        for row in [0, 20, 30] {
            page(&mut app, SlotListPageMessage::SelectionToggle(row));
        }
        // Consume drops the played first song; the next one plays and is
        // followed.
        load(&mut app, rows().split_off(1));
        let _ = app.update(Message::Queue(QueueMessage::FocusCurrentPlaying(
            1001, true,
        )));
        assert_eq!(ticked(&app), [1020, 1030], "{layout:?}");

        let _ = app.handle_remove_from_queue();
        let left = order(&app);
        assert_eq!(left.len(), TOTAL - 3, "{layout:?}");
        assert!(left.contains(&1001), "{layout:?}");
        assert!(!left.contains(&1020) && !left.contains(&1030));
    }
}

/// The last tick left is still a tick after the jump to the next song, also
/// when it was the row clicked last.
#[test]
fn the_last_tick_is_not_taken_for_a_click() {
    for layout in [QueueLayout::Slots, QueueLayout::List, QueueLayout::Albums] {
        let mut app = app_with(layout);
        for (row, keys) in [(0, Modifiers::empty()), (3, Modifiers::CTRL)] {
            page(&mut app, SlotListPageMessage::SetOffset(row, keys));
        }
        load(&mut app, rows().split_off(1));
        let _ = app.update(Message::Queue(QueueMessage::FocusCurrentPlaying(
            1001, true,
        )));
        assert_eq!(ticked(&app), [1003], "{layout:?}");
    }
}

/// A row dragged outside the selection becomes the selection: the row clicked
/// or ticked before it is let go, so Ctrl+D takes the song just dragged.
#[test]
fn ctrl_d_after_a_drag_takes_the_dragged_song() {
    for (layout, before) in [
        (QueueLayout::Slots, SlotListPageMessage::SelectionToggle(0)),
        (
            QueueLayout::Slots,
            SlotListPageMessage::SetOffset(0, Modifiers::empty()),
        ),
        (QueueLayout::List, SlotListPageMessage::SelectionToggle(0)),
    ] {
        let mut app = app_with(layout);
        page(&mut app, before);
        for event in [
            DragEvent::Picked { index: 2 },
            DragEvent::Dropped {
                index: 2,
                target_index: 1,
            },
        ] {
            let _ = app.update(Message::Queue(QueueMessage::DragReorder(event)));
        }
        assert_eq!(order(&app)[1], 1002, "{layout:?}");
        let _ = app.handle_remove_from_queue();
        let left = order(&app);
        assert!(!left.contains(&1002), "{layout:?}");
        assert_eq!(left.len(), TOTAL - 1, "{layout:?}");
    }
}

/// Songs dragged together stay ticked where they land, with the cursor on the
/// first, through a reload too: Ctrl+D then takes them and nothing else.
#[test]
fn songs_dragged_together_stay_ticked() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for layout in [QueueLayout::Slots, QueueLayout::List, QueueLayout::Albums] {
        for down in [false, true] {
            let case = format!("{layout:?}, down {down}");
            let mut app = app_with(layout);
            let rows = |app: &Nokkvi| match app.queue_page.common.slot_list.list() {
                Some(list) => list.viewport().visible_rows().len(),
                None => app.queue_page.common.slot_list.slot_count,
            };
            let slot = |app: &Nokkvi, item: usize| {
                let list = &app.queue_page.common.slot_list;
                (0..rows(app))
                    .find(|&slot| list.items_at_slot(slot, TOTAL) == Some(item..item + 1))
                    .expect("the song's row")
            };
            for item in [1, 3] {
                page(&mut app, SlotListPageMessage::SelectionToggle(item));
            }
            let index = slot(&app, 3);
            let target_index = if down { slot(&app, 5) } else { slot(&app, 0) };
            for event in [
                DragEvent::Picked { index },
                DragEvent::Dropped {
                    index,
                    target_index,
                },
            ] {
                let _ = app.update(Message::Queue(QueueMessage::DragReorder(event)));
            }
            let start = if down { 3 } else { 0 };
            assert_eq!(order(&app)[start..start + 2], [1001, 1003], "{case}");
            assert_eq!(ticked(&app), [1001, 1003], "{case}");
            assert_eq!(focused(&app), Some(start), "{case}");

            let songs = app.library.queue_songs.iter().cloned().collect();
            load(&mut app, songs);
            assert_eq!(ticked(&app), [1001, 1003], "{case}: after a reload");
            let _ = app.update(Message::Hotkey(HotkeyMessage::RemoveFromQueue));
            let left = order(&app);
            assert_eq!(left.len(), TOTAL - 2, "{case}");
            assert!(!left.contains(&1001) && !left.contains(&1003), "{case}");
        }
    }
}

/// After any drop the dropped songs show, the block as far as it fits, clear
/// of the held header: mid-list, at the end, on the gap at either edge and on
/// the held header. A drop that shows them already scrolls nothing.
#[test]
fn dropped_songs_show_wherever_they_land() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut hidden = Vec::new();
    for layout in [QueueLayout::List, QueueLayout::Albums] {
        for block in [1, 5] {
            // Where the list is at the pick, then the scroll to the drop.
            for (from, by, onto) in [
                (317.0, 1203.0, "bottom"),
                (2017.0, -1203.0, "top"),
                (317.0, 9999.0, "bottom"),
                (2017.0, -1203.0, "held"),
                (817.0, 0.0, "middle"),
                (917.0, 0.0, "middle"),
                (1017.0, 0.0, "middle"),
            ] {
                let case = format!("{layout:?}, {block} from {from} by {by} to the {onto}");
                if onto == "held" && layout == QueueLayout::List {
                    continue;
                }
                let mut app = app_with(layout);
                if onto == "middle" {
                    // Room below the block at every row height.
                    (app.window.width, app.window.height) = (3000.0, 1600.0);
                    app.resync_slot_counts();
                }
                let drag = |app: &mut Nokkvi, event| {
                    let _ = app.update(Message::Queue(QueueMessage::DragReorder(event)));
                };
                page(&mut app, SlotListPageMessage::ScrollListBy(from));
                let start = list(&app).viewport().visible_rows().start;
                let index = (2..)
                    .find(|slot| {
                        let row = list(&app).viewport().layout().rows()[start + slot];
                        matches!(row, ListRow::Song(_))
                    })
                    .expect("a song's row");
                let item = list(&app).viewport().layout().item_at_row(start + index);
                let moved: Vec<u64> = order(&app)[item..item + block].to_vec();
                if block > 1 {
                    let ticks = (item..item + block).collect();
                    app.queue_page.common.slot_list.selected_indices = ticks;
                }
                drag(&mut app, DragEvent::Picked { index });
                page(&mut app, SlotListPageMessage::ScrollListBy(by));
                let rows = list(&app).viewport().visible_rows();
                let target_index = match onto {
                    "bottom" => rows.len(),
                    "top" => 0,
                    "held" => HELD_SLOT,
                    // Past the song after the block, headers between or not.
                    _ => (index..rows.len())
                        .find(|slot| {
                            let layout = list(&app).viewport().layout();
                            layout.item_at_row(rows.start + slot) > item + block
                        })
                        .expect("a row further down"),
                };
                let before = scroll(&app);
                drag(
                    &mut app,
                    DragEvent::Dropped {
                        index,
                        target_index,
                    },
                );
                let at = order(&app).iter().position(|e| *e == moved[0]).expect("it");
                assert_ne!(at, item, "{case}: it moved");
                assert_eq!(order(&app)[at..at + block], moved, "{case}");
                let view = list(&app).viewport();
                if !(at..at + block).all(|song| view.shows_song(song)) {
                    hidden.push(case);
                } else if onto == "middle" {
                    assert_eq!(scroll(&app), before, "{case}: shown already");
                }
            }
        }
    }
    assert!(hidden.is_empty(), "out of sight: {hidden:#?}");
}

/// A song wholly behind the header held at the top is out of sight too, and so
/// is one below the bottom edge whose own header still shows.
#[test]
fn a_song_behind_a_header_is_out_of_sight() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with(QueueLayout::Albums);
    for (song, on_top) in [(50, true), (50, false)] {
        page(
            &mut app,
            SlotListPageMessage::SetOffset(song, Modifiers::empty()),
        );
        let y = {
            let view = list(&app).viewport();
            let rows = view.layout().rows();
            let row = rows.iter().position(|row| *row == ListRow::Song(song));
            let row = row.expect("the song's row");
            f64::from(view.row_y(row)) + view.scroll()
        };
        // Its top at the window's top, under the held header, or at the
        // window's bottom, under its own.
        let below = f64::from(list(&app).viewport().height());
        let to = if on_top { y } else { y - below } - scroll(&app);
        page(&mut app, SlotListPageMessage::ScrollListBy(to as f32));
        assert!(!app.queue_page.common.slot_list.shows_item(song, TOTAL));
        let key = || Message::Hotkey(crate::app_message::HotkeyMessage::RemoveFromQueue);
        let before = order(&app).len();
        let _ = app.update(key());
        assert_eq!(order(&app).len(), before, "shown first");
        assert!(app.queue_page.common.slot_list.shows_item(song, TOTAL));
        let _ = app.update(key());
        assert_eq!(order(&app).len(), before - 1, "then removed");
    }
}

/// Songs taken out above the cursor leave it on its song.
#[test]
fn removing_a_song_above_keeps_the_cursor_on_its_song() {
    for layout in [QueueLayout::List, QueueLayout::Albums] {
        let mut app = app_with(layout);
        page(
            &mut app,
            SlotListPageMessage::SetOffset(9, Modifiers::empty()),
        );
        let remove = QueueMessage::ContextMenuAction(2, QueueContextEntry::RemoveFromQueue);
        let _ = app.update(Message::Queue(remove));
        assert_eq!(focused(&app).map(|row| order(&app)[row]), Some(1009));
        let gone = std::iter::once(1000).collect();
        let _ = app.handle_queue_duplicates_removed(gone);
        assert_eq!(focused(&app).map(|row| order(&app)[row]), Some(1009));
    }
}

/// A roulette spin moves the list every frame and paces its own cover
/// fetches; the rows it stops on are fetched when it is over.
#[test]
fn a_roulette_spin_fetches_covers_at_its_own_pace() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    use crate::app_message::RouletteMessage;

    let mut app = app_with(QueueLayout::List);
    let _ = app.handle_roulette_message(RouletteMessage::Start(View::Queue));
    app.queue_page.common.slot_list.centre_offset(60, TOTAL);
    app.resync_slot_counts();
    assert!(app.cover_new_queue_rows().is_none());
    app.roulette = None;
    assert!(app.cover_new_queue_rows().is_some());
}

/// Shift+Down on an album selected by its header moves the album past the next
/// one whole, and it stays selected for the next press.
#[test]
fn shift_down_moves_a_selected_album_past_the_next() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with(QueueLayout::Albums);
    let album = SlotListPageMessage::SelectRange(10..20, Modifiers::empty());
    page(&mut app, album);
    let album: Vec<u64> = (1010..1020).collect();
    for start in [20, 30] {
        let _ = app.handle_move_track(false);
        app.resync_slot_counts();
        assert_eq!(order(&app)[start..start + 10], album);
        assert_eq!(ticked(&app), album);
        assert_eq!(list(&app).viewport().layout().groups().len(), ALBUMS);
        assert!(app.queue_page.common.slot_list.shows_item(start + 9, TOTAL));
        assert_eq!(focused(&app), Some(start), "Enter plays its first song");
    }
    for _ in 0..5 {
        let _ = app.handle_move_track(true);
        app.resync_slot_counts();
    }
    assert_eq!(order(&app)[..10], album, "up to the top and no further");
}

/// Restore Order undoes every sort since the queue came in, a move by hand
/// included, and is offered only while there is something to undo.
#[test]
fn restore_order_puts_the_queue_back() {
    for layout in [QueueLayout::Slots, QueueLayout::List, QueueLayout::Albums] {
        let mut app = app_with(layout);
        let send = |app: &mut Nokkvi, message| {
            let _ = app.update(Message::Queue(message));
        };
        let before = order(&app);
        assert!(app.queue_page.order_before_sort.is_none());
        app.queue_page.common.sort_ascending = false;
        send(
            &mut app,
            QueueMessage::SortModeSelected(QueueSortMode::Title),
        );
        let _ = app.handle_move_track(false);
        send(
            &mut app,
            QueueMessage::SortModeSelected(QueueSortMode::Album),
        );
        assert_ne!(order(&app), before, "{layout:?}");

        let mut reloaded = Vec::clone(&app.library.queue_songs);
        reloaded.retain(|song| song.entry_id != before[4]);
        let _ = app.handle_queue_loaded(Ok(reloaded));
        send(&mut app, QueueMessage::RestoreOrder);
        let mut left = before.clone();
        left.remove(4);
        assert_eq!(order(&app), left, "{layout:?}");
        assert!(app.queue_page.order_before_sort.is_none());
        assert!(!app.queue_page.queue_sorted);
    }
}

/// The app on a real backend holding songs `s0`.., the first one current.
async fn app_on_backend(
    layout: QueueLayout,
    count: usize,
) -> (Nokkvi, Backend, std::path::PathBuf) {
    let (shelled, db_path) = super::library::test_app_with_shell().await;
    let shell = shelled.app_service.clone().expect("shell");
    let _ = shell
        .queue()
        .set_queue(backend_songs(0..count), Some(0))
        .await;
    let mut app = app_with(layout);
    app.app_service = Some(shell.clone());
    let rows = shell.queue().rows().await;
    load(&mut app, rows);
    (app, shell, db_path)
}

/// Songs whose titles are in another order than their numbers.
fn backend_songs(numbers: std::ops::Range<usize>) -> Vec<nokkvi_data::types::song::Song> {
    numbers
        .map(|i| {
            serde_json::from_value(serde_json::json!({
                "id": format!("s{i}"),
                "title": format!("Song {:03}", (i * 37) % 101),
                "artist": "Artist",
                "album": format!("Album {i}"),
                "albumId": format!("a{i}"),
                "duration": 100,
            }))
            .expect("song")
        })
        .collect()
}

type Backend = nokkvi_data::backend::app_service::AppService;

/// The backend's rows, the row it plays, and the order it plays them in.
async fn backend_rows(shell: &Backend) -> (Vec<u64>, Option<u64>, Vec<u64>) {
    let qm = shell.queue().queue_manager();
    let qm = qm.lock().await;
    let rows: Vec<u64> = qm.rows().iter().map(|row| row.entry_id).collect();
    let current = qm.current_index().map(|at| rows[at]);
    let plays = qm.get_queue().order.iter().map(|&at| rows[at]).collect();
    (rows, current, plays)
}

/// Wait until the backend holds the songs shown in the order shown, and return
/// whether it came to. Rows only one of them has yet (a page of a play, a
/// consumed song) are left out.
async fn backend_follows(app: &Nokkvi, shell: &Backend) -> bool {
    for wait in 0..200 {
        // What an update spawned runs on this thread.
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        let (mut held, ..) = backend_rows(shell).await;
        let mut shown = order(app);
        shown.retain(|entry| held.contains(entry));
        held.retain(|entry| shown.contains(entry));
        if held == shown {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(wait.min(5))).await;
    }
    false
}

/// Shift+Down on one song moves that song in the backend too, while rows the
/// Queue has not loaded yet sit among the ones it shows.
#[tokio::test]
async fn shift_down_moves_the_same_song_in_the_backend() {
    let (mut app, shell, db_path) = app_on_backend(QueueLayout::Slots, 4).await;
    // A page of a large play lands; the Queue shows it at its next reload.
    let _ = shell.queue().add_songs(backend_songs(4..12)).await;
    let sort = QueueMessage::SortModeSelected(QueueSortMode::Title);
    let _ = app.update(Message::Queue(sort));
    assert!(backend_follows(&app, &shell).await);
    page(
        &mut app,
        SlotListPageMessage::SetOffset(1, Modifiers::empty()),
    );
    let _ = app.handle_move_track(false);
    assert!(backend_follows(&app, &shell).await);
    let _ = std::fs::remove_file(db_path);
}

/// Moving from a row onto the held header keeps a drop target: the header's
/// enter comes first and the row's exit last.
#[tokio::test]
async fn moving_onto_the_held_header_keeps_a_drop_target() {
    let mut ui = Ui::new(app_with(QueueLayout::Albums)).await;
    let top = ui.top();
    page(&mut ui.app, SlotListPageMessage::ScrollListBy(900.0));
    let header = list(&ui.app).viewport().layout().metrics().header;
    ui.move_to(top + header + 5.0);
    assert!(ui.hovered().is_some_and(|row| row.slot_index() < HELD_SLOT));
    ui.move_to(top + header - 10.0);
    let over = ui.hovered().expect("over the held header");
    assert_eq!(over.slot_index(), HELD_SLOT);
}

/// The toolbar's button writes the setting the Settings row shows, so the
/// rows are built again on the next visit.
#[test]
fn the_layout_button_marks_the_settings_rows_stale() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = scattered(QueueLayout::Slots);
    app.settings_page.config_dirty = false;
    let _ = app.update(Message::Queue(QueueMessage::SetLayout(QueueLayout::List)));
    assert!(app.settings_page.config_dirty);
}

/// Shift+Down onto the last shown row, while the backend holds rows the Queue
/// has not loaded: the song goes below its neighbour, not to the very end.
#[tokio::test]
async fn shift_down_onto_the_last_shown_row_stays_above_what_is_not_loaded() {
    let (mut app, shell, db_path) = app_on_backend(QueueLayout::Slots, 4).await;
    let _ = shell.queue().add_songs(backend_songs(4..8)).await;
    page(
        &mut app,
        SlotListPageMessage::SetOffset(2, Modifiers::empty()),
    );
    let _ = app.handle_move_track(false);
    assert!(backend_follows(&app, &shell).await);
    let rows = shell.queue().rows().await;
    let held: Vec<&str> = rows.iter().map(|song| song.id.as_str()).collect();
    assert_eq!(held, ["s0", "s1", "s3", "s2", "s4", "s5", "s6", "s7"]);
    let _ = std::fs::remove_file(db_path);
}

/// The rows a scrollbar drag stops on get their covers, also when a wheel
/// notch that shows no other row follows within the settle time.
#[tokio::test]
async fn a_wheel_notch_after_a_seek_keeps_the_covers() {
    for layout in [QueueLayout::List, QueueLayout::Albums] {
        let (mut app, db_path) = super::library::test_app_with_shell().await;
        app.screen = crate::Screen::Home;
        app.current_view = View::Queue;
        app.window.width = 1000.0;
        app.window.height = 800.0;
        app.settings.queue_layout = layout;
        let mut songs = rows();
        for song in &mut songs {
            song.artwork_url = "http://localhost/cover".to_string();
        }
        app.library.queue_songs = songs.into();
        let _ = app.update(Message::NoOp);
        assert!(!app.artwork.album_art_pending.contains("a9"));
        page(&mut app, SlotListPageMessage::ScrollListTo(1.0));
        let timer = app.queue_page.common.slot_list.scroll_generation_id;
        page(&mut app, SlotListPageMessage::ScrollListBy(90.0));
        let settled = crate::app_message::SlotListMessage::SeekSettled(View::Queue, timer);
        let _ = app.update(Message::SlotList(settled));
        assert!(app.artwork.album_art_pending.contains("a9"), "{layout:?}");
        let _ = std::fs::remove_file(db_path);
    }
}

/// The step between the two lists keeps a cursor that shows on show.
#[test]
fn switching_between_the_lists_keeps_the_cursor_on_show() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut lost = Vec::new();
    for (from, to) in [
        (QueueLayout::List, QueueLayout::Albums),
        (QueueLayout::Albums, QueueLayout::List),
    ] {
        for cursor in 30..60 {
            let mut app = app_with(from);
            page(&mut app, SlotListPageMessage::ScrollListBy(1600.0));
            if !app.queue_page.common.slot_list.shows_item(cursor, TOTAL) {
                continue;
            }
            page(
                &mut app,
                SlotListPageMessage::SetOffset(cursor, Modifiers::empty()),
            );
            app.settings.queue_layout = to;
            app.resync_slot_counts();
            if !app.queue_page.common.slot_list.shows_item(cursor, TOTAL) {
                lost.push((to, cursor));
            }
        }
    }
    assert!(lost.is_empty(), "out of sight: {lost:?}");
}

/// Ctrl+D takes no song that is wholly behind the held header, whatever the
/// scale leaves of it in rounding.
#[test]
fn ctrl_d_at_a_scale_takes_no_song_behind_the_header() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for scale in [1.0, 1.05, 1.1, 1.25] {
        let mut app = app_with(QueueLayout::Albums);
        app.settings.ui_scale = scale;
        app.resync_slot_counts();
        page(
            &mut app,
            SlotListPageMessage::SetOffset(43, Modifiers::empty()),
        );
        let to = {
            let view = list(&app).viewport();
            let rows = view.layout().rows();
            let next = rows
                .iter()
                .position(|r| *r == ListRow::Song(44))
                .expect("row");
            view.row_y(next) - view.layout().metrics().header
        };
        page(&mut app, SlotListPageMessage::ScrollListBy(to));
        let key = crate::app_message::HotkeyMessage::RemoveFromQueue;
        let _ = app.update(Message::Hotkey(key));
        assert_eq!(order(&app).len(), TOTAL, "removed unseen at {scale}");
    }
}

/// Play Next on the album that is playing moves its other songs and leaves the
/// playing one current: taken along, the row after it showed as playing.
#[tokio::test]
async fn play_next_on_the_playing_album_leaves_the_playing_song() {
    let (mut app, shell, db_path) = app_on_backend(QueueLayout::Albums, 4).await;
    let rows = order(&app);
    app.queue_current.entry_id = Some(rows[0]);
    let said = |app: &Nokkvi| app.toast.current().map(|toast| toast.message.clone());
    let play_next = |rows| QueueMessage::AlbumMenuAction(rows, QueueContextEntry::PlayNext);

    let _ = app.update(Message::Queue(play_next(0..1)));
    assert_eq!(
        said(&app).as_deref(),
        Some("That song is already the current one")
    );
    let _ = app.update(Message::Queue(play_next(0..3)));
    assert_eq!(said(&app).as_deref(), Some("2 songs will play next"));

    // As the task the menu returned does it, the UI's idea of the playing row
    // a song behind.
    shell.play_next_in_queue(vec![rows[0], rows[3]]).await;
    let held: Vec<u64> = shell
        .queue()
        .rows()
        .await
        .iter()
        .map(|s| s.entry_id)
        .collect();
    assert_eq!(held, [rows[0], rows[3], rows[1], rows[2]]);
    assert_eq!(shell.queue().current_index().await, Some(0));
    let _ = std::fs::remove_file(db_path);
}

/// Songs queued after the first sort keep the order they were queued in when a
/// second sort, a Group Albums or a Random after them is undone.
#[test]
fn restore_order_keeps_songs_queued_since_in_the_order_they_came() {
    let sort = |app: &mut Nokkvi| {
        let title = QueueMessage::SortModeSelected(QueueSortMode::Title);
        let _ = app.update(Message::Queue(title));
    };
    let group = |app: &mut Nokkvi| {
        let _ = app.update(Message::Queue(QueueMessage::GroupAlbums));
    };
    let random = |app: &mut Nokkvi| {
        let _ = app.dispatch_random_queue_shuffle();
        let mut songs = Vec::clone(&app.library.queue_songs);
        songs.reverse();
        let shuffled = QueueLoaderMessage::Shuffled(songs);
        let _ = app.update(Message::QueueLoader(shuffled));
    };
    // The later songs come with their albums scattered, or grouping would leave
    // them in the order they came.
    let mut all = rows();
    let late = all.split_off(40);
    all.extend(late.iter().step_by(2).cloned());
    all.extend(late.iter().skip(1).step_by(2).cloned());
    for second in [sort as fn(&mut Nokkvi), group, random] {
        let mut app = app_with(QueueLayout::List);
        app.queue_page.common.sort_ascending = false;
        let queued: Vec<u64> = all.iter().map(|song| song.entry_id).collect();
        load(&mut app, all[..40].to_vec());
        sort(&mut app);
        let mut more = Vec::clone(&app.library.queue_songs);
        more.extend_from_slice(&all[40..]);
        load(&mut app, more);
        let before = order(&app);
        second(&mut app);
        assert_ne!(order(&app), before);
        let _ = app.update(Message::Queue(QueueMessage::RestoreOrder));
        assert_eq!(order(&app), queued);
    }
}

/// Continue with an instant mix keeps the playing row and brings a new queue,
/// which has no older order to go back to.
#[test]
fn restore_order_is_gone_once_a_mix_replaces_all_but_the_playing_song() {
    let mut app = app_with(QueueLayout::List);
    app.queue_page.common.sort_ascending = false;
    let title = QueueMessage::SortModeSelected(QueueSortMode::Title);
    let _ = app.update(Message::Queue(title));
    assert!(app.queue_page.order_before_sort.is_some());
    let mut mix = rows()[..6].to_vec();
    for song in &mut mix[1..] {
        song.entry_id += 5000;
    }
    load(&mut app, mix);
    assert!(app.queue_page.order_before_sort.is_none());
}

/// Six songs of three albums, none beside another of its own.
fn scattered(layout: QueueLayout) -> Nokkvi {
    let mut app = app_with(layout);
    let mut songs = rows();
    songs.truncate(6);
    for (song, album) in songs.iter_mut().zip(["a", "b", "a", "c", "b", "a"]) {
        song.album_id = album.into();
    }
    app.library.queue_songs = songs.into();
    app.resync_slot_counts();
    app
}

fn pick_layout(app: &mut Nokkvi, layout: QueueLayout) {
    let mut settings = app.settings.clone();
    settings.queue_layout = layout;
    let effect = nokkvi_data::services::settings_tables::SettingsSideEffect::None;
    let _ = app.finish_general_setting(false, effect, settings);
}

fn play(app: &mut Nokkvi, row: usize) {
    let song = &app.library.queue_songs[row];
    app.scrobble.tracked_song_id = Some(song.id.clone());
    app.queue_current.entry_id = Some(song.entry_id);
}

fn hints(app: &Nokkvi) -> usize {
    let toasts = app.toast.toasts.iter();
    toasts.filter(|t| t.message.contains("scattered")).count()
}

/// Picking a layout never moves a song: it only says where to group albums
/// when Albums finds them scattered.
#[test]
fn picking_a_layout_never_moves_a_song() {
    // The load writes every theme atomic other tests read.
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = scattered(QueueLayout::Slots);
    let before = order(&app);
    for (layout, said) in [
        (QueueLayout::List, 0),
        (QueueLayout::Albums, 1),
        // Any other setting, with Albums on.
        (QueueLayout::Albums, 1),
        (QueueLayout::Slots, 1),
    ] {
        pick_layout(&mut app, layout);
        assert_eq!(order(&app), before, "{layout:?}");
        assert_eq!(hints(&app), said, "{layout:?}");
    }
    assert!(app.queue_page.order_before_sort.is_none());

    // Whole albums need no hint.
    let mut app = app_with(QueueLayout::Slots);
    pick_layout(&mut app, QueueLayout::Albums);
    assert_eq!(hints(&app), 0);
}

/// The first queue that comes in scattered says so, and no later one: every
/// mix is. A reload, a song added to it and the queue a launch brings back
/// say nothing.
#[test]
fn a_new_queue_in_albums_hints_at_scattered_albums() {
    let mut app = scattered(QueueLayout::Albums);
    let songs = Vec::clone(&app.library.queue_songs);
    let mut more = songs.clone();
    more.push(rows().remove(40));
    let _ = app.handle_queue_loaded(Ok(more));
    assert_eq!(hints(&app), 0);
    let mut other = songs.clone();
    for song in &mut other {
        song.entry_id += 5000;
    }
    let before: Vec<u64> = other.iter().map(|song| song.entry_id).collect();
    let _ = app.handle_queue_loaded(Ok(other.clone()));
    assert_eq!(hints(&app), 1);
    assert_eq!(order(&app), before);
    app.toast.toasts.clear();
    for song in &mut other {
        song.entry_id += 5000;
    }
    let _ = app.handle_queue_loaded(Ok(other));
    assert_eq!(hints(&app), 0, "a second mix");

    let mut app = app_with(QueueLayout::Albums);
    app.library.queue_songs = Vec::new().into();
    let _ = app.handle_queue_loaded(Ok(songs));
    assert_eq!(hints(&app), 0);
}

/// Group Albums brings each album together where its first song is, and
/// Restore Order leads back to the exact order, whatever played since.
#[test]
fn group_albums_and_restore_order() {
    let send = |app: &mut Nokkvi, message| {
        let _ = app.update(Message::Queue(message));
    };
    let mut app = scattered(QueueLayout::Albums);
    let said = |app: &Nokkvi| app.toast.current().expect("a toast").message.clone();
    let before = order(&app);
    send(&mut app, QueueMessage::GroupAlbums);
    assert_eq!(order(&app), [1000, 1002, 1005, 1001, 1004, 1003]);
    assert_eq!(said(&app), "Songs grouped by album");
    send(&mut app, QueueMessage::GroupAlbums);
    assert_eq!(said(&app), "Albums are already grouped");
    send(&mut app, QueueMessage::RestoreOrder);
    assert_eq!(order(&app), before);
    assert_eq!(said(&app), "Queue order restored");

    // Song 1001 plays: what is to come stays below it.
    play(&mut app, 1);
    send(&mut app, QueueMessage::GroupAlbums);
    assert_eq!(order(&app), [1000, 1001, 1004, 1002, 1005, 1003]);
    // Album a stays on both sides of it, and the toast says why.
    for start in ["Songs grouped by album. ", "Nothing to group: "] {
        assert!(said(&app).starts_with(start), "{}", said(&app));
        assert!(said(&app).ends_with("stays in two parts."));
        send(&mut app, QueueMessage::GroupAlbums);
    }
    play(&mut app, 2);
    // Grouping again keeps the first order.
    send(&mut app, QueueMessage::GroupAlbums);
    send(&mut app, QueueMessage::RestoreOrder);
    assert_eq!(order(&app), before);
}

/// Under shuffle each album comes together whole, still without putting a
/// song from below the playing one above it: turning shuffle off plays on
/// down the rows.
#[test]
fn grouping_under_shuffle_skips_nothing_once_shuffle_is_off() {
    let mut app = scattered(QueueLayout::Albums);
    app.modes.random = true;
    play(&mut app, 1);
    let _ = app.update(Message::Queue(QueueMessage::GroupAlbums));
    assert_eq!(order(&app), [1001, 1004, 1000, 1002, 1005, 1003]);
}

/// Another queue has nothing to go back to.
#[test]
fn a_replaced_queue_forgets_the_order_before_the_sort() {
    let mut app = app_with(QueueLayout::Albums);
    app.queue_page.common.sort_ascending = false;
    app.apply_queue_sort(QueueSortMode::Title, false);
    assert!(app.queue_page.order_before_sort.is_some());
    let mut other = rows();
    for song in &mut other {
        song.entry_id += 5000;
    }
    let _ = app.handle_queue_loaded(Ok(other));
    assert!(app.queue_page.order_before_sort.is_none());
}

/// Ticked songs move one row at a time, in every layout.
#[test]
fn shift_up_moves_the_ticked_songs_together() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for layout in [QueueLayout::Slots, QueueLayout::List, QueueLayout::Albums] {
        let mut app = app_with(layout);
        for row in [22, 23] {
            page(&mut app, SlotListPageMessage::SelectionToggle(row));
        }
        let _ = app.handle_move_track(true);
        app.resync_slot_counts();
        assert_eq!(order(&app)[20..25], [1020, 1022, 1023, 1021, 1024]);
        assert_eq!(ticked(&app), [1022, 1023], "{layout:?}");
        assert_eq!(focused(&app), Some(21), "{layout:?}");
    }
}

fn load(app: &mut Nokkvi, songs: Vec<QueueSongUIViewData>) {
    let loaded = QueueLoaderMessage::Loaded(Ok(songs));
    let _ = app.update(Message::QueueLoader(loaded));
}

/// The songs ticked beyond a plain click's marker, in the order shown.
fn ticked(app: &Nokkvi) -> Vec<u64> {
    let shown = app.filter_queue_songs();
    let rows = app.queue_page.common.activation_batch();
    rows.unwrap_or_default()
        .into_iter()
        .map(|row| shown.get(row).expect("a ticked row that shows").entry_id)
        .collect()
}

/// A small repeatable random source, so a failure names a seed to run again.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number below `n` (0 for an empty range).
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }
}

/// What must hold after any message, whatever came before it.
fn check(app: &Nokkvi, trail: &str) {
    let shown = app.filter_queue_songs().len();
    let slots = &app.queue_page.common.slot_list;
    assert!(
        slots.viewport_offset < shown.max(1),
        "cursor {} of {shown} rows: {trail}",
        slots.viewport_offset
    );
    let marked = slots.selected_offset.iter().chain(&slots.anchor_index);
    for row in marked.chain(&slots.selected_indices) {
        assert!(*row < shown, "row {row} marked of {shown}: {trail}");
    }

    let mut entries = order(app);
    let all = entries.len();
    entries.sort_unstable();
    entries.dedup();
    assert_eq!(entries.len(), all, "a row twice: {trail}");

    let Some(list) = slots.list() else {
        assert_eq!(app.settings.queue_layout, QueueLayout::Slots, "{trail}");
        return;
    };
    let view = list.viewport();
    assert_eq!(view.layout().item_count(), shown, "stale rows: {trail}");
    // The end is the exact one rounded to a whole screen pixel.
    let pixel = f64::from(view.layout().metrics().pixel);
    assert!(
        view.scroll() >= 0.0 && view.scroll() < view.max_scroll() + pixel,
        "scrolled to {} of {}: {trail}",
        view.scroll(),
        view.max_scroll()
    );
    assert!(view.visible_items().end <= shown, "{trail}");
    if shown > 0 && view.height() > 0.0 {
        assert!(!view.visible_rows().is_empty(), "a blank list: {trail}");
    }
}

/// Thousands of random moves in any order (scroll, step, click, tick, search,
/// sort, remove, drag, resize, change layout, change song, reload), checked
/// after each. A failure prints its seed and the moves that led there.
#[test]
fn random_moves_never_leave_the_list_broken() {
    const LAYOUTS: [QueueLayout; 3] = [QueueLayout::Slots, QueueLayout::List, QueueLayout::Albums];
    const KEYS: [Modifiers; 3] = [Modifiers::empty(), Modifiers::CTRL, Modifiers::SHIFT];
    const SEARCHES: [&str; 5] = ["", "", "Song 1", "Album 3", "nothing has this"];

    // Row heights and bars are process-wide, and other tests change them.
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();

    for seed in 0..60 {
        let mut dice = Dice(seed);
        let mut app = app_with(dice.pick(&LAYOUTS));
        app.settings.auto_follow_playing = dice.below(2) == 0;
        let mut fresh = 5000;
        let mut trail = format!("seed {seed}");
        for _ in 0..150 {
            let shown = app.filter_queue_songs().len();
            let row = dice.below(shown);
            let keys = dice.pick(&KEYS);
            let step = dice.below(27);
            trail.push_str(&format!(" | {step}:{row}"));
            match step {
                0 => page(&mut app, SlotListPageMessage::NavigateUp),
                1 => page(&mut app, SlotListPageMessage::NavigateDown),
                2 => {
                    let pixels = dice.below(6000) as f32 - 3000.0;
                    page(&mut app, SlotListPageMessage::ScrollListBy(pixels));
                }
                3 => {
                    let share = dice.below(101) as f32 / 100.0;
                    page(&mut app, SlotListPageMessage::ScrollListTo(share));
                }
                4 | 5 => page(&mut app, SlotListPageMessage::SetOffset(row, keys)),
                6 | 7 => page(&mut app, SlotListPageMessage::SelectionToggle(row)),
                8 => page(&mut app, SlotListPageMessage::SelectAllToggle),
                9 => {
                    let end = (row + 1 + dice.below(12)).min(shown);
                    page(&mut app, SlotListPageMessage::SelectRange(row..end, keys));
                }
                10 => {
                    let query = dice.pick(&SEARCHES).to_string();
                    page(&mut app, SlotListPageMessage::SearchQueryChanged(query));
                }
                11 => {
                    let mode = dice.pick(&[
                        QueueSortMode::Album,
                        QueueSortMode::Title,
                        QueueSortMode::Artist,
                    ]);
                    let message = match dice.below(4) {
                        0 => QueueMessage::RestoreOrder,
                        1 => QueueMessage::GroupAlbums,
                        _ => QueueMessage::SortModeSelected(mode),
                    };
                    let _ = app.update(Message::Queue(message));
                }
                12 => {
                    let takes = ticked(&app);
                    let before = order(&app);
                    // Only a list can be scrolled away from its cursor.
                    let cursor = app.queue_page.common.get_center_item_index(shown);
                    let slots = &app.queue_page.common.slot_list;
                    let in_sight = slots.list().is_none()
                        || cursor.is_some_and(|row| slots.shows_item(row, shown));
                    let key = crate::app_message::HotkeyMessage::RemoveFromQueue;
                    let _ = app.update(Message::Hotkey(key));
                    let left = order(&app);
                    if takes.len() > 1 {
                        assert_eq!(left.len(), before.len() - takes.len(), "{trail}");
                        assert!(takes.iter().all(|e| !left.contains(e)), "{trail}");
                    } else if takes.is_empty() && !in_sight {
                        assert_eq!(left, before, "removed unseen: {trail}");
                    }
                }
                13 => {
                    let up = dice.below(2) == 0;
                    let before = ticked(&app);
                    let _ = app.handle_move_track(up);
                    app.resync_slot_counts();
                    assert_eq!(ticked(&app), before, "ticks after a move: {trail}");
                }
                14 => {
                    let drawn = app
                        .queue_page
                        .common
                        .slot_list
                        .list()
                        .map_or(9, |list| list.viewport().layout().rows().len());
                    let index = dice.below(drawn);
                    let target_index = dice.below(drawn + 1);
                    for event in [
                        DragEvent::Picked { index },
                        DragEvent::Dropped {
                            index,
                            target_index,
                        },
                    ] {
                        let _ = app.update(Message::Queue(QueueMessage::DragReorder(event)));
                    }
                }
                15 => {
                    let width = 700.0 + dice.below(1500) as f32;
                    let height = 120.0 + dice.below(1400) as f32;
                    let _ = app.handle_window_resized(width, height);
                }
                16 => {
                    app.settings.queue_layout = dice.pick(&LAYOUTS);
                    app.resync_slot_counts();
                }
                // The columns menu in List and Albums. No store takes the
                // height here, so it is set as its load would.
                26 => {
                    let column = dice.pick(QueueListColumn::ALL);
                    let ticks = ticked(&app);
                    let _ = app.update(Message::Queue(QueueMessage::ToggleListColumn(column)));
                    let height = dice.pick(&ListRowHeight::ALL);
                    let _ = app.update(Message::Queue(QueueMessage::SetRowHeight(height)));
                    app.settings.list_row_height = height;
                    app.resync_slot_counts();
                    assert_eq!(ticked(&app), ticks, "ticks after a column: {trail}");
                }
                20 => {
                    let was = app.ui_scale();
                    app.settings.ui_scale = dice.pick(&[0.9, 1.0, 1.1, 1.25, 1.5]);
                    let _ = app.ui_scale_changed(was);
                    app.window.scale_factor = dice.pick(&[1.0, 1.0, 1.25, 1.6]);
                    app.resync_slot_counts();
                }
                // A slow touchpad: steps of about a pixel.
                21 => {
                    let pixels = dice.below(100) as f32 / 40.0 - 1.25;
                    for _ in 0..5 {
                        page(&mut app, SlotListPageMessage::ScrollListBy(pixels));
                    }
                }
                // The held header dragged at an edge, sometimes through a
                // reload.
                22 if app.queue_page.common.slot_list.list().is_some() => {
                    let index = HELD_SLOT;
                    let target_index = dice.below(30);
                    let before = order(&app).len();
                    let drag = |app: &mut Nokkvi, event| {
                        let _ = app.update(Message::Queue(QueueMessage::DragReorder(event)));
                    };
                    drag(&mut app, DragEvent::Picked { index });
                    let dragged = DragEvent::Dragged {
                        cursor: Point::new(100.0, 300.0),
                        edge: dice.pick(&[EdgeZone::Top, EdgeZone::Bottom]),
                        target_slot: target_index,
                    };
                    drag(&mut app, dragged);
                    for _ in 0..dice.below(6) {
                        let _ = app.tick_within_list_autoscroll();
                        app.resync_slot_counts();
                    }
                    if dice.below(3) == 0 {
                        let songs = app.library.queue_songs.to_vec();
                        load(&mut app, songs);
                    }
                    let dropped = DragEvent::Dropped {
                        index,
                        target_index,
                    };
                    drag(&mut app, dropped);
                    assert_eq!(order(&app).len(), before, "{trail}");
                }
                // An album's own menu.
                23 => {
                    let list = app.queue_page.common.slot_list.list();
                    let groups = list.map_or(0, |list| list.viewport().layout().groups().len());
                    if groups > 0 {
                        let group = dice.below(groups);
                        let layout = app.queue_page.common.slot_list.list().expect("a list");
                        let items = layout.viewport().layout().groups()[group].items.clone();
                        let shown = app.filter_queue_songs();
                        let mut rows: Vec<usize> = items.clone().collect();
                        // A whole album among the ticked songs takes them all.
                        let ticks = &app.queue_page.common.slot_list.selected_indices;
                        if rows.iter().all(|row| ticks.contains(row)) {
                            rows = ticks.iter().copied().collect();
                        }
                        let takes: Vec<u64> = rows
                            .iter()
                            .filter_map(|&row| shown.get(row))
                            .map(|song| song.entry_id)
                            .collect();
                        let mut wanted = order(&app);
                        wanted.retain(|entry| !takes.contains(entry));
                        let entry = QueueContextEntry::RemoveFromQueue;
                        let menu = QueueMessage::AlbumMenuAction(items, entry);
                        let _ = app.update(Message::Queue(menu));
                        assert_eq!(order(&app), wanted, "{trail}");
                    }
                }
                24 => {
                    let mut songs = app.library.queue_songs.to_vec();
                    for at in (1..songs.len()).rev() {
                        songs.swap(at, dice.below(at + 1));
                    }
                    let shuffled = QueueLoaderMessage::Shuffled(songs);
                    let _ = app.update(Message::QueueLoader(shuffled));
                }
                25 => {
                    let mut gone = order(&app);
                    gone.retain(|_| dice.below(9) == 0);
                    let removed = QueueLoaderMessage::DuplicatesRemoved(gone);
                    let _ = app.update(Message::QueueLoader(removed));
                }
                // The next song, with the played one consumed half the time.
                17 | 18 if !app.library.queue_songs.is_empty() => {
                    let next = dice.pick(&order(&app));
                    let mut songs = app.library.queue_songs.to_vec();
                    if let Some(played) = app.queue_current.entry_id
                        && played != next
                        && dice.below(2) == 0
                    {
                        songs.retain(|song| song.entry_id != played);
                    }
                    app.queue_current.entry_id = Some(next);
                    let kept: Vec<u64> = ticked(&app)
                        .into_iter()
                        .filter(|e| songs.iter().any(|s| s.entry_id == *e))
                        .collect();
                    load(&mut app, songs);
                    assert_eq!(ticked(&app), kept, "ticks after a reload: {trail}");
                    if app.settings.auto_follow_playing {
                        let follow = QueueMessage::FocusCurrentPlaying(next, true);
                        let _ = app.update(Message::Queue(follow));
                        assert_eq!(ticked(&app), kept, "ticks after a jump: {trail}");
                        // A window too short for any list shows no row.
                        let list = app.queue_page.common.slot_list.list();
                        let room = list.is_none_or(|list| list.viewport().height() > 0.0);
                        assert!(
                            !room || !app.queue_list_hides(next),
                            "not followed: {trail}"
                        );
                    }
                }
                // Another queue, sometimes a short or an empty one.
                _ => {
                    let count = dice.pick(&[0, 1, 7, TOTAL]);
                    let mut songs = rows();
                    songs.truncate(count);
                    for song in &mut songs {
                        song.entry_id = fresh;
                        fresh += 1;
                    }
                    load(&mut app, songs);
                    assert!(ticked(&app).is_empty(), "{trail}");
                }
            }
            check(&app, &trail);
        }
    }
}

/// The Queue takes the backend's rows and playing row, as a song change does.
async fn reload_from(app: &mut Nokkvi, shell: &Backend) {
    let songs = shell.queue().rows().await;
    let (rows, current, _) = backend_rows(shell).await;
    app.queue_current.entry_id = current;
    app.queue_current.index = rows.iter().position(|row| Some(*row) == current);
    let playing = songs.iter().find(|song| Some(song.entry_id) == current);
    app.scrobble.tracked_song_id = playing.map(|song| song.id.clone());
    load(app, songs);
}

/// Whatever is ticked, sorted, grouped, dragged or removed, in any layout,
/// with songs the Queue has not seen come and go: the backend plays the order
/// shown, the playing song stays the playing one, and a move changes nothing
/// about what a shuffled queue plays next. A failure prints its seed and the
/// moves that led there.
#[tokio::test]
async fn random_queue_edits_keep_the_backend_in_step() {
    const LAYOUTS: [QueueLayout; 3] = [QueueLayout::Slots, QueueLayout::List, QueueLayout::Albums];
    const SORTS: [QueueSortMode; 4] = [
        QueueSortMode::Album,
        QueueSortMode::Title,
        QueueSortMode::Artist,
        QueueSortMode::Duration,
    ];
    // A few ids over few albums: songs repeat, albums are scattered.
    let song = |id: usize| -> nokkvi_data::types::song::Song {
        serde_json::from_value(serde_json::json!({
            "id": format!("s{id}"),
            "title": format!("Song {:03}", (id * 37) % 101),
            "artist": format!("Artist {}", id % 5),
            "album": format!("Album {}", id % 6),
            "albumId": format!("a{}", id % 6),
            "duration": 100 + id % 7,
            "track": id / 6 % 4,
        }))
        .expect("song")
    };

    for seed in 0..60 {
        let mut dice = Dice(seed * 7919);
        let (shelled, db_path) = super::library::test_app_with_shell().await;
        let shell = shelled.app_service.clone().expect("shell");
        let manager = shell.queue().queue_manager();
        let songs = (0..40).map(|_| song(dice.below(30))).collect();
        let _ = shell.queue().set_queue(songs, Some(dice.below(40))).await;
        let shuffled = dice.below(2) == 0;
        if shuffled {
            let _ = manager.lock().await.toggle_shuffle();
        }
        let mut app = app_with(dice.pick(&LAYOUTS));
        app.modes.random = shuffled;
        app.app_service = Some(shell.clone());
        reload_from(&mut app, &shell).await;

        let mut trail = format!("seed {seed} shuffle {shuffled}");
        for _ in 0..60 {
            let shown = app.filter_queue_songs().len();
            let row = dice.below(shown);
            let step = dice.below(13);
            trail.push_str(&format!(" | {step}:{row}"));
            let (rows, playing, plays) = backend_rows(&shell).await;
            // The Queue has not heard of the last song change yet.
            let behind = app.queue_current.entry_id != playing;
            let mut consumed = false;
            match step {
                // The next song plays and Consume takes the last one.
                0 => {
                    let mut manager = manager.lock().await;
                    if let Some(played) = playing
                        && manager.get_next_song().is_some()
                    {
                        let _ = manager.remove_entry_by_id(played);
                        consumed = true;
                    }
                }
                1 => page(&mut app, SlotListPageMessage::SelectionToggle(row)),
                2 => page(
                    &mut app,
                    SlotListPageMessage::SetOffset(row, Modifiers::empty()),
                ),
                3 => {
                    let end = (row + 1 + dice.below(6)).min(shown);
                    let select = SlotListPageMessage::SelectRange(row..end, Modifiers::empty());
                    page(&mut app, select);
                }
                4 => {
                    let query = dice.pick(&["", "", "Album 3", "Artist 1"]).to_string();
                    page(&mut app, SlotListPageMessage::SearchQueryChanged(query));
                }
                5 => {
                    app.queue_page.common.sort_ascending = dice.below(2) == 0;
                    let sort = QueueMessage::SortModeSelected(dice.pick(&SORTS));
                    let _ = app.update(Message::Queue(sort));
                }
                6 => {
                    let _ = app.update(Message::Queue(QueueMessage::GroupAlbums));
                }
                7 => {
                    let _ = app.update(Message::Queue(QueueMessage::RestoreOrder));
                }
                8 => {
                    let before = ticked(&app);
                    let _ = app.handle_move_track(dice.below(2) == 0);
                    app.resync_slot_counts();
                    assert_eq!(ticked(&app), before, "ticks after a move: {trail}");
                }
                9 => {
                    let list = app.queue_page.common.slot_list.list();
                    let drawn = list.map_or(9, |list| list.viewport().layout().rows().len());
                    let index = dice.below(drawn);
                    let target_index = dice.below(drawn + 1);
                    let dropped = DragEvent::Dropped {
                        index,
                        target_index,
                    };
                    for event in [DragEvent::Picked { index }, dropped] {
                        let _ = app.update(Message::Queue(QueueMessage::DragReorder(event)));
                    }
                }
                10 if shown > 12 => {
                    let key = crate::app_message::HotkeyMessage::RemoveFromQueue;
                    let _ = app.update(Message::Hotkey(key));
                }
                // A page of a large play lands.
                11 => {
                    let more = (0..dice.below(6)).map(|_| song(dice.below(40))).collect();
                    let _ = shell.queue().add_songs(more).await;
                }
                _ => {
                    let mut kept = ticked(&app);
                    kept.retain(|entry| rows.contains(entry));
                    reload_from(&mut app, &shell).await;
                    if app.queue_page.common.search_query.is_empty() {
                        let mut now = ticked(&app);
                        now.sort_unstable();
                        kept.sort_unstable();
                        assert_eq!(now, kept, "ticks after a reload: {trail}");
                    }
                }
            }

            let follows = backend_follows(&app, &shell).await;
            let (held, now_playing, now_plays) = backend_rows(&shell).await;
            // A move above a song that is gone is refused: the songs stay
            // where they were until the reload that is on its way.
            let refused = behind && matches!(step, 8 | 9) && held == rows;
            assert!(follows || refused, "shown against the backend: {trail}");
            if consumed {
                continue;
            }
            if step == 10 || refused {
                reload_from(&mut app, &shell).await;
                continue;
            }
            assert_eq!(now_playing, playing, "the playing row moved off: {trail}");
            if shuffled && matches!(step, 6..=9) {
                assert_eq!(now_plays, plays, "what plays next changed: {trail}");
            }
            // Grouping skips nothing that is still to come.
            if step == 6
                && !shuffled
                && !behind
                && let Some(playing) = playing
            {
                let played = plays.split(|row| *row == playing).next().unwrap_or(&[]);
                let above = held.split(|row| *row == playing).next().unwrap_or(&[]);
                assert!(above.iter().all(|row| played.contains(row)), "{trail}");
            }
        }
        let _ = std::fs::remove_file(db_path);
    }
}

/// Ctrl+D leaves the cursor on the song that moved up, so a second press
/// takes its neighbour: in the middle, at the end, under a search, and for
/// ticked songs, whose first place it goes to.
#[test]
fn a_second_remove_press_takes_the_next_song() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let key = || Message::Hotkey(HotkeyMessage::RemoveFromQueue);
    for layout in [QueueLayout::Slots, QueueLayout::List, QueueLayout::Albums] {
        for reload in [false, true] {
            let case = format!("{layout:?}, reloaded {reload}");
            let twice = |app: &mut Nokkvi| {
                for _ in 0..2 {
                    let _ = app.update(key());
                    if reload {
                        let left = app.library.queue_songs.to_vec();
                        load(app, left);
                    }
                }
            };
            let gone = |app: &Nokkvi| -> Vec<u64> {
                let left = order(app);
                (1000..1000 + TOTAL as u64)
                    .filter(|entry| !left.contains(entry))
                    .collect()
            };
            let click = |app: &mut Nokkvi, row, keys| {
                page(app, SlotListPageMessage::SetOffset(row, keys));
            };

            let mut app = app_with(layout);
            click(&mut app, 3, Modifiers::empty());
            twice(&mut app);
            assert_eq!(gone(&app), [1003, 1004], "{case}");

            // The last row goes, then the one that is last now.
            let mut app = app_with(layout);
            page(&mut app, SlotListPageMessage::ScrollListTo(1.0));
            click(&mut app, TOTAL - 1, Modifiers::empty());
            twice(&mut app);
            assert_eq!(gone(&app), [1098, 1099], "{case}, at the end");

            // Shows 5, 50..59, 15, 25.. in queue order: 1005, 1015, 1025...
            let mut app = app_with(layout);
            let search = SlotListPageMessage::SearchQueryChanged("5".into());
            page(&mut app, search);
            click(&mut app, 1, Modifiers::empty());
            twice(&mut app);
            assert_eq!(gone(&app), [1015, 1025], "{case}, under a search");

            let mut app = app_with(layout);
            click(&mut app, 2, Modifiers::empty());
            click(&mut app, 4, Modifiers::CTRL);
            click(&mut app, 6, Modifiers::CTRL);
            twice(&mut app);
            assert_eq!(gone(&app), [1002, 1003, 1004, 1006], "{case}, ticked");

            // Ticked by their boxes, which leave no cursor.
            let mut app = app_with(layout);
            page(&mut app, SlotListPageMessage::SelectionToggle(5));
            page(&mut app, SlotListPageMessage::SelectionToggle(3));
            let _ = app.update(key());
            assert_eq!(gone(&app), [1003, 1005], "{case}, boxes");
            if layout == QueueLayout::Slots {
                let _ = app.update(key());
                assert_eq!(gone(&app), [1003, 1004, 1005], "{case}, boxes");
            }
        }
    }
}

/// Auto-Follow centres the slots on the playing song whenever its place
/// changes. A removal by the user changes it too, and must not take the
/// cursor along: not for a row above the playing one, nor for that row itself.
#[test]
fn a_removal_keeps_the_cursor_from_auto_follow() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let tick = |app: &mut Nokkvi, entry: u64| {
        let index = order(app).iter().position(|e| *e == entry);
        let mut tick = super::playback::make_playback_update();
        tick.song_id = Some(format!("s{}", entry - 1000));
        tick.current_index = index;
        tick.current_entry_id = Some(entry);
        let _ = app.handle_playback_state_updated(tick);
        // What the tick asks for: a reload, and the row when it is due.
        let rows = app.library.queue_songs.to_vec();
        load(app, rows);
        if app.queue_page.follow_due(entry) {
            let focus = QueueMessage::FocusCurrentPlaying(entry, true);
            let _ = app.update(Message::Queue(focus));
        }
    };
    let key = || Message::Hotkey(HotkeyMessage::RemoveFromQueue);
    for layout in [QueueLayout::Slots, QueueLayout::List, QueueLayout::Albums] {
        // The row, what plays, what plays once the row is gone.
        for (row, playing, next) in [(3, 1008, 1008), (3, 1003, 1040)] {
            let case = format!("{layout:?}, {playing} plays");
            let mut app = app_with(layout);
            app.settings.auto_follow_playing = true;
            tick(&mut app, playing);
            let click = SlotListPageMessage::SetOffset(row, Modifiers::empty());
            page(&mut app, click);
            let _ = app.update(key());
            tick(&mut app, next);
            let _ = app.update(key());
            let left = order(&app);
            assert_eq!(left.len(), TOTAL - 2, "{case}");
            assert!(!left.contains(&1003) && !left.contains(&1004), "{case}");
            // The next song to start is followed again.
            tick(&mut app, next + 1);
            assert_eq!(app.queue_page.followed_entry, Some(next + 1), "{case}");
        }
    }
}

/// A drop from another pane that brings no song (it failed, or resolved to
/// none) leaves nothing for a later load to scroll to: songs added at that
/// place, or another queue. Nor does one whose queue was replaced meanwhile.
#[tokio::test]
async fn a_drop_that_brings_nothing_is_forgotten() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let other = || {
        let mut songs = rows();
        for song in &mut songs {
            song.entry_id += 5000;
        }
        songs
    };
    let drop_songs = |app: &mut Nokkvi| {
        app.cross_pane_drag.pending_queue_insert_position = Some(60);
        let nothing = nokkvi_data::types::batch::BatchPayload::new();
        let _ = app.add_or_insert_batch_to_queue_task(nothing);
        assert_eq!(app.queue_page.dropped_at, Some(60));
    };
    for layout in [QueueLayout::List, QueueLayout::Albums] {
        for result in [Ok(0), Err(anyhow::anyhow!("no such album"))] {
            let case = format!("{layout:?}, {result:?}");
            let mut app = app_with(layout);
            drop_songs(&mut app);
            let answer = Nokkvi::queue_insert_message(result, 60, |_| "Inserted".to_string());
            let _ = app.update(answer);
            load(&mut app, other());
            assert_eq!(scroll(&app), 0.0, "{case}: another queue starts at its top");
            assert_eq!(app.queue_page.dropped_at, None, "{case}");
        }
        // Songs that came are still waited for.
        let mut app = app_with(layout);
        drop_songs(&mut app);
        let answer = Nokkvi::queue_insert_message(Ok(2), 60, |_| "Inserted".to_string());
        let _ = app.update(answer);
        assert_eq!(app.queue_page.dropped_at, Some(60), "{layout:?}");

        // Another queue came in first.
        load(&mut app, other());
        assert_eq!(scroll(&app), 0.0, "{layout:?}: replaced");
        assert_eq!(app.queue_page.dropped_at, None, "{layout:?}: replaced");

        drop_songs(&mut app);
        let _ = app.reset_session_state(crate::update::components::SessionEnd::Ended);
        assert_eq!(app.queue_page.dropped_at, None, "{layout:?}: signed out");
    }
}
