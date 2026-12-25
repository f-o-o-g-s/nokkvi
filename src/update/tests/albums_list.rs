//! The Albums view shown as a list.

use iced::keyboard::Modifiers;
use nokkvi_data::types::{
    library_lists::LibraryList,
    list_columns::{AlbumsListColumn, SongsListColumn},
    player_settings::ListRowHeight,
};

use super::list_texts::{Shown, at, click_at, texts_of};
use crate::{
    Nokkvi, View,
    app_message::Message,
    test_helpers::*,
    views::{AlbumsMessage, AlbumsPage},
    widgets::{
        SlotListPageMessage,
        base_slot_list_layout::ArtworkBleed,
        context_menu::{LibraryContextEntry, RowHolds},
    },
};

/// Albums as a list of 40, the third of them "Hail To The Thief".
fn app(row_height: ListRowHeight) -> Nokkvi {
    let mut app = home_app();
    app.current_view = View::Albums;
    app.window.width = 1000.0;
    app.window.height = 800.0;
    let mut albums = albums_indexed(40);
    let thief = &mut albums[2];
    thief.name = "Hail To The Thief".into();
    thief.artist = "Radiohead".into();
    thief.year = Some(2003);
    thief.song_count = 14;
    thief.duration = Some(3_426.0);
    seed_albums(&mut app, albums);
    app.settings.list_row_height = row_height;
    app.settings.library_lists.set(LibraryList::Albums, true);
    app.resync_slot_counts();
    app
}

fn albums(app: &mut Nokkvi, message: AlbumsMessage) {
    let _ = app.update(Message::Albums(message));
}

/// Open the third album, whose second song is a guest's.
fn open(app: &mut Nokkvi) {
    albums(app, AlbumsMessage::FocusAndExpand(2));
    let songs = (1..=3).map(|track| {
        let artist = if track == 2 { "A Guest" } else { "Radiohead" };
        let mut song = make_song(&format!("s{track}"), &format!("Song {track}"), artist);
        // The last has no number.
        song.track = (track < 3).then_some(track);
        song.duration = 100 + track;
        song.album = "Hail To The Thief".into();
        song
    });
    let id = app.library.albums[2].id.clone();
    albums(app, AlbumsMessage::TracksLoaded(id, songs.collect()));
}

fn shown(app: &Nokkvi, renderer: &iced::Renderer) -> Shown {
    let data = app.build_albums_view_data(true, ArtworkBleed::NONE);
    texts_of(app.albums_page.view(data, None), renderer)
}

/// The view is a list when Show as a List says so, and the cursor keeps its
/// row both ways.
#[test]
fn albums_are_a_list_when_the_setting_says_so() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::TwoLines);
    assert!(app.albums_page.common.slot_list.list().is_some());
    albums(
        &mut app,
        AlbumsMessage::SlotList(SlotListPageMessage::SetOffset(30, Default::default())),
    );
    let cursor = |app: &Nokkvi| app.albums_page.common.get_center_item_index(40);
    for list in [false, true, false] {
        app.show_as_list(LibraryList::Albums, list);
        app.resync_slot_counts();
        assert_eq!(app.albums_page.common.slot_list.list().is_some(), list);
        assert_eq!(cursor(&app), Some(30), "{list}");
    }
}

/// An open album says its year and count beside its columns, its songs their
/// track numbers and times under its name and time, and the artist only where
/// a song has another.
#[tokio::test]
async fn an_open_album_reads_like_its_header() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for height in [ListRowHeight::OneLine, ListRowHeight::TwoLines] {
        let mut app = app(height);
        let closed = shown(&app, &renderer);
        assert!(at(&closed, "2003 · 14 songs").is_none(), "{height:?}");
        let time = at(&closed, "57:06").expect("its time");

        open(&mut app);
        let shown = shown(&app, &renderer);
        assert!(at(&shown, "2003 · 14 songs").is_some(), "{height:?}");
        assert_eq!(at(&shown, "57:06").expect("its time").x, time.x);
        let name = at(&shown, "Hail To The Thief").expect("its name");
        let song = at(&shown, "Song 1").expect("its first song");
        assert_eq!(song.x, name.x, "{height:?}");
        assert_eq!(at(&shown, "Song 3").map(|song| song.x), Some(name.x));
        assert!(at(&shown, "1:41").is_some());
        assert!(at(&shown, "A Guest").is_some());
        // Once, in the open row: its songs don't repeat it.
        assert_eq!(shown.iter().filter(|(t, _)| t == "Radiohead").count(), 1);
    }
}

