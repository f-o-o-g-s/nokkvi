//! The playlist editor shown as a list: its songs scroll freely, apart from
//! the cursor, and are reordered with the Queue's drag.

use std::collections::BTreeSet;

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
        library_lists::LibraryList,
        player_settings::{ListRowHeight, ListSpacing},
        playlist_edit::PlaylistEditState,
    },
};

use crate::{
    Nokkvi, View,
    app_message::{EditorMessage, HotkeyMessage, Message, SlotListMessage, SplitViewMessage},
    state::{EditorLoadState, PlaylistEditorState},
    test_helpers::*,
    widgets::{
        SlotListPageMessage,
        drag_column::{DragEvent, EdgeZone},
        slot_list_view::ListMode,
    },
};

const TOTAL: usize = 100;

fn rows(count: usize) -> Vec<QueueSongUIViewData> {
    (0..count)
        .map(|i| {
            let mut song = make_queue_song(
                &format!("s{i}"),
                &format!("Song {i}"),
                "Artist",
                &format!("Album {}", i / 10),
            );
            song.album_id = format!("a{}", i / 10);
            song.entry_id = i as u64;
            song
        })
        .collect()
}

/// The editor on a playlist of `count` songs, in a window 1000 by 800.
fn app_of(count: usize, list: bool) -> Nokkvi {
    let mut app = home_app();
    app.current_view = View::PlaylistEditor;
    app.window.width = 1000.0;
    app.window.height = 800.0;
    app.settings
        .library_lists
        .set(LibraryList::PlaylistEditor, list);
    app.playlist_editor = Some(PlaylistEditorState::new(PlaylistEditState::new(
        "p1".into(),
        "Playlist".into(),
        String::new(),
        true,
        Vec::new(),
    )));
    // Beside the browsing panel, as every session is.
    app.browsing_panel = Some(crate::views::BrowsingPanel::new());
    send(&mut app, EditorMessage::SongsLoaded(rows(count)));
    app
}

fn app() -> Nokkvi {
    app_of(TOTAL, true)
}

fn editor(app: &Nokkvi) -> &PlaylistEditorState {
    app.playlist_editor.as_ref().expect("a session")
}

fn editor_mut(app: &mut Nokkvi) -> &mut PlaylistEditorState {
    app.playlist_editor.as_mut().expect("a session")
}

fn list(app: &Nokkvi) -> &ListMode {
    editor(app).common.slot_list.list().expect("a list")
}

fn scroll(app: &Nokkvi) -> f64 {
    list(app).viewport().scroll()
}

fn send(app: &mut Nokkvi, message: EditorMessage) {
    let _ = app.update(Message::Editor(message));
}

fn page(app: &mut Nokkvi, message: SlotListPageMessage) {
    send(app, EditorMessage::SlotList(message));
}

fn click(app: &mut Nokkvi, row: usize) {
    page(app, SlotListPageMessage::SetOffset(row, Modifiers::empty()));
}

fn drag(app: &mut Nokkvi, event: DragEvent) {
    send(app, EditorMessage::DragReorder(event));
}

fn order(app: &Nokkvi) -> Vec<u64> {
    editor(app).songs.iter().map(|s| s.entry_id).collect()
}

/// The cursor's row.
fn cursor(app: &Nokkvi) -> Option<usize> {
    let editor = editor(app);
    editor.common.get_center_item_index(editor.songs.len())
}

/// The song under the cursor.
fn under_cursor(app: &Nokkvi) -> Option<u64> {
    cursor(app).map(|row| order(app)[row])
}

fn shows(app: &Nokkvi, row: usize) -> bool {
    list(app).viewport().shows_song(row)
}

fn is_dirty(app: &Nokkvi) -> bool {
    editor(app).edit.is_dirty(&app.editor_song_ids())
}

fn remove_key(app: &mut Nokkvi) {
    let _ = app.update(Message::Hotkey(HotkeyMessage::RemoveFromQueue));
}

/// The chip in Settings alone makes it a list: a row per song, no headers
/// over its albums, in the shared row height. In slots it is as it was.
#[test]
fn the_chip_makes_it_a_list_without_headers() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_of(TOTAL, false);
    assert!(editor(&app).common.slot_list.list().is_none());

    app.show_as_list(LibraryList::PlaylistEditor, true);
    for height in ListRowHeight::ALL {
        app.settings.list_row_height = height;
        app.resync_slot_counts();
        let layout = list(&app).viewport().layout();
        assert_eq!(layout.rows().len(), TOTAL, "{height:?}");
        assert!(layout.groups().is_empty(), "{height:?}");
        assert_eq!(layout.metrics().one_line, height == ListRowHeight::OneLine);
    }

    app.show_as_list(LibraryList::PlaylistEditor, false);
    app.resync_slot_counts();
    assert!(editor(&app).common.slot_list.list().is_none());
}

