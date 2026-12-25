//! The Genres view shown as a list.

use nokkvi_data::types::{
    ItemKind,
    library_lists::LibraryList,
    list_columns::{AlbumsListColumn, GenresListColumn},
    name_set::NameSet,
    player_settings::ListRowHeight,
};

use super::{
    library::test_app_with_shell,
    list_texts::{Shown, at, click_at, texts_of},
};
use crate::{
    Nokkvi, View,
    app_message::Message,
    test_helpers::*,
    views::{
        GenresAction, GenresMessage, GenresPage, list_menu::ListMenuMessage,
        settings::items::SettingValue,
    },
    widgets::{
        SlotListPageMessage,
        base_slot_list_layout::ArtworkBleed,
        context_menu::{LibraryContextEntry, RowHolds},
    },
};

/// Genres as a list of 40, the third of them "Electronic".
fn app(row_height: ListRowHeight) -> Nokkvi {
    listed(home_app(), row_height)
}

fn listed(mut app: Nokkvi, row_height: ListRowHeight) -> Nokkvi {
    app.current_view = View::Genres;
    app.window.width = 1000.0;
    app.window.height = 800.0;
    let mut genres = genres_indexed(40);
    let electronic = &mut genres[2];
    electronic.name = "Electronic".into();
    electronic.album_count = 690;
    electronic.song_count = 6_831;
    seed_genres(&mut app, genres);
    app.settings.list_row_height = row_height;
    app.settings.library_lists.set(LibraryList::Genres, true);
    app.resync_slot_counts();
    app
}

fn genres(app: &mut Nokkvi, message: GenresMessage) {
    let _ = app.update(Message::Genres(message));
}

/// Open the third genre, with `count` albums of an artist each.
fn open(app: &mut Nokkvi, count: usize) {
    genres(app, GenresMessage::FocusAndExpand(2));
    let albums = (1..=count).map(|n| {
        let mut album = make_album(
            &format!("a{n}"),
            &format!("Record {n}"),
            &format!("Band {n}"),
        );
        album.duration = Some(3_426.0);
        album.artwork_url = format!("http://srv/art/a{n}");
        album
    });
    let id = app.library.genres[2].id.clone();
    genres(app, GenresMessage::AlbumsLoaded(id, albums.collect()));
}

fn shown(app: &Nokkvi, renderer: &iced::Renderer) -> Shown {
    let data = app.build_genres_view_data(true, ArtworkBleed::NONE);
    texts_of(app.genres_page.view(data, None), renderer)
}

/// The view is a list when Show as a List says so, and the cursor keeps its
/// row both ways.
#[test]
fn genres_are_a_list_when_the_setting_says_so() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::TwoLines);
    assert!(app.genres_page.common.slot_list.list().is_some());
    genres(
        &mut app,
        GenresMessage::SlotList(SlotListPageMessage::SetOffset(30, Default::default())),
    );
    for list in [false, true, false] {
        app.show_as_list(LibraryList::Genres, list);
        app.resync_slot_counts();
        let page = &app.genres_page.common;
        assert_eq!(page.slot_list.list().is_some(), list);
        assert_eq!(page.get_center_item_index(40), Some(30), "{list}");
    }
}

/// An open genre says its counts under its name, once, and each album under it
/// its artist and its time.
#[tokio::test]
async fn an_open_genre_reads_like_a_header() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for height in [ListRowHeight::OneLine, ListRowHeight::TwoLines] {
        let mut app = app(height);
        let closed = shown(&app, &renderer);
        let name = at(&closed, "Electronic").expect("its name");
        if height == ListRowHeight::OneLine {
            let albums = at(&closed, "690 albums").expect("its albums");
            assert!(at(&closed, "6831 songs").is_some());
            // The columns of figures line up on their right edges.
            let others = at(&closed, "3 albums").expect("another's");
            assert_eq!(others.x + others.width, albums.x + albums.width);
        }

        open(&mut app, 3);
        let shown = shown(&app, &renderer);
        let counts = at(&shown, "690 albums · 6831 songs").expect("its counts");
        let opened = at(&shown, "Electronic").expect("its name");
        assert_eq!(opened.x, name.x, "{height:?}");
        assert!(counts.y > opened.y && counts.x == opened.x, "{height:?}");
        assert!(at(&shown, "690 albums").is_none());
        for text in ["Record 1", "Band 1", "57:06"] {
            assert!(at(&shown, text).is_some(), "{text}, {height:?}");
        }
        // One line: the artist stands beside the album.
        let (record, band) = (at(&shown, "Record 1"), at(&shown, "Band 1"));
        let (record, band) = (record.expect("an album"), band.expect("its artist"));
        assert!(band.x > record.x && (band.center_y() - record.center_y()).abs() < 4.0);
    }
}

