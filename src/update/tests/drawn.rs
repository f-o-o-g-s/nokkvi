//! What the window draws, and what a click in it sends: the whole `view()`,
//! laid out as in the app and read back as its texts.
//!
//! Where a pane stands, how large it is and which view it holds are answers
//! the app gives itself (`layout.rs`); these look at what comes of them.

use iced::{Event, Point, Rectangle, Renderer, Size, mouse};
use nokkvi_data::types::{
    pane_layout::{LAYOUT_PRESETS, PaneLayout, PaneView, PanelKind},
    player_settings::{ArtworkCover, CoverPaneFit, LyricsMode, QueueLayout, VisualizationMode},
};

use super::list_texts::{Shown, at};
use crate::{
    Nokkvi, View,
    app_message::{ContextMenuId, LayoutMessage, Message, OpenMenu, TheaterMessage},
    test_helpers::*,
    theme,
    views::header_row::shown::texts,
    widgets::theater_corner::{CORNER_BUTTON_SIZE, CORNER_INSET},
};

/// The home screen on Albums, the panes as `spec` has them, over a library of
/// a few albums and songs.
fn window(spec: &str) -> Nokkvi {
    let mut app = home_app();
    app.current_view = View::Albums;
    seed_albums(&mut app, albums_indexed(3));
    seed_songs(&mut app, songs_indexed(3));
    let layout = PaneLayout::parse(spec).expect("a layout");
    let _ = app.apply_pane_layout(&layout);
    // Wide enough for every chip of the layout editor's banner.
    let _ = app.handle_window_resized(2000.0, 900.0);
    settle(&mut app);
    app
}

fn size(app: &Nokkvi) -> Size {
    Size::new(app.window.width, app.window.height)
}

fn shown(app: &Nokkvi, renderer: &Renderer) -> Shown {
    let Size { width, height } = size(app);
    let window = app.view(iced::window::Id::unique());
    texts(window, width, height, renderer)
}

pub(super) fn click_on(app: &Nokkvi, at: Point, renderer: &Renderer) -> Vec<Message> {
    let window = app.view(iced::window::Id::unique());
    click(renderer, window, size(app), (at.x, at.y))
}

/// What a right press at `at` sends from the whole window.
pub(super) fn right_click(app: &Nokkvi, at: Point, renderer: &Renderer) -> Vec<Message> {
    let window = app.view(iced::window::Id::unique());
    let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right));
    send(renderer, window, size(app), &press, (at.x, at.y)).sent
}

/// The message that opens the menu `id` for a right press at `at`: a menu
/// opens a little off the pointer.
pub(super) fn opens(id: ContextMenuId, at: Point) -> Message {
    Message::SetOpenMenu(Some(OpenMenu::Context {
        id,
        position: at + iced::Vector::new(5.0, 5.0),
    }))
}

/// Where the pane of `kind` stands in the window.
fn pane_box(app: &Nokkvi, kind: PanelKind) -> Rectangle {
    let pane = app.layout.pane_of(kind).expect("the layout has the panel");
    let grid = app.layout_grid_size();
    let region = app.layout.regions(grid)[&pane];
    // The grid ends where the player bar begins.
    let bottom = app.window.height - crate::widgets::player_bar::player_bar_height();
    region + iced::Vector::new(app.window.width - grid.width, bottom - grid.height)
}

#[tokio::test]
async fn every_pane_shows_its_own_panel() {
    let renderer = software_renderer().await;
    let mut app = window("row(50, main, col(50, songs, row(50, lyrics, visualizer)))");
    // Each of the two says so in its own pane while it has nothing to draw.
    app.settings.visualization_mode = VisualizationMode::Off;
    app.settings.lyrics_mode = LyricsMode::Off;
    let shown = shown(&app, &renderer);
    for (text, panel) in [
        ("Album 0", PanelKind::Main),
        ("Song 0", PanelKind::View(PaneView::Songs)),
        ("Lyrics are off", PanelKind::Lyrics),
        ("The visualizer is off", PanelKind::Visualizer),
    ] {
        let found: Vec<_> = shown.iter().filter(|(said, _)| said == text).collect();
        assert_eq!(found.len(), 1, "{text:?} in {shown:#?}");
        let (pane, stands) = (pane_box(&app, panel), found[0].1.center());
        assert!(
            pane.contains(stands),
            "{text:?} at {stands:?}, not in {pane:?}"
        );
    }
}

