//! The Artists view shown as a list.

use nokkvi_data::types::{
    discography::ReleaseType,
    library_lists::LibraryList,
    list_columns::{AlbumsListColumn, ArtistsListColumn},
    player_settings::ListRowHeight,
};

use super::{
    discography::typed,
    list_texts::{Shown, at, click_at, texts_of},
};
use crate::{
    Nokkvi, View,
    app_message::Message,
    test_helpers::*,
    views::{ArtistsMessage, ArtistsPage},
    widgets::{
        SlotListPageMessage,
        base_slot_list_layout::ArtworkBleed,
        context_menu::{LibraryContextEntry, RowHolds},
    },
};

/// Artists as a list of 40, the third of them Radiohead.
fn app(row_height: ListRowHeight) -> Nokkvi {
    let mut app = home_app();
    app.current_view = View::Artists;
    app.window.width = 1000.0;
    app.window.height = 800.0;
    let mut artists: Vec<_> = (0..40)
        .map(|i| make_artist(&format!("r{i}"), &format!("Artist {i}")))
        .collect();
    artists[2].name = "Radiohead".into();
    artists[2].album_count = 9;
    artists[2].song_count = 100;
    seed_artists(&mut app, artists);
    app.settings.list_row_height = row_height;
    app.settings.library_lists.set(LibraryList::Artists, true);
    app.resync_slot_counts();
    app
}

fn artists(app: &mut Nokkvi, message: ArtistsMessage) {
    let _ = app.update(Message::Artists(message));
}

/// Open Radiohead: an album, a live EP, and one of another artist's.
fn open(app: &mut Nokkvi) {
    artists(app, ArtistsMessage::FocusAndExpand(2));
    let own = |mut album: nokkvi_data::backend::albums::AlbumUIViewData, name: &str| {
        album.name = name.into();
        album.artist = "Radiohead".into();
        album.album_artist_ids = vec!["r2".into()];
        album
    };
    let albums = vec![
        own(typed("a1", &[ReleaseType::Album], 1997), "OK Computer"),
        own(
            typed("a2", &[ReleaseType::Ep, ReleaseType::Live], 2001),
            "I Might Be Wrong",
        ),
        {
            let mut guest = typed("a3", &[ReleaseType::Album], 2010);
            guest.name = "A Compilation".into();
            guest.artist = "Someone Else".into();
            guest.album_artist_ids = vec!["other".into()];
            guest
        },
    ];
    artists(app, ArtistsMessage::AlbumsLoaded("r2".into(), albums));
}

fn shown(app: &Nokkvi, renderer: &iced::Renderer) -> Shown {
    let data = app.build_artists_view_data(true, ArtworkBleed::NONE);
    texts_of(app.artists_page.view(data, None), renderer)
}

/// The text's row in `shown`, from the left.
fn row_of(shown: &Shown, text: &str) -> Vec<String> {
    let middle = at(shown, text).expect("the row").center_y();
    let mut row: Vec<_> = (shown.iter())
        .filter(|(text, bounds)| !text.is_empty() && (bounds.center_y() - middle).abs() < 5.0)
        .collect();
    row.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
    row.into_iter().map(|(text, _)| text.clone()).collect()
}

#[test]
fn artists_are_a_list_when_the_setting_says_so() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::TwoLines);
    let cursor = |app: &Nokkvi| app.artists_page.common.get_center_item_index(40);
    let click = SlotListPageMessage::SetOffset(30, Default::default());
    artists(&mut app, ArtistsMessage::SlotList(click));
    for list in [false, true, false] {
        app.show_as_list(LibraryList::Artists, list);
        app.resync_slot_counts();
        assert_eq!(app.artists_page.common.slot_list.list().is_some(), list);
        assert_eq!(cursor(&app), Some(30), "{list}");
    }
}

/// An artist who is only credited on songs has no album to show. Their open
/// row is drawn as a header, so it takes a header's room.
#[tokio::test]
async fn an_artist_without_an_album_opens_all_the_same() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::OneLine);
    artists(&mut app, ArtistsMessage::FocusAndExpand(2));
    artists(&mut app, ArtistsMessage::AlbumsLoaded("r2".into(), vec![]));
    let shown = shown(&app, &renderer);
    let y = |text| at(&shown, text).expect("a text of the list").y;
    let row = y("Artist 4") - y("Artist 3");
    let open = y("Artist 3") - y("Radiohead");
    assert!(
        open > row * 1.4,
        "{open} for the open row, {row} for the others"
    );
    assert!(y("9 albums · 100 songs") > y("Radiohead"));
}

