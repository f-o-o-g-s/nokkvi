//! Loading for a paged view shown as a list (`update/list_loading.rs`): the
//! list is as long as the server says, asks for the rows on show, and lets
//! what is done to a row that is not here wait for it.

use std::time::Duration;

use iced::keyboard::Modifiers;
use nokkvi_data::{
    backend::{albums::AlbumUIViewData, songs::SongUIViewData},
    types::{
        library_lists::LibraryList,
        paged_buffer::PageSlot,
        player_settings::{ListRowHeight, ListSpacing},
        trawl::TrawlSeed,
    },
};

use crate::{
    Nokkvi, View,
    app_message::{
        GenresLoaderMessage, HotkeyMessage, InstantMixMessage, Message, MixOutcome, MixRequest,
        SlotListMessage, SongsLoaderMessage,
    },
    state::{CrossPaneDragState, PendingExpand},
    test_helpers::*,
    update::{
        AlbumsTarget, GenresTarget, Reload, SongsTarget,
        list_loading::{RowsAsk, missing_rows},
        list_target::ListTarget,
    },
    views::{AlbumsMessage, QueueMessage, SongsMessage},
    widgets::{
        HoveredSlot,
        SlotListPageMessage::{self, NavigateDown, ScrollListBy, ScrollListTo, SetOffset},
        list_layout::{ListLayout, ListRow, ListShape, ListViewport},
        list_view::list_metrics,
        slot_list_page::SelectAllState,
        view_header::SortMode,
    },
};

const PAGE: usize = 500;
const TOTAL: usize = 18_291;
const NONE: Modifiers = Modifiers::empty();

fn shape() -> ListShape {
    ListShape {
        metrics: list_metrics(1.0, ListRowHeight::TwoLines, ListSpacing::Tight),
        albums: false,
    }
}

/// Song `i` of the server's list, in the order numbered `order`.
fn songs(order: usize, rows: std::ops::Range<usize>) -> Vec<SongUIViewData> {
    rows.map(|i| make_song(&format!("o{order}s{i}"), &format!("Song {i}"), "Artist"))
        .collect()
}

/// The Songs view as a list with its first page loaded.
fn songs_list(total: usize) -> Nokkvi {
    let mut app = home_app();
    app.current_view = View::Songs;
    app.window.width = 1000.0;
    app.window.height = 800.0;
    (app.library.songs).set_first_page(songs(0, 0..PAGE.min(total)), total);
    app.songs_page.common.slot_list.list_for_test = Some(shape());
    app.resync_slot_counts();
    app
}

fn slot(message: SlotListPageMessage) -> Message {
    Message::Songs(SongsMessage::SlotList(message))
}

fn send(app: &mut Nokkvi, message: SlotListPageMessage) {
    let _ = app.update(slot(message));
}

fn view(app: &Nokkvi) -> &ListViewport {
    let list = app.songs_page.common.slot_list.list();
    list.expect("a list").viewport()
}

/// The bar comes to rest.
fn rest(app: &mut Nokkvi) {
    let drag = app.songs_page.common.slot_list.scroll_generation_id;
    let rests = SlotListMessage::ListRests(Some(View::Songs), drag);
    let _ = app.update(Message::SlotList(rests));
}

/// What the request that is out asked for, `None` when none is.
fn asked(app: &mut Nokkvi) -> Option<RowsAsk> {
    if !app.library.songs.is_loading() {
        return None;
    }
    app.library.songs.set_loading(false);
    let ask = app.list_ask::<SongsTarget>();
    app.library.songs.set_loading_quiet();
    ask
}

fn page(slot: PageSlot, result: Result<Vec<SongUIViewData>, String>, total: usize) -> Message {
    Message::SongsLoader(SongsLoaderMessage::PageLoaded {
        slot,
        result,
        total_count: total,
    })
}

/// The answer to the request that is out: `rows` rows of the list in `order`.
fn lands(app: &mut Nokkvi, order: usize, rows: usize) {
    let library = &app.library.songs;
    let (loaded, total) = (library.len(), library.total_count());
    let slot = library.page_slot(loaded);
    let rows = songs(order, loaded..(loaded + rows).min(total));
    let _ = app.update(page(slot, Ok(rows), total));
}

fn starred(app: &Nokkvi) -> Vec<usize> {
    let songs = app.library.songs.iter().enumerate();
    songs
        .filter(|(_, s)| s.is_starred)
        .map(|(i, _)| i)
        .collect()
}

fn ticks(app: &Nokkvi) -> Vec<usize> {
    let slots = &app.songs_page.common.slot_list;
    slots.selected_indices.iter().copied().collect()
}

// L1, L2

#[test]
fn a_list_is_as_long_as_the_server_says() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let app = songs_list(TOTAL);
    let layout = view(&app).layout();
    assert_eq!(layout.item_count(), TOTAL);
    assert_eq!(layout.missing(), TOTAL - PAGE);
    assert_eq!(layout.rows()[PAGE], ListRow::Missing(PAGE));
    assert_eq!(missing_rows::<SongsTarget>(&app), TOTAL - PAGE);
}

#[test]
fn a_missing_row_takes_the_cursor() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    send(&mut app, SetOffset(9_000, NONE));
    let slots = &app.songs_page.common.slot_list;
    assert_eq!(slots.cursor(), 9_000);
    assert_eq!(slots.get_effective_center_index(PAGE), None);
    send(&mut app, NavigateDown);
    assert_eq!(app.songs_page.common.slot_list.cursor(), 9_001);

    // The slots show the loaded rows alone.
    app.songs_page.common.slot_list.list_for_test = None;
    app.resync_slot_counts();
    assert_eq!(app.songs_page.common.slot_list.cursor(), PAGE - 1);
}

#[test]
fn the_slots_have_no_missing_rows() {
    let mut app = songs_list(TOTAL);
    app.songs_page.common.slot_list.list_for_test = None;
    app.resync_slot_counts();
    send(&mut app, SetOffset(9_000, NONE));
    assert_eq!(app.songs_page.common.slot_list.cursor(), 0);
    let _ = app.update(Message::NoOp);
    assert!(!app.library.songs.is_loading());
}

// L3

#[test]
fn a_drop_far_down_asks_for_all_of_it_once_the_bar_rests() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    send(&mut app, ScrollListTo(0.5));
    assert!(!app.library.songs.is_loading(), "asked under the bar");
    rest(&mut app);
    let through = view(&app).visible_items().end;
    let ask = asked(&mut app).expect("a request");
    assert_eq!(ask.from, PAGE);
    assert_eq!(ask.rows % PAGE, 0);
    assert!(ask.from + ask.rows >= through + 100);
    assert!(ask.from + ask.rows < through + 100 + 2 * PAGE);
}

#[test]
fn the_rows_on_show_ask_and_not_the_cursor() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    let row = f64::from(shape().metrics.song);
    send(&mut app, ScrollListBy((row * 200.0) as f32));
    assert!(!app.library.songs.is_loading());
    send(&mut app, ScrollListBy((row * 199.0) as f32));
    assert_eq!(app.songs_page.common.slot_list.cursor(), 0);
    let next = RowsAsk {
        from: PAGE,
        rows: PAGE,
    };
    assert_eq!(asked(&mut app), Some(next));
}

/// A page that is not enough is followed by the next request, and rows that
/// are loaded ask for nothing.
#[test]
fn one_request_at_a_time_until_the_rows_are_here() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    send(&mut app, ScrollListTo(0.2));
    rest(&mut app);
    let first = view(&app).visible_items();
    let slot = app.list_loading.songs.out;
    send(&mut app, ScrollListBy(40.0));
    assert_eq!(app.list_loading.songs.out, slot, "asked twice");
    lands(&mut app, 0, PAGE);
    assert_eq!(asked(&mut app).map(|ask| ask.from), Some(2 * PAGE));
    lands(&mut app, 0, 8 * PAGE);
    assert!(!app.library.songs.is_loading());
    assert!(app.library.songs.len() > first.end);
}

#[test]
fn a_view_that_is_not_on_screen_asks_for_nothing() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    send(&mut app, ScrollListTo(0.5));
    app.current_view = View::Queue;
    rest(&mut app);
    assert!(!app.library.songs.is_loading());
}

/// The server counts more rows than it sends: the list ends where they do.
#[test]
fn an_empty_page_ends_the_list() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    send(&mut app, SetOffset(9_000, NONE));
    send(&mut app, ScrollListTo(1.0));
    rest(&mut app);
    lands(&mut app, 0, 0);
    assert!(!app.library.songs.is_loading());
    assert_eq!(view(&app).layout().item_count(), PAGE);
    assert_eq!(app.songs_page.common.slot_list.cursor(), PAGE - 1);
}

// L4