/// A smart playlist's preview rows are drawn by their own view, in slots.
#[test]
fn a_smart_playlists_rules_stay_as_they_are() {
    use nokkvi_data::types::smart_criteria::ServerCaps;

    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = home_app();
    app.settings
        .library_lists
        .set(LibraryList::PlaylistEditor, true);
    app.rules_editor.caps_state =
        crate::state::CapsState::Fetched(ServerCaps::from_version_str("0.63.2"));
    app.session_user_id = "user-9".into();
    let _ = app.update(Message::SplitView(SplitViewMessage::EnterRulesMode {
        target: crate::app_message::RulesEntryTarget::Create,
    }));
    assert!(editor(&app).rules_session().is_some());
    assert!(editor(&app).common.slot_list.list().is_none());
}

/// Switching from slots to the list and back keeps the cursor's row, and shows
/// it.
#[test]
fn switching_keeps_the_cursors_row() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_of(TOTAL, false);
    click(&mut app, 57);
    for shown in [true, false, true] {
        app.show_as_list(LibraryList::PlaylistEditor, shown);
        app.resync_slot_counts();
        assert_eq!(cursor(&app), Some(57), "list: {shown}");
        let slot_list = &editor(&app).common.slot_list;
        assert!(slot_list.shows_item(57, TOTAL), "list: {shown}");
    }
}

/// A step key with the caret in `field` (`None`: in no field), as the app hears
/// it: it asks for the caret first, and `false` is a key that asked nothing.
fn step_key(app: &mut Nokkvi, key: SlotListMessage, field: Option<&'static str>) -> bool {
    let down = matches!(key, SlotListMessage::NavigateDown);
    // One task is the scroll bar's fade, as after every step key.
    let asked = app.handle_slot_list_message(key).units() > 1;
    if asked {
        let field = field.map(iced::widget::Id::new);
        send(app, EditorMessage::StepKey { down, field });
    }
    asked
}

/// The keys step the list's cursor and bring it back from wherever the wheel
/// left it. The slots never heard them, and still don't.
#[test]
fn the_keys_step_the_cursor_of_the_list() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app();
    click(&mut app, 5);
    page(&mut app, SlotListPageMessage::ScrollListBy(2000.0));
    assert!(!shows(&app, 5));
    assert_eq!(cursor(&app), Some(5), "the wheel leaves the cursor");
    for (key, row) in [
        (SlotListMessage::NavigateDown, 6),
        (SlotListMessage::NavigateDown, 7),
        (SlotListMessage::NavigateUp, 6),
    ] {
        assert!(step_key(&mut app, key, None));
        assert_eq!(cursor(&app), Some(row));
        assert!(shows(&app, row));
    }

    // The library half of the split view has the keyboard.
    app.pane_focus = crate::state::PaneFocus::Browser;
    let _ = app.update(Message::SlotList(SlotListMessage::NavigateDown));
    assert_eq!(cursor(&app), Some(6));

    let mut slots = app_of(TOTAL, false);
    click(&mut slots, 5);
    assert!(!step_key(&mut slots, SlotListMessage::NavigateDown, None));
    assert_eq!(cursor(&slots), Some(5));
}

/// Under a search the rows are its matches: the keys of the list and the wheel
/// of the slots stop at the last one, and Select All ticks no row past it.
#[test]
fn the_cursor_stops_at_a_searchs_last_match() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for shown in [true, false] {
        let mut app = app_of(TOTAL, shown);
        let search = SlotListPageMessage::SearchQueryChanged("Song 4".into());
        page(&mut app, search);
        // 4, and 40 to 49.
        assert_eq!(app.filter_editor_songs().len(), 11);
        let at = |app: &Nokkvi| editor(app).common.slot_list.cursor();
        for _ in 0..14 {
            if shown {
                assert!(step_key(&mut app, SlotListMessage::NavigateDown, None));
            } else {
                page(&mut app, SlotListPageMessage::NavigateDown);
            }
        }
        assert_eq!(at(&app), 10, "list: {shown}");
        page(&mut app, SlotListPageMessage::NavigateUp);
        assert_eq!(at(&app), 9, "list: {shown}");
        page(&mut app, SlotListPageMessage::SelectAllToggle);
        let ticked = &editor(&app).common.slot_list.selected_indices;
        assert_eq!(ticked.len(), 11, "list: {shown}");
    }
}

/// Tab and Down reach the app from a text field too: while a name is typed the
/// list stays where it is.
#[test]
fn a_step_key_in_the_name_field_leaves_the_list() {
    use crate::views::playlist_editor::view::{EDITOR_COMMENT_INPUT_ID, EDITOR_NAME_INPUT_ID};

    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app();
    click(&mut app, 5);
    page(&mut app, SlotListPageMessage::ScrollListBy(2000.0));
    let before = scroll(&app);
    for field in [EDITOR_NAME_INPUT_ID, EDITOR_COMMENT_INPUT_ID] {
        for key in [SlotListMessage::NavigateDown, SlotListMessage::NavigateUp] {
            step_key(&mut app, key, Some(field));
            assert_eq!((scroll(&app), cursor(&app)), (before, Some(5)), "{field}");
        }
    }
}

