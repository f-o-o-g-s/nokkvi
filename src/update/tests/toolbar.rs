//! The pages' toolbars: what their data reads of the app's state.

use crate::{
    Nokkvi, View,
    app_message::{Message, OpenMenu},
    test_helpers::*,
};

fn bounds(x: f32) -> iced::Rectangle {
    iced::Rectangle::new(iced::Point::new(x, 4.0), iced::Size::new(24.0, 24.0))
}

fn queue_toolbar(app: &Nokkvi) -> crate::views::QueueToolbarData<'_> {
    app.queue_toolbar_data(&app.filter_queue_songs(), &app.queue_chrome_inputs())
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
            app.albums_toolbar_data().columns_at,
            queue.base.columns_at,
            queue.sync_at,
            queue.playlist.and_then(|playlist| playlist.menu_at),
            app.playlists_toolbar_data().create_at,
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
            app.albums_toolbar_data().collapsed,
            app.songs_toolbar_data().collapsed,
            app.harbour_toolbar_data().base.collapsed,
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