#[test]
fn a_key_on_a_missing_row_waits_for_it_and_runs_once() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    send(&mut app, SetOffset(900, NONE));
    let _ = app.update(Message::Hotkey(HotkeyMessage::ToggleStar));
    assert!(app.list_loading.awaited.is_some());
    assert_eq!(app.toast.toasts.len(), 0, "nothing said, nothing done");
    let ask = asked(&mut app).expect("its rows are asked for");
    assert!(ask.from + ask.rows > 900);

    lands(&mut app, 0, ask.rows);
    assert!(app.list_loading.awaited.is_none());
    assert_eq!(app.toast.toasts.len(), 1, "it ran");
    let _ = app.update(Message::NoOp);
    assert_eq!(app.toast.toasts.len(), 1, "it ran once");
}

/// Enter plays the row it was pressed on, not whatever the cursor finds.
#[test]
fn enter_on_a_missing_row_plays_that_row() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    seed_radio_playback(&mut app);
    send(&mut app, SetOffset(900, NONE));
    send(&mut app, SlotListPageMessage::ActivateCenter(false));
    assert!(app.active_playback.is_radio(), "played before it was here");
    lands(&mut app, 0, 2 * PAGE);
    assert!(!app.active_playback.is_radio());
    assert_eq!(app.songs_page.common.slot_list.cursor(), 900);
}

fn mix_request() -> MixRequest {
    let seed = TrawlSeed::from_album("al1", "Blue Train", "Coltrane");
    MixRequest::from_seeds(vec![seed]).expect("one seed")
}

/// Enter waits for its row, and meanwhile the user plays something else in
/// another pane. The row came, the Enter ran and took that queue away. A star
/// given to the same row still waits.
#[test]
fn something_played_since_ends_the_wait_of_an_enter() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let enter = SlotListPageMessage::ActivateCenter(false);
    let play = |app: &mut Nokkvi, what| match what {
        "an album" => app.update(Message::Albums(AlbumsMessage::SlotList(enter.clone()))),
        "a queued song" => app.update(Message::Queue(QueueMessage::SlotList(enter.clone()))),
        "a station" => {
            seed_radio_playback(app);
            let station = app.active_playback.radio_station().expect("one").clone();
            app.start_station(station, "play station")
        }
        _ => app.start_instant_mix(mix_request()),
    };
    for what in ["an album", "a queued song", "a station", "a mix"] {
        let mut app = songs_list(TOTAL);
        app.library.albums.set_first_page(albums_indexed(10), 10);
        app.library.queue_songs = make_queue_songs_with_art(10).into();
        send(&mut app, SetOffset(900, NONE));
        send(&mut app, enter.clone());
        let _ = app.update(Message::Hotkey(HotkeyMessage::InstantMix));
        let _ = app.update(Message::Hotkey(HotkeyMessage::ToggleStar));
        let _ = play(&mut app, what);
        let since = app.playback.play_attempt.current();
        let toasts = app.toast.toasts.len();
        lands(&mut app, 0, PAGE);
        assert_eq!(app.playback.play_attempt.current(), since, "after {what}");
        assert_eq!(app.toast.toasts.len(), toasts + 1, "no star after {what}");
    }
}

/// From the split view's library Enter adds to the queue: a song played there
/// takes nothing from it.
#[test]
fn an_enter_that_adds_waits_on_through_a_play() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_beside_a_queue();
    send(&mut app, SetOffset(900, NONE));
    send(&mut app, SlotListPageMessage::ActivateCenter(false));
    let enter = QueueMessage::SlotList(SlotListPageMessage::ActivateCenter(false));
    let _ = app.update(Message::Queue(enter));
    assert!(app.list_loading.awaited.is_some());
}

/// A mix is built for seconds. One that is done while an Enter pressed since
/// waits for its row is outrun by it, as by one that did not have to wait.
#[test]
fn a_waiting_enter_outruns_the_mix_asked_for_before_it() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    seed_radio_playback(&mut app);
    let ticket = app.mix_ticket(&mix_request());
    let _ = app.start_instant_mix(mix_request());
    send(&mut app, SetOffset(900, NONE));
    send(&mut app, SlotListPageMessage::ActivateCenter(false));
    let mix = MixOutcome::Songs {
        lead: None,
        songs: songs(0, 0..3).into_iter().map(Into::into).collect(),
    };
    let done = InstantMixMessage::Resolved {
        ticket,
        outcome: mix,
    };
    let _ = app.update(Message::InstantMix(done));
    assert!(app.active_playback.is_radio(), "the mix plays");
    lands(&mut app, 0, PAGE);
    assert!(!app.active_playback.is_radio(), "the row does not");
}

#[test]
fn a_click_that_plays_waits_with_the_cursor_on_its_row() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    app.settings.stable_viewport = false;
    seed_radio_playback(&mut app);
    send(&mut app, SlotListPageMessage::ClickPlay(900));
    assert_eq!(app.songs_page.common.slot_list.cursor(), 900);
    assert!(app.active_playback.is_radio());
    lands(&mut app, 0, PAGE);
    assert!(!app.active_playback.is_radio());
}

#[test]
fn a_shift_click_across_missing_rows_waits_for_all_of_them() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    send(&mut app, SetOffset(490, NONE));
    send(&mut app, SetOffset(1_200, Modifiers::SHIFT));
    assert_eq!(ticks(&app), [490]);
    lands(&mut app, 0, PAGE);
    assert_eq!(ticks(&app), [490], "half of them are here");
    lands(&mut app, 0, PAGE);
    assert_eq!(ticks(&app), (490..=1_200).collect::<Vec<_>>());
}

#[test]
fn a_ctrl_click_on_a_missing_row_ticks_it_when_it_is_here() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    send(&mut app, SetOffset(3, NONE));
    send(&mut app, SetOffset(700, Modifiers::CTRL));
    assert_eq!(ticks(&app), [3]);
    lands(&mut app, 0, PAGE);
    assert_eq!(ticks(&app), [3, 700]);
}

#[test]
fn the_wait_ends_when_the_user_moves_on() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let star = |app: &mut Nokkvi| {
        send(app, SetOffset(900, NONE));
        let _ = app.update(Message::Hotkey(HotkeyMessage::ToggleStar));
        assert!(app.list_loading.awaited.is_some());
    };
    let gone = |app: &mut Nokkvi, how: &str| {
        assert!(app.list_loading.awaited.is_none(), "{how}");
        assert!(
            starred(app).is_empty() && app.toast.toasts.is_empty(),
            "{how}"
        );
    };

    let mut app = songs_list(TOTAL);
    star(&mut app);
    send(&mut app, NavigateDown);
    gone(&mut app, "the cursor moved");

    let mut app = songs_list(TOTAL);
    star(&mut app);
    app.current_view = View::Queue;
    let _ = app.update(Message::NoOp);
    gone(&mut app, "the view was left");

    let mut app = songs_list(TOTAL);
    star(&mut app);
    send(
        &mut app,
        SlotListPageMessage::SortModeSelected(SortMode::Title),
    );
    let _ = app.update(Message::LoadSongs);
    gone(&mut app, "another sort");

    // Its rows failed: one word from the request, none from the key.
    let mut app = songs_list(TOTAL);
    star(&mut app);
    let slot = app.library.songs.page_slot(PAGE);
    let _ = app.update(page(slot, Err("no answer".into()), 0));
    assert!(app.list_loading.awaited.is_none());
    assert_eq!(app.toast.toasts.len(), 1);
}

#[test]
fn a_loaded_row_never_waits() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    send(&mut app, SetOffset(12, NONE));
    let _ = app.update(Message::Hotkey(HotkeyMessage::ToggleStar));
    assert!(app.list_loading.awaited.is_none());
    assert_eq!(app.toast.toasts.len(), 1);
}

/// Said twice it is still one wish; two different ones both run, in order.
#[test]
fn all_that_was_done_to_missing_rows_runs() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    for row in [900, 700, 1_200] {
        send(&mut app, SetOffset(row, Modifiers::CTRL));
    }
    // A loaded row ticked meanwhile joins them.
    send(&mut app, SetOffset(5, Modifiers::CTRL));
    send(&mut app, SlotListPageMessage::SelectionToggle(6));
    assert_eq!(ticks(&app), [5, 6]);
    lands(&mut app, 0, PAGE);
    assert_eq!(ticks(&app), [5, 6, 700, 900], "1,200 is not here");
    lands(&mut app, 0, PAGE);
    assert_eq!(ticks(&app), [5, 6, 700, 900, 1_200]);

    let mut app = songs_list(TOTAL);
    seed_radio_playback(&mut app);
    send(&mut app, SetOffset(900, NONE));
    send(&mut app, SlotListPageMessage::ActivateCenter(false));
    let _ = app.update(Message::Hotkey(HotkeyMessage::ToggleStar));
    let _ = app.update(Message::Hotkey(HotkeyMessage::ToggleStar));
    let before = app.toast.toasts.len();
    lands(&mut app, 0, PAGE);
    assert!(!app.active_playback.is_radio(), "it plays");
    let stars = app.toast.toasts.iter().skip(before);
    assert_eq!(stars.count(), 1, "and is starred, once");
}