#[tokio::test]
async fn the_player_bar_is_drawn_along_the_windows_bottom_edge() {
    let renderer = software_renderer().await;
    for spec in ["", "row(50, main, songs)"] {
        let app = window(spec);
        let bar = app.window.height - crate::widgets::player_bar::player_bar_height();
        let shown = shown(&app, &renderer);
        // The time played and the song's length.
        let times = shown.iter().filter(|(said, _)| said == "0:00");
        let below = times.filter(|(_, stands)| stands.y >= bar).count();
        assert_eq!(below, 2, "{spec:?}: {shown:#?}");
    }
}

#[tokio::test]
async fn a_built_in_layouts_chip_applies_that_layout() {
    let renderer = software_renderer().await;
    let mut app = window("row(50, main, songs)");
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    let shown = shown(&app, &renderer);
    for preset in LAYOUT_PRESETS {
        let chip = at(&shown, preset.label).expect(preset.label).center();
        let sent = click_on(&app, chip, &renderer);
        let applied = sent.iter().any(|message| {
            matches!(message, Message::Layout(LayoutMessage::ApplyPreset(key)) if *key == preset.key)
        });
        assert!(applied, "{} sent {sent:?}", preset.label);
    }
}

/// From the left: split right, split down, keep the width, add a tab, choose
/// another panel, close.
#[tokio::test]
async fn a_pane_titles_buttons_do_what_their_icons_say() {
    let renderer = software_renderer().await;
    let mut app = window("row(50, main, songs)");
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    settle(&mut app);
    let songs = PanelKind::View(PaneView::Songs);
    let pane = app.layout.pane_of(songs).expect("the Songs pane");
    let y = at(&shown(&app, &renderer), "Songs")
        .expect("the title")
        .center_y();

    let mut sent: Vec<String> = Vec::new();
    // The buttons end at the pane's edge, here the window's.
    let mut x = app.window.width - 200.0;
    while x < app.window.width {
        for message in click_on(&app, Point::new(x, y), &renderer) {
            let said = format!("{message:?}");
            // Beside the buttons a press picks the pane up.
            let carried = said.starts_with("Layout(Dragged(");
            if !carried && sent.last() != Some(&said) {
                sent.push(said);
            }
        }
        x += 6.0;
    }
    let buttons = [
        format!("Split({pane:?}, Row)"),
        format!("Split({pane:?}, Column)"),
        format!("ToggleFixed({pane:?})"),
        format!("PickTab({pane:?})"),
        format!("PickPanel({pane:?})"),
        format!("Close({pane:?})"),
    ]
    .map(|button| format!("Layout({button})"));
    assert_eq!(sent, buttons);
}

/// The Time tick in the columns menu, in Songs and in the Queue.
#[tokio::test]
async fn a_song_lists_time_column_follows_its_tick() {
    let renderer = software_renderer().await;
    for ticked in [true, false] {
        let mut app = window("row(50, songs, queue)");
        let mut row = make_queue_song("q", "Queued", "Artist", "Album");
        (row.duration, row.duration_seconds) = ("4:00".to_owned(), 240);
        app.library.queue_songs = vec![row].into();
        app.settings.queue_layout = QueueLayout::Slots;
        app.songs_page.column_visibility.duration = ticked;
        app.queue_page.column_visibility.duration = ticked;
        app.resync_slot_counts();
        let shown = shown(&app, &renderer);
        for (row, time) in [("Song 0", "3:00"), ("Queued", "4:00")] {
            assert!(at(&shown, row).is_some(), "precondition: {row}");
            assert_eq!(at(&shown, time).is_some(), ticked, "{time} in {shown:#?}");
        }
    }
}

/// Libraries deleted on the server stay ticked for a moment: "7/5" would not
/// fit the button either, so it is drawn as with all of them ticked.
#[tokio::test]
async fn the_library_button_never_counts_past_the_libraries_there_are() {
    use crate::widgets::library_filter_trigger::library_filter_trigger;
    let renderer = software_renderer().await;
    let (all, some) = (Size::new(30.0, 30.0), Size::new(60.0, 30.0));
    let width = |active| {
        let button = library_filter_trigger(5, active, false, all, some, |_, _| ());
        laid_out(&renderer, button, Size::new(200.0, 50.0)).width
    };
    assert_eq!([width(3), width(5), width(7)], [60.0, 30.0, 30.0]);
}

