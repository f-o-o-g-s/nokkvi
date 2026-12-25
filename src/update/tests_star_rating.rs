//! Tests for cross-view star/rating propagation
//!
//! Verifies that `handle_song_starred_status_updated()` and
//! `handle_song_rating_updated()` correctly propagate state changes
//! across all 6 parallel data lists. Historically this gap caused
//! 10 fix commits where starring/rating only updated some views.

use crate::test_helpers::*;

// ══════════════════════════════════════════════════════════════════════
//  Song Star Propagation
// ══════════════════════════════════════════════════════════════════════

#[test]
fn star_propagates_to_queue_songs() {
    let mut app = test_app();
    app.library.queue_songs = vec![
        make_queue_song("s1", "Song A", "Artist", "Album"),
        make_queue_song("s2", "Song B", "Artist", "Album"),
    ]
    .into();

    let _ = app.handle_song_starred_status_updated("s1".to_string(), true);
    assert!(app.library.queue_songs[0].starred);
    assert!(!app.library.queue_songs[1].starred);
}

#[test]
fn star_propagates_to_songs_list() {
    let mut app = test_app();
    app.library
        .songs
        .set_from_vec(vec![make_song("s1", "Song A", "Artist")]);

    let _ = app.handle_song_starred_status_updated("s1".to_string(), true);
    assert!(app.library.songs[0].is_starred);
}

#[test]
fn star_propagates_to_similar_songs() {
    let mut app = test_app();
    let song = make_song("s1", "Song A", "Artist").into();
    app.similar_songs = Some(crate::state::SimilarSongsState {
        songs: vec![song].into(),
        source: crate::state::SimilarSource::SimilarTo("Song A".into()),
        loading: false,
    });

    let _ = app.handle_song_starred_status_updated("s1".to_string(), true);
    assert!(app.similar_songs.unwrap().songs[0].starred);
}

#[test]
fn star_propagates_to_album_expansion_children() {
    let mut app = test_app();
    // Simulate expanded album with track children
    let mut track = make_song("s1", "Track 1", "Artist");
    track.is_starred = false;
    app.albums_page.expansion.children = vec![track].into();
    app.albums_page.expansion.expanded_id = Some("album-1".to_string());

    let _ = app.handle_song_starred_status_updated("s1".to_string(), true);
    assert!(
        app.albums_page.expansion.children[0].is_starred,
        "star must propagate to album expansion children"
    );
}

#[test]
fn star_propagates_to_playlist_expansion_children() {
    let mut app = test_app();
    let mut track = make_song("s1", "Track 1", "Artist");
    track.is_starred = false;
    app.playlists_page.expansion.children = vec![track].into();
    app.playlists_page.expansion.expanded_id = Some("pl-1".to_string());

    let _ = app.handle_song_starred_status_updated("s1".to_string(), true);
    assert!(
        app.playlists_page.expansion.children[0].is_starred,
        "star must propagate to playlist expansion children"
    );
}

#[test]
fn star_song_not_in_any_list_is_noop() {
    let mut app = test_app();
    app.library.queue_songs = vec![make_queue_song("s1", "Song A", "Artist", "Album")].into();
    app.library
        .songs
        .set_from_vec(vec![make_song("s1", "Song A", "Artist")]);

    // Star a non-existent song — should not panic or modify anything
    let _ = app.handle_song_starred_status_updated("nonexistent".to_string(), true);
    assert!(!app.library.queue_songs[0].starred);
    assert!(!app.library.songs[0].is_starred);
}

// ══════════════════════════════════════════════════════════════════════
//  Song Rating Propagation
// ══════════════════════════════════════════════════════════════════════

#[test]
fn rating_propagates_to_all_song_views() {
    let mut app = test_app();
    app.library.queue_songs = vec![make_queue_song("s1", "Song A", "Artist", "Album")].into();
    app.library
        .songs
        .set_from_vec(vec![make_song("s1", "Song A", "Artist")]);

    // Set up expansion children
    app.albums_page.expansion.children = vec![make_song("s1", "Song A", "Artist")].into();
    app.playlists_page.expansion.children = vec![make_song("s1", "Song A", "Artist")].into();

    let _ = app.handle_song_rating_updated("s1".to_string(), 4);

    assert_eq!(app.library.queue_songs[0].rating, Some(4), "queue");
    assert_eq!(app.library.songs[0].rating, Some(4), "songs");
    assert_eq!(
        app.albums_page.expansion.children[0].rating,
        Some(4),
        "album expansion"
    );
    assert_eq!(
        app.playlists_page.expansion.children[0].rating,
        Some(4),
        "playlist expansion"
    );
}