/// Enter takes the ticked rows. Ticks made while it waits for row 900 are not
/// what it was pressed for.
#[test]
fn ticks_made_while_a_key_waits_end_the_wait() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for tick in [
        SlotListPageMessage::SelectionToggle(3),
        SlotListPageMessage::SelectAllToggle,
        SetOffset(3, Modifiers::CTRL),
    ] {
        let mut app = songs_list(TOTAL);
        seed_radio_playback(&mut app);
        send(&mut app, SetOffset(900, NONE));
        send(&mut app, SlotListPageMessage::ActivateCenter(false));
        assert!(app.list_loading.awaited.is_some());
        send(&mut app, tick.clone());
        lands(&mut app, 0, 2 * PAGE);
        assert!(app.active_playback.is_radio(), "played after {tick:?}");
    }
}

/// A missing row under the cursor is no tick: nothing could be done with it.
#[test]
fn a_missing_row_never_becomes_a_tick() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for tick in [
        SetOffset(5, Modifiers::CTRL),
        SlotListPageMessage::SelectionToggle(5),
    ] {
        let mut app = songs_list(TOTAL);
        send(&mut app, SetOffset(900, NONE));
        send(&mut app, tick);
        assert_eq!(ticks(&app), [5]);
    }
}

/// A server event brings the same rows again. Nobody sees it, so what waits
/// goes on waiting.
#[test]
fn a_reload_does_not_end_a_wait() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    send(&mut app, SetOffset(5, NONE));
    let reload = reload_goes_out(&mut app);
    send(&mut app, SetOffset(900, NONE));
    let _ = app.update(Message::Hotkey(HotkeyMessage::ToggleStar));
    let _ = app.update(reload);
    assert_eq!(app.songs_page.common.slot_list.cursor(), 900);
    assert!(app.list_loading.awaited.is_some());
    lands(&mut app, 0, PAGE);
    assert_eq!(app.toast.toasts.len(), 1, "it ran");
}

/// Rows dragged to the Queue go where they were dropped, also when they come
/// later. Given up, they leave no place behind for the next add.
#[test]
fn a_missing_row_dropped_on_the_queue_keeps_its_place() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let drop_row = |app: &mut Nokkvi| {
        app.library.queue_songs = make_queue_songs_with_art(10).into();
        send(app, SetOffset(900, NONE));
        app.cross_pane_drag.pending_queue_insert_position = Some(4);
        send(app, SlotListPageMessage::AddCenterToQueue);
        assert!(app.list_loading.awaited.is_some());
        assert_eq!(app.cross_pane_drag.pending_queue_insert_position, None);
    };
    let mut app = songs_list(TOTAL);
    drop_row(&mut app);
    lands(&mut app, 0, PAGE);
    assert_eq!(app.queue_page.dropped_at, Some(4));
    assert_eq!(app.cross_pane_drag.pending_queue_insert_position, None);

    let mut app = songs_list(TOTAL);
    drop_row(&mut app);
    send(&mut app, NavigateDown);
    lands(&mut app, 0, PAGE);
    assert_eq!(app.queue_page.dropped_at, None);
    assert_eq!(app.cross_pane_drag.pending_queue_insert_position, None);
}

/// The queue beside the browsing panel on Songs.
fn songs_beside_a_queue() -> Nokkvi {
    let mut app = songs_list(TOTAL);
    app.current_view = View::Queue;
    let mut panel = crate::views::BrowsingPanel::new();
    panel.active_view = crate::views::BrowsingView::Songs;
    app.browsing_panel = Some(panel);
    app.library.queue_songs = (0..10)
        .map(|i| make_queue_song(&format!("q{i}"), &format!("Queued {i}"), "Band", "Album"))
        .collect::<Vec<_>>()
        .into();
    app.resync_slot_counts();
    app
}

/// Press on the row `slot` of the Songs list and carry it off.
fn carry(app: &mut Nokkvi, slot_index: usize, item_index: usize) {
    let items_len = app.library.songs.len();
    app.songs_page.common.slot_list.hovered_slot = Some(HoveredSlot::Item {
        slot_index,
        item_index,
        items_len,
    });
    app.cross_pane_drag.last_cursor_position = iced::Point::new(800.0, 300.0);
    let _ = app.handle_cross_pane_drag_pressed();
    let _ = app.handle_cross_pane_drag_moved(iced::Point::new(700.0, 300.0));
    assert!(app.cross_pane_drag.active.is_some());
    app.songs_page.common.slot_list.hovered_slot = None;
}

/// Let go above the queue's row `row`, or past its last.
fn let_go(app: &mut Nokkvi, row: usize) {
    let items_len = app.library.queue_songs.len();
    app.queue_page.common.slot_list.hovered_slot = Some(if row < items_len {
        HoveredSlot::Item {
            slot_index: row,
            item_index: row,
            items_len,
        }
    } else {
        HoveredSlot::Empty {
            slot_index: row,
            items_len,
        }
    });
    let _ = app.handle_cross_pane_drag_released();
    app.queue_page.common.slot_list.hovered_slot = None;
    send(app, SlotListPageMessage::AddCenterToQueue);
}

/// A row that is not loaded, dropped above the queue's row `row`.
fn missing_row_dropped(row: usize) -> Nokkvi {
    let mut app = songs_beside_a_queue();
    app.library.songs.set_loading_quiet();
    send(&mut app, ScrollListTo(0.05));
    let first = view(&app).visible_items().start;
    assert!(first > PAGE);
    carry(&mut app, first + 2, first + 2);
    assert_eq!(ticks(&app), Vec::<usize>::new(), "ticks are loaded rows");
    let_go(&mut app, row);
    assert_eq!(app.songs_page.common.slot_list.cursor(), first + 2);
    assert!(app.list_loading.awaited.is_some());
    assert_eq!(app.cross_pane_drag.pending_queue_insert_position, None);
    app
}

/// Seconds can pass before the row is here, and the queue moves on: the drop
/// stays above the row it was let go on, or the next one that is left.
#[test]
fn a_waiting_drop_stays_above_the_row_under_the_line() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let landed = |row: usize, meanwhile: fn(&mut Nokkvi)| {
        let mut app = missing_row_dropped(row);
        meanwhile(&mut app);
        let _ = app.update(Message::NoOp);
        lands(&mut app, 0, 2 * PAGE);
        assert!(app.list_loading.awaited.is_none(), "it ran");
        assert_eq!(app.cross_pane_drag.pending_queue_insert_position, None);
        app.queue_page.dropped_at
    };
    assert_eq!(landed(4, |_| {}), Some(4));
    // Consume plays on: the first two are gone.
    let consumed = |app: &mut Nokkvi| drop(app.library.queue_songs.drain(..2));
    assert_eq!(landed(4, consumed), Some(2));
    assert_eq!(landed(1, consumed), Some(0));
    // Its row was removed.
    let removed = |app: &mut Nokkvi| drop(app.library.queue_songs.remove(4));
    assert_eq!(landed(4, removed), Some(4));
    // It was moved.
    let moved = |app: &mut Nokkvi| {
        let row = app.library.queue_songs.remove(4);
        app.library.queue_songs.insert(7, row);
    };
    assert_eq!(landed(4, moved), Some(7));
    // Past the last row, and rows were added.
    let longer = |app: &mut Nokkvi| {
        let row = make_queue_song("new", "New", "Band", "Album");
        app.library.queue_songs.push(row);
    };
    assert_eq!(landed(10, longer), Some(11));
    // Another queue has none of its rows.
    let another = |app: &mut Nokkvi| {
        app.library.queue_songs = (0..3)
            .map(|i| make_queue_song(&format!("n{i}"), "Another", "Band", "Album"))
            .collect::<Vec<_>>()
            .into();
    };
    assert_eq!(landed(1, another), Some(3));
}

/// Dropped on the queue is not dropped on a playlist.
#[test]
fn a_waiting_drop_never_lands_in_a_playlist_opened_since() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = missing_row_dropped(4);
    app.playlist_editor = Some(crate::state::PlaylistEditorState::new(
        nokkvi_data::types::playlist_edit::PlaylistEditState::new(
            "p1".into(),
            "Playlist".into(),
            String::new(),
            true,
            Vec::new(),
        ),
    ));
    let _ = app.update(Message::NoOp);
    assert!(app.list_loading.awaited.is_none());
}

/// A loaded row is ticked and added as ever, also beside missing ones.
#[test]
fn a_loaded_row_is_dragged_as_ever() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_beside_a_queue();
    carry(&mut app, 3, 3);
    assert_eq!(ticks(&app), [3]);
    let_go(&mut app, 4);
    assert_eq!(app.queue_page.dropped_at, Some(4));
}

