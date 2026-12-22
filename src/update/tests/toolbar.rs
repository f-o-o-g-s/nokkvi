//! The pages' toolbars: what their data reads of the app's state.

use crate::{
    Nokkvi, View,
    app_message::{Message, OpenMenu},
    app_view::LibraryPage,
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
    app.queue_toolbar_data(LINE, &app.filter_queue_songs(), &chrome)
}

/// A search narrows the count and its duration; the total stays.
#[test]
fn the_queue_toolbar_counts_the_shown_rows() {
    let mut app = test_app();
    app.library.queue_songs = vec![
        make_queue_song_full("s1", "Pop Song", "A", "Album", 1, 100, "Pop"),
        make_queue_song_full("s2", "Rock Song", "B", "Album", 2, 200, "Rock"),
        make_queue_song_full("s3", "Rock Again", "C", "Album", 3, 30, "Rock"),
    ]
    .into();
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
    let _full = crate::test_helpers::FullToolbar::under_held_lock();
    crate::theme::set_autohide_toolbar(true);
    let mut app = test_app();
    app.albums_page.common.set_window_focused(true);
    app.songs_page.common.set_window_focused(true);
    let collapsed = |app: &Nokkvi| {
        [
            LibraryPage::Albums,
            LibraryPage::Songs,
            LibraryPage::Harbour,
        ]
        .map(|page| {
            let room = app.library_page_chrome(page).header_room();
            room.expect("the page draws its header").collapsed
        })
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
    let _theme = crate::theme::THEME_MODE_LOCK.lock();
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
    let _theme = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = test_app();
    app.active_playlist_info = Some(crate::state::ActivePlaylistContext::minimal(
        "pl-1".into(),
        "A playlist with a name far too long for any toolbar it will be on".into(),
        "A comment".into(),
    ));
    // Hovered long enough to open its detail block on the page's own header.
    app.queue_page.playlist_strip_expanded = true;
    let on_line = app.page_toolbar(View::Queue, LINE).expect("a toolbar");
    let size = laid_out(&renderer, on_line, iced::Size::new(LINE.width, 200.0));
    assert_eq!(size.height, LINE.height, "the line has no room under it");
    // The tools stand at the line's end: the name is the first thing on it.
    let pressed_at = |width: f32, x: f32| {
        let toolbar = app
            .page_toolbar(View::Queue, ToolbarRoom::line(width, 38.0))
            .expect("the queue has a toolbar");
        let size = iced::Size::new(width, 200.0);
        press(&renderer, toolbar, size, (x, 36.0)).sent
    };
    let name_at = |width: f32| {
        let sent = (0..width as u16)
            .step_by(12)
            .map(|x| pressed_at(width, f32::from(x)))
            .find(|sent| !sent.is_empty())
            .expect("a button on the line");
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

/// A line with too little room for its tools cuts them at their own end: a
/// press on what stands after them (the navigation's library picker) never
/// reaches the button hidden behind it.
#[tokio::test]
async fn tools_cut_by_a_narrow_line_take_no_press_past_their_end() {
    let renderer = software_renderer().await;
    let _theme = crate::theme::THEME_MODE_LOCK.lock();
    let app = test_app();
    for width in [40.0_f32, 90.0, 130.0] {
        for past in (4..160).step_by(12).map(|x| width + x as f32) {
            let tools = app
                .page_toolbar(View::Albums, ToolbarRoom::line(width, 37.0))
                .expect("a toolbar");
            let line = iced::widget::row![
                iced::widget::container(tools).width(width),
                iced::widget::Space::new().width(400.0),
            ];
            let size = iced::Size::new(width + 400.0, 37.0);
            let pressed = press(&renderer, iced::Widget::boxed(line), size, (past, 18.0));
            assert!(
                pressed.sent.is_empty() && !pressed.captured,
                "a press {past} on tools {width} wide sent {:?}",
                pressed.sent
            );
        }
    }
}

/// What a diff from `old` to a page shaped like `new` drops: a node whose tag
/// changes, and the children past the new count.
fn dropped<'t>(
    old: &'t iced::advanced::widget::Tree,
    new: &iced::advanced::widget::Tree,
) -> Vec<&'t iced::advanced::widget::Tree> {
    if old.tag != new.tag {
        return vec![old];
    }
    let kept = old.children.len().min(new.children.len());
    let mut gone: Vec<_> = old.children[kept..].iter().collect();
    for (old, new) in old.children.iter().zip(&new.children) {
        gone.extend(dropped(old, new));
    }
    gone
}

fn nodes(tree: &iced::advanced::widget::Tree) -> usize {
    1 + tree.children.iter().map(nodes).sum::<usize>()
}

/// The page's column in both trees: the node that keeps its size while its first
/// row, the header with the select-all bar under it, shrinks.
fn page_columns<'t>(
    with: &'t iced::advanced::widget::Tree,
    without: &'t iced::advanced::widget::Tree,
) -> Option<[&'t iced::advanced::widget::Tree; 2]> {
    let first_row = |column: &iced::advanced::widget::Tree| Some(column.children.first()?.size);
    if with.size == without.size && first_row(with)? != first_row(without)? {
        return Some([with, without]);
    }
    let mut pairs = with.children.iter().zip(&without.children);
    pairs.find_map(|(with, without)| page_columns(with, without))
}

fn holds(tree: &iced::advanced::widget::Tree, tag: iced::advanced::widget::tree::Tag) -> bool {
    tree.tag == tag || tree.children.iter().any(|child| holds(child, tag))
}