/// What a column of an open row says is not said again beside it.
#[tokio::test]
async fn an_open_album_says_each_fact_once() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::OneLine);
    open(&mut app);
    let columns = &mut app.albums_page.list_columns;
    columns.set(AlbumsListColumn::Year, true);
    let year = shown(&app, &renderer);
    assert!(at(&year, "2003 · 14 songs").is_none());
    assert_eq!(year.iter().filter(|(t, _)| t.contains("2003")).count(), 1);
    assert_eq!(year.iter().filter(|(t, _)| t == "14 songs").count(), 1);

    let columns = &mut app.albums_page.list_columns;
    columns.set(AlbumsListColumn::SongCount, true);
    let both = shown(&app, &renderer);
    assert_eq!(both.iter().filter(|(t, _)| t == "14 songs").count(), 1);
}

/// The songs show the columns ticked for Songs' list, whether that view is one
/// or not; their index and their box follow Albums'.
#[tokio::test]
async fn the_songs_take_the_columns_of_songs() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::OneLine);
    open(&mut app);
    assert!(!app.settings.library_lists.has(LibraryList::Songs));
    let songs = &mut app.songs_page.list_columns;
    songs.set(SongsListColumn::Plays, true);
    songs.set(SongsListColumn::Select, true);
    songs.set(SongsListColumn::Album, true);
    let with_plays = shown(&app, &renderer);
    assert_eq!(
        with_plays.iter().filter(|(t, _)| t == "0 plays").count(),
        3,
        "the three songs and no album"
    );
    // The open row is the album.
    let named = with_plays.iter().filter(|(t, _)| t == "Hail To The Thief");
    assert_eq!(named.count(), 1);
    let song = at(&with_plays, "Song 1").expect("a song").x;

    app.songs_page
        .list_columns
        .set(SongsListColumn::Duration, false);
    let without = shown(&app, &renderer);
    assert!(at(&without, "1:41").is_none());
    assert_eq!(at(&without, "Song 1").expect("a song").x, song);
}

/// The Index column counts the albums, an open one's songs left out, and has
/// the same room open and closed.
#[tokio::test]
async fn the_index_counts_the_albums_alone() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::OneLine);
    let columns = &mut app.albums_page.list_columns;
    columns.set(AlbumsListColumn::Index, true);
    let fourth = app.library.albums[3].name.clone();
    let closed = shown(&app, &renderer);
    let name = at(&closed, &fourth).expect("the fourth album").x;
    open(&mut app);
    let open = shown(&app, &renderer);
    assert_eq!(at(&open, &fourth).expect("the fourth album").x, name);
    let row = at(&open, &fourth).expect("the fourth album").center_y();
    let numbers = open
        .iter()
        .filter(|(_, bounds)| (bounds.center_y() - row).abs() < 4.0);
    let first = numbers.min_by(|a, b| a.1.x.total_cmp(&b.1.x));
    assert_eq!(first.map(|(text, _)| text.as_str()), Some("4"));
}