/// The place of a drop is for the add it sends: one that finds no row leaves
/// nothing for the next.
#[test]
fn a_drop_that_adds_nothing_leaves_no_place_behind() {
    use crate::views::{AlbumsMessage, ArtistsMessage, GenresMessage, SimilarMessage};
    let add = || SlotListPageMessage::AddCenterToQueue;
    let with_a_row = |app: &mut Nokkvi| {
        app.library
            .albums
            .set_from_vec(vec![make_album("a", "Album", "Band")]);
        app.library
            .artists
            .set_from_vec(vec![make_artist("b", "Band")]);
        app.library.genres.set_from_vec(genres_indexed(1));
        app.library.songs.set_from_vec(songs(0, 0..1));
    };
    for message in [
        Message::Albums(AlbumsMessage::SlotList(add())),
        Message::Artists(ArtistsMessage::SlotList(add())),
        Message::Genres(GenresMessage::SlotList(add())),
        Message::Songs(SongsMessage::SlotList(add())),
        Message::Similar(SimilarMessage::SlotList(add())),
    ] {
        let mut app = home_app();
        app.cross_pane_drag.pending_queue_insert_position = Some(4);
        let _ = app.update(message.clone());
        let left = app.cross_pane_drag.pending_queue_insert_position;
        assert_eq!(left, None, "{message:?}");
        assert_eq!(app.queue_page.dropped_at, None, "{message:?}");

        // With a row it lands there.
        if matches!(message, Message::Similar(_)) {
            continue;
        }
        with_a_row(&mut app);
        app.cross_pane_drag.pending_queue_insert_position = Some(4);
        let _ = app.update(message.clone());
        assert_eq!(app.queue_page.dropped_at, Some(4), "{message:?}");
    }
}

/// The header's box says so when rows are left that are not ticked. A second
/// click still clears it.
#[test]
fn select_all_is_not_all_while_rows_are_missing() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(2 * PAGE);
    let state = |app: &Nokkvi| {
        let loaded = app.library.songs.len();
        app.songs_page.common.select_all_state(loaded)
    };
    send(&mut app, SlotListPageMessage::SelectAllToggle);
    assert_eq!(ticks(&app).len(), PAGE);
    assert_eq!(state(&app), SelectAllState::Some);
    send(&mut app, SlotListPageMessage::SelectAllToggle);
    assert_eq!(ticks(&app).len(), 0);
    lands(&mut app, 0, PAGE);
    send(&mut app, SlotListPageMessage::SelectAllToggle);
    assert_eq!(state(&app), SelectAllState::All);
}

/// The Albums view as a list, half of its two pages loaded.
fn albums_list() -> Nokkvi {
    let mut app = home_app();
    app.current_view = View::Albums;
    app.window.width = 1000.0;
    app.window.height = 800.0;
    let rows = albums_indexed(PAGE);
    app.library.albums.set_first_page(rows, 2 * PAGE);
    app.albums_page.common.slot_list.list_for_test = Some(shape());
    app.resync_slot_counts();
    app
}

/// The other half.
fn albums_land(app: &mut Nokkvi) {
    let slot = app.library.albums.page_slot(PAGE);
    let page = crate::app_message::AlbumsLoaderMessage::PageLoaded {
        slot,
        result: Ok(albums_indexed(2 * PAGE).split_off(PAGE)),
        total_count: 2 * PAGE,
    };
    let _ = app.update(Message::AlbumsLoader(page));
}

/// An album asked to open before it is here opens once it is.
#[test]
fn an_album_opens_when_it_is_here() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = albums_list();
    let click = SetOffset(800, NONE);
    let _ = app.update(Message::Albums(AlbumsMessage::SlotList(click)));
    let _ = app.update(Message::Albums(AlbumsMessage::ExpandCenter));
    assert!(app.list_loading.awaited.is_some());
    albums_land(&mut app);
    assert!(app.list_loading.awaited.is_none());
    assert!(app.albums_page.expansion.takes_children("a800"));
}

/// An album above opens or closes while something waits for a row: it is that
/// row still, under another number.
#[test]
fn what_waits_follows_its_row_when_an_album_above_opens() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let album = |app: &mut Nokkvi, message| {
        let _ = app.update(Message::Albums(message));
    };
    let click = |row, modifiers| AlbumsMessage::SlotList(SetOffset(row, modifiers));
    let opens = |app: &mut Nokkvi| {
        let songs = AlbumsMessage::TracksLoaded("a100".into(), songs(0, 0..12));
        let _ = app.update(Message::Albums(songs));
        assert_eq!(app.albums_page.expansion.children.len(), 12);
    };
    let ticks = |app: &Nokkvi| {
        let slots = &app.albums_page.common.slot_list;
        slots.selected_indices.iter().copied().collect::<Vec<_>>()
    };

    let mut app = albums_list();
    album(&mut app, click(100, NONE));
    album(&mut app, AlbumsMessage::ExpandCenter);
    album(&mut app, click(900, Modifiers::CTRL));
    opens(&mut app);
    albums_land(&mut app);
    assert_eq!(ticks(&app), [912]);

    // It closes.
    let mut app = albums_list();
    album(&mut app, click(100, NONE));
    album(&mut app, AlbumsMessage::ExpandCenter);
    opens(&mut app);
    album(&mut app, click(912, Modifiers::CTRL));
    album(&mut app, AlbumsMessage::ExpandCenter);
    assert!(app.albums_page.expansion.children.is_empty());
    albums_land(&mut app);
    assert_eq!(ticks(&app), [900]);

    // The cursor is on the row itself.
    let mut app = albums_list();
    album(&mut app, click(100, NONE));
    album(&mut app, AlbumsMessage::ExpandCenter);
    album(&mut app, click(800, NONE));
    let _ = app.update(Message::Hotkey(HotkeyMessage::ToggleStar));
    opens(&mut app);
    assert_eq!(app.albums_page.common.slot_list.cursor(), 812);
    assert!(app.list_loading.awaited.is_some());
    albums_land(&mut app);
    assert_eq!(app.toast.toasts.len(), 1, "it ran");
}

// L5

fn first_page(app: &mut Nokkvi, order: usize, rows: usize, total: usize, background: bool) {
    let message = SongsLoaderMessage::Loaded {
        result: Ok(songs(order, 0..rows)),
        total_count: total,
        background,
        anchor_id: None,
        replace: None,
    };
    let _ = app.update(Message::SongsLoader(message));
}

/// A server event sends a reload. Its answer, the rows as they were in order 0,
/// is to land later, after whatever the user does meanwhile.
fn reload_goes_out(app: &mut Nokkvi) -> Message {
    let reload = app.background_reload::<SongsTarget>().expect("a reload");
    let _ = app.handle_load_songs(Some(reload.clone()));
    reload_answer(app, 0, reload)
}

/// The server's answer to the `reload` that is out.
fn reload_answer(app: &mut Nokkvi, order: usize, reload: Reload) -> Message {
    let total = app.library.songs.total_count();
    Message::SongsLoader(SongsLoaderMessage::Loaded {
        result: Ok(songs(order, 0..reload.rows.min(total))),
        total_count: total,
        background: true,
        anchor_id: reload.anchor_id,
        // In place of the one `load_paged` drew, which no test can see.
        replace: Some(app.library.songs.begin_replace()),
    })
}

/// The user goes on while a reload is on its way: to a row that is not loaded,
/// or to one the reload does not reach. It put the cursor back on the row it
/// was on when the reload was sent, far out of sight, and the next Enter played
/// that one.
#[test]
fn a_late_reload_leaves_the_cursor_where_it_went() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for (loaded, row) in [(PAGE, 9_141), (4 * PAGE, 1_500)] {
        let mut app = songs_list(TOTAL);
        (app.library.songs).set_first_page(songs(0, 0..loaded), TOTAL);
        send(&mut app, SetOffset(5, NONE));
        let reload = reload_goes_out(&mut app);
        send(&mut app, SetOffset(row, NONE));
        let _ = app.update(reload);
        assert_eq!(app.library.songs.len(), PAGE, "it landed");
        assert_eq!(app.songs_page.common.slot_list.cursor(), row);
    }
}

#[test]
fn a_new_sort_starts_at_the_top_and_a_reload_keeps_its_rows() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    send(&mut app, SetOffset(5, NONE));
    send(&mut app, ScrollListBy(8_000.0));
    let at = view(&app).scroll();
    first_page(&mut app, 0, PAGE, TOTAL, true);
    assert_eq!(view(&app).scroll(), at, "a reload moved the list");
    assert_eq!(app.songs_page.common.slot_list.cursor(), 5);
    first_page(&mut app, 1, PAGE, TOTAL, false);
    assert_eq!(view(&app).scroll(), 0.0);
    assert_eq!(app.songs_page.common.slot_list.cursor(), 0);
}