#[test]
fn rating_propagates_to_similar_songs() {
    let mut app = test_app();
    let song = make_song("s1", "Song A", "Artist").into();
    app.similar_songs = Some(crate::state::SimilarSongsState {
        songs: vec![song].into(),
        source: crate::state::SimilarSource::SimilarTo("Song A".into()),
        loading: false,
    });

    let _ = app.handle_song_rating_updated("s1".to_string(), 4);

    assert_eq!(app.similar_songs.unwrap().songs[0].rating, Some(4));
}

#[test]
fn rating_zero_stored_as_none() {
    let mut app = test_app();
    let mut song = make_song("s1", "Song A", "Artist");
    song.rating = Some(3);
    app.library.songs.set_from_vec(vec![song]);

    let _ = app.handle_song_rating_updated("s1".to_string(), 0);
    assert_eq!(
        app.library.songs[0].rating, None,
        "rating=0 should be stored as None"
    );
}

// ══════════════════════════════════════════════════════════════════════
//  Album Star/Rating Propagation
// ══════════════════════════════════════════════════════════════════════

#[test]
fn album_star_propagates_to_albums_list() {
    let mut app = test_app();
    app.library
        .albums
        .set_from_vec(vec![make_album("a1", "My Album", "Artist")]);

    let _ = app.handle_album_starred_status_updated("a1".to_string(), true);
    assert!(app.library.albums[0].is_starred);
}

#[test]
fn album_star_propagates_to_artist_expansion() {
    let mut app = test_app();
    app.artists_page.expansion.children =
        vec![make_album("a1", "My Album", "Artist").into()].into();
    app.artists_page.expansion.expanded_id = Some("artist-1".to_string());

    let _ = app.handle_album_starred_status_updated("a1".to_string(), true);
    assert!(
        app.artists_page
            .expanded_albums()
            .next()
            .unwrap()
            .is_starred,
        "album star must propagate to artist expansion"
    );
}

#[test]
fn album_star_propagates_to_genre_expansion() {
    let mut app = test_app();
    app.genres_page.expansion.children = vec![make_album("a1", "My Album", "Artist")].into();
    app.genres_page.expansion.expanded_id = Some("genre-1".to_string());

    let _ = app.handle_album_starred_status_updated("a1".to_string(), true);
    assert!(
        app.genres_page.expansion.children[0].is_starred,
        "album star must propagate to genre expansion"
    );
}

#[test]
fn album_rating_propagates_to_all_views() {
    let mut app = test_app();
    app.library
        .albums
        .set_from_vec(vec![make_album("a1", "My Album", "Artist")]);
    app.artists_page.expansion.children =
        vec![make_album("a1", "My Album", "Artist").into()].into();
    app.genres_page.expansion.children = vec![make_album("a1", "My Album", "Artist")].into();

    let _ = app.handle_album_rating_updated("a1".to_string(), 5);

    assert_eq!(app.library.albums[0].rating, Some(5), "albums list");
    assert_eq!(
        app.artists_page.expanded_albums().next().unwrap().rating,
        Some(5),
        "artist expansion"
    );
    assert_eq!(
        app.genres_page.expansion.children[0].rating,
        Some(5),
        "genre expansion"
    );
}

// ══════════════════════════════════════════════════════════════════════
//  Artist Star/Rating Propagation
// ══════════════════════════════════════════════════════════════════════

#[test]
fn artist_star_propagates_to_artists_list() {
    let mut app = test_app();
    app.library
        .artists
        .set_from_vec(vec![make_artist("ar1", "My Artist")]);

    let _ = app.handle_artist_starred_status_updated("ar1".to_string(), true);
    assert!(app.library.artists[0].is_starred);
}

#[test]
fn artist_rating_propagates_to_artists_list() {
    let mut app = test_app();
    app.library
        .artists
        .set_from_vec(vec![make_artist("ar1", "My Artist")]);

    let _ = app.handle_artist_rating_updated("ar1".to_string(), 3);
    assert_eq!(app.library.artists[0].rating, Some(3));
}

// ══════════════════════════════════════════════════════════════════════
//  Artists Background Reload: viewport/selection preservation
// ══════════════════════════════════════════════════════════════════════