/// Holding a dragged row at an edge scrolls the list and leaves the cursor;
/// away from the edges, and once the drag is over, it stays put.
#[test]
fn only_a_drag_held_at_an_edge_scrolls_the_list() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for height in ListRowHeight::ALL {
        let mut app = app();
        app.settings.list_row_height = height;
        app.resync_slot_counts();
        drag(&mut app, DragEvent::Picked { index: 3 });
        let _ = app.tick_within_list_autoscroll();
        assert_eq!(scroll(&app), 0.0, "{height:?}: no edge");

        editor_mut(&mut app).drag_edge = EdgeZone::Bottom;
        let _ = app.tick_within_list_autoscroll();
        let down = scroll(&app);
        // The Queue's own step.
        let step = f64::from(list(&app).viewport().layout().metrics().grouped_song);
        assert_eq!(down, step, "{height:?}: bottom edge");
        assert_eq!(cursor(&app), Some(3), "{height:?}");

        editor_mut(&mut app).drag_edge = EdgeZone::Top;
        let _ = app.tick_within_list_autoscroll();
        assert!(scroll(&app) < down, "{height:?}: top edge");

        editor_mut(&mut app).drag_edge = EdgeZone::Bottom;
        editor_mut(&mut app).drag_source = None;
        let before = scroll(&app);
        let _ = app.tick_within_list_autoscroll();
        assert_eq!(scroll(&app), before, "{height:?}: drag over");
    }
}

/// After any drop the dropped songs show, one or several, wherever they land:
/// on the gap at either edge, at the end, or among the rows on screen, where
/// nothing scrolls.
#[test]
fn dropped_songs_show_wherever_they_land() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for height in ListRowHeight::ALL {
        for block in [1, 4] {
            for (from, by, onto) in [
                (317.0, 1203.0, "bottom"),
                (2017.0, -1203.0, "top"),
                (317.0, 99999.0, "bottom"),
                (817.0, 0.0, "middle"),
            ] {
                let case = format!("{height:?}, {block} from {from} by {by} to the {onto}");
                let mut app = app();
                app.settings.list_row_height = height;
                app.resync_slot_counts();
                page(&mut app, SlotListPageMessage::ScrollListBy(from));
                let index = 2;
                let item = list(&app).viewport().visible_rows().start + index;
                let moved = order(&app)[item..item + block].to_vec();
                if block > 1 {
                    let ticks = (item..item + block).collect();
                    editor_mut(&mut app).common.slot_list.selected_indices = ticks;
                }
                drag(&mut app, DragEvent::Picked { index });
                page(&mut app, SlotListPageMessage::ScrollListBy(by));
                let shown = list(&app).viewport().visible_rows().len();
                let target_index = match onto {
                    "bottom" => shown,
                    "top" => 0,
                    _ => index + block + 2,
                };
                let before = scroll(&app);
                drag(
                    &mut app,
                    DragEvent::Dropped {
                        index,
                        target_index,
                    },
                );
                let at = order(&app).iter().position(|e| *e == moved[0]);
                let at = at.expect("the song is still there");
                assert_ne!(at, item, "{case}: it moved");
                assert_eq!(order(&app)[at..at + block], moved, "{case}");
                assert!((at..at + block).all(|row| shows(&app, row)), "{case}");
                assert_eq!(cursor(&app), Some(at), "{case}");
                assert!(is_dirty(&app), "{case}: unsaved");
                if onto == "middle" {
                    assert_eq!(scroll(&app), before, "{case}: shown already");
                }
            }
        }
    }
}

/// Songs dropped from the browsing panel show, and the cursor stays on its own
/// song.
#[test]
fn songs_from_the_browsing_panel_show_and_leave_the_cursor() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app();
    click(&mut app, 60);
    for scrolled in [0.0, 1517.0, 99999.0] {
        page(&mut app, SlotListPageMessage::ScrollListTo(0.0));
        page(&mut app, SlotListPageMessage::ScrollListBy(scrolled));
        let total = editor(&app).songs.len();
        let visible = list(&app).viewport().visible_rows();
        let above = order(&app)[visible.start];
        let last = order(&app).last().copied();
        let new = |ids: [&str; 3]| ids.map(|id| make_queue_song(id, id, "New", "New")).to_vec();
        for at in [visible.start, total + 3] {
            let before = order(&app).len();
            send(
                &mut app,
                EditorMessage::SongsInserted {
                    rows: new(["n1", "n2", "n3"]),
                    at,
                },
            );
            assert_eq!(order(&app).len(), before + 3);
            let end = if at == visible.start {
                above
            } else {
                last.unwrap_or(0)
            };
            let near = order(&app).iter().position(|e| *e == end).expect("it");
            let landed = if at == visible.start {
                near - 3..near
            } else {
                near + 1..near + 4
            };
            assert!(landed.clone().all(|row| shows(&app, row)), "{landed:?}");
            assert_eq!(under_cursor(&app), Some(60), "{scrolled}");
        }
    }
}