/// The user scrolls on through loaded rows while a reload from the top is on
/// its way. Landed as it is, it cut the list down to its few rows and turned
/// those on show into bare numbers. It is asked for again, as far down as the
/// list is now, once: a user who never rests would else wait for ever.
#[test]
fn a_reload_that_falls_short_is_asked_for_again_once() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let scroll_to = |app: &mut Nokkvi, row: usize| {
        let layout = view(app).layout();
        let y = layout.total_height() * row as f64 / layout.item_count() as f64;
        send(app, ScrollListBy((y - view(app).scroll()) as f32));
    };
    let scrolled = |loaded: usize| {
        let mut app = songs_list(TOTAL);
        (app.library.songs).set_first_page(songs(0, 0..loaded), TOTAL);
        app.resync_slot_counts();
        app
    };
    let mut app = scrolled(8 * PAGE);
    let first = reload_goes_out(&mut app);
    scroll_to(&mut app, 1_500);
    let at = view(&app).scroll();
    let _ = app.update(first);
    assert_eq!(app.library.songs.len(), 8 * PAGE, "it landed");
    assert_eq!(view(&app).scroll(), at);
    assert!(app.library.songs.is_loading(), "not asked for again");
    app.library.songs.set_loading(false);
    let second = reload_goes_out(&mut app);
    scroll_to(&mut app, 3_000);
    let _ = app.update(second);
    assert_eq!(app.library.songs.len(), 4 * PAGE, "again and again");

    // Its next one has its own second chance.
    let mut app = scrolled(8 * PAGE);
    for _ in 0..2 {
        send(&mut app, ScrollListTo(0.0));
        rest(&mut app);
        app.library.songs.set_loading(false);
        let first = reload_goes_out(&mut app);
        scroll_to(&mut app, 1_500);
        let _ = app.update(first);
        assert_eq!(app.library.songs.len(), 8 * PAGE, "it landed");
        app.library.songs.set_loading(false);
        let second = reload_goes_out(&mut app);
        let _ = app.update(second);
        assert_eq!(app.library.songs.len(), 4 * PAGE);
        (app.library.songs).set_first_page(songs(0, 0..8 * PAGE), TOTAL);
        app.resync_slot_counts();
    }

    // Too far down for a reload: the list keeps its rows, as for any event.
    let mut app = scrolled(12_000);
    let first = reload_goes_out(&mut app);
    scroll_to(&mut app, 11_000);
    let _ = app.update(first);
    assert_eq!(app.library.songs.len(), 12_000);
    assert!(!app.library.songs.is_loading());
    assert_eq!(app.list_loading.songs.asked_again, None);

    // Nothing is lost: the rows on show were not here, or are gone from the
    // server too.
    let mut app = scrolled(PAGE);
    let first = reload_goes_out(&mut app);
    scroll_to(&mut app, 3_000);
    let _ = app.update(first);
    assert_eq!(app.list_loading.songs.asked_again, None);
    let mut app = scrolled(8 * PAGE);
    scroll_to(&mut app, 1_500);
    first_page(&mut app, 0, 40, 40, true);
    assert_eq!(app.library.songs.len(), 40);
}

/// The same for an album opened while the reload was out: it would close.
#[test]
fn a_reload_that_lacks_the_open_album_is_asked_for_again() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = albums_list();
    let total = 4 * PAGE;
    (app.library.albums).set_first_page(albums_indexed(total), total);
    app.resync_slot_counts();
    let _ = app.update(Message::Albums(AlbumsMessage::FocusAndExpand(900)));
    app.albums_page.common.slot_list.set_offset(3, total);
    let message = crate::app_message::AlbumsLoaderMessage::Loaded {
        result: Ok(albums_indexed(PAGE)),
        total_count: total,
        background: true,
        anchor_id: None,
        replace: None,
    };
    let _ = app.update(Message::AlbumsLoader(message));
    assert_eq!(app.library.albums.len(), total, "it landed");
    assert!(app.library.albums.is_loading(), "not asked for again");
    let id = app.library.albums[900].id.clone();
    assert!(app.albums_page.expansion.takes_children(&id), "closed");
}

/// A server event while a sort or a search loads: its reload outranks that and
/// brings the rows the user waits for, so they start at the top as well, in the
/// slots too. They came up scrolled to where the order before was left.
#[test]
fn an_event_during_a_sort_still_starts_at_the_top() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for as_list in [true, false] {
        let mut app = songs_list(TOTAL);
        app.songs_page.common.slot_list.list_for_test = as_list.then(shape);
        app.resync_slot_counts();
        send(&mut app, SetOffset(300, NONE));
        send(&mut app, ScrollListBy(8_000.0));
        let _ = app.handle_load_songs(None);
        let reload = app.background_reload::<SongsTarget>().expect("a reload");
        let _ = app.handle_load_songs(Some(reload.clone()));
        let answer = reload_answer(&mut app, 1, reload);
        let _ = app.update(answer);
        assert_eq!(app.library.songs[0].id, "o1s0", "it landed");
        assert_eq!(app.songs_page.common.slot_list.cursor(), 0, "{as_list}");
        if as_list {
            assert_eq!(view(&app).scroll(), 0.0);
        }

        // It fails: the rows are still those of the order before.
        let _ = app.handle_load_songs(None);
        let ticket = app.library.songs.begin_replace();
        let _ = app.update(Message::SongsLoader(SongsLoaderMessage::Loaded {
            result: Err("no answer".into()),
            total_count: 0,
            background: true,
            anchor_id: None,
            replace: Some(ticket),
        }));
        assert!(app.list_loading.songs.outdated.is_some(), "{as_list}");
    }
}

/// A server event while a big request is out: a reload now would cut the list
/// back to the rows it had, so it waits and then covers all of them.
#[test]
fn a_reload_waits_for_the_request_that_is_out() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    send(&mut app, ScrollListTo(0.2));
    rest(&mut app);
    let ask = asked(&mut app).expect("a request");
    assert_eq!(app.background_reload::<SongsTarget>(), None);
    lands(&mut app, 0, ask.rows);
    assert!(app.list_loading.songs.reload_waits.is_none(), "not sent");
    assert!(app.library.songs.is_loading(), "not sent");

    // Rows are being dragged to the Queue when it is due.
    send(&mut app, ScrollListTo(0.4));
    rest(&mut app);
    lands(&mut app, 0, PAGE);
    assert_eq!(app.background_reload::<SongsTarget>(), None);
    app.cross_pane_drag.active = Some(CrossPaneDragState {
        origin: iced::Point::ORIGIN,
        cursor: iced::Point::ORIGIN,
        center_index: None,
        selection_count: 2,
    });
    let rows = asked(&mut app).map_or(0, |ask| ask.rows);
    lands(&mut app, 0, rows);
    assert!(!app.library.songs.is_loading(), "pulls no row away");
    assert!(app.list_loading.songs.reload_waits.is_some());
    app.cross_pane_drag.active = None;
    let _ = app.update(Message::NoOp);
    assert!(app.list_loading.songs.reload_waits.is_none(), "not sent");
    assert!(app.library.songs.is_loading(), "not sent");

    app.library.songs.set_loading(false);
    let reload = app.background_reload::<SongsTarget>().expect("a reload");
    assert!(reload.rows > view(&app).visible_items().end);
}

/// A page failed, then two server events come, one after the other. The second
/// took the first one's reload for that page, waited for it, and was forgotten
/// when the reload landed: what it was about never showed.
#[test]
fn an_event_after_a_failed_page_is_not_lost() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    send(&mut app, ScrollListTo(0.2));
    rest(&mut app);
    let slot = app.library.songs.page_slot(PAGE);
    let _ = app.update(page(slot, Err("no answer".into()), 0));
    assert!(!app.library.songs.is_loading(), "it failed");
    let _late = reload_goes_out(&mut app);
    let second = app.background_reload::<SongsTarget>();
    assert!(second.is_some(), "nothing is on its way but a reload");
    assert_eq!(app.list_loading.songs.reload_waits, None);
}

/// It covers the rows on show, wherever the cursor is, and too many rows are
/// not asked for again at all.
#[test]
fn a_reload_covers_the_rows_on_show() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    app.library.songs.set_first_page(songs(0, 0..TOTAL), TOTAL);
    app.resync_slot_counts();
    send(&mut app, ScrollListTo(0.3));
    let through = view(&app).visible_items().end;
    let rows = |app: &mut Nokkvi| Some(app.background_reload::<SongsTarget>()?.rows);
    let covers = rows(&mut app).expect("a reload");
    assert!((through..through + 2 * PAGE).contains(&covers), "{covers}");
    send(&mut app, ScrollListTo(1.0));
    assert_eq!(rows(&mut app), None);
}