/// Two Lines say a genre's counts under its name, closed as open: opening one
/// moves neither. Closed, they are the ticked ones.
#[tokio::test]
async fn two_lines_say_the_counts_under_the_name() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::TwoLines);
    let both = "690 albums · 6831 songs";
    let closed = shown(&app, &renderer);
    let (name, counts) = (at(&closed, "Electronic"), at(&closed, both));
    assert!(counts.expect("its counts").y > name.expect("its name").y);
    assert!(at(&closed, "690 albums").is_none());
    let columns = &mut app.genres_page.list_columns;
    columns.set(GenresListColumn::SongCount, false);
    let fewer = shown(&app, &renderer);
    let albums = at(&fewer, "690 albums").expect("its albums");
    assert_eq!(albums.x, counts.expect("its counts").x);
    assert!(at(&fewer, both).is_none());

    open(&mut app, 3);
    let opened = shown(&app, &renderer);
    let place = |text| at(&opened, text).map(|it| (it.x, it.y));
    assert_eq!(place("Electronic"), name.map(|it| (it.x, it.y)));
    assert_eq!(place(both), counts.map(|it| (it.x, it.y)));
}

/// A count says the same wherever it stands: a click on the albums opens the
/// row or closes it, one on the songs goes to Songs. So in the columns of One
/// Line, and in the line under the name of Two Lines and of an open row.
#[tokio::test]
async fn a_genre_s_counts_are_two_links() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for height in [ListRowHeight::OneLine, ListRowHeight::TwoLines] {
        for opened in [false, true] {
            let mut app = app(height);
            if opened {
                open(&mut app, 3);
            }
            crate::theme::set_slot_text_links(true);
            let shown = shown(&app, &renderer);
            let click = |text: &str| {
                let data = app.build_genres_view_data(true, ArtworkBleed::NONE);
                let bounds = at(&shown, text)?;
                Some(click_at(
                    app.genres_page.view(data, None),
                    bounds,
                    &renderer,
                ))
            };
            let (albums, songs) = (click("690 albums"), click("6831 songs"));
            crate::theme::set_slot_text_links(false);
            let case = format!("{height:?}, open: {opened}: {albums:?} {songs:?}");
            assert!(
                matches!(
                    albums.as_deref(),
                    Some([GenresMessage::FocusAndExpand(2), ..])
                ),
                "{case}"
            );
            assert!(
                matches!(
                    songs.as_deref(),
                    Some([GenresMessage::NavigateAndFilter(View::Songs, _), ..])
                ),
                "{case}"
            );
        }
    }
}

/// The albums under a genre go in by a cover, though a genre shows none: it
/// is how a list says where the open one ends.
#[tokio::test]
async fn its_albums_go_in_without_its_cover() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for height in [ListRowHeight::OneLine, ListRowHeight::TwoLines] {
        let mut app = app(height);
        open(&mut app, 3);
        let x = |shown: &Shown, text: &str| at(shown, text).expect("a name").x;
        let covered = shown(&app, &renderer);
        let albums = &mut app.albums_page.list_columns;
        albums.set(AlbumsListColumn::Thumbnail, false);
        let bare = shown(&app, &renderer);
        let genre = x(&bare, "Electronic");
        let cover = x(&covered, "Record 1") - x(&bare, "Record 1");
        assert!(cover > 20.0, "{height:?}");
        assert!(x(&bare, "Record 1") - genre >= cover, "{height:?}");
    }
}

/// Its albums show the columns ticked for Albums' list, and count from one
/// where Genres' Index is ticked.
#[tokio::test]
async fn its_albums_take_the_columns_of_albums() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::OneLine);
    let columns = &mut app.genres_page.list_columns;
    columns.set(GenresListColumn::Index, true);
    let fourth = app.library.genres[3].name.clone();
    let closed = shown(&app, &renderer);
    open(&mut app, 3);
    let albums = &mut app.albums_page.list_columns;
    albums.set(AlbumsListColumn::Artist, false);
    albums.set(AlbumsListColumn::SongCount, true);
    let shown = shown(&app, &renderer);
    assert!(at(&shown, "Band 1").is_none());
    let counts = shown.iter().filter(|(text, _)| text == "10 songs").count();
    assert_eq!(counts, 3);
    // Opening moved no name, and the third album is "3".
    let x = |shown: &Shown, text: &str| at(shown, text).expect("a name").x;
    assert_eq!(x(&shown, &fourth), x(&closed, &fourth));
    let row = at(&shown, "Record 3").expect("the third album").center_y();
    let first = shown
        .iter()
        .filter(|(_, bounds)| (bounds.center_y() - row).abs() < 4.0)
        .min_by(|a, b| a.1.x.total_cmp(&b.1.x));
    assert_eq!(first.map(|(text, _)| text.as_str()), Some("3"));
}

/// An album's stars rate it, a click on the last one lit clears them, and a
/// genre has none.
#[test]
fn an_album_under_a_genre_takes_a_rating() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::OneLine);
    open(&mut app, 3);
    let genres = app.library.genres.to_vec();
    let mut rate = |row: usize, stars: usize| {
        let message = GenresMessage::ClickSetRating(row, stars);
        app.genres_page.update(message, genres.len(), &genres).1
    };
    let action = rate(4, 5);
    assert!(
        matches!(&action, GenresAction::SetRating(id, ItemKind::Album, 5) if id == "a2"),
        "{action:?}"
    );
    assert!(matches!(rate(0, 5), GenresAction::None));
    app.genres_page.expansion.children[1].rating = Some(4);
    let message = GenresMessage::ClickSetRating(4, 4);
    let action = app.genres_page.update(message, genres.len(), &genres).1;
    assert!(
        matches!(&action, GenresAction::SetRating(_, _, 3)),
        "{action:?}"
    );
}