/// Ctrl+D on a row the wheel left out of sight shows it first. Ticked songs go
/// at once.
#[test]
fn ctrl_d_shows_a_row_out_of_sight_before_removing_it() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app();
    click(&mut app, 3);
    page(&mut app, SlotListPageMessage::ScrollListBy(2000.0));
    remove_key(&mut app);
    assert_eq!(order(&app).len(), TOTAL);
    assert!(shows(&app, 3));
    for gone in [3, 4] {
        remove_key(&mut app);
        assert!(!order(&app).contains(&gone));
    }
    assert_eq!(under_cursor(&app), Some(5), "then the next song's turn");

    page(&mut app, SlotListPageMessage::SelectionToggle(10));
    page(&mut app, SlotListPageMessage::SelectionToggle(12));
    page(&mut app, SlotListPageMessage::ScrollListBy(2000.0));
    remove_key(&mut app);
    assert_eq!(order(&app).len(), TOTAL - 4);
}

/// Removing songs, one or every duplicate, holds the picture and leaves the
/// cursor on its song.
#[test]
fn removals_keep_the_place_and_the_cursor() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app();
    // Every song of the second half is one of the first half again.
    for i in TOTAL / 2..TOTAL {
        let copy = editor(&app).songs[i - TOTAL / 2].id.clone();
        let songs = &mut editor_mut(&mut app).songs;
        // Two of every three, so some of the second half stay.
        if i % 3 != 0 {
            songs[i].id = copy;
        }
    }
    click(&mut app, 60);
    page(&mut app, SlotListPageMessage::ScrollListTo(0.0));
    page(&mut app, SlotListPageMessage::ScrollListBy(1003.0));
    let top = order(&app)[list(&app).viewport().visible_items().start + 1];
    let y = |app: &Nokkvi, song| {
        let row = order(app).iter().position(|e| *e == song).expect("it");
        list(app).viewport().row_y(row)
    };
    let at = y(&app, top);

    send(&mut app, EditorMessage::RemoveAt(2));
    assert_eq!(y(&app, top), at, "a row above goes");
    assert_eq!(under_cursor(&app), Some(60));

    send(&mut app, EditorMessage::RemoveDuplicates);
    assert!(order(&app).len() < TOTAL - 20);
    assert_eq!(y(&app, top), at, "the rows below go");
    assert_eq!(under_cursor(&app), Some(60));
}

/// Remove Duplicates that takes the cursor's own song leaves it on a song.
#[test]
fn removing_the_cursors_duplicate_leaves_a_cursor() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app();
    let first = editor(&app).songs[0].id.clone();
    editor_mut(&mut app).songs[TOTAL - 1].id = first;
    click(&mut app, TOTAL - 1);
    send(&mut app, EditorMessage::RemoveDuplicates);
    assert_eq!(under_cursor(&app), Some(TOTAL as u64 - 2));

    // Another copy goes far above it: the cursor stays where it was, on the
    // song that moved up into its place.
    for (copy, of) in [(3, 0), (60, 1)] {
        let id = editor(&app).songs[of].id.clone();
        editor_mut(&mut app).songs[copy].id = id;
    }
    click(&mut app, 60);
    page(&mut app, SlotListPageMessage::ScrollListTo(1.0));
    let before = scroll(&app);
    send(&mut app, EditorMessage::RemoveDuplicates);
    assert_eq!(under_cursor(&app), Some(61));
    let row = f64::from(list(&app).viewport().layout().metrics().song);
    assert_eq!(
        before - scroll(&app),
        2.0 * row,
        "the end, two rows shorter"
    );
}

/// Shift+Up and Shift+Down carry the cursor's song and scroll no more than it
/// takes to show it.
#[test]
fn moving_a_song_by_key_scrolls_the_least() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app();
    page(&mut app, SlotListPageMessage::ScrollListBy(1000.0));
    let last = list(&app).viewport().visible_items().end - 3;
    click(&mut app, last);
    let song = under_cursor(&app);
    let step = f64::from(list(&app).viewport().layout().metrics().song);
    for _ in 0..12 {
        let before = scroll(&app);
        let _ = app.handle_move_track(false);
        app.resync_slot_counts();
        assert_eq!(under_cursor(&app), song);
        assert!(shows(&app, cursor(&app).expect("a cursor")));
        assert!(scroll(&app) - before <= step * 2.0, "a jump");
    }
    let before = scroll(&app);
    let _ = app.handle_move_track(true);
    app.resync_slot_counts();
    assert_eq!(scroll(&app), before, "it shows already");
}