/// An album is open far down and the user is back at the top. The reload of a
/// server event did not reach the album, which closed as one the server lost,
/// in the slots too. One whose songs are still on their way counts as open.
#[test]
fn a_reload_reaches_the_open_album() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let album = |app: &mut Nokkvi, message| {
        let _ = app.update(Message::Albums(message));
    };
    for (as_list, songs_here) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut app = albums_list();
        let total = 4 * PAGE;
        (app.library.albums).set_first_page(albums_indexed(total), total);
        app.albums_page.common.slot_list.list_for_test = as_list.then(shape);
        app.resync_slot_counts();
        album(&mut app, AlbumsMessage::FocusAndExpand(900));
        let id = app.library.albums[900].id.clone();
        let tracks = AlbumsMessage::TracksLoaded(id.clone(), songs(0, 0..12));
        if songs_here {
            album(&mut app, tracks.clone());
        }
        app.albums_page.common.slot_list.set_offset(3, total);
        app.resync_slot_counts();

        let reload = app.background_reload::<AlbumsTarget>().expect("a reload");
        assert_eq!(reload.rows, 2 * PAGE, "as far as the album");
        let message = crate::app_message::AlbumsLoaderMessage::Loaded {
            result: Ok(albums_indexed(reload.rows)),
            total_count: total,
            background: true,
            anchor_id: reload.anchor_id,
            replace: None,
        };
        let _ = app.update(Message::AlbumsLoader(message));
        if !songs_here {
            album(&mut app, tracks);
        }
        assert!(
            app.albums_page.expansion.is_expanded_parent(&id),
            "closed: list {as_list}, songs here {songs_here}"
        );
        assert_eq!(app.albums_page.common.slot_list.cursor(), 3);
    }
}

fn genres(range: std::ops::Range<usize>) -> Vec<nokkvi_data::backend::genres::GenreUIViewData> {
    range
        .map(|i| make_genre(&format!("g{i}"), &format!("Genre {i}")))
        .collect()
}

/// The Genres come whole. A server event reloads them behind the user's back:
/// the rows stay on screen, with the cursor on its genre. The slots drew
/// "Loading..." and started again at the top.
#[test]
fn the_genres_stay_on_their_rows_through_a_reload() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for as_list in [true, false] {
        let mut app = home_app();
        app.current_view = View::Genres;
        app.window.width = 1000.0;
        app.window.height = 800.0;
        seed_genres(&mut app, genres(0..200));
        app.genres_page.common.slot_list.list_for_test = as_list.then(shape);
        app.resync_slot_counts();
        app.genres_page.common.slot_list.set_offset(20, 200);
        app.resync_slot_counts();
        let slots = &mut app.genres_page.common.slot_list;
        slots.scroll_list_by(1_000.0);
        let at = slots.list().map(|list| list.viewport().scroll());

        let _ = app.reload_genres_in_background();
        assert!(app.library.genres.is_loading(), "list {as_list}");
        assert!(!app.library.genres.shows_loading(), "list {as_list}");
        // Three genres are gone from the top.
        let _ = app.handle_genres_loaded(Ok(genres(3..200)), 197, None, true);
        let _ = app.update(Message::NoOp);
        let slots = &app.genres_page.common.slot_list;
        assert_eq!(slots.cursor(), 17, "list {as_list}");
        if let (Some(at), Some(list)) = (at, slots.list()) {
            let gone = f64::from(3.0 * shape().metrics.song);
            assert!((list.viewport().scroll() - (at - gone)).abs() < 1.0);
        }
        assert_eq!(missing_rows::<GenresTarget>(&app), 0);
    }
}

/// Random deals a new order on every load, so a server event leaves the
/// Genres alone under it, like the other lists.
#[test]
fn a_server_event_leaves_random_genres_as_they_are() {
    for as_list in [false, true] {
        let mut app = test_app();
        app.show_as_list(LibraryList::Genres, as_list);
        app.library.genres.set_from_vec(genres(0..200));
        app.genres_page.common.current_sort_mode = SortMode::Random;

        let _ = app.reload_genres_in_background();

        assert!(!app.library.genres.is_loading(), "list {as_list}");
    }
}

/// The slots ask for the covers of the rows a reload brought under them, the
/// centred genre's whole collage with them.
#[test]
fn a_genres_reload_asks_for_the_covers_of_the_slots_on_show() {
    let mut session = crate::test_session::Session::start();
    let app = &mut session.app;
    app.show_as_list(LibraryList::Genres, false);
    app.library.genres.set_from_vec(genres(0..40));
    app.genres_page.common.slot_list.set_offset(20, 40);
    let centre = app.library.genres[20].id.clone();

    let sent = session.send(Message::GenresLoader(GenresLoaderMessage::Loaded(
        Ok(genres(3..40)),
        37,
        None,
        true,
    )));

    assert_eq!(session.app.genres_page.common.slot_list.viewport_offset, 17);
    let asked = sent.iter().any(|message| {
        matches!(
            message,
            Message::Artwork(crate::app_message::ArtworkMessage::LoadCollage(_, id, ..))
                if *id == centre
        )
    });
    assert!(asked, "{sent:?}");
}

// L6

#[test]
fn a_find_keeps_the_rows_and_doubles_them() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    send(&mut app, ScrollListBy(2_000.0));
    let at = view(&app).scroll();
    let find = PendingExpand::Song {
        song_id: "o0s1700".into(),
        for_browsing_pane: false,
    };
    let _ = app.start_center_on_playing_chain(find);
    assert!(!app.library.songs.shows_loading(), "\"Loading...\"");
    assert_eq!(app.library.songs.len(), PAGE);
    assert_eq!(view(&app).scroll(), at, "jumped on the way");

    for rows in [PAGE, 2 * PAGE] {
        assert!(app.library.songs.is_loading());
        let loaded = app.library.songs.len();
        assert_eq!(app.find_chain_rows::<SongsTarget>(loaded), rows);
        assert_eq!(view(&app).scroll(), at, "jumped on the way");
        lands(&mut app, 0, rows);
    }
    let slots = &app.songs_page.common.slot_list;
    assert_eq!(slots.cursor(), 1_700);
    assert!(view(&app).shows_song(1_700));
    assert!(app.pending_expand.target.is_none());
}

/// A row that is here already is gone to without asking the server.
#[test]
fn a_find_among_the_loaded_rows_loads_nothing() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    let find = PendingExpand::Song {
        song_id: "o0s300".into(),
        for_browsing_pane: false,
    };
    let _ = app.start_center_on_playing_chain(find);
    app.resync_slot_counts();
    assert!(view(&app).shows_song(300));
    assert!(!app.library.songs.is_loading());
}

// L8

/// A list's toolbar counts the loaded rows, as the slots' does: with another
/// count the layout button slid from under the pointer, and a second click hit
/// the button beside it.
#[test]
fn switching_the_layout_changes_nothing_in_the_toolbars_count() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let room = crate::widgets::view_header::ToolbarRoom::header(900.0, false);
    let total = PAGE + 100;
    for loaded in [PAGE, total] {
        let mut app = home_app();
        app.window.width = 1000.0;
        app.window.height = 800.0;
        let albums = (0..loaded).map(|i| AlbumUIViewData {
            duration: Some(60.0),
            ..make_album(&format!("al{i}"), &format!("Album {i}"), "Artist")
        });
        let artists = (0..loaded).map(|i| make_artist(&format!("ar{i}"), &format!("Artist {i}")));
        (app.library.albums).set_first_page(albums.collect(), total);
        (app.library.artists).set_first_page(artists.collect(), total);
        (app.library.songs).set_first_page(songs(0, 0..loaded), total);
        app.library.counts.albums = total;
        app.library.counts.artists = total;
        app.library.counts.songs = total;
        for list in [
            LibraryList::Albums,
            LibraryList::Artists,
            LibraryList::Songs,
        ] {
            let count = |app: &Nokkvi| {
                let data = match list {
                    LibraryList::Albums => app.albums_toolbar_data(room),
                    LibraryList::Artists => app.artists_toolbar_data(room),
                    _ => app.songs_toolbar_data(room),
                };
                (data.shown, data.total, data.duration_secs)
            };
            let slots = count(&app);
            assert_eq!((slots.0, slots.1), (loaded, total), "{list:?}");
            assert_eq!(slots.2.is_some(), list != LibraryList::Artists, "{list:?}");
            app.show_as_list(list, true);
            let _ = app.update(Message::NoOp);
            assert!(app.list_shape(list, false).is_some(), "{list:?} is a list");
            assert_eq!(count(&app), slots, "{list:?}, {loaded} loaded");
        }
    }
}

// L9

#[test]
fn a_failed_request_is_told_once_and_asked_again_by_the_next_scroll() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    send(&mut app, ScrollListTo(0.5));
    rest(&mut app);
    let slot = app.library.songs.page_slot(PAGE);
    let _ = app.update(page(slot, Err("no answer".into()), 0));
    for _ in 0..5 {
        let _ = app.update(Message::NoOp);
    }
    assert!(!app.library.songs.is_loading(), "asks for ever");
    assert_eq!(app.toast.toasts.len(), 1);
    assert_eq!(view(&app).layout().item_count(), TOTAL);
    assert!(view(&app).visible_items().start > PAGE, "the numbers stay");

    send(&mut app, ScrollListBy(60.0));
    assert!(app.library.songs.is_loading());
}

