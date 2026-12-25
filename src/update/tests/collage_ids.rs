//! The Genres and Playlists views' collage album ids: the bulk prefetch asks
//! for the rows nearest the centre first, a few at a time, and keeps what
//! lands, so a reload (a search keystroke, a sort, a server event) takes the
//! ids back from the cache instead of asking for every row again.

use nokkvi_data::types::collage_artwork::CollageArtworkItem;

use crate::{
    app_message::{ArtworkMessage, CollageIds, CollageTarget, Message},
    test_helpers::{make_genre, make_playlist, test_app},
    update::collage::plan_collage_ids,
};

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|id| (*id).to_owned()).collect()
}

fn landed(row: &impl CollageArtworkItem, album_ids: &[&str]) -> CollageIds {
    CollageIds {
        id: row.id().to_owned(),
        version: row.collage_version(),
        album_ids: ids(album_ids),
    }
}

fn prefetch(app: &mut crate::Nokkvi, target: CollageTarget) {
    let _ = app.update(Message::Artwork(ArtworkMessage::StartCollagePrefetch(
        target,
    )));
}

/// Ids that landed are kept: the rows a reload brings back have none, and
/// the next prefetch puts them back without asking the server.
#[test]
fn a_reload_takes_genre_collage_ids_from_the_cache() {
    let mut app = test_app();
    let rows = || vec![make_genre("g1", "Rock"), make_genre("g2", "Jazz")];
    app.library.genres.set_first_page(rows(), 2);
    let landing = vec![landed(&app.library.genres[0], &["a1", "a2"])];
    let _ = app.update(Message::Artwork(ArtworkMessage::CollageAlbumIdsLoaded(
        CollageTarget::Genre,
        landing,
    )));

    app.library.genres.set_first_page(rows(), 2);
    prefetch(&mut app, CollageTarget::Genre);

    assert_eq!(app.library.genres[0].artwork_album_ids, ids(&["a1", "a2"]));
    assert!(app.library.genres[1].artwork_album_ids.is_empty());
}

/// The same for a playlist.
#[test]
fn a_reload_takes_playlist_collage_ids_from_the_cache() {
    let mut app = test_app();
    let rows = || vec![make_playlist("p1", "Mix")];
    app.library.playlists.set_first_page(rows(), 1);
    let landing = vec![landed(&app.library.playlists[0], &["a9"])];
    let _ = app.update(Message::Artwork(ArtworkMessage::CollageAlbumIdsLoaded(
        CollageTarget::Playlist,
        landing,
    )));

    app.library.playlists.set_first_page(rows(), 1);
    prefetch(&mut app, CollageTarget::Playlist);

    assert_eq!(app.library.playlists[0].artwork_album_ids, ids(&["a9"]));
}

/// A row whose version changed (a genre gained an album, a playlist was
/// edited) asks again instead of taking the old ids.
#[test]
fn a_changed_row_does_not_take_the_old_ids() {
    let mut app = test_app();
    app.library
        .genres
        .set_first_page(vec![make_genre("g1", "Rock")], 1);
    let landing = vec![landed(&app.library.genres[0], &["a1"])];
    let _ = app.update(Message::Artwork(ArtworkMessage::CollageAlbumIdsLoaded(
        CollageTarget::Genre,
        landing,
    )));

    let mut grown = make_genre("g1", "Rock");
    grown.album_count += 1;
    app.library.genres.set_first_page(vec![grown], 1);
    prefetch(&mut app, CollageTarget::Genre);

    assert!(app.library.genres[0].artwork_album_ids.is_empty());
}

/// A landing clears the item's in-flight mark and fills its row; an empty
/// answer (a failed request) is not kept, so the next prefetch asks again.
#[test]
fn a_landing_clears_its_mark_and_keeps_only_real_answers() {
    let mut app = test_app();
    app.library
        .genres
        .set_first_page(vec![make_genre("g1", "Rock"), make_genre("g2", "Jazz")], 2);
    app.artwork.genre.ids_pending.insert("g1".to_owned());
    app.artwork.genre.ids_pending.insert("g2".to_owned());
    let landing = vec![
        landed(&app.library.genres[0], &["a1"]),
        landed(&app.library.genres[1], &[]),
    ];

    let _ = app.update(Message::Artwork(ArtworkMessage::CollageAlbumIdsLoaded(
        CollageTarget::Genre,
        landing,
    )));

    assert!(app.artwork.genre.ids_pending.is_empty());
    assert_eq!(app.library.genres[0].artwork_album_ids, ids(&["a1"]));
    assert!(app.artwork.genre.album_ids.contains_key("g1"));
    assert!(!app.artwork.genre.album_ids.contains_key("g2"));
}