/// A pane that shows a cover opens its menu wherever it is right-clicked,
/// beside a square cover as well as on it. The two cover panes stand 1400
/// wide and some 800 high here, so 300 on each side is no cover.
#[tokio::test]
async fn a_right_click_beside_a_panes_cover_opens_the_panes_menu() {
    let renderer = software_renderer().await;
    theme::set_artwork_cover(ArtworkCover::Show);
    // Two albums' covers as a collage, a square at every fit.
    let genres = |app: &mut Nokkvi| {
        let mut genre = make_genre("g1", "Rock");
        genre.album_count = 2;
        seed_genres(app, vec![genre]);
        let tile = iced::widget::image::Handle::from_rgba(1, 1, vec![0; 4]);
        let collages = &mut app.artwork.genre.collage;
        collages.put("g1".to_owned(), vec![tile.clone(), tile]);
        app.current_view = View::Genres;
        app.sync_main_view();
    };
    let on_the_queue = |app: &mut Nokkvi| {
        app.current_view = View::Queue;
        app.sync_main_view();
    };
    type Setup<'a> = &'a dyn Fn(&mut Nokkvi);
    let cases: [(&str, PanelKind, Setup<'_>); 6] = [
        ("Now Playing", PanelKind::NowPlaying, &|_| {}),
        ("Visualizer", PanelKind::Visualizer, &|_| {}),
        ("Lyrics", PanelKind::Lyrics, &|_| {}),
        ("Browsing Art on Albums", PanelKind::Artwork, &|_| {}),
        ("Browsing Art on a collage", PanelKind::Artwork, &genres),
        (
            "Browsing Art on the playing song",
            PanelKind::Artwork,
            &on_the_queue,
        ),
    ];
    let mut wrong = Vec::new();
    for (name, kind, setup) in cases {
        let mut app = window(&format!("row(30, main, {})", kind.key()));
        setup(&mut app);
        settle(&mut app);
        let pane = app.layout.pane_of(kind).expect("the pane");
        let stands = pane_box(&app, kind);
        assert!(stands.width > stands.height + 400.0, "{name}: {stands:?}");
        for fit in CoverPaneFit::ALL {
            theme::set_cover_pane_fit(fit);
            for (side, x) in [
                ("left edge", stands.x + 4.0),
                ("beside the cover", stands.x + 200.0),
                ("middle", stands.center_x()),
                ("right edge", stands.x + stands.width - 4.0),
            ] {
                let at = Point::new(x, stands.center_y());
                let expected = [
                    Message::Layout(LayoutMessage::PaneClicked(pane)),
                    opens(ContextMenuId::LayoutPanel(kind), at),
                ];
                let sent = right_click(&app, at, &renderer);
                if format!("{sent:?}") != format!("{expected:?}") {
                    wrong.push(format!("{name}, {fit:?}, {side}: {sent:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A view's own artwork column opens its menu wherever it is right-clicked,
/// beside a square cover as well as on it; the views whose cover has no menu
/// have none beside it either.
#[tokio::test]
async fn a_right_click_beside_a_columns_cover_opens_the_views_menu() {
    use nokkvi_data::types::player_settings::ArtworkColumnMode;

    let renderer = software_renderer().await;
    let mut app = home_app();
    seed_albums(&mut app, albums_indexed(3));
    seed_songs(&mut app, songs_indexed(3));
    seed_artists(&mut app, artists_indexed(3));
    seed_genres(&mut app, genres_indexed(3));
    app.library
        .playlists
        .set_from_vec(vec![make_playlist("p1", "Mix")]);
    app.library.queue_songs = vec![make_queue_song("q1", "One", "Artist", "Album")].into();
    app.library.radio_stations = vec![nokkvi_data::types::radio_station::RadioStation {
        id: "r1".into(),
        name: "Station".into(),
        stream_url: "http://example.invalid/stream".into(),
        home_page_url: None,
        cover_art: None,
    }]
    .into();
    // The middle of each mode's column, and how far from there its ends are.
    // Auto's column is always as wide as it is high, so its cover reaches them.
    let sideways = iced::Vector::new(1.0, 0.0);
    let upright = iced::Vector::new(0.0, 1.0);
    let shapes = [
        (
            ArtworkColumnMode::AlwaysNative,
            Size::new(1600.0, 1000.0),
            Point::new(1280.0, 500.0),
            upright * 494.0,
        ),
        (
            ArtworkColumnMode::Auto,
            Size::new(2000.0, 1000.0),
            Point::new(1500.0, 500.0),
            upright * 494.0,
        ),
        (
            ArtworkColumnMode::AlwaysVerticalNative,
            Size::new(1600.0, 1000.0),
            Point::new(800.0, 250.0),
            sideways * 794.0,
        ),
    ];
    let mut wrong = Vec::new();
    for (mode, size, middle, to_the_end) in shapes {
        theme::set_artwork_column_mode(mode);
        for (view, has_menu) in [
            (View::Queue, true),
            (View::Albums, true),
            (View::Songs, true),
            (View::Playlists, true),
            (View::Radios, true),
            (View::Artists, false),
            (View::Genres, false),
        ] {
            app.current_view = view;
            app.sync_main_view();
            let _ = app.handle_window_resized(size.width, size.height);
            settle(&mut app);
            for (place, at) in [
                ("before the cover", middle - to_the_end),
                ("on the cover", middle),
                ("after the cover", middle + to_the_end),
            ] {
                let sent = right_click(&app, at, &renderer);
                let opened = format!("{sent:?}");
                let menu = opens(ContextMenuId::ArtworkPanel(view), at);
                let menu = format!("{menu:?}");
                // The view's message carries what the root's would.
                let right = match (has_menu, sent.len()) {
                    (true, 1) => opened.contains(menu.trim_start_matches("SetOpenMenu")),
                    (false, 0) => true,
                    _ => false,
                };
                if !right {
                    wrong.push(format!("{view:?}, {mode:?}, {place}: {opened}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// In a pane Auto's column is no wider than its square cover, and a change to
/// it from a wider column with the view on screen puts the cover there: Radios
/// kept the offset it was centred by.
#[tokio::test]
async fn a_columns_cover_moves_with_the_artwork_mode() {
    use iced::advanced::widget::Tree;
    use nokkvi_data::types::player_settings::ArtworkColumnMode;

    let mut renderer = software_renderer().await;
    let mut app = window("row(70, main, lyrics)");
    app.library.radio_stations = vec![nokkvi_data::types::radio_station::RadioStation {
        id: "r1".into(),
        name: "Station".into(),
        stream_url: "http://example.invalid/stream".into(),
        home_page_url: None,
        cover_art: None,
    }]
    .into();
    app.current_view = View::Radios;
    app.sync_main_view();
    let _ = app.handle_window_resized(3000.0, 700.0);
    let room = Size::new(3000, 700);
    let id = iced::window::Id::unique();
    let mut kept = Tree::empty();
    for mode in [ArtworkColumnMode::AlwaysNative, ArtworkColumnMode::Auto] {
        theme::set_artwork_column_mode(mode);
        settle(&mut app);
        let after = picture_after(&mut renderer, app.view(id), &mut kept, room);
        let fresh = picture(&mut renderer, app.view(id), room);
        assert!(after == fresh, "{mode:?}: drawn off its place");
    }
    let stands = pane_box(&app, PanelKind::Main);
    let right = stands.x + stands.width;
    let opened = |x: f32| {
        let at = Point::new(x, stands.center_y());
        let sent = right_click(&app, at, &renderer);
        format!("{sent:?}").contains("ArtworkPanel(Radios)")
    };
    assert!(opened(right - stands.height / 2.0), "on the cover");
    assert!(!opened(right - stands.height - 30.0), "on the list");
}

/// Theater Mode's icon sits in the corner of the Queue's cover, not of the
/// column it stands in.
#[tokio::test]
async fn the_queues_theater_icon_keeps_to_the_corner_of_its_square_cover() {
    use nokkvi_data::types::player_settings::ArtworkColumnMode;

    let renderer = software_renderer().await;
    theme::set_artwork_column_mode(ArtworkColumnMode::AlwaysNative);
    let mut app = home_app();
    app.library.queue_songs = vec![make_queue_song("q1", "One", "Artist", "Album")].into();
    app.current_view = View::Queue;
    app.sync_main_view();
    let _ = app.handle_window_resized(1600.0, 1000.0);
    settle(&mut app);
    let inset = CORNER_INSET + CORNER_BUTTON_SIZE / 2.0;
    let enters = |bottom: f32| {
        let at = Point::new(1600.0 - inset, bottom - inset);
        let sent = click_on(&app, at, &renderer);
        format!("{sent:?}").contains("EnterTheater")
    };
    // A column 640 wide around a cover as high, less its hairline.
    assert!(enters(500.0 + 320.0));
    assert!(!enters(1000.0));
}

/// Theater Mode's icon sits in the corner of the cover, not of the pane.
#[tokio::test]
async fn a_panes_theater_icon_keeps_to_the_corner_of_its_square_cover() {
    let renderer = software_renderer().await;
    theme::set_artwork_cover(ArtworkCover::Show);
    theme::set_cover_pane_fit(CoverPaneFit::Native);
    let app = window("row(30, main, now-playing)");
    let stands = pane_box(&app, PanelKind::NowPlaying);
    let inset = CORNER_INSET + CORNER_BUTTON_SIZE / 2.0;
    let enters = |right: f32| {
        let at = Point::new(right - inset, stands.y + stands.height - inset);
        let sent = click_on(&app, at, &renderer);
        sent.iter()
            .any(|message| matches!(message, Message::Theater(TheaterMessage::Toggle)))
    };
    assert!(enters(stands.center_x() + stands.height / 2.0));
    assert!(!enters(stands.x + stands.width));
}