/// A page whose toolbar is drawn elsewhere leaves its header out and nothing
/// else moves: the toolbar is all the page's widget tree loses (the select-all
/// bar and the list keep their state), the list gets the header's height, and a
/// search goes on narrowing it.
#[tokio::test]
async fn a_page_leaves_its_header_out_and_keeps_the_rest() {
    use iced::{Widget as _, advanced::widget::Tree};

    use crate::widgets::slot_list::{SELECT_HEADER_HEIGHT, view_header_chrome};

    let renderer = software_renderer().await;
    let _theme = crate::theme::THEME_MODE_LOCK.lock();
    let _full = crate::test_helpers::FullToolbar::under_held_lock();
    let input =
        Tree::new::<String, iced::Theme, iced::Renderer>(&iced::widget::text_input("", "")).tag;
    let mut app = test_app();
    app.library.queue_songs = vec![make_queue_song("s1", "Alone", "A", "Album")].into();
    let albums = vec![make_album("a1", "Alone", "A"), make_album("a2", "Al", "B")];
    app.library.albums.set_from_vec(albums);
    app.queue_page.common.search_query = "alone".to_string();
    app.albums_page.common.search_query = "alone".to_string();
    for select in [false, true] {
        app.queue_page.column_visibility.select = select;
        app.albums_page.column_visibility.select = select;

        let bleed = crate::widgets::base_slot_list_layout::ArtworkBleed::NONE;
        let albums = |on_line: bool| {
            let mut data = app.build_albums_view_data(true, bleed);
            data.chrome.header_on_line = on_line;
            let toolbar = data
                .chrome
                .header_room()
                .map(|room| app.albums_toolbar_data(room));
            assert_eq!(toolbar.is_none(), on_line);
            app.albums_page
                .view(data, toolbar)
                .map(Message::Albums)
                .boxed()
        };
        let queue = |on_line: bool| {
            let mut data = app.build_queue_view_data(bleed);
            data.chrome.header_on_line = on_line;
            let toolbar = data
                .chrome
                .header_room()
                .map(|room| app.queue_toolbar_data(room, &data.queue_songs, &data.chrome));
            app.queue_page
                .view(data, toolbar)
                .map(Message::Queue)
                .boxed()
        };
        let tree_of = |mut page: iced::Element<'_, Message>| {
            mount(&renderer, &mut page, iced::Size::new(1000.0, 700.0))
        };
        let header = ToolbarRoom::header(1000.0, false);
        let mut albums_toolbar = app.albums_page.toolbar(&app.albums_toolbar_data(header));
        let mut queue_toolbar = app.queue_page.toolbar(&app.queue_toolbar_data(
            header,
            &app.filter_queue_songs(),
            &app.queue_chrome_inputs(),
        ));
        let max = iced::Size::new(1000.0, 200.0);
        let height = view_header_chrome();
        for (what, toolbar, with, without) in [
            (
                "Albums",
                mount(&renderer, &mut albums_toolbar, max),
                tree_of(albums(false)),
                tree_of(albums(true)),
            ),
            (
                "the queue",
                mount(&renderer, &mut queue_toolbar, max),
                tree_of(queue(false)),
                tree_of(queue(true)),
            ),
        ] {
            let gone = dropped(&with, &without);
            assert!(
                gone.iter().any(|node| holds(node, input)),
                "{what}: the search field went with the toolbar"
            );
            assert_eq!(
                gone.into_iter().map(nodes).sum::<usize>(),
                nodes(&toolbar),
                "{what}, select {select}: the toolbar goes, the rest stays"
            );
            assert!(!holds(&without, input), "{what}: no field is left behind");
            let [with, without] = page_columns(&with, &without)
                .unwrap_or_else(|| panic!("{what}: the page shrinks its first row"));
            let bar = if select { SELECT_HEADER_HEIGHT } else { 0.0 };
            let first = |column: &Tree| column.children[0].size.height;
            assert_eq!([first(with), first(without)], [height + bar, bar], "{what}");
            let rest = |column: &Tree| -> f32 {
                let below = column.children[1..].iter();
                below.map(|row| row.size.height).sum()
            };
            assert_eq!(
                rest(without) - rest(with),
                height,
                "{what}, select {select}: the list gets the header's height"
            );
        }

        // The slot count the page renders and the one `resync_slot_counts`
        // stores come from these chromes.
        let mut library = app.library_page_chrome(LibraryPage::Albums);
        let mut queue = app.queue_chrome_inputs();
        let chrome_height = crate::views::queue::view::queue_chrome_height;
        let before = [library.height(), chrome_height(&queue)];
        library.header_on_line = true;
        queue.header_on_line = true;
        for (before, after) in before
            .into_iter()
            .zip([library.height(), chrome_height(&queue)])
        {
            assert!((before - after - height).abs() < 0.01, "select {select}");
        }
    }
    assert_eq!(
        queue_toolbar(&app).base.shown,
        1,
        "the query still narrows it"
    );
}

/// A page's header is as tall as its chrome counts, folded away or not: the
/// chrome answers once a frame, and a second answer could differ (the
/// hotkeys' reveal runs out by the clock).
#[tokio::test]
async fn a_header_is_folded_away_exactly_when_its_chrome_says_so() {
    let renderer = software_renderer().await;
    let _theme = crate::theme::THEME_MODE_LOCK.lock();
    let _full = crate::test_helpers::FullToolbar::under_held_lock();
    let app = test_app();
    let max = iced::Size::new(1000.0, 200.0);
    for hidden in [false, true] {
        let mut chrome = app.library_page_chrome(LibraryPage::Albums);
        chrome.toolbar_collapsed = hidden;
        let room = chrome.header_room().expect("the page draws its header");
        let toolbar = app.albums_page.toolbar(&app.albums_toolbar_data(room));
        let counted = chrome.height();
        chrome.header_on_line = true;
        assert!(
            (laid_out(&renderer, toolbar, max).height - (counted - chrome.height())).abs() < 0.01,
            "hidden: {hidden}"
        );
    }
}
