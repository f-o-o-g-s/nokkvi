//! Enter (or a click) on a library row takes one route for every row kind
//! (`Nokkvi::activate_row_task`, `update/components/row_activation.rs`): the
//! split view's library pane adds the row, Enter / Click Behavior = Append &
//! Play keeps the queue and appends the row, Play All and Play Single replace
//! the queue. Until 2026-12-12 a track under an album or a playlist, an album
//! under an artist or a genre, a section header, a multi-selection and every
//! Harbour pick replaced the queue under Append & Play.

use nokkvi_data::types::player_settings::EnterBehavior;

use crate::{
    Nokkvi,
    app_message::Message,
    test_helpers::*,
    views::{
        AlbumsMessage, ArtistsMessage, BrowsingPanel, GenresMessage, HarbourMessage,
        PlaylistsMessage, SongsMessage,
        harbour::{HarbourRow, HarbourSectionId, RandomKind},
    },
    widgets::SlotListPageMessage::ActivateCenter,
};

/// The route a press took, read from what it changed: a play leaves radio
/// mode (`guard_play_action`), a queue-replacing play also stops a running
/// Songs load (`enter_new_playback_context`), and an add does neither but
/// takes a pending drop position (the tests leave one in the split view).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    AddToQueue,
    AppendAndPlay,
    Replace,
    /// Nothing ran: no play, no add.
    Nothing,
}

fn expected(behavior: EnterBehavior, split: bool) -> Route {
    if split {
        return Route::AddToQueue;
    }
    match behavior {
        EnterBehavior::AppendAndPlay => Route::AppendAndPlay,
        EnterBehavior::PlayAll | EnterBehavior::PlaySingle => Route::Replace,
    }
}

/// A station on air, a Songs load filling the queue, a playlist in its Playing
/// From header, the behaviour set, and in the split view a stale drop position
/// the add would take.
fn app_for(behavior: EnterBehavior, split: bool) -> (Nokkvi, u64) {
    let mut app = test_app();
    let chain = app.library.start_progressive_queue_load(500);
    app.settings.enter_behavior = behavior;
    seed_radio_playback(&mut app);
    app.active_playlist_info = Some(super::components::make_playlist_ctx());
    if split {
        app.browsing_panel = Some(BrowsingPanel::new());
        app.cross_pane_drag.pending_queue_insert_position = Some(0);
    }
    (app, chain)
}

fn observed(app: &Nokkvi, chain: u64, split: bool) -> Route {
    let radio_kept = app.active_playback.is_radio();
    let load_kept = app.library.progressive_queue_generation.is_current(chain);
    let drop_taken = app.cross_pane_drag.pending_queue_insert_position.is_none();
    match (radio_kept, load_kept) {
        (true, true) if split && drop_taken => Route::AddToQueue,
        (true, _) => Route::Nothing,
        (false, true) => Route::AppendAndPlay,
        (false, false) => Route::Replace,
    }
}

/// Whether the queue still says it plays from the playlist it had.
fn header_kept(app: &Nokkvi) -> bool {
    let playlist = super::components::make_playlist_ctx();
    app.active_playlist_info
        .as_ref()
        .is_some_and(|playing| playing.id == playlist.id)
}

/// One row kind: put the row (or the selection) under the cursor and press
/// Enter, with Ctrl held when `force`.
struct RowCase {
    name: &'static str,
    /// The row sits in one of the browsing panel's tabs (Songs, Albums,
    /// Artists, Genres), so the split view's library pane can hold it.
    in_browsing_tab: bool,
    press: fn(&mut Nokkvi, bool),
}

fn tick(slot_list: &mut crate::widgets::SlotListView, rows: &[usize]) {
    slot_list.selected_offset = None;
    slot_list.selected_indices = rows.iter().copied().collect();
}

fn albums_enter(app: &mut Nokkvi, force: bool) {
    let _ = app.update(Message::Albums(AlbumsMessage::SlotList(ActivateCenter(
        force,
    ))));
}

fn artists_enter(app: &mut Nokkvi, force: bool) {
    let _ = app.update(Message::Artists(ArtistsMessage::SlotList(ActivateCenter(
        force,
    ))));
}

fn genres_enter(app: &mut Nokkvi, force: bool) {
    let _ = app.update(Message::Genres(GenresMessage::SlotList(ActivateCenter(
        force,
    ))));
}

fn playlists_enter(app: &mut Nokkvi, force: bool) {
    let _ = app.update(Message::Playlists(PlaylistsMessage::SlotList(
        ActivateCenter(force),
    )));
}

