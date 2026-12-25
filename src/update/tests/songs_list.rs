//! The Songs view shown as a list.

use iced::keyboard::Modifiers;
use nokkvi_data::types::{
    library_lists::LibraryList, list_columns::SongsListColumn, player_settings::ListRowHeight,
    sort_mode::SortMode,
};

use super::list_texts::{Shown, at, texts_of};
use crate::{
    Nokkvi, View,
    app_message::{Message, SongsLoaderMessage},
    test_helpers::*,
    views::{RowAction, SongsAction, SongsMessage},
    widgets::{
        SlotListPageMessage,
        base_slot_list_layout::ArtworkBleed,
        context_menu::{LibraryContextEntry, batch_entries},
        list_layout::ListLayout,
        slot_list::SLOT_LIST_SELECT_WIDTH,
    },
};

const HEIGHTS: [ListRowHeight; 2] = [ListRowHeight::OneLine, ListRowHeight::TwoLines];

/// Songs as a list by album: one on its own, three of "Hail To The Thief" with
/// a guest on the second and no number on the third, then 40 more on their own.
fn app(row_height: ListRowHeight) -> Nokkvi {
    let mut app = home_app();
    app.current_view = View::Songs;
    app.window.width = 1000.0;
    app.window.height = 800.0;
    let mut songs = songs_indexed(44);
    for (at, song) in songs.iter_mut().enumerate() {
        song.album = format!("Album {at}");
        song.album_id = Some(format!("a{at}"));
        song.duration = 100 + at as u32;
        song.track = Some(7);
        if (1..=3).contains(&at) {
            let guest = at == 2;
            song.album = "Hail To The Thief".into();
            song.album_id = Some("thief".into());
            song.album_artist = Some("Radiohead".into());
            song.artist = if guest { "A Guest" } else { "Radiohead" }.into();
            song.track = (at < 3).then_some(at as u32 + 10);
        }
    }
    seed_songs(&mut app, songs);
    app.songs_page.common.current_sort_mode = SortMode::Album;
    app.settings.list_row_height = row_height;
    app.settings.library_lists.set(LibraryList::Songs, true);
    app.resync_slot_counts();
    app
}

fn songs(app: &mut Nokkvi, message: SlotListPageMessage) {
    let _ = app.update(Message::Songs(SongsMessage::SlotList(message)));
}

fn tick(app: &mut Nokkvi, column: SongsListColumn, on: bool) {
    app.songs_page.list_columns.set(column, on);
    app.resync_slot_counts();
}

fn layout(app: &Nokkvi) -> &ListLayout {
    let list = app.songs_page.common.slot_list.list();
    list.expect("a list").viewport().layout()
}

fn shown(app: &Nokkvi, renderer: &iced::Renderer) -> Shown {
    let data = app.build_songs_view_data(true, ArtworkBleed::NONE);
    texts_of(app.songs_page.view(data, None), renderer)
}

fn count(shown: &Shown, text: &str) -> usize {
    shown.iter().filter(|(said, _)| said == text).count()
}

/// The view is a list when Show as a List says so, and the cursor keeps its
/// row both ways.
#[test]
fn songs_are_a_list_when_the_setting_says_so() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::TwoLines);
    songs(
        &mut app,
        SlotListPageMessage::SetOffset(30, Modifiers::default()),
    );
    let cursor = |app: &Nokkvi| app.songs_page.common.get_center_item_index(44);
    for list in [false, true, false] {
        app.show_as_list(LibraryList::Songs, list);
        app.resync_slot_counts();
        assert_eq!(app.songs_page.common.slot_list.list().is_some(), list);
        assert_eq!(cursor(&app), Some(30), "{list}");
    }
}

/// Album Headers do their work while the songs of an album stand together, and
/// nothing under any other sort.
#[test]
fn headers_follow_the_tick_and_the_sort() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::OneLine);
    for &sort in crate::views::sort_api::sort_modes_for_view(View::Songs) {
        app.songs_page.common.current_sort_mode = sort;
        for ticked in [true, false] {
            tick(&mut app, SongsListColumn::AlbumHeaders, ticked);
            let headers = ticked && matches!(sort, SortMode::Album | SortMode::Artist);
            assert_eq!(layout(&app).grouped(), headers, "{sort:?}");
            assert_eq!(layout(&app).groups().len(), usize::from(headers));
        }
    }
}

/// A header says the album and its artist, and no count: the page may end in
/// the middle of it. Its songs say their numbers and times, and an artist only
/// where it is another. A song on its own says it all.
#[tokio::test]
async fn an_albums_songs_leave_to_the_header_what_it_says() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for height in HEIGHTS {
        let app = app(height);
        let shown = shown(&app, &renderer);
        assert_eq!(count(&shown, "Hail To The Thief"), 1, "{height:?}");
        assert_eq!(count(&shown, "Radiohead"), 1, "{height:?}");
        assert_eq!(count(&shown, "A Guest"), 1, "{height:?}");
        assert!(!shown.iter().any(|(text, _)| text.contains("3 songs")));
        assert!(at(&shown, "11").is_some() && at(&shown, "12").is_some());
        // The album of a song on its own shows for the sort.
        assert_eq!(count(&shown, "Album 0"), 1, "{height:?}");
        assert_eq!(count(&shown, "7"), 0, "no number beside a cover");

        let x = |text| at(&shown, text).expect("a text of the list").x;
        assert_eq!(x("Song 0"), x("Song 1"), "{height:?}");
        assert_eq!(x("Song 0"), x("Song 3"), "one without a number");
        let end = |text| {
            let time = at(&shown, text).expect("a time");
            time.x + time.width
        };
        assert_eq!(end("1:40"), end("1:41"), "{height:?}");
    }
}