/// A server that takes longer than the watchdog waits: no second request on
/// top of the first, and the late rows still land.
#[test]
fn a_request_that_timed_out_is_not_sent_again_at_once() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    send(&mut app, ScrollListTo(0.2));
    rest(&mut app);
    app.list_rows_timed_out(Duration::ZERO);
    app.library.songs.set_loading(false);
    let _ = app.update(Message::NoOp);
    assert!(!app.library.songs.is_loading());
    lands(&mut app, 0, PAGE);
    assert_eq!(app.library.songs.len(), 2 * PAGE);
    assert!(app.library.songs.is_loading(), "goes on once rows come");
}

/// A whole list may be older than what is looked for: the server is asked once
/// more, and that answer is the last word.
#[test]
fn a_find_in_a_whole_list_asks_the_server_once() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let genres = || {
        let mut app = home_app();
        app.window.width = 1000.0;
        app.window.height = 800.0;
        app.library.genres.set_from_vec(genres_indexed(40));
        app.genres_page.common.slot_list.list_for_test = Some(shape());
        app.resync_slot_counts();
        app
    };
    let answer = |app: &mut Nokkvi, rows: usize| {
        let ticket = app.library.genres.begin_replace();
        let _ = app.update(Message::GenresLoader(GenresLoaderMessage::Loaded(
            Ok(genres_indexed(rows)),
            rows,
            Some(ticket),
            true,
        )));
    };
    // One that is there is found with no request.
    let mut app = genres();
    let _ = app.handle_navigate_and_expand_genre("Genre 30".into());
    assert!(app.pending_expand.target.is_none(), "found");
    assert!(!app.library.genres.is_loading());

    // One that came to the server since.
    let mut app = genres();
    let _ = app.handle_navigate_and_expand_genre("Genre 41".into());
    assert!(app.toast.toasts.is_empty(), "not given up yet");
    assert!(app.library.genres.is_loading() && !app.library.genres.shows_loading());
    answer(&mut app, 42);
    assert!(app.pending_expand.target.is_none());
    assert_eq!(app.genres_page.common.slot_list.cursor(), 41);
    assert!(app.toast.toasts.is_empty());

    // One the server does not have either.
    let mut app = genres();
    let _ = app.handle_browser_pane_navigate_and_expand_genre("Nowhere".into());
    assert!(app.library.genres.is_loading());
    answer(&mut app, 40);
    assert!(app.pending_expand.target.is_none());
    assert!(!app.library.genres.is_loading(), "once");
    assert_eq!(app.toast.toasts.len(), 1);

    // A paged list with all its rows is no other.
    let mut app = songs_list(40);
    app.library
        .albums
        .set_from_vec(vec![make_album("a1", "Album", "Band")]);
    app.albums_page.common.slot_list.list_for_test = Some(shape());
    app.resync_slot_counts();
    let _ = app.handle_navigate_and_expand_album("a2".into());
    assert!(app.toast.toasts.is_empty());
    assert!(app.library.albums.is_loading());
}

/// The answer to a sort: none.
fn sort_fails(app: &mut Nokkvi) {
    app.library.songs.set_loading(true);
    let message = SongsLoaderMessage::Loaded {
        result: Err("no answer".into()),
        total_count: 0,
        background: false,
        anchor_id: None,
        replace: None,
    };
    let _ = app.update(Message::SongsLoader(message));
}

/// A sort that fails leaves the rows of the order before. More rows would come
/// in the new one, so the next scroll that needs some asks for the list again.
#[test]
fn a_failed_sort_never_mixes_two_orders() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    send(&mut app, ScrollListTo(0.2));
    rest(&mut app);
    sort_fails(&mut app);
    assert!(!app.library.songs.is_loading(), "not again at once");
    assert_eq!(app.toast.toasts.len(), 1);
    send(&mut app, ScrollListBy(30.0));
    assert!(app.library.songs.shows_loading(), "the list, from the top");
    // Found once it is here, not after the rows of the order before.
    sort_fails(&mut app);
    assert!(!app.keep_rows_for_find::<SongsTarget>(|_| {}));
    // It comes: all is as ever.
    send(&mut app, ScrollListBy(30.0));
    first_page(&mut app, 1, PAGE, TOTAL, false);
    send(&mut app, ScrollListTo(0.2));
    rest(&mut app);
    assert!(asked(&mut app).is_some() && !app.library.songs.shows_loading());
    assert!(app.keep_rows_for_find::<SongsTarget>(|_| {}));

    // A first page that takes for ever is one that failed.
    app.library.songs.set_loading(true);
    app.list_rows_timed_out(Duration::ZERO);
    app.library.songs.set_loading(false);
    assert!(!app.keep_rows_for_find::<SongsTarget>(|_| {}));
}

/// A slow genres list, or a failure while a view was slots, is no reason for a
/// list to ask for nothing.
#[test]
fn only_a_lists_own_failure_stops_it() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    app.library.genres.set_loading(true);
    app.list_rows_timed_out(Duration::ZERO);
    assert!(app.list_loading.songs.failed.is_none());

    app.songs_page.common.slot_list.list_for_test = None;
    app.resync_slot_counts();
    app.library.songs.set_loading_quiet();
    let slot = app.library.songs.page_slot(PAGE);
    let _ = app.update(page(slot, Err("no answer".into()), 0));
    assert!(app.list_loading.songs.failed.is_none());
}

/// Rows asked for in the order before land while the new order loads.
#[test]
fn rows_of_the_order_before_are_dropped() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = songs_list(TOTAL);
    send(&mut app, ScrollListTo(0.2));
    rest(&mut app);
    app.library.songs.set_loading(true);
    lands(&mut app, 0, PAGE);
    assert_eq!(app.library.songs.len(), PAGE);
    assert!(app.library.songs.shows_loading());
}

/// A server with one list of songs in some order, and the answers it still
/// owes, which arrive late and in any order.
struct Server {
    order: usize,
    total: usize,
    owes: Vec<Message>,
}

impl Server {
    /// A server event: the reload it sends is answered later.
    fn has_news(&mut self, app: &mut Nokkvi) {
        if let Some(reload) = app.background_reload::<SongsTarget>() {
            let _ = app.handle_load_songs(Some(reload.clone()));
            let answer = reload_answer(app, self.order, reload);
            self.owes.push(answer);
        }
    }

    /// Take the request the app has out, if it has one the server has not
    /// seen.
    fn hears(&mut self, app: &mut Nokkvi, seen: &mut Option<PageSlot>, trail: &str) {
        let out = app.list_loading.songs.out;
        let library = &app.library.songs;
        if !library.is_loading() || library.shows_loading() {
            return;
        }
        // An event that waited for rows sends its reload as they land.
        let is_reload = |owed: &Message| {
            matches!(
                owed,
                Message::SongsLoader(SongsLoaderMessage::Loaded { .. })
            )
        };
        if out.is_none() && !self.owes.iter().any(is_reload) {
            app.library.songs.set_loading(false);
            self.has_news(app);
            return;
        }
        if out == *seen {
            return;
        }
        let Some(slot) = out.filter(|slot| library.takes_page(*slot)) else {
            return;
        };
        *seen = out;
        let loaded = library.len();
        assert!(loaded < self.total, "asked past the end: {trail}");
        let rows = asked(app).map_or(PAGE, |ask| ask.rows);
        let rows = songs(self.order, loaded..(loaded + rows).min(self.total));
        self.owes.push(page(slot, Ok(rows), self.total));
    }
}

/// The row the first thing that waits needs.
fn waits_for(app: &Nokkvi) -> Option<usize> {
    let awaited = app.list_loading.awaited.as_ref()?;
    Some(awaited.acts[0].needs.own)
}

/// What must hold after any message, whatever came before it.
fn check(app: &Nokkvi, server: &Server, trail: &str) {
    let library = &app.library.songs;
    let loaded = library.len();
    // One run from the top, in one order, nothing twice and nothing skipped.
    let order = library.first().map(|s| s.id.split_once('s').map(|p| p.0));
    for (i, song) in library.iter().enumerate() {
        let (of, place) = song.id.split_once('s').expect("an id");
        assert_eq!(place, i.to_string(), "row {i} is another: {trail}");
        assert_eq!(Some(Some(of)), order, "two orders: {trail}");
    }
    let slots = &app.songs_page.common.slot_list;
    let Some(list) = slots.list() else {
        assert!(app.list_loading.awaited.is_none(), "{trail}");
        assert!(slots.viewport_offset < loaded.max(1), "{trail}");
        return;
    };
    let view = list.viewport();
    let layout = view.layout();
    let missing = missing_rows::<SongsTarget>(app);
    let fresh = ListLayout::new(&SongsTarget::items(app), layout.metrics(), layout.grouped())
        .with_missing(missing);
    assert_eq!(layout.rows(), fresh.rows(), "stale rows: {trail}");
    assert_eq!(layout.item_count(), loaded + missing, "{trail}");
    assert!(
        slots.cursor() < layout.item_count().max(1),
        "cursor {}: {trail}",
        slots.cursor()
    );
    let only_marker = slots
        .selected_offset
        .filter(|_| slots.selected_indices.len() == 1);
    for row in &slots.selected_indices {
        assert!(*row < loaded || Some(*row) == only_marker, "{row}: {trail}");
    }
    let pixel = f64::from(layout.metrics().pixel);
    assert!(
        view.scroll() >= 0.0 && view.scroll() < view.max_scroll() + pixel,
        "{trail}"
    );
    if layout.item_count() > 0 && view.height() > 0.0 {
        assert!(!view.visible_rows().is_empty(), "a blank list: {trail}");
    }
    // Rows on show that are not here are on their way, but under a moving bar
    // and until the next scroll after a failure.
    let shown = view.visible_items();
    let failed = app.list_loading.songs.failed.is_some();
    if shown.end > loaded && !slots.list_is_sought() && !failed && loaded > 0 {
        assert!(library.is_loading(), "nobody asks for {shown:?}: {trail}");
    }
    if let Some(awaited) = &app.list_loading.awaited {
        assert!(awaited.acts[0].needs.own >= loaded, "kept waiting: {trail}");
        assert!(library.is_loading() || slots.list_is_sought(), "{trail}");
    }
    assert!(loaded <= server.total.max(loaded), "{trail}");
}