/// A background reload fetches every row down to the viewport, so a missing
/// anchor means the artist is gone: the viewport keeps its offset, clamped
/// into the new list, rather than jumping to the top (Random-sort lists, where
/// the anchor was usually missing from a fresh random page, are no longer
/// reloaded in the background at all).
#[test]
fn background_artists_reload_anchor_not_found_keeps_offset_in_bounds() {
    let mut app = test_app();

    // Initial list: 5 artists, centered on "ar3" (viewport_offset = 2)
    app.library.artists.set_from_vec(vec![
        make_artist("ar1", "Alpha"),
        make_artist("ar2", "Beta"),
        make_artist("ar3", "Gamma"),
        make_artist("ar4", "Delta"),
        make_artist("ar5", "Epsilon"),
    ]);
    app.artists_page.common.slot_list.viewport_offset = 2;

    // Background reload returns rows that do NOT contain "ar3"
    let new_page = vec![
        make_artist("ar6", "Zeta"),
        make_artist("ar7", "Eta"),
        make_artist("ar8", "Theta"),
    ];
    let _ = app.handle_artists_loaded(Ok(new_page.clone()), 8, true, Some("ar3".to_string()), None);
    assert_eq!(
        app.artists_page.common.slot_list.viewport_offset, 2,
        "a missing anchor keeps the viewport where it was"
    );

    // Past the end of the new list, the offset is clamped into it.
    app.artists_page.common.slot_list.viewport_offset = 4;
    let _ = app.handle_artists_loaded(Ok(new_page), 3, true, Some("ar3".to_string()), None);
    assert_eq!(app.artists_page.common.slot_list.viewport_offset, 2);
}

#[test]
fn background_artists_reload_keeps_the_highlight_on_its_artist() {
    let mut app = test_app();

    app.library.artists.set_from_vec(vec![
        make_artist("ar1", "Alpha"),
        make_artist("ar2", "Beta"),
        make_artist("ar3", "Gamma"),
    ]);
    app.artists_page.common.slot_list.viewport_offset = 1;
    app.artists_page.common.slot_list.selected_offset = Some(1); // user had clicked "ar2"

    // Background reload: ar2 is now at a different index in the new order
    let new_page = vec![
        make_artist("ar3", "Gamma"),
        make_artist("ar1", "Alpha"),
        make_artist("ar2", "Beta"),
    ];
    let _ = app.handle_artists_loaded(Ok(new_page), 3, true, Some("ar2".to_string()), None);

    // The highlight follows its row to the new index: the old index now
    // names another artist, and dropping the highlight instead moved the
    // panel off a row the user had just jumped to.
    let highlighted = app.artists_page.common.slot_list.selected_offset;
    assert_eq!(highlighted, Some(2));
    assert_eq!(
        highlighted
            .and_then(|i| app.library.artists.get(i))
            .map(|x| x.id.as_str()),
        Some("ar2")
    );
}

#[test]
fn artist_rating_update_does_not_move_viewport() {
    let mut app = test_app();

    app.library.artists.set_from_vec(vec![
        make_artist("ar1", "Alpha"),
        make_artist("ar2", "Beta"),
        make_artist("ar3", "Gamma"),
    ]);
    app.artists_page.common.slot_list.viewport_offset = 1; // centered on "ar2"

    let _ = app.handle_artist_rating_updated("ar2".to_string(), 4);

    assert_eq!(
        app.artists_page.common.slot_list.viewport_offset, 1,
        "in-place rating patch must not move the viewport"
    );
    assert_eq!(
        app.library.artists[1].id, "ar2",
        "rating update must not reorder the list"
    );
    assert_eq!(
        app.library.artists[1].rating,
        Some(4),
        "rating must be applied in-place"
    );
}

// ══════════════════════════════════════════════════════════════════════
//  Songs Background Reload: viewport/selection preservation
// ══════════════════════════════════════════════════════════════════════

/// Same as `background_artists_reload_anchor_not_found_keeps_offset_in_bounds`.
#[test]
fn background_songs_reload_anchor_not_found_keeps_offset_in_bounds() {
    let mut app = test_app();

    app.library.songs.set_from_vec(vec![
        make_song("s1", "Alpha", "Artist"),
        make_song("s2", "Beta", "Artist"),
        make_song("s3", "Gamma", "Artist"),
        make_song("s4", "Delta", "Artist"),
        make_song("s5", "Epsilon", "Artist"),
    ]);
    app.songs_page.common.slot_list.viewport_offset = 2;

    // Background reload returns rows that do NOT contain "s3"
    let new_page = vec![
        make_song("s6", "Zeta", "Artist"),
        make_song("s7", "Eta", "Artist"),
        make_song("s8", "Theta", "Artist"),
    ];
    let _ = app.handle_songs_loaded(Ok(new_page.clone()), 8, true, Some("s3".to_string()), None);
    assert_eq!(
        app.songs_page.common.slot_list.viewport_offset, 2,
        "a missing anchor keeps the viewport where it was"
    );

    app.songs_page.common.slot_list.viewport_offset = 4;
    let _ = app.handle_songs_loaded(Ok(new_page), 3, true, Some("s3".to_string()), None);
    assert_eq!(app.songs_page.common.slot_list.viewport_offset, 2);
}

