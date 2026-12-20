//! The pages' toolbars: what their data reads of the app's state.

use crate::{
    Nokkvi, View,
    app_message::{Message, OpenMenu},
    test_helpers::*,
    widgets::view_header::ToolbarRoom,
};

/// The line the tabs and a toolbar share, as tall as a flat top bar.
const LINE: ToolbarRoom = ToolbarRoom::line(700.0, 38.0);

fn bounds(x: f32) -> iced::Rectangle {
    iced::Rectangle::new(iced::Point::new(x, 4.0), iced::Size::new(24.0, 24.0))
}

fn queue_toolbar(app: &Nokkvi) -> crate::views::QueueToolbarData<'_> {
    let chrome = app.queue_chrome_inputs();
    app.queue_toolbar_data(chrome.header_room(), &app.filter_queue_songs(), &chrome)
}

/// A search narrows the count and its duration; the total stays.
#[test]
fn the_queue_toolbar_counts_the_shown_rows() {
    let mut app = test_app();
    app.library.queue_songs = vec![
        make_queue_song_full("s1", "Pop Song", "A", "Album", 1, 100, "Pop"),
        make_queue_song_full("s2", "Rock Song", "B", "Album", 2, 200, "Rock"),
        make_queue_song_full("s3", "Rock Again", "C", "Album", 3, 30, "Rock"),
    ];
    let all = queue_toolbar(&app).base;
    assert_eq!((all.shown, all.total), (3, 3));
    assert_eq!(all.duration_secs, Some(330));

    app.queue_page.common.search_query = "rock".to_string();
    let found = queue_toolbar(&app).base;
    assert_eq!((found.shown, found.total), (2, 3));
    assert_eq!(found.duration_secs, Some(230));
}

/// Each menu's button hears of its own menu and of no other.
#[test]
fn a_toolbar_knows_where_its_own_menus_opened() {
    let mut app = test_app();
    app.active_playlist_info = Some(crate::state::ActivePlaylistContext::minimal(
        "pl-1".into(),
        "Mix".into(),
        String::new(),
    ));
    let at = |app: &Nokkvi| {
        let queue = queue_toolbar(app);
        [
            app.albums_toolbar_data(LINE).columns_at,
            queue.base.columns_at,
            queue.sync_at,
            queue.playlist.and_then(|playlist| playlist.menu_at),
            app.playlists_toolbar_data(LINE).create_at,
        ]
    };
    assert_eq!(at(&app), [None; 5]);
    for (index, menu) in [
        OpenMenu::CheckboxDropdown {
            view: View::Albums,
            trigger_bounds: bounds(1.0),
        },
        OpenMenu::CheckboxDropdown {
            view: View::Queue,
            trigger_bounds: bounds(1.0),
        },
        OpenMenu::QueueSync {
            trigger_bounds: bounds(1.0),
        },
        OpenMenu::QueuePlaylist {
            trigger_bounds: bounds(1.0),
        },
        OpenMenu::PlaylistsCreate {
            trigger_bounds: bounds(1.0),
        },
    ]
    .into_iter()
    .enumerate()
    {
        app.open_menu = Some(menu);
        let mut expected = [None; 5];
        expected[index] = Some(bounds(1.0));
        assert_eq!(at(&app), expected, "menu {index}");
    }
}

/// The queue's commands follow the server and the station.
#[test]
fn the_queue_toolbar_offers_the_server_pair_only_while_it_means_something() {
    let mut app = test_app();
    assert!(!queue_toolbar(&app).server_queue, "before the probe");
    let _ = app.update(Message::OpenSubsonicExtensionsFetched(Some(vec![
        "indexBasedQueue".to_string(),
    ])));
    assert!(queue_toolbar(&app).server_queue);
    seed_radio_playback(&mut app);
    assert!(!queue_toolbar(&app).server_queue, "a station plays");
}

/// An open header menu holds an auto-hide toolbar out, on the page whose menu
/// it is; Harbour's never collapses.
#[test]
fn a_library_toolbar_collapses_unless_its_menu_is_open() {
    let _theme = crate::theme::THEME_MODE_LOCK.lock();
    crate::theme::set_autohide_toolbar(true);
    let mut app = test_app();
    app.albums_page.common.set_window_focused(true);
    app.songs_page.common.set_window_focused(true);
    let collapsed = |app: &Nokkvi| {
        [
            app.albums_toolbar_data(LINE).collapsed,
            app.songs_toolbar_data(LINE).collapsed,
            app.harbour_toolbar_data(LINE).base.collapsed,
        ]
    };
    let closed = collapsed(&app);
    app.open_menu = Some(OpenMenu::CheckboxDropdown {
        view: View::Albums,
        trigger_bounds: bounds(1.0),
    });
    let open = collapsed(&app);
    crate::theme::set_autohide_toolbar(false);
    assert_eq!(closed, [true, true, false]);
    assert_eq!(open, [false, true, false]);
}

/// Each page's toolbar can be drawn away from the page, as tall as the line it
/// is put on and with nothing under it.
#[tokio::test]
async fn every_list_page_has_a_toolbar_for_a_line() {
    let renderer = software_renderer().await;
    let app = test_app();
    for view in View::ALL.iter().copied() {
        let toolbar = app.page_toolbar(view, LINE);
        if matches!(view, View::Settings | View::PlaylistEditor) {
            assert!(toolbar.is_none(), "{view:?} has no list toolbar");
            continue;
        }
        let size = laid_out(
            &renderer,
            toolbar.unwrap_or_else(|| panic!("{view:?} has a toolbar")),
            iced::Size::new(LINE.width, 200.0),
        );
        assert_eq!(size, iced::Size::new(700.0, 38.0), "{view:?}");
    }
}

/// The playlist's name is fitted to the line it is on, not to the list: its
/// button, which the menu hangs from, narrows with the room.
#[tokio::test]
async fn the_playing_playlists_name_fits_the_room_it_is_given() {
    let renderer = software_renderer().await;
    let mut app = test_app();
    app.active_playlist_info = Some(crate::state::ActivePlaylistContext::minimal(
        "pl-1".into(),
        "A playlist with a name far too long for any toolbar it will be on".into(),
        String::new(),
    ));
    let name_at = |width: f32| {
        let toolbar = app
            .page_toolbar(View::Queue, ToolbarRoom::line(width, 38.0))
            .expect("the queue has a toolbar");
        let sent = press(
            &renderer,
            toolbar,
            iced::Size::new(width, 200.0),
            (12.0, 36.0),
        )
        .sent;
        match sent.as_slice() {
            [
                Message::Queue(crate::views::QueueMessage::SetOpenMenu(Some(
                    OpenMenu::QueuePlaylist { trigger_bounds },
                ))),
            ] => *trigger_bounds,
            other => panic!("the name's button opens its menu, not {other:?}"),
        }
    };
    let (wide, narrow) = (name_at(900.0), name_at(420.0));
    assert_eq!((wide.height, narrow.height), (38.0, 38.0));
    assert!(
        narrow.width < wide.width - 40.0,
        "{narrow:?} on the narrow line, {wide:?} on the wide one"
    );
}