/// Renaming, saving, and the reload after songs were added elsewhere leave the
/// list where it was, with the cursor on its row.
#[test]
fn renaming_saving_and_a_reload_keep_the_place() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app();
    click(&mut app, 7);
    page(&mut app, SlotListPageMessage::ScrollListBy(1234.0));
    let before = scroll(&app);
    send(&mut app, EditorMessage::NameChanged("Another".into()));
    send(&mut app, EditorMessage::CommentChanged("Words".into()));
    send(&mut app, EditorMessage::PublicToggled(false));
    assert_eq!(scroll(&app), before);
    let saved = SplitViewMessage::PlaylistEditsSaved("later".into());
    let _ = app.update(Message::SplitView(saved));
    assert_eq!((scroll(&app), cursor(&app)), (before, Some(7)));
    assert_eq!(editor(&app).edit.playlist_name, "Another");

    send(&mut app, EditorMessage::SongsLoaded(rows(TOTAL + 5)));
    assert_eq!((scroll(&app), cursor(&app)), (before, Some(7)));

    // A shorter playlist has no row for the cursor or for the scroll.
    send(&mut app, EditorMessage::SongsLoaded(rows(4)));
    assert_eq!((scroll(&app), cursor(&app)), (0.0, Some(3)));
    send(&mut app, EditorMessage::SongsLoaded(rows(TOTAL)));
    assert_eq!(cursor(&app), Some(3));
}

/// What the server answers for the songs `ids`: rows numbered anew.
fn from_server(ids: Vec<String>) -> EditorMessage {
    let rows = ids.into_iter().enumerate().map(|(i, id)| {
        let mut song = make_queue_song(&id, &id, "Artist", "Album");
        song.entry_id = i as u64;
        song
    });
    EditorMessage::SongsLoaded(rows.collect())
}

/// A reload numbers the rows anew, so after songs were removed and saved a
/// number names another song. The list goes by the songs: what shows stays put
/// and the cursor stays on its own, the second copy of a song included.
#[test]
fn a_reload_goes_by_the_songs_and_not_by_their_numbers() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app();
    let twice = editor(&app).songs[30].id.clone();
    editor_mut(&mut app).songs[70].id = twice.clone();
    editor_mut(&mut app).common.slot_list.selected_indices = (2..22).collect();
    send(&mut app, EditorMessage::RemoveAt(2));
    assert_eq!(order(&app).len(), TOTAL - 20);
    click(&mut app, 50);
    page(&mut app, SlotListPageMessage::ScrollListTo(0.0));
    page(&mut app, SlotListPageMessage::ScrollListBy(1503.0));
    let cursors = |app: &Nokkvi| {
        let row = cursor(app).expect("a cursor");
        (row, editor(app).songs[row].id.clone())
    };
    assert_eq!(cursors(&app), (50, twice.clone()));
    let _ = app.update(Message::SplitView(SplitViewMessage::PlaylistEditsSaved(
        "later".into(),
    )));
    let before = scroll(&app);

    // One more at the end, added from the browsing panel.
    let mut ids = app.editor_song_ids();
    ids.push("new".into());
    send(&mut app, from_server(ids.clone()));
    assert_eq!(scroll(&app), before);
    assert_eq!(cursors(&app), (50, twice.clone()));

    // Two above are gone, by another client: the rows move up by themselves.
    ids.drain(3..5);
    send(&mut app, from_server(ids.clone()));
    let row = f64::from(list(&app).viewport().layout().metrics().song);
    assert_eq!(scroll(&app), before - 2.0 * row);
    assert_eq!(cursors(&app), (48, twice));

    // Its own song is gone: the next one has its place.
    ids.remove(48);
    let next = ids[48].clone();
    send(&mut app, from_server(ids));
    assert_eq!(cursors(&app), (48, next));
}

/// In slots a reload leaves the cursor and the scroll alone, as it always did.
#[test]
fn a_reload_in_slots_changes_no_position() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_of(TOTAL, false);
    editor_mut(&mut app).common.slot_list.set_offset(10, TOTAL);
    editor_mut(&mut app)
        .common
        .slot_list
        .set_selected(14, TOTAL);
    send(&mut app, EditorMessage::SongsLoaded(rows(13)));
    let slot_list = &editor(&app).common.slot_list;
    assert_eq!(slot_list.viewport_offset, 10);
    assert_eq!(slot_list.selected_offset, Some(14));
}

/// A window made smaller keeps the cursor's row in view, as the slots do. A
/// list scrolled away from its cursor stays where the user put it.
#[test]
fn a_smaller_window_keeps_the_cursor_in_view() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app();
    let _ = app.handle_window_resized(1000.0, 1100.0);
    let last = list(&app).viewport().visible_items().end - 2;
    click(&mut app, last);
    for height in [1000.0, 800.0, 650.0, 500.0] {
        let _ = app.handle_window_resized(1000.0, height);
        app.resync_slot_counts();
        assert!(shows(&app, last), "{height} tall");
    }
    page(&mut app, SlotListPageMessage::ScrollListTo(0.7));
    let before = scroll(&app);
    let _ = app.handle_window_resized(1000.0, 450.0);
    app.resync_slot_counts();
    assert_eq!(scroll(&app), before);
}