/// Under a header a song is one line in either Row Height.
#[tokio::test]
async fn a_song_under_a_header_is_one_line() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for height in HEIGHTS {
        let shown = shown(&app(height), &renderer);
        let y = |text| at(&shown, text).expect("a text of the list").center_y();
        assert!((y("Song 2") - y("A Guest")).abs() < 4.0, "{height:?}");
        let under = shown.iter().filter(|(text, _)| text == "Artist");
        let below = under.map(|(_, bounds)| bounds.center_y() - y("Song 0"));
        let below = below.fold(f32::MAX, f32::min);
        assert_eq!(below > 4.0, height == ListRowHeight::TwoLines, "{below}");
    }
}

/// With the covers off a song under a header keeps its number, and one on its
/// own starts at the edge.
#[tokio::test]
async fn numbers_stay_without_the_covers() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::OneLine);
    tick(&mut app, SongsListColumn::Thumbnail, false);
    let shown = shown(&app, &renderer);
    let x = |text| at(&shown, text).expect("a text of the list").x;
    assert!(x("11") < x("Song 1"));
    assert!(x("Song 0") < x("Song 1"));
}

/// The value the list is sorted by shows, whether its column is ticked or not.
#[tokio::test]
async fn a_sort_shows_what_it_sorts_by() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::OneLine);
    app.library.songs[0].play_count = Some(77);
    app.library.songs[0].bpm = Some(123);
    for (sort, says) in [(SortMode::MostPlayed, "77 plays"), (SortMode::Bpm, "123")] {
        let says = |app: &Nokkvi| {
            let shown = shown(app, &renderer);
            shown.iter().any(|(text, _)| text.starts_with(says))
        };
        app.songs_page.common.current_sort_mode = SortMode::Title;
        app.resync_slot_counts();
        assert!(!says(&app), "{sort:?}");
        app.songs_page.common.current_sort_mode = sort;
        app.resync_slot_counts();
        assert!(says(&app), "{sort:?}");
    }
}

/// A header's menu acts on all the songs under it, one of them ticked or none;
/// with the whole album ticked among others, on every tick.
#[test]
fn a_headers_menu_takes_the_album() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let queued = |ticks: &[usize]| {
        let mut app = app(ListRowHeight::OneLine);
        app.songs_page.common.slot_list.selected_indices = ticks.iter().copied().collect();
        let items = layout(&app).groups()[0].items.clone();
        let songs = app.library.songs.to_vec();
        let add = SongsMessage::AlbumMenuAction(items, LibraryContextEntry::AddToQueue);
        let (_, action) = app.songs_page.update(add, &songs);
        let SongsAction::Row(RowAction::AddToQueue(payload)) = action else {
            panic!("{action:?}");
        };
        payload.items.len()
    };
    assert_eq!(queued(&[]), 3);
    assert_eq!(queued(&[2]), 3);
    assert_eq!(queued(&[1, 2, 3, 9]), 4);
    // As a row's menu does, it leaves the cursor where it is.
    let mut app = app(ListRowHeight::OneLine);
    songs(
        &mut app,
        SlotListPageMessage::SetOffset(9, Modifiers::default()),
    );
    let add = SongsMessage::AlbumMenuAction(1..4, LibraryContextEntry::AddToQueue);
    let rows = app.library.songs.to_vec();
    let _ = app.songs_page.update(add, &rows);
    assert_eq!(app.songs_page.common.get_center_item_index(44), Some(9));
    // Every entry of it is one that takes the ticks.
    let entries = batch_entries();
    let acts = entries
        .iter()
        .filter(|entry| !matches!(entry, LibraryContextEntry::Separator));
    assert!(acts.into_iter().all(|entry| entry.takes_selection()));
}