fn songs_enter(app: &mut Nokkvi, force: bool) {
    let _ = app.update(Message::Songs(SongsMessage::SlotList(ActivateCenter(
        force,
    ))));
}

fn harbour_enter(app: &mut Nokkvi, force: bool) {
    let _ = app.update(Message::Harbour(HarbourMessage::SlotList(ActivateCenter(
        force,
    ))));
}

/// Centre the first Harbour row `pick` matches.
fn centre_harbour_row(app: &mut Nokkvi, pick: impl Fn(&HarbourRow) -> bool) {
    let rows = app.harbour_rows();
    let idx = rows
        .iter()
        .position(pick)
        .expect("the Harbour row is present");
    app.harbour_page
        .common
        .slot_list
        .set_selected(idx, rows.len());
}

fn playlists(app: &mut Nokkvi, ids: &[&str]) {
    app.library.playlists.set_from_vec(
        ids.iter()
            .map(|id| super::playlists::playlist_row(id, id, false))
            .collect(),
    );
}

const CASES: &[RowCase] = &[
    RowCase {
        name: "album",
        in_browsing_tab: true,
        press: |app, force| {
            seed_albums(app, vec![make_album("a1", "Album", "Band")]);
            albums_enter(app, force);
        },
    },
    RowCase {
        name: "track under an album",
        in_browsing_tab: true,
        press: |app, force| {
            seed_albums(app, vec![make_album("a1", "Album", "Band")]);
            expand_albums_with(app, "a1", vec![make_song("t1", "Track", "Band")]);
            app.albums_page.common.slot_list.selected_offset = Some(1);
            albums_enter(app, force);
        },
    },
    RowCase {
        name: "albums selected",
        in_browsing_tab: true,
        press: |app, force| {
            seed_albums(
                app,
                vec![
                    make_album("a1", "One", "Band"),
                    make_album("a2", "Two", "Band"),
                ],
            );
            tick(&mut app.albums_page.common.slot_list, &[0, 1]);
            albums_enter(app, force);
        },
    },
    RowCase {
        name: "artist",
        in_browsing_tab: true,
        press: |app, force| {
            seed_artists(app, vec![make_artist("ar1", "Band")]);
            artists_enter(app, force);
        },
    },
    RowCase {
        name: "album under an artist",
        in_browsing_tab: true,
        press: |app, force| {
            seed_artists(app, vec![make_artist("ar1", "Band")]);
            expand_artists_with(app, "ar1", vec![make_album("a1", "Album", "Band")]);
            app.artists_page.common.slot_list.selected_offset = Some(1);
            artists_enter(app, force);
        },
    },
    RowCase {
        name: "section header under an artist",
        in_browsing_tab: true,
        press: |app, force| {
            seed_artists(app, vec![make_artist("ar1", "One")]);
            super::discography::albums_land(app, "ar1", super::discography::mixed());
            let header = app
                .artists_page
                .expansion
                .children
                .iter()
                .position(|row| matches!(row, crate::views::DiscographyRow::Section(_)))
                .expect("the mixed discography loads under headers");
            // The artist's own row comes first.
            super::discography::centre(app, header + 1);
            artists_enter(app, force);
        },
    },
    RowCase {
        name: "artists selected",
        in_browsing_tab: true,
        press: |app, force| {
            seed_artists(
                app,
                vec![make_artist("ar1", "One"), make_artist("ar2", "Two")],
            );
            tick(&mut app.artists_page.common.slot_list, &[0, 1]);
            artists_enter(app, force);
        },
    },
    RowCase {
        name: "genre",
        in_browsing_tab: true,
        press: |app, force| {
            seed_genres(app, vec![make_genre("g1", "Ambient")]);
            genres_enter(app, force);
        },
    },
    RowCase {
        name: "album under a genre",
        in_browsing_tab: true,
        press: |app, force| {
            seed_genres(app, vec![make_genre("g1", "Ambient")]);
            expand_genres_with(app, "g1", vec![make_album("a1", "Album", "Band")]);
            app.genres_page.common.slot_list.selected_offset = Some(1);
            genres_enter(app, force);
        },
    },
    RowCase {
        name: "genres selected",
        in_browsing_tab: true,
        press: |app, force| {
            seed_genres(
                app,
                vec![make_genre("g1", "Ambient"), make_genre("g2", "Jazz")],
            );
            tick(&mut app.genres_page.common.slot_list, &[0, 1]);
            genres_enter(app, force);
        },
    },
    RowCase {
        name: "playlist",
        in_browsing_tab: false,
        press: |app, force| {
            playlists(app, &["p1"]);
            playlists_enter(app, force);
        },
    },
    RowCase {
        name: "track under a playlist",
        in_browsing_tab: false,
        press: |app, force| {
            playlists(app, &["p1"]);
            expand_playlists_with(app, "p1", vec![make_song("t1", "Track", "Band")]);
            app.playlists_page.common.slot_list.selected_offset = Some(1);
            playlists_enter(app, force);
        },
    },
    RowCase {
        name: "playlists selected",
        in_browsing_tab: false,
        press: |app, force| {
            playlists(app, &["p1", "p2"]);
            tick(&mut app.playlists_page.common.slot_list, &[0, 1]);
            playlists_enter(app, force);
        },
    },
    RowCase {
        name: "song",
        in_browsing_tab: true,
        press: |app, force| {
            seed_songs(app, songs_indexed(1));
            songs_enter(app, force);
        },
    },
    RowCase {
        name: "songs selected",
        in_browsing_tab: true,
        press: |app, force| {
            seed_songs(app, songs_indexed(2));
            tick(&mut app.songs_page.common.slot_list, &[0, 1]);
            songs_enter(app, force);
        },
    },
    RowCase {
        name: "Harbour item",
        in_browsing_tab: false,
        press: |app, force| {
            app.settings.harbour_expandable_shelves = true;
            app.harbour.recently_added = vec![make_album("a1", "Added", "Band")];
            app.harbour_page
                .collapsed
                .remove(&HarbourSectionId::RecentlyAdded);
            centre_harbour_row(app, |row| matches!(row, HarbourRow::Item { .. }));
            harbour_enter(app, force);
        },
    },
    RowCase {
        name: "Harbour shelf",
        in_browsing_tab: false,
        press: |app, force| {
            app.harbour.recently_added = vec![make_album("a1", "Added", "Band")];
            centre_harbour_row(app, |row| {
                matches!(
                    row,
                    HarbourRow::ShelfPlay {
                        id: HarbourSectionId::RecentlyAdded,
                        ..
                    }
                )
            });
            harbour_enter(app, force);
        },
    },
    RowCase {
        name: "Harbour random album",
        in_browsing_tab: false,
        press: |app, force| {
            app.harbour.random_album = Some(make_album("ra1", "Drawn", "Band"));
            centre_harbour_row(app, |row| {
                matches!(
                    row,
                    HarbourRow::RandomPlay {
                        kind: RandomKind::Albums
                    }
                )
            });
            harbour_enter(app, force);
        },
    },
    RowCase {
        name: "Harbour random genre",
        in_browsing_tab: false,
        press: |app, force| {
            app.harbour.random_genre = Some(make_genre("g1", "Ambient"));
            centre_harbour_row(app, |row| {
                matches!(
                    row,
                    HarbourRow::RandomPlay {
                        kind: RandomKind::Genres
                    }
                )
            });
            harbour_enter(app, force);
        },
    },
];

