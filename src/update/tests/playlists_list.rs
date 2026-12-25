//! The Playlists view shown as a list.

use nokkvi_data::types::{
    ItemKind,
    library_lists::LibraryList,
    list_columns::{PlaylistsListColumn, SongsListColumn},
    player_settings::ListRowHeight,
};

use super::list_texts::{Shown, at, texts_of};
use crate::{
    Nokkvi, View,
    app_message::{Message, PlaylistMutation, PlaylistsLoaderMessage},
    test_helpers::*,
    views::{
        PlaylistsAction, PlaylistsMessage,
        playlists::{
            PlaylistContextEntry,
            view::{PlaylistRowFlags, playlist_context_entries},
        },
    },
    widgets::{
        SlotListPageMessage,
        base_slot_list_layout::ArtworkBleed,
        context_menu::{LibraryContextEntry, RowHolds},
    },
};

/// Playlists as a list of 40, the third of them "Pure House".
fn app(row_height: ListRowHeight) -> Nokkvi {
    let mut app = home_app();
    app.current_view = View::Playlists;
    app.window.width = 1000.0;
    app.window.height = 800.0;
    let mut playlists: Vec<_> = (0..40)
        .map(|n| make_playlist(&format!("p{n}"), &format!("Playlist {n}")))
        .collect();
    let house = &mut playlists[2];
    house.name = "Pure House".into();
    house.song_count = 80;
    house.duration = 25_500.0;
    house.updated_at = "2026-12-24T12:00:00Z".into();
    let count = playlists.len();
    app.library.playlists.append_page(playlists, count);
    app.playlists_page.annotations = true;
    app.settings.list_row_height = row_height;
    app.settings.library_lists.set(LibraryList::Playlists, true);
    app.resync_slot_counts();
    app
}

fn playlists(app: &mut Nokkvi, message: PlaylistsMessage) {
    let _ = app.update(Message::Playlists(message));
}

/// Open the third playlist, with `count` songs of an album each.
fn open(app: &mut Nokkvi, count: usize) {
    playlists(app, PlaylistsMessage::FocusAndExpand(2));
    let songs = (1..=count).map(|n| {
        let mut song = make_song(&format!("s{n}"), &format!("Song {n}"), &format!("Band {n}"));
        song.album_id = Some(format!("a{n}"));
        song.duration = 199;
        song
    });
    playlists(
        app,
        PlaylistsMessage::TracksLoaded("p2".into(), songs.collect()),
    );
}

fn shown(app: &Nokkvi, renderer: &iced::Renderer) -> Shown {
    let data = app.build_playlists_view_data(ArtworkBleed::NONE);
    texts_of(app.playlists_page.view(data, None), renderer)
}

/// The view is a list when Show as a List says so, and the cursor keeps its
/// row both ways.
#[test]
fn playlists_are_a_list_when_the_setting_says_so() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::TwoLines);
    assert!(app.playlists_page.common.slot_list.list().is_some());
    playlists(
        &mut app,
        PlaylistsMessage::SlotList(SlotListPageMessage::SetOffset(30, Default::default())),
    );
    for list in [false, true, false] {
        app.show_as_list(LibraryList::Playlists, list);
        app.resync_slot_counts();
        let page = &app.playlists_page.common;
        assert_eq!(page.slot_list.list().is_some(), list);
        assert_eq!(page.get_center_item_index(40), Some(30), "{list}");
    }
}