/// Thousands of random moves over a list that is still loading: scrolled,
/// dragged, clicked, waited on, sorted and reloaded, with pages that land late,
/// twice, out of turn or not at all. A failure prints its seed and the moves
/// that led there.
#[test]
fn random_moves_never_leave_a_loading_list_broken() {
    const KEYS: [Modifiers; 4] = [NONE, NONE, Modifiers::CTRL, Modifiers::SHIFT];
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let heights = [ListRowHeight::OneLine, ListRowHeight::TwoLines];
    // What the moves got to, so that a passing run says something.
    let (mut waits, mut ran, mut dropped, mut again, mut reloads) = (0, 0, 0, 0, 0);

    for seed in 0..60 {
        let mut dice = Dice(seed);
        let mut server = Server {
            order: 0,
            total: [40, 700, 3_333][dice.below(3)],
            owes: Vec::new(),
        };
        let mut app = songs_list(server.total);
        let albums = dice.below(2) == 0;
        let list = ListShape {
            metrics: list_metrics(1.0, heights[dice.below(2)], ListSpacing::ALL[dice.below(3)]),
            albums,
        };
        app.songs_page.common.slot_list.list_for_test = Some(list);
        app.resync_slot_counts();
        let mut seen = None;
        let mut trail = format!("seed {seed}");
        for _ in 0..120 {
            let slots = &app.songs_page.common.slot_list;
            let shown = slots.reach(app.library.songs.len());
            let row = dice.below(shown);
            let step = dice.below(22);
            trail.push_str(&format!(" | {step}:{row}"));
            let waited = waits_for(&app);
            match step {
                0 => send(&mut app, SlotListPageMessage::NavigateUp),
                1 => send(&mut app, NavigateDown),
                2 | 3 => {
                    let pixels = dice.below(9_000) as f32 - 4_500.0;
                    send(&mut app, ScrollListBy(pixels));
                }
                4 | 5 => {
                    let share = dice.below(101) as f32 / 100.0;
                    send(&mut app, ScrollListTo(share));
                }
                6 | 7 => rest(&mut app),
                8 => send(&mut app, SetOffset(row, KEYS[dice.below(4)])),
                9 => send(&mut app, SlotListPageMessage::ActivateCenter(false)),
                10 => {
                    let key = [HotkeyMessage::ToggleStar, HotkeyMessage::AddToQueue];
                    let _ = app.update(Message::Hotkey(key[dice.below(2)].clone()));
                }
                11 => send(&mut app, SlotListPageMessage::SelectAllToggle),
                // Another order: covered until its first page is here, and a
                // page of the one before may still come.
                12 => {
                    server.order += 1;
                    let _sort = app.library.songs.begin_replace();
                    app.library.songs.set_loading(true);
                    let _ = app.update(Message::NoOp);
                    if dice.below(2) == 0 && !server.owes.is_empty() {
                        let late = server.owes.remove(dice.below(server.owes.len()));
                        let _ = app.update(late);
                    }
                    let rows = PAGE.min(server.total);
                    if dice.below(4) == 0 {
                        sort_fails(&mut app);
                    } else {
                        first_page(&mut app, server.order, rows, server.total, false);
                    }
                }
                19 => send(&mut app, SlotListPageMessage::SelectionToggle(row)),
                // A server event, answered at once or after more moves.
                13 if dice.below(2) == 0 => server.has_news(&mut app),
                13 => {
                    let Some(reload) = app.background_reload::<SongsTarget>() else {
                        continue;
                    };
                    let rows = reload.rows.min(server.total);
                    first_page(&mut app, server.order, rows, server.total, true);
                }
                14 => {
                    let width = 700.0 + dice.below(1_500) as f32;
                    let height = 200.0 + dice.below(1_300) as f32;
                    let _ = app.handle_window_resized(width, height);
                    let _ = app.update(Message::NoOp);
                }
                15 => {
                    let slots = &mut app.songs_page.common.slot_list;
                    slots.list_for_test = (dice.below(3) > 0).then_some(list);
                    app.resync_slot_counts();
                    let _ = app.update(Message::NoOp);
                }
                16 => {
                    let library = &app.library.songs;
                    if library.is_loading() && !library.shows_loading() {
                        let slot = library.page_slot(library.len());
                        let _ = app.update(page(slot, Err("no answer".into()), 0));
                    }
                }
                // Go to a row that is not here and do something to it.
                20 | 21 => {
                    let loaded = app.library.songs.len();
                    if loaded < shown {
                        let far = loaded + dice.below(shown - loaded);
                        send(&mut app, SetOffset(far, NONE));
                        let _ = app.update(Message::Hotkey(HotkeyMessage::ToggleStar));
                    }
                }
                _ if server.owes.is_empty() => {}
                // Sometimes the same answer again later.
                _ => {
                    let answer = server.owes.remove(dice.below(server.owes.len()));
                    if dice.below(8) == 0 {
                        server.owes.push(answer.clone());
                    }
                    let is_reload = matches!(
                        &answer,
                        Message::SongsLoader(SongsLoaderMessage::Loaded { .. })
                    );
                    let cursor = app.songs_page.common.slot_list.cursor();
                    let shows_rows = |app: &Nokkvi| {
                        let list = app.songs_page.common.slot_list.list()?;
                        let shown = list.viewport().visible_items();
                        Some(shown.end <= app.library.songs.len())
                    };
                    let showed = shows_rows(&app) == Some(true);
                    let first = app.list_loading.songs.asked_again.is_none();
                    let _ = app.update(answer);
                    if is_reload && showed && first && !list.albums {
                        assert_eq!(shows_rows(&app), Some(true), "rows lost: {trail}");
                    }
                    // What waited for a row can move it, as it runs.
                    let list = app.songs_page.common.slot_list.list().is_some();
                    if is_reload && list && waited.is_none() {
                        reloads += 1;
                        let now = app.songs_page.common.slot_list.cursor();
                        assert_eq!(now, cursor, "a reload moved the cursor: {trail}");
                    }
                }
            }
            let waiting = waits_for(&app);
            match (waited, waiting) {
                (None, Some(_)) => waits += 1,
                (Some(row), None) if row < app.library.songs.len() => ran += 1,
                (Some(_), None) => dropped += 1,
                (None, None) | (Some(_), Some(_)) => {}
            }
            // A sort that failed, asked for again.
            if app.library.songs.shows_loading() {
                again += 1;
                let rows = PAGE.min(server.total);
                first_page(&mut app, server.order, rows, server.total, false);
            }
            server.hears(&mut app, &mut seen, &trail);
            check(&app, &server, &trail);
        }

        // Left alone, every row on show comes.
        let slots = &app.songs_page.common.slot_list;
        if slots.list().is_none() {
            continue;
        }
        send(&mut app, ScrollListBy(30.0));
        rest(&mut app);
        for _ in 0..40 {
            let library = &app.library.songs;
            if !library.is_loading() {
                break;
            }
            if library.shows_loading() {
                let rows = PAGE.min(server.total);
                first_page(&mut app, server.order, rows, server.total, false);
                continue;
            }
            let ask = asked(&mut app).map_or(PAGE, |ask| ask.rows);
            lands(&mut app, server.order, ask);
        }
        let end = view(&app).visible_items().end;
        assert!(end <= app.library.songs.len(), "rows never came: {trail}");
        assert!(app.list_loading.awaited.is_none(), "still waits: {trail}");
    }
    assert!(
        waits > 100 && ran > 20 && dropped > 20 && again > 5 && reloads > 50,
        "{waits} waits, {ran} ran, {dropped} dropped, {again} asked again, {reloads} reloads"
    );
}

#[test]
fn an_album_list_counts_its_missing_rows_too() {
    let mut app = home_app();
    app.library.albums.set_first_page(albums_indexed(10), 25);
    assert_eq!(AlbumsTarget::missing(&app), 15);
}