/// A long playlist reaches its end, and a song picked up there lands at the
/// start.
#[test]
fn a_playlist_of_thousands_reaches_its_end() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_of(5000, true);
    page(&mut app, SlotListPageMessage::ScrollListTo(1.0));
    assert!(shows(&app, 4999));
    drag(&mut app, DragEvent::Picked { index: 2 });
    let picked = editor(&app).drag_source.clone().expect("a drag");
    page(&mut app, SlotListPageMessage::ScrollListTo(0.0));
    let dropped = DragEvent::Dropped {
        index: 2,
        target_index: 1,
    };
    drag(&mut app, dropped);
    assert_eq!(order(&app)[1], picked[0]);
    assert!(shows(&app, 1));
    assert_eq!(scroll(&app), 0.0);
}

/// The window drawn and driven by the pointer, as a user has it.
struct Ui {
    app: Nokkvi,
    tree: Option<Tree>,
    renderer: iced::Renderer,
    id: window::Id,
    /// Rows are measured across several events, and other tests change their
    /// process-wide sizes.
    _sizes: parking_lot::MutexGuard<'static, ()>,
}

impl Ui {
    async fn new(list: bool, height: ListRowHeight) -> Self {
        let renderer = software_renderer().await;
        let sizes = crate::theme::THEME_MODE_LOCK.lock();
        let mut app = app_of(TOTAL, list);
        app.settings.list_row_height = height;
        // The bars take their form as the app settles, which moves the list.
        settle(&mut app);
        app.resync_slot_counts();
        Self {
            app,
            tree: None,
            renderer,
            id: window::Id::unique(),
            _sizes: sizes,
        }
    }

    fn send(&mut self, event: Event, at: Point) -> Vec<String> {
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
            &event,
            layout,
            mouse::Cursor::Available(at),
            &self.renderer,
            &mut shell,
            &Rectangle::with_size(size),
        );
        drop(root);
        self.tree = Some(tree);
        let messages: Vec<Message> = bus.drain().map(|(message, _)| message).collect();
        let sent = messages.iter().map(|m| format!("{m:?}")).collect();
        for message in messages {
            let _ = self.app.update(message);
        }
        sent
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

    /// The list's top edge in the window: the first height with a row under it.
    fn top(&mut self) -> f32 {
        (0..700)
            .map(|y| y as f32)
            .find(|y| {
                self.move_to(y + 0.5);
                editor(&self.app).common.slot_list.hovered_slot.is_some()
            })
            .expect("a list on screen")
    }
}

/// A row dragged by the pointer lands on the line, on a row's upper or lower
/// half, on itself, and past the list's edges, and is then highlighted. The
/// label never lies over the line.
#[tokio::test]
async fn a_row_dragged_by_the_pointer_lands_on_the_line() {
    for height in ListRowHeight::ALL {
        let mut ui = Ui::new(true, height).await;
        let top = ui.top();
        let row = list(&ui.app).viewport().layout().metrics().song;
        let foot = list(&ui.app).viewport().height();
        let from = top + row * 5.5;
        for (to, at) in [
            (row * 8.0 + 3.0, 7),
            (row * 9.0 - 3.0, 8),
            (row * 2.0 + 3.0, 2),
            // In its own place, by either half.
            (row * 5.0 + 3.0, 5),
            (row * 6.0 - 3.0, 5),
            // Let go above the list.
            (-30.0, 0),
        ] {
            let case = format!("{height:?}: to {to}");
            send(&mut ui.app, EditorMessage::SongsLoaded(rows(TOTAL)));
            page(&mut ui.app, SlotListPageMessage::ScrollListTo(0.0));
            ui.press(from);
            ui.move_to(from + 40.0);
            ui.move_to(top + to);
            assert_eq!(editor(&ui.app).drag_source, Some(vec![5]), "{case}");
            assert!(ui.app.render_within_list_drag_slot().is_some(), "{case}");
            let sent = ui.release(top + to);
            assert!(sent.iter().all(|m| !m.contains("SetOffset")), "{case}");
            assert_eq!(order(&ui.app)[at], 5, "{case}: {:?}", &order(&ui.app)[..12]);
            assert_eq!(cursor(&ui.app), Some(at), "{case}");
            assert_eq!(is_dirty(&ui.app), at != 5, "{case}");
        }

        // Held at the foot it scrolls, and lands where the line is by then.
        send(&mut ui.app, EditorMessage::SongsLoaded(rows(TOTAL)));
        page(&mut ui.app, SlotListPageMessage::ScrollListTo(0.0));
        ui.press(from);
        ui.move_to(from + 40.0);
        ui.move_to(top + foot - 10.0);
        assert_eq!(editor(&ui.app).drag_edge, EdgeZone::Bottom, "{height:?}");
        for _ in 0..10 {
            let _ = ui.app.tick_within_list_autoscroll();
            ui.app.resync_slot_counts();
        }
        assert!(scroll(&ui.app) > f64::from(row) * 5.0, "{height:?}");
        ui.move_to(top + foot - 10.0);
        let line = editor(&ui.app).drag_target_slot.expect("a line");
        let line = list(&ui.app).viewport().visible_rows().start + line;
        ui.release(top + foot - 10.0);
        let at = order(&ui.app).iter().position(|e| *e == 5);
        assert_eq!(at, Some(line - 1), "{height:?}");
        assert!(shows(&ui.app, line - 1), "{height:?}");
    }
}