/// The loaded rows can end inside an album. Its header's menu waits for the
/// rest, once more where that is still not all, and takes the whole album.
#[test]
fn a_headers_menu_waits_for_the_rest_of_its_album() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    // Albums of ten, 100 songs on the server.
    let rows = |rows: std::ops::Range<usize>| -> Vec<_> {
        let songs = songs_indexed(rows.end).into_iter().enumerate();
        songs
            .skip(rows.start)
            .map(|(at, mut song)| {
                song.album = format!("Album {}", at / 10);
                song.album_id = Some(format!("a{}", at / 10));
                song
            })
            .collect()
    };
    let lands = |app: &mut Nokkvi, to: usize| {
        let library = &app.library.songs;
        assert!(library.is_loading(), "the rest is asked for");
        let slot = library.page_slot(library.len());
        let page = SongsLoaderMessage::PageLoaded {
            slot,
            result: Ok(rows(library.len()..to)),
            total_count: 100,
        };
        let _ = app.update(Message::SongsLoader(page));
    };
    let cut = |loaded: usize| {
        let mut app = app(ListRowHeight::OneLine);
        app.library.songs.set_first_page(rows(0..loaded), 100);
        app.resync_slot_counts();
        app
    };
    let menu = |app: &mut Nokkvi| {
        let items = layout(app).groups().last().expect("a header").items.clone();
        let entry = LibraryContextEntry::AddToMix;
        let _ = app.update(Message::Songs(SongsMessage::AlbumMenuAction(items, entry)));
    };
    let mixed = |app: &Nokkvi| app.trawl.mix.len();

    let mut app = cut(44);
    menu(&mut app);
    assert_eq!(mixed(&app), 0);
    lands(&mut app, 47);
    assert_eq!(mixed(&app), 0, "three more, and still not all");
    lands(&mut app, 100);
    assert_eq!(mixed(&app), 10);

    // Whole albums run at once: one with the next one's first song loaded, and
    // the last of the library.
    for loaded in [42, 100] {
        let mut app = cut(loaded);
        let items = layout(&app).groups()[if loaded == 42 { 3 } else { 9 }]
            .items
            .clone();
        let entry = LibraryContextEntry::AddToMix;
        let _ = app.update(Message::Songs(SongsMessage::AlbumMenuAction(items, entry)));
        assert_eq!(mixed(&app), 10, "{loaded} loaded");
    }

    // Ticked whole among others, it acts on the ticks, which are all here.
    let mut app = cut(44);
    app.songs_page.common.slot_list.selected_indices = [2, 40, 41, 42, 43].into();
    menu(&mut app);
    assert_eq!(mixed(&app), 5);
}

/// A header's Shuffle Play waits for the rest of its album too. Something else
/// played since ends that, and leaves an add from the same menu waiting.
#[test]
fn something_played_since_ends_a_headers_waiting_play() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for (entry, waits) in [
        (LibraryContextEntry::ShufflePlay, false),
        (LibraryContextEntry::InstantMix, false),
        (LibraryContextEntry::AddToQueue, true),
    ] {
        let mut app = app(ListRowHeight::OneLine);
        let mut rows = songs_indexed(4);
        for song in &mut rows {
            song.album = "Thief".to_string();
            song.album_id = Some("thief".to_string());
        }
        app.library.songs.set_first_page(rows, 14);
        app.resync_slot_counts();
        let items = layout(&app)
            .groups()
            .last()
            .expect("a header")
            .items
            .clone();
        let _ = app.update(Message::Songs(SongsMessage::AlbumMenuAction(items, entry)));
        assert!(app.list_loading.awaited.is_some(), "{entry:?} waits");
        app.guard_play_action();
        assert_eq!(app.list_loading.awaited.is_some(), waits, "{entry:?}");
    }
}

/// A click on a header ticks the album; Enter then plays those, and not the
/// whole library from the first of them on.
#[test]
fn a_click_on_a_header_ticks_the_album() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::OneLine);
    let items = layout(&app).groups()[0].items.clone();
    songs(
        &mut app,
        SlotListPageMessage::SelectRange(items.clone(), Modifiers::default()),
    );
    let ticked = &app.songs_page.common.slot_list.selected_indices;
    assert!(ticked.iter().copied().eq(items));
    let songs = app.library.songs.to_vec();
    let enter = SongsMessage::SlotList(SlotListPageMessage::ActivateCenter(false));
    let (_, action) = app.songs_page.update(enter, &songs);
    assert!(
        matches!(&action, SongsAction::PlaySelection(items, false) if items.items.len() == 3),
        "{action:?}"
    );
}

/// The click moves the cursor to the album's first song, so the large cover
/// beside the list is that album's from then on.
#[test]
fn a_click_on_a_header_asks_for_the_albums_large_cover() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::OneLine);
    let rows = app.library.songs.to_vec();
    let click = SlotListPageMessage::SelectRange(1..4, Modifiers::default());
    let (_, action) = app.songs_page.update(SongsMessage::SlotList(click), &rows);
    assert!(
        matches!(&action, SongsAction::LoadLargeArtwork(key) if key == "thief"),
        "{action:?}"
    );
}

/// A row that is not loaded yet keeps the Select column's room free, as the
/// loaded rows have it, so it does not step aside as it lands.
#[tokio::test]
async fn a_missing_row_keeps_room_for_the_select_column() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for row_height in HEIGHTS {
        let mut app = app(row_height);
        app.songs_page.common.current_sort_mode = SortMode::Title;
        app.library.songs.set_first_page(songs_indexed(2), 40);
        let mut number_at = |select: bool| {
            tick(&mut app, SongsListColumn::Select, select);
            at(&shown(&app, &renderer), "5").expect("row 5's number").x
        };
        assert_eq!(
            number_at(true),
            number_at(false) + SLOT_LIST_SELECT_WIDTH,
            "{row_height:?}"
        );
    }
}