#[test]
fn background_songs_reload_keeps_the_highlight_on_its_song() {
    let mut app = test_app();

    app.library.songs.set_from_vec(vec![
        make_song("s1", "Alpha", "Artist"),
        make_song("s2", "Beta", "Artist"),
        make_song("s3", "Gamma", "Artist"),
    ]);
    app.songs_page.common.slot_list.viewport_offset = 1;
    app.songs_page.common.slot_list.selected_offset = Some(1); // user had clicked "s2"

    // Background reload: s2 is now at a different index in the new order
    let new_page = vec![
        make_song("s3", "Gamma", "Artist"),
        make_song("s1", "Alpha", "Artist"),
        make_song("s2", "Beta", "Artist"),
    ];
    let _ = app.handle_songs_loaded(Ok(new_page), 3, true, Some("s2".to_string()), None);

    // The highlight follows its row to the new index: the old index now
    // names another song, and dropping the highlight instead moved the
    // panel off a row the user had just jumped to.
    let highlighted = app.songs_page.common.slot_list.selected_offset;
    assert_eq!(highlighted, Some(2));
    assert_eq!(
        highlighted
            .and_then(|i| app.library.songs.get(i))
            .map(|x| x.id.as_str()),
        Some("s2")
    );
}

#[test]
fn song_rating_update_does_not_move_songs_viewport() {
    let mut app = test_app();

    app.library.songs.set_from_vec(vec![
        make_song("s1", "Alpha", "Artist"),
        make_song("s2", "Beta", "Artist"),
        make_song("s3", "Gamma", "Artist"),
    ]);
    app.songs_page.common.slot_list.viewport_offset = 1; // centered on "s2"

    let _ = app.handle_song_rating_updated("s2".to_string(), 4);

    assert_eq!(
        app.songs_page.common.slot_list.viewport_offset, 1,
        "in-place rating patch must not move the viewport"
    );
    assert_eq!(
        app.library.songs[1].id, "s2",
        "rating update must not reorder the list"
    );
    assert_eq!(
        app.library.songs[1].rating,
        Some(4),
        "rating must be applied in-place"
    );
}

// ══════════════════════════════════════════════════════════════════════
//  Albums Background Reload: viewport/selection preservation
// ══════════════════════════════════════════════════════════════════════

#[test]
fn background_albums_reload_keeps_the_highlight_on_its_album() {
    let mut app = test_app();

    app.library.albums.set_from_vec(vec![
        make_album("a1", "Alpha", "Artist"),
        make_album("a2", "Beta", "Artist"),
        make_album("a3", "Gamma", "Artist"),
    ]);
    app.albums_page.common.slot_list.viewport_offset = 1;
    app.albums_page.common.slot_list.selected_offset = Some(1); // user had clicked "a2"

    // Background reload: a2 is now at a different index in the new order
    let new_page = vec![
        make_album("a3", "Gamma", "Artist"),
        make_album("a1", "Alpha", "Artist"),
        make_album("a2", "Beta", "Artist"),
    ];
    let _ = app.handle_albums_loaded(Ok(new_page), 3, true, Some("a2".to_string()), None);

    // The highlight follows its row to the new index: the old index now
    // names another album, and dropping the highlight instead moved the
    // panel off a row the user had just jumped to.
    let highlighted = app.albums_page.common.slot_list.selected_offset;
    assert_eq!(highlighted, Some(2));
    assert_eq!(
        highlighted
            .and_then(|i| app.library.albums.get(i))
            .map(|x| x.id.as_str()),
        Some("a2")
    );
}

#[test]
fn album_rating_update_does_not_move_albums_viewport() {
    let mut app = test_app();

    app.library.albums.set_from_vec(vec![
        make_album("a1", "Alpha", "Artist"),
        make_album("a2", "Beta", "Artist"),
        make_album("a3", "Gamma", "Artist"),
    ]);
    app.albums_page.common.slot_list.viewport_offset = 1; // centered on "a2"

    let _ = app.handle_album_rating_updated("a2".to_string(), 4);

    assert_eq!(
        app.albums_page.common.slot_list.viewport_offset, 1,
        "in-place rating patch must not move the viewport"
    );
    assert_eq!(
        app.library.albums[1].id, "a2",
        "rating update must not reorder the list"
    );
    assert_eq!(
        app.library.albums[1].rating,
        Some(4),
        "rating must be applied in-place"
    );
}