/// The discs of an open album are named over its songs' names, on the rows'
/// own edge, whatever columns stand before them.
#[tokio::test]
async fn the_discs_of_an_open_album_stand_over_its_songs() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for bare in [true, false] {
        let mut app = app(ListRowHeight::OneLine);
        albums(&mut app, AlbumsMessage::FocusAndExpand(2));
        let songs = (1..=4).map(|track| {
            let mut song = make_song(&format!("s{track}"), &format!("Song {track}"), "Radiohead");
            song.track = Some(track);
            song.disc = Some(1 + track / 3);
            song
        });
        let id = app.library.albums[2].id.clone();
        albums(&mut app, AlbumsMessage::TracksLoaded(id, songs.collect()));
        let columns = &mut app.albums_page.list_columns;
        columns.set(AlbumsListColumn::Index, !bare);
        columns.set(AlbumsListColumn::Select, !bare);
        let shown = shown(&app, &renderer);
        let song = at(&shown, "Song 1").expect("a song").x;
        for disc in ["Disc 1", "Disc 2"] {
            assert_eq!(at(&shown, disc).expect("its line").x, song, "{disc} {bare}");
        }
    }
}

/// A click on the row under the cursor plays, with several songs picked as with
/// one. (Under an album's header in the Queue it takes the song: the header's
/// click put the cursor there unseen.)
#[tokio::test]
async fn a_click_on_the_highlighted_song_plays_what_is_picked() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::OneLine);
    open(&mut app);
    for (row, held) in [(3, Modifiers::empty()), (5, Modifiers::CTRL)] {
        let click = SlotListPageMessage::SetOffset(row, held);
        albums(&mut app, AlbumsMessage::SlotList(click));
    }
    assert_eq!(app.albums_page.common.slot_list.selected_indices.len(), 2);
    let song = *at(&shown(&app, &renderer), "Song 3").expect("the third song");
    let data = app.build_albums_view_data(true, ArtworkBleed::NONE);
    let sent = click_at(app.albums_page.view(data, None), &song, &renderer);
    assert!(
        matches!(
            sent[..],
            [AlbumsMessage::SlotList(
                SlotListPageMessage::ActivateCenter(false)
            )]
        ),
        "{sent:?}"
    );
}

/// The count at the end of an open album's row closes it, while names are
/// links.
#[tokio::test]
async fn a_click_on_the_count_closes_an_open_album() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::OneLine);
    open(&mut app);
    crate::theme::set_slot_text_links(true);
    let count = *at(&shown(&app, &renderer), "2003 · 14 songs").expect("the count");
    let data = app.build_albums_view_data(true, ArtworkBleed::NONE);
    let sent = click_at(app.albums_page.view(data, None), &count, &renderer);
    crate::theme::set_slot_text_links(false);
    assert!(
        matches!(sent[..], [AlbumsMessage::FocusAndExpand(2), ..]),
        "{sent:?}"
    );
    for message in sent {
        albums(&mut app, message);
    }
    assert!(!app.albums_page.expansion.is_expanded());
}

/// The list's menu opens a row and closes it, and so does the count.
#[test]
fn the_menu_and_the_count_close_an_open_album() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let entry = |open| LibraryContextEntry::Unfold {
        holds: RowHolds::Songs,
        open,
    };
    let offers = |menu: Vec<LibraryContextEntry>, wanted: bool| {
        menu.iter().any(|entry| {
            matches!(entry, LibraryContextEntry::Unfold { holds: RowHolds::Songs, open }
                if *open == wanted)
        })
    };
    assert!(offers(AlbumsPage::list_menu(false), false));
    assert!(offers(AlbumsPage::list_menu(true), true));
    let in_slots = AlbumsPage::parent_menu();
    assert!(!offers(in_slots.clone(), false) && !offers(in_slots, true));

    let mut app = app(ListRowHeight::OneLine);
    open(&mut app);
    // Another album's opens that one instead.
    albums(&mut app, AlbumsMessage::ContextMenuAction(0, entry(false)));
    let first = app.library.albums[0].id.clone();
    assert!(app.albums_page.expansion.takes_children(&first));

    open(&mut app);
    assert!(app.albums_page.expansion.is_expanded());
    albums(&mut app, AlbumsMessage::ContextMenuAction(2, entry(true)));
    assert!(!app.albums_page.expansion.is_expanded());
}