#[test]
fn enter_takes_one_route_for_every_row_kind() {
    let mut wrong = Vec::new();
    for case in CASES {
        for behavior in [
            EnterBehavior::PlayAll,
            EnterBehavior::PlaySingle,
            EnterBehavior::AppendAndPlay,
        ] {
            for split in [false, true] {
                if split && !case.in_browsing_tab {
                    continue;
                }
                for force in [false, true] {
                    let (mut app, chain) = app_for(behavior, split);
                    (case.press)(&mut app, force);
                    let got = observed(&app, chain, split);
                    let want = expected(behavior, split);
                    // Only an add leaves the queue the playlist's.
                    let kept = header_kept(&app);
                    if got != want || kept != split {
                        wrong.push(format!(
                            "{} ({behavior:?}, split view {split}, Ctrl {force}): \
                             {got:?}, expected {want:?}; header kept: {kept}",
                            case.name
                        ));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "wrong routes:\n{}", wrong.join("\n"));
}

/// Append & Play keeps the queue, so a queue it no longer matches loses its
/// Playing From header; an add from the split view keeps it.
#[test]
fn append_and_play_drops_the_playing_from_header() {
    let (mut app, _chain) = app_for(EnterBehavior::AppendAndPlay, false);
    app.active_playlist_info = Some(super::components::make_playlist_ctx());
    seed_albums(&mut app, vec![make_album("a1", "Album", "Band")]);
    expand_albums_with(&mut app, "a1", vec![make_song("t1", "Track", "Band")]);
    app.albums_page.common.slot_list.selected_offset = Some(1);

    albums_enter(&mut app, false);

    assert!(app.active_playlist_info.is_none());
}