/// An open playlist says its count and time under its name, once, and nothing
/// before them moves; its songs have their artist and their time.
#[tokio::test]
async fn an_open_playlist_reads_like_a_header() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for height in [ListRowHeight::OneLine, ListRowHeight::TwoLines] {
        let mut app = app(height);
        let columns = &mut app.playlists_page.list_columns;
        columns.set(PlaylistsListColumn::UpdatedAt, true);
        let closed = shown(&app, &renderer);
        let name = at(&closed, "Pure House").expect("its name");
        let updated = at(&closed, "12/24/26").expect("its date");
        // Two Lines say them under the name, closed as open.
        let under = at(&closed, "80 songs · 7h 5m");
        assert_eq!(under.is_some(), height == ListRowHeight::TwoLines);
        for alone in ["80 songs", "7h 5m"] {
            assert_eq!(at(&closed, alone).is_none(), under.is_some());
        }

        open(&mut app, 3);
        let shown = shown(&app, &renderer);
        let facts = at(&shown, "80 songs · 7h 5m").expect("its facts");
        assert!(under.is_none_or(|under| (under.x, under.y) == (facts.x, facts.y)));
        let opened = at(&shown, "Pure House").expect("its name");
        // One line grows into a header, whose cover is larger.
        if height == ListRowHeight::OneLine {
            assert!(opened.x > name.x);
        } else {
            assert_eq!(opened.x, name.x);
        }
        assert!(facts.y > opened.y && facts.x == opened.x, "{height:?}");
        assert!(at(&shown, "80 songs").is_none() && at(&shown, "7h 5m").is_none());
        assert_eq!(at(&shown, "12/24/26").expect("its date").x, updated.x);
        for text in ["Song 1", "Band 1", "3:19"] {
            assert!(at(&shown, text).is_some(), "{text}, {height:?}");
        }
    }
}

/// Its songs show the columns ticked for Songs' list, and their place in the
/// playlist where Playlists' Index is ticked.
#[tokio::test]
async fn its_songs_take_the_columns_of_songs() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::OneLine);
    let columns = &mut app.playlists_page.list_columns;
    columns.set(PlaylistsListColumn::Index, true);
    let closed = shown(&app, &renderer);
    open(&mut app, 3);
    let songs = &mut app.songs_page.list_columns;
    songs.set(SongsListColumn::Artist, false);
    songs.set(SongsListColumn::Plays, true);
    let shown = shown(&app, &renderer);
    assert!(at(&shown, "Band 1").is_none());
    let plays = shown.iter().filter(|(text, _)| text == "0 plays").count();
    assert_eq!(plays, 3, "the songs and no playlist");
    let x = |shown: &Shown, text: &str| at(shown, text).expect("a name").x;
    assert_eq!(x(&shown, "Playlist 3"), x(&closed, "Playlist 3"));
    let row = at(&shown, "Song 3").expect("the third song").center_y();
    let first = shown
        .iter()
        .filter(|(_, bounds)| (bounds.center_y() - row).abs() < 4.0)
        .min_by(|a, b| a.1.x.total_cmp(&b.1.x));
    assert_eq!(first.map(|(text, _)| text.as_str()), Some("3"));
}

/// A song's stars rate it, with the rating it has cleared by a click on it,
/// also where the server rates no playlist.
#[test]
fn a_song_under_a_playlist_takes_a_rating() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::OneLine);
    app.playlists_page.annotations = false;
    open(&mut app, 3);
    app.playlists_page.expansion.children[2].rating = Some(4);
    let playlists = app.library.playlists.to_vec();
    let mut rate = |row: usize, stars: usize| {
        let message = PlaylistsMessage::ClickSetRating(row, stars);
        (app.playlists_page)
            .update(message, playlists.len(), &playlists)
            .1
    };
    let action = rate(4, 5);
    assert!(
        matches!(&action, PlaylistsAction::SetRating(id, ItemKind::Song, 5) if id == "s2"),
        "{action:?}"
    );
    let action = rate(5, 4);
    assert!(
        matches!(&action, PlaylistsAction::SetRating(id, ItemKind::Song, 3) if id == "s3"),
        "{action:?}"
    );
    assert!(matches!(rate(0, 5), PlaylistsAction::None));
}