/// A drag from the browsing panel goes by the row under the pointer, wherever
/// the list is scrolled to: its line and its drop are both at that row's top.
#[tokio::test]
async fn a_drag_from_the_browsing_panel_goes_by_the_row_under_the_pointer() {
    for height in ListRowHeight::ALL {
        let mut ui = Ui::new(true, height).await;
        let top = ui.top();
        for scrolled in [0.0, 1517.0, 99999.0] {
            page(&mut ui.app, SlotListPageMessage::ScrollListTo(0.0));
            page(&mut ui.app, SlotListPageMessage::ScrollListBy(scrolled));
            let foot = list(&ui.app).viewport().height();
            // The first and the last row on screen are cut by the edges.
            for y in [1.0, foot * 0.4, foot - 1.0] {
                ui.move_to(top + y);
                let at = ui.app.compute_editor_drop_slot().expect("a place");
                let hovered = editor(&ui.app).common.slot_list.hovered_slot;
                let line = hovered.expect("a row").slot_index();
                let view = list(&ui.app).viewport();
                assert_eq!(view.visible_rows().start + line, at, "{height:?} {y}");
                let row = view.row_y(at)..view.row_y(at + 1);
                assert!(row.contains(&y), "{height:?}: {y} in {row:?}");
            }
        }
    }
}

/// A click selects, one with Ctrl or Shift adds, and a second one on the same
/// row plays nothing.
#[tokio::test]
async fn a_click_selects_and_never_plays() {
    let mut ui = Ui::new(true, ListRowHeight::OneLine).await;
    let y = ui.top() + 100.0;
    ui.press(y);
    ui.release(y);
    let row = cursor(&ui.app);
    let songs = order(&ui.app);
    ui.press(y);
    let sent = ui.release(y).join(" ");
    // It asks for what Enter does, which the editor has no use for.
    assert!(sent.contains("ActivateCenter"), "{sent}");
    let enter = EditorMessage::SlotList(SlotListPageMessage::ActivateCenter(false));
    assert_eq!(ui.app.handle_editor_message(enter).units(), 0);
    assert_eq!((cursor(&ui.app), order(&ui.app)), (row, songs));
    for (row, keys, ticked) in [
        (9, Modifiers::CTRL, vec![3, 9]),
        (12, Modifiers::SHIFT, vec![9, 10, 11, 12]),
    ] {
        if ticked.len() == 2 {
            click(&mut ui.app, 3);
        }
        page(&mut ui.app, SlotListPageMessage::SetOffset(row, keys));
        let ticks = &editor(&ui.app).common.slot_list.selected_indices;
        assert_eq!(*ticks, ticked.into_iter().collect::<BTreeSet<_>>());
    }
}

/// A small repeatable random source, so a failure names a seed to run again.
struct Dice(u64);

impl Dice {
    /// A number below `n` (0 for an empty range).
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % n.max(1) as u64) as usize
    }
}