/// Closed in One Line, the counts are columns; open, or in Two Lines, they are
/// the second line, and the room of the columns is the name's.
#[tokio::test]
async fn an_open_artist_says_its_counts_under_its_name() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for height in [ListRowHeight::OneLine, ListRowHeight::TwoLines] {
        let mut app = app(height);
        let closed = shown(&app, &renderer);
        let in_columns =
            |shown: &Shown| ["9 albums", "100 songs"].map(|it| at(shown, it).is_some());
        assert_eq!(in_columns(&closed), [height == ListRowHeight::OneLine; 2]);
        open(&mut app);
        let open = shown(&app, &renderer);
        let mut second_lines = vec![&open];
        if height == ListRowHeight::TwoLines {
            second_lines.push(&closed);
        }
        for shown in second_lines {
            let counts = at(shown, "9 albums · 100 songs").expect("the second line");
            assert_eq!(in_columns(shown), [false; 2]);
            let name = at(shown, "Radiohead").expect("its name");
            assert_eq!(counts.x, name.x, "{height:?}");
            assert!(counts.y > name.y);
        }
    }
}

/// A count says the same wherever it stands: a click on the albums opens the
/// row or closes it, one on the songs goes to Songs. So in the columns of One
/// Line, and in the line under the name of Two Lines and of an open row.
#[tokio::test]
async fn an_artist_s_counts_are_two_links() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for height in [ListRowHeight::OneLine, ListRowHeight::TwoLines] {
        for opened in [false, true] {
            let mut app = app(height);
            if opened {
                open(&mut app);
            }
            crate::theme::set_slot_text_links(true);
            let shown = shown(&app, &renderer);
            let click = |text: &str| {
                let data = app.build_artists_view_data(true, ArtworkBleed::NONE);
                let bounds = at(&shown, text)?;
                Some(click_at(
                    app.artists_page.view(data, None),
                    bounds,
                    &renderer,
                ))
            };
            let (albums, songs) = (click("9 albums"), click("100 songs"));
            crate::theme::set_slot_text_links(false);
            let case = format!("{height:?}, open: {opened}: {albums:?} {songs:?}");
            assert!(
                matches!(
                    albums.as_deref(),
                    Some([ArtistsMessage::FocusAndExpand(2), ..])
                ),
                "{case}"
            );
            assert!(
                matches!(
                    songs.as_deref(),
                    Some([ArtistsMessage::NavigateAndFilter(View::Songs, _), ..])
                ),
                "{case}"
            );
        }
    }
}

/// An album says its year beside its name, what its release type's line leaves
/// out as a tag, and its artist only on Appears On.
#[tokio::test]
async fn an_artist_s_albums_stand_under_the_lines_of_their_types() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::OneLine);
    let columns = &mut app.albums_page.list_columns;
    columns.set(AlbumsListColumn::Duration, false);
    open(&mut app);
    let shown = shown(&app, &renderer);
    assert_eq!(row_of(&shown, "OK Computer"), ["OK Computer", "1997"]);
    let live = row_of(&shown, "I Might Be Wrong");
    assert!(live.contains(&"2001".to_string()) && live.contains(&"Live".to_string()));
    let guest = row_of(&shown, "A Compilation");
    assert_eq!(guest, ["A Compilation", "Someone Else"]);
    // Nothing else in the row or over it says whose it is, so it does without
    // Albums' Artist column too.
    (app.albums_page.list_columns).set(AlbumsListColumn::Artist, false);
    let without = self::shown(&app, &renderer);
    assert_eq!(row_of(&without, "A Compilation"), guest);
    assert_eq!(row_of(&shown, "EPs"), ["EPs", "1 release · 2001"]);
    assert_eq!(row_of(&shown, "Appears On").len(), 2);
    // Its own albums say Radiohead no more than the open row.
    assert_eq!(shown.iter().filter(|(t, _)| t == "Radiohead").count(), 1);
}

/// The albums number on through the lines between them, in the room the
/// artists' own numbers have.
#[tokio::test]
async fn the_index_numbers_an_artist_s_albums() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::OneLine);
    let columns = &mut app.artists_page.list_columns;
    columns.set(ArtistsListColumn::Index, true);
    open(&mut app);
    let shown = shown(&app, &renderer);
    assert_eq!(row_of(&shown, "OK Computer")[0], "1");
    assert_eq!(row_of(&shown, "I Might Be Wrong")[0], "2");
    assert_eq!(row_of(&shown, "A Compilation")[0], "3");
    assert_eq!(row_of(&shown, "Artist 3")[0], "4");
}

/// The list's menu shows an artist's albums and hides them.
#[test]
fn the_menu_shows_and_hides_an_artist_s_albums() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let has = |menu: Vec<LibraryContextEntry>, wanted: bool| {
        menu.iter().any(|entry| {
            matches!(entry, LibraryContextEntry::Unfold { holds: RowHolds::Albums, open }
                if *open == wanted)
        })
    };
    assert!(has(ArtistsPage::list_menu(false), false));
    assert!(has(ArtistsPage::list_menu(true), true));
    assert!(!has(ArtistsPage::parent_menu(), false));

    let mut app = app(ListRowHeight::TwoLines);
    open(&mut app);
    let hide = LibraryContextEntry::Unfold {
        holds: RowHolds::Albums,
        open: true,
    };
    artists(&mut app, ArtistsMessage::ContextMenuAction(2, hide));
    assert!(!app.artists_page.expansion.is_expanded());
}