/// The list's menu shows a genre's albums and hides them again.
#[test]
fn the_menu_opens_and_closes_a_genre() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let entry = |open| LibraryContextEntry::Unfold {
        holds: RowHolds::Albums,
        open,
    };
    let offers = |menu: Vec<LibraryContextEntry>, wanted: bool| {
        menu.iter().any(|entry| {
            matches!(entry, LibraryContextEntry::Unfold { holds: RowHolds::Albums, open }
                if *open == wanted)
        })
    };
    assert!(offers(GenresPage::list_menu(false), false));
    assert!(offers(GenresPage::list_menu(true), true));
    let mut app = app(ListRowHeight::OneLine);
    genres(&mut app, GenresMessage::ContextMenuAction(1, entry(false)));
    let second = app.library.genres[1].id.clone();
    assert!(app.genres_page.expansion.takes_children(&second));
    open(&mut app, 3);
    assert!(app.genres_page.expansion.is_expanded());
    genres(&mut app, GenresMessage::ContextMenuAction(2, entry(true)));
    assert!(!app.genres_page.expansion.is_expanded());
}

/// A tick in Albums' menu changes the rows under an open genre too, which can
/// stand in the pane beside it: their covers are asked for again.
#[test]
fn a_tick_in_albums_asks_for_the_covers_again() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::OneLine);
    open(&mut app, 3);
    let asks = |app: &mut Nokkvi| app.genres_page.common.slot_list.list_rows_changed();
    asks(&mut app);
    assert!(!asks(&mut app));
    let _ = app.handle_list_menu(ListMenuMessage::Column(AlbumsListColumn::Thumbnail));
    assert!(asks(&mut app));
}

/// A list fetches the covers on show, and the slots expect all of an open
/// genre's: a switch to them, by the button or in Settings, fetches the rest.
#[tokio::test]
async fn a_switch_to_slots_fetches_the_rest_of_the_covers() {
    for by_button in [true, false] {
        let (shelled, db_path) = test_app_with_shell().await;
        let sizes = crate::theme::THEME_MODE_LOCK.lock();
        let mut app = listed(shelled, ListRowHeight::OneLine);
        app.current_view = View::Genres;
        open(&mut app, 300);
        let asked = |app: &Nokkvi| {
            let pending = &app.artwork.album_art_pending;
            (1..=300)
                .filter(|n| pending.contains(&format!("a{n}")))
                .count()
        };
        assert!((20..150).contains(&asked(&app)), "{}", asked(&app));
        let _ = if by_button {
            app.handle_list_menu(ListMenuMessage::<GenresListColumn>::ShowAsList(false))
        } else {
            let badge = LibraryList::Genres.setting_key().to_string();
            app.handle_settings_general(badge, SettingValue::Bool(false))
        };
        assert_eq!(asked(&app), 300, "by the button: {by_button}");
        drop(sizes);
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }
}

/// The same by hand: a config.toml that no longer lists Genres is read again.
/// A load that changes nothing here asks for nothing.
#[tokio::test]
async fn a_reload_to_slots_fetches_the_rest_of_the_covers() {
    let (shelled, db_path) = test_app_with_shell().await;
    let sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = listed(shelled, ListRowHeight::OneLine);
    app.start_view_applied = true;
    open(&mut app, 300);
    let load = |app: &mut Nokkvi, lists: &[LibraryList]| {
        let mut settings = nokkvi_data::services::settings_tables::shipped_live_settings();
        settings.list_row_height = ListRowHeight::OneLine;
        settings.library_lists = NameSet::of(lists.iter().copied());
        let _ = app.handle_player_settings_loaded(settings);
        app.artwork.album_art_pending.len()
    };
    let before = app.artwork.album_art_pending.len();
    assert!((20..150).contains(&before), "{before}");
    assert_eq!(load(&mut app, &[LibraryList::Genres]), before);
    assert!(load(&mut app, &[]) >= 300);
    drop(sizes);
    drop(app);
    let _ = std::fs::remove_file(&db_path);
}

/// A genre of 690 albums asks for the covers of the rows on show, not for all.
#[test]
fn a_large_genre_asks_for_the_covers_on_show() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::OneLine);
    open(&mut app, 690);
    let wanted = app.genre_albums_on_show();
    assert!((20..120).contains(&wanted.len()), "{}", wanted.len());
    assert_eq!(wanted.first().map(|(id, ..)| id.as_str()), Some("a1"));
    let list = SlotListPageMessage::ScrollListTo(0.5);
    genres(&mut app, GenresMessage::SlotList(list));
    let wanted = app.genre_albums_on_show();
    assert!(wanted.len() < 150 && wanted.iter().any(|(id, ..)| id == "a345"));

    app.show_as_list(LibraryList::Genres, false);
    app.resync_slot_counts();
    assert!(app.genre_albums_on_show().is_empty());
}