/// Whatever is clicked, dragged, removed, added, resized or switched: the list
/// has a row per song, the cursor and the ticks name songs that are there, and
/// no song is lost or doubled by a move.
#[test]
fn random_edits_never_leave_the_list_broken() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for seed in 0..60 {
        let mut dice = Dice(seed);
        let mut app = app_of([0, 1, 7, TOTAL][dice.below(4)], dice.below(4) > 0);
        let mut trail = format!("seed {seed}");
        for _ in 0..120 {
            let total = order(&app).len();
            let row = dice.below(total);
            let step = dice.below(16);
            trail.push_str(&format!(" | {step}:{row}"));
            let mut before = order(&app);
            before.sort_unstable();
            let mut moves_only = true;
            match step {
                0 | 1 => {
                    let key = EditorMessage::StepKey {
                        down: step == 1,
                        field: None,
                    };
                    send(&mut app, key);
                }
                2 => {
                    let pixels = dice.below(6000) as f32 - 3000.0;
                    page(&mut app, SlotListPageMessage::ScrollListBy(pixels));
                }
                3 => {
                    let share = dice.below(101) as f32 / 100.0;
                    page(&mut app, SlotListPageMessage::ScrollListTo(share));
                }
                4 | 5 if total > 0 => {
                    let keys = [Modifiers::empty(), Modifiers::CTRL, Modifiers::SHIFT];
                    let click = SlotListPageMessage::SetOffset(row, keys[dice.below(3)]);
                    page(&mut app, click);
                }
                6 if total > 0 => page(&mut app, SlotListPageMessage::SelectionToggle(row)),
                7 => page(&mut app, SlotListPageMessage::SelectAllToggle),
                8 => {
                    let drawn = editor(&app).common.slot_list.list();
                    let drawn = drawn.map_or(9, |list| list.viewport().visible_rows().len());
                    let index = dice.below(drawn);
                    drag(&mut app, DragEvent::Picked { index });
                    let dragged = DragEvent::Dragged {
                        cursor: Point::new(100.0, 300.0),
                        edge: [EdgeZone::Top, EdgeZone::Bottom][dice.below(2)],
                        target_slot: 1,
                    };
                    drag(&mut app, dragged);
                    for _ in 0..dice.below(6) {
                        let _ = app.tick_within_list_autoscroll();
                        app.resync_slot_counts();
                    }
                    let target_index = dice.below(drawn + 1);
                    let picked = editor(&app).drag_source.clone();
                    let dropped = DragEvent::Dropped {
                        index,
                        target_index,
                    };
                    drag(&mut app, dropped);
                    if let (Some(picked), true) = (
                        picked.filter(|picked| !picked.is_empty()),
                        editor(&app).common.slot_list.list().is_some(),
                    ) {
                        assert_eq!(under_cursor(&app), Some(picked[0]), "{trail}");
                        let room = list(&app).viewport().height();
                        let one = list(&app).viewport().layout().metrics().song;
                        let at = cursor(&app).expect("a cursor");
                        assert!(room < one || shows(&app, at), "out of sight: {trail}");
                    }
                }
                9 => {
                    let ticked = editor(&app).common.activation_batch();
                    let _ = app.handle_move_track(dice.below(2) == 0);
                    app.resync_slot_counts();
                    let after = editor(&app).common.activation_batch();
                    assert_eq!(
                        ticked.map(|rows| rows.len()),
                        after.map(|rows| rows.len()),
                        "{trail}"
                    );
                }
                10 => {
                    moves_only = false;
                    remove_key(&mut app);
                }
                11 => {
                    moves_only = false;
                    let entry = [
                        EditorMessage::RemoveAt(row),
                        EditorMessage::RemoveDuplicates,
                    ];
                    let cursor_song = under_cursor(&app);
                    let is_list = editor(&app).common.slot_list.list().is_some();
                    send(&mut app, entry[dice.below(2)].clone());
                    if let Some(song) = cursor_song.filter(|song| order(&app).contains(song))
                        && is_list
                    {
                        assert_eq!(under_cursor(&app), Some(song), "{trail}");
                    }
                }
                12 => {
                    moves_only = false;
                    let count = 1 + dice.below(4);
                    let inserted = EditorMessage::SongsInserted {
                        rows: rows(count),
                        at: dice.below(total + 2),
                    };
                    let cursor_song = under_cursor(&app);
                    let is_list = editor(&app).common.slot_list.list().is_some();
                    send(&mut app, inserted);
                    assert_eq!(order(&app).len(), total + count, "{trail}");
                    if is_list && cursor_song.is_some() {
                        assert_eq!(under_cursor(&app), cursor_song, "{trail}");
                    }
                }
                14 if editor(&app).common.slot_list.list().is_some() => {
                    // The server's rows, some gone and some new.
                    moves_only = false;
                    let mut ids = app.editor_song_ids();
                    ids.drain(row..(row + dice.below(4)).min(total));
                    ids.extend((0..dice.below(3)).map(|i| format!("new{i}")));
                    let count = |ids: &[String], id: &str| ids.iter().filter(|i| *i == id).count();
                    let song =
                        |app: &Nokkvi| cursor(app).map(|row| editor(app).songs[row].id.clone());
                    let was = song(&app).filter(|id| {
                        let all = count(&app.editor_song_ids(), id);
                        all == count(&ids, id)
                    });
                    send(&mut app, from_server(ids));
                    if was.is_some() {
                        assert_eq!(song(&app), was, "{trail}");
                    }
                }
                13 => {
                    let width = 700.0 + dice.below(1500) as f32;
                    let height = 120.0 + dice.below(1400) as f32;
                    let _ = app.handle_window_resized(width, height);
                }
                _ => {
                    app.settings.list_row_height = ListRowHeight::ALL[dice.below(2)];
                    app.settings.list_spacing = ListSpacing::ALL[dice.below(3)];
                    app.show_as_list(LibraryList::PlaylistEditor, dice.below(3) > 0);
                    app.resync_slot_counts();
                }
            }

            let now = order(&app);
            if moves_only {
                let mut now = now.clone();
                now.sort_unstable();
                assert_eq!(now, before, "songs lost or doubled: {trail}");
            }
            let editor = editor(&app);
            assert_eq!(editor.load_state, EditorLoadState::Loaded);
            let slot_list = &editor.common.slot_list;
            let ticks = &slot_list.selected_indices;
            assert!(ticks.iter().all(|row| *row < now.len()), "{trail}");
            assert_eq!(cursor(&app).is_some(), !now.is_empty(), "{trail}");
            if let Some(list) = slot_list.list() {
                let view = list.viewport();
                assert_eq!(view.layout().item_count(), now.len(), "{trail}");
                assert_eq!(view.layout().rows().len(), now.len(), "{trail}");
                assert!(view.scroll() >= 0.0, "{trail}");
                assert!(view.visible_rows().end <= now.len(), "{trail}");
            }
        }
    }
}