/// The list's menu shows a playlist's songs and hides them; the slots' menu
/// has no such entry.
#[test]
fn the_menu_opens_and_closes_a_playlist() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let unfold = |open| {
        PlaylistContextEntry::Library(LibraryContextEntry::Unfold {
            holds: RowHolds::Songs,
            open,
        })
    };
    let offered = |unfold: Option<bool>| {
        let flags = PlaylistRowFlags {
            unfold,
            ..PlaylistRowFlags::default()
        };
        playlist_context_entries(flags)
            .into_iter()
            .find_map(|entry| match entry {
                PlaylistContextEntry::Library(LibraryContextEntry::Unfold {
                    holds: RowHolds::Songs,
                    open,
                }) => Some(open),
                _ => None,
            })
    };
    for unfold in [None, Some(false), Some(true)] {
        assert_eq!(offered(unfold), unfold);
    }
    let mut app = app(ListRowHeight::OneLine);
    playlists(
        &mut app,
        PlaylistsMessage::PlaylistContextAction(1, unfold(false)),
    );
    assert!(app.playlists_page.expansion.takes_children("p1"));
    open(&mut app, 3);
    assert!(app.playlists_page.expansion.is_expanded());
    playlists(
        &mut app,
        PlaylistsMessage::PlaylistContextAction(2, unfold(true)),
    );
    assert!(!app.playlists_page.expansion.is_expanded());
}

/// A playlist of 10 000 songs asks for the covers of the rows on show, and for
/// none where Songs' list has no Thumbnail or the view is in slots.
#[test]
fn a_huge_playlist_asks_for_the_covers_on_show() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::OneLine);
    open(&mut app, 10_000);
    let ids = |app: &Nokkvi| -> Vec<String> {
        let songs = app.playlist_songs_on_show();
        songs.iter().map(|song| song.id.clone()).collect()
    };
    let first = ids(&app);
    assert!((20..120).contains(&first.len()), "{}", first.len());
    assert_eq!(first[0], "s1");
    let list = SlotListPageMessage::ScrollListTo(0.5);
    playlists(&mut app, PlaylistsMessage::SlotList(list));
    let half = ids(&app);
    assert!(half.len() < 150 && half.iter().any(|id| id == "s5000"));

    let columns = &mut app.songs_page.list_columns;
    columns.set(SongsListColumn::Thumbnail, false);
    assert!(ids(&app).is_empty());
    let columns = &mut app.songs_page.list_columns;
    columns.set(SongsListColumn::Thumbnail, true);
    app.show_as_list(LibraryList::Playlists, false);
    app.resync_slot_counts();
    assert!(ids(&app).is_empty());
}

/// An edit loads the playlists again. The list keeps its rows on show and its
/// cursor; the slots start at the top, as they always did.
#[test]
fn an_edit_keeps_the_place_in_the_list() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let edits = [
        Message::Playlists(PlaylistsMessage::TrackRemovalSettled {
            playlist_id: "p2".into(),
            removed: true,
        }),
        Message::PlaylistMutated(PlaylistMutation::Renamed("Purer House".into())),
    ];
    for edit in edits {
        for list in [true, false] {
            let mut app = app(ListRowHeight::OneLine);
            app.show_as_list(LibraryList::Playlists, list);
            app.resync_slot_counts();
            open(&mut app, 300);
            for message in [
                SlotListPageMessage::SetOffset(203, Default::default()),
                SlotListPageMessage::ScrollListTo(0.6),
            ] {
                playlists(&mut app, PlaylistsMessage::SlotList(message));
            }
            let place = |app: &Nokkvi| {
                let page = &app.playlists_page.common;
                let on_show = page.slot_list.list().map(|l| l.viewport().visible_items());
                (page.get_center_item_index(340), on_show)
            };
            let before = place(&app);

            let _ = app.update(edit.clone());
            let covers = app.library.playlists.shows_loading();
            assert_eq!(covers, !list, "{edit:?}, list: {list}");
            let rows: Vec<_> = app.library.playlists.iter().cloned().collect();
            let count = rows.len();
            let loaded = PlaylistsLoaderMessage::Loaded(Ok(rows), count, None, !covers);
            let _ = app.update(Message::PlaylistsLoader(loaded));
            if list {
                assert_eq!(before.0, Some(203));
                assert_eq!(place(&app), before, "{edit:?}");
            } else {
                assert_eq!(app.playlists_page.common.slot_list.viewport_offset, 0);
            }
        }
    }
}