/// A row reads its album ids twice at a cold start: for its one tile and for
/// the prefetch. Where the prefetch came back with none, the tile's own are
/// kept, or the row stays on that one tile.
#[test]
fn the_ids_a_tile_was_loaded_with_reach_its_row() {
    let mut app = test_app();
    let rows = vec![make_playlist("p1", "Mix"), make_playlist("p2", "Other")];
    app.library.playlists.set_first_page(rows, 2);
    let landing = vec![
        landed(&app.library.playlists[0], &[]),
        landed(&app.library.playlists[1], &["b1", "b2"]),
    ];
    let _ = app.update(Message::Artwork(ArtworkMessage::CollageAlbumIdsLoaded(
        CollageTarget::Playlist,
        landing,
    )));

    for id in ["p1", "p2"] {
        let _ = app.update(Message::Artwork(ArtworkMessage::CollageMiniLoaded(
            CollageTarget::Playlist,
            id.to_owned(),
            None,
            ids(&["a1", "a2"]),
        )));
    }

    assert_eq!(
        app.library.playlists[0].artwork_album_ids,
        ids(&["a1", "a2"])
    );
    // A row that has its ids keeps them.
    assert_eq!(
        app.library.playlists[1].artwork_album_ids,
        ids(&["b1", "b2"])
    );
}

/// A cover that failed, landing with the ids its row has, changes no row. A
/// list takes a changed row for new rows on show and asks for their covers:
/// it asked for a broken one again and again.
#[test]
fn a_failed_cover_changes_no_row() {
    let mut app = test_app();
    app.library
        .genres
        .set_first_page(vec![make_genre("g1", "Rock")], 1);
    let land = |app: &mut crate::Nokkvi| {
        let _ = app.update(Message::Artwork(ArtworkMessage::CollageLoaded(
            CollageTarget::Genre,
            "g1".to_owned(),
            None,
            Vec::new(),
            ids(&["a1", "a2"]),
        )));
        app.library.genres.generation()
    };
    let first = land(&mut app);
    assert_eq!(app.library.genres[0].artwork_album_ids, ids(&["a1", "a2"]));
    assert_eq!(land(&mut app), first);
}

/// The plan asks for the rows nearest the centre first (the ones on
/// screen), skips rows that have ids or are already asked for, and takes
/// cached ids for the rows they still fit.
#[test]
fn the_plan_asks_nearest_the_centre_first() {
    let mut app = test_app();
    let mut rows: Vec<_> = (0..7)
        .map(|i| make_genre(&format!("g{i}"), &format!("Genre {i}")))
        .collect();
    rows[5].artwork_album_ids = ids(&["have"]);
    let cache = &mut app.artwork.genre;
    cache.ids_pending.insert("g2".to_owned());
    cache.album_ids.insert(
        "g4".to_owned(),
        (rows[4].collage_version(), ids(&["cached"])),
    );

    let plan = plan_collage_ids(&rows, cache, 3);

    assert_eq!(plan.fill, vec![("g4".to_owned(), ids(&["cached"]))]);
    let asked: Vec<&str> = plan.fetch.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(asked, ["g3", "g1", "g6", "g0"]);
    assert_eq!(plan.fetch[0].1, rows[3].collage_version());
}

/// An answer asked for before the row changed (a playlist edited while its
/// ids were on the way) is kept under the version it was asked for and not
/// put on the changed row, which the next plan asks about again.
#[test]
fn an_answer_for_an_older_row_stays_off_the_changed_row() {
    let mut app = test_app();
    app.library
        .playlists
        .set_first_page(vec![make_playlist("p1", "Mix")], 1);
    let asked = landed(&app.library.playlists[0], &["old"]);
    app.artwork.playlist.ids_pending.insert("p1".to_owned());
    let mut edited = make_playlist("p1", "Mix");
    edited.song_count += 3;
    app.library.playlists.set_first_page(vec![edited], 1);

    let _ = app.update(Message::Artwork(ArtworkMessage::CollageAlbumIdsLoaded(
        CollageTarget::Playlist,
        vec![asked],
    )));

    assert!(app.library.playlists[0].artwork_album_ids.is_empty());
    assert!(app.artwork.playlist.ids_pending.is_empty());
    let plan = plan_collage_ids(&app.library.playlists, &app.artwork.playlist, 0);
    let asked_again: Vec<&str> = plan.fetch.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(asked_again, ["p1"]);
}
