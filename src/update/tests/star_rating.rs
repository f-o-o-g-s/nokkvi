//! Tests for cross-view star and play-count propagation update handlers.

use crate::test_helpers::*;

// ============================================================================
// Optimistic Play-Count Increment (scrobbling.rs / star_rating.rs)
// ============================================================================

#[test]
fn play_count_increment_bumps_queue_song() {
    let mut app = test_app();
    let mut song = make_queue_song("s1", "Song 1", "Artist", "Album");
    song.play_count = Some(5);
    app.library.queue_songs = vec![song, make_queue_song("s2", "Song 2", "Artist", "Album")].into();

    let _ = app.handle_song_play_count_incremented("s1".to_string());
    assert_eq!(app.library.queue_songs[0].play_count, Some(6));
    assert_eq!(app.library.queue_songs[1].play_count, None); // sibling unaffected
}

#[test]
fn play_count_increment_starts_from_none() {
    let mut app = test_app();
    let mut song = make_queue_song("s1", "Song 1", "Artist", "Album");
    song.play_count = None;
    app.library.queue_songs = vec![song].into();

    let _ = app.handle_song_play_count_incremented("s1".to_string());
    assert_eq!(app.library.queue_songs[0].play_count, Some(1));
}

#[test]
fn play_count_increment_propagates_to_songs_list() {
    let mut app = test_app();
    let mut song = make_song("s1", "Shared Song", "Artist");
    song.play_count = Some(2);
    app.library.songs.set_from_vec(vec![song]);
    let mut queue_song = make_queue_song("s1", "Shared Song", "Artist", "Album");
    queue_song.play_count = Some(2);
    app.library.queue_songs = vec![queue_song].into();

    let _ = app.handle_song_play_count_incremented("s1".to_string());
    assert_eq!(app.library.songs[0].play_count, Some(3));
    assert_eq!(app.library.queue_songs[0].play_count, Some(3));
}

#[test]
fn play_count_increment_propagates_to_expansion_children() {
    let mut app = test_app();
    let mut album_track = make_song("s1", "Track", "Artist");
    album_track.play_count = Some(7);
    expand_albums_with(&mut app, "a1", vec![album_track]);

    let mut playlist_track = make_song("s1", "Track", "Artist");
    playlist_track.play_count = Some(7);
    expand_playlists_with(&mut app, "p1", vec![playlist_track]);

    let _ = app.handle_song_play_count_incremented("s1".to_string());
    assert_eq!(app.albums_page.expansion.children[0].play_count, Some(8));
    assert_eq!(app.playlists_page.expansion.children[0].play_count, Some(8));
}

#[test]
fn play_count_increment_propagates_to_similar_songs() {
    let mut app = test_app();
    let mut song: nokkvi_data::types::song::Song = make_song("s1", "Song A", "Artist").into();
    song.play_count = Some(2);
    app.similar_songs = Some(crate::state::SimilarSongsState {
        songs: vec![song].into(),
        source: crate::state::SimilarSource::SimilarTo("Song A".into()),
        loading: false,
    });

    let _ = app.handle_song_play_count_incremented("s1".to_string());
    assert_eq!(app.similar_songs.unwrap().songs[0].play_count, Some(3));
}

#[test]
fn play_count_increment_no_match_is_noop() {
    let mut app = test_app();
    let mut song = make_queue_song("s1", "Song 1", "Artist", "Album");
    song.play_count = Some(4);
    app.library.queue_songs = vec![song].into();

    let _ = app.handle_song_play_count_incremented("nonexistent".to_string());
    assert_eq!(app.library.queue_songs[0].play_count, Some(4));
}

// Cross-View Star Sync — Album-level expansion (star_rating.rs)
// ============================================================================

// ============================================================================
// Starred → Auto-5-Star Side Effect (star_rating.rs)
// ============================================================================

#[test]
fn unstarring_song_does_not_touch_rating() {
    let mut app = test_app();
    let mut song = make_song("s1", "Rated Song", "Artist");
    song.is_starred = true;
    song.rating = Some(3);
    app.library.songs.set_from_vec(vec![song]);
    let mut queue_song = make_queue_song("s1", "Rated Song", "Artist", "Album");
    queue_song.starred = true;
    queue_song.rating = Some(3);
    app.library.queue_songs = vec![queue_song].into();

    // Unstar should NOT change the existing rating
    let _ = app.handle_song_starred_status_updated("s1".to_string(), false);
    assert!(!app.library.songs[0].is_starred);
    assert_eq!(
        app.library.songs[0].rating,
        Some(3),
        "unstarring should not change rating"
    );
    assert_eq!(
        app.library.queue_songs[0].rating,
        Some(3),
        "unstarring should not change queue rating"
    );
}

/// A failed unstar must put the star back and nothing else. The revert used
/// to be the love message, whose `true` also rates five stars locally and on
/// the server, so a server hiccup during an unstar rewrote the song's rating.
#[test]
fn a_failed_unstar_restores_the_star_and_leaves_the_rating_alone() {
    use nokkvi_data::types::ItemKind;

    let mut app = test_app();
    app.screen = crate::Screen::Home;
    // The optimistic unstar has already landed: flag off, rating untouched.
    let mut song = make_song("s1", "Rated Song", "Artist");
    song.is_starred = false;
    song.rating = Some(3);
    app.library.songs.set_from_vec(vec![song]);
    let mut queue_song = make_queue_song("s1", "Rated Song", "Artist", "Album");
    queue_song.starred = false;
    queue_song.rating = Some(3);
    app.library.queue_songs = vec![queue_song].into();

    let (_, revert) = error_toast_then(crate::Nokkvi::star_result_message(
        Err(anyhow::anyhow!("boom")),
        "s1".into(),
        ItemKind::Song,
        false,
    ));
    let _ = app.update(revert);

    assert!(app.library.songs[0].is_starred, "the star is back");
    assert!(app.library.queue_songs[0].starred, "in the queue too");
    assert_eq!(
        app.library.songs[0].rating,
        Some(3),
        "the revert never rates"
    );
    assert_eq!(app.library.queue_songs[0].rating, Some(3));
}

/// A song rated three stars, in the Songs view and the queue.
fn app_with_a_three_star_song() -> crate::Nokkvi {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    let mut song = make_song("s1", "Song", "Artist");
    song.rating = Some(3);
    app.library.songs.set_from_vec(vec![song]);
    let mut queue_song = make_queue_song("s1", "Song", "Artist", "Album");
    queue_song.rating = Some(3);
    app.library.queue_songs = vec![queue_song].into();
    app
}

/// A love rates five stars once the server has taken the star, not before.
#[test]
fn a_love_rates_five_stars_once_the_server_takes_it() {
    use nokkvi_data::types::ItemKind;

    let mut app = app_with_a_three_star_song();

    let _ = app.update(crate::Nokkvi::starred_flag_message(
        "s1".into(),
        ItemKind::Song,
        true,
    ));
    assert!(app.library.songs[0].is_starred, "the heart fills at once");
    assert_eq!(
        app.library.songs[0].rating,
        Some(3),
        "the stars wait for the server"
    );

    let _ = app.update(crate::Nokkvi::star_result_message(
        Ok(()),
        "s1".into(),
        ItemKind::Song,
        true,
    ));
    assert_eq!(app.library.songs[0].rating, Some(5));
    assert_eq!(app.library.queue_songs[0].rating, Some(5));
}

/// A love the server refused leaves no stars behind: it used to rate five
/// stars beside the star write, and the revert put back only the flag.
#[test]
fn a_failed_love_leaves_the_rating_alone() {
    use nokkvi_data::types::ItemKind;

    let mut app = app_with_a_three_star_song();

    let _ = app.update(crate::Nokkvi::starred_flag_message(
        "s1".into(),
        ItemKind::Song,
        true,
    ));
    let (_, revert) = error_toast_then(crate::Nokkvi::star_result_message(
        Err(anyhow::anyhow!("boom")),
        "s1".into(),
        ItemKind::Song,
        true,
    ));
    let _ = app.update(revert);

    assert!(!app.library.songs[0].is_starred, "the flag is put back");
    assert_eq!(app.library.songs[0].rating, Some(3));
    assert_eq!(app.library.queue_songs[0].rating, Some(3));
}

// ============================================================================
// Star-message routing truth table
// ============================================================================

#[test]
fn starred_flag_message_routes_each_kind_to_its_flag_handler() {
    use nokkvi_data::types::ItemKind;

    use crate::app_message::{HotkeyMessage, Message};
    let msg = crate::Nokkvi::starred_flag_message("id1".to_string(), ItemKind::Album, true);
    assert!(
        matches!(
            msg,
            Message::Hotkey(HotkeyMessage::AlbumStarredStatusUpdated(ref id, true))
            if id == "id1"
        ),
        "got {msg:?}"
    );
    let msg = crate::Nokkvi::starred_flag_message("id2".to_string(), ItemKind::Artist, false);
    assert!(
        matches!(
            msg,
            Message::Hotkey(HotkeyMessage::ArtistStarredStatusUpdated(ref id, false))
            if id == "id2"
        ),
        "got {msg:?}"
    );
    let msg = crate::Nokkvi::starred_flag_message("s1".to_string(), ItemKind::Song, true);
    assert!(
        matches!(
            msg,
            Message::Hotkey(HotkeyMessage::SongStarredStatusUpdated(ref id, true))
            if id == "s1"
        ),
        "got {msg:?}"
    );
    let msg = crate::Nokkvi::starred_flag_message("pl1".to_string(), ItemKind::Playlist, true);
    assert!(
        matches!(
            msg,
            Message::Hotkey(HotkeyMessage::PlaylistStarredStatusUpdated(ref id, true))
            if id == "pl1"
        ),
        "got {msg:?}"
    );
}

/// Only a song's confirmed love takes the five-star path; every other
/// confirmed star replays its event, and a failure restores the flag.
#[test]
fn star_result_message_sends_only_a_songs_confirmed_love_to_the_rating() {
    use nokkvi_data::types::ItemKind;

    use crate::app_message::{HotkeyMessage, Message};
    let msg = crate::Nokkvi::star_result_message(Ok(()), "s1".into(), ItemKind::Song, true);
    assert!(
        matches!(msg, Message::Hotkey(HotkeyMessage::SongLoved(ref id)) if id == "s1"),
        "got {msg:?}"
    );
    for (kind, star) in [
        (ItemKind::Song, false),
        (ItemKind::Album, true),
        (ItemKind::Artist, true),
    ] {
        let msg = crate::Nokkvi::star_result_message(Ok(()), "x".into(), kind, star);
        assert!(
            matches!(msg, Message::LibraryChanged(_)),
            "{kind:?} {star}: got {msg:?}"
        );
    }
    let msg = crate::Nokkvi::star_result_message(
        Err(anyhow::anyhow!("Failed to star song: HTTP 500")),
        "s1".into(),
        ItemKind::Song,
        true,
    );
    let (text, msg) = error_toast_then(msg);
    assert_eq!(
        text, "Failed to star song: HTTP 500",
        "the API error names the action"
    );
    assert!(
        matches!(
            msg,
            Message::Hotkey(HotkeyMessage::SongStarredStatusUpdated(ref id, false))
            if id == "s1"
        ),
        "a failed love restores the flag only, got {msg:?}"
    );
    let msg = crate::Nokkvi::star_result_message(
        Err(nokkvi_data::types::error::NokkviError::Unauthorized.into()),
        "s1".into(),
        ItemKind::Song,
        true,
    );
    assert!(matches!(msg, Message::SessionExpired), "got {msg:?}");
}

#[test]
fn rating_revert_message_routes_album_to_album_handler() {
    use nokkvi_data::types::ItemKind;

    use crate::app_message::{HotkeyMessage, Message};
    let msg = crate::Nokkvi::rating_revert_message("a1".to_string(), ItemKind::Album, 4);
    assert!(
        matches!(
            msg,
            Message::Hotkey(HotkeyMessage::AlbumRatingUpdated(ref id, 4))
            if id == "a1"
        ),
        "Album kind must route to AlbumRatingUpdated"
    );
}

#[test]
fn rating_revert_message_routes_artist_to_artist_handler() {
    use nokkvi_data::types::ItemKind;

    use crate::app_message::{HotkeyMessage, Message};
    let msg = crate::Nokkvi::rating_revert_message("ar1".to_string(), ItemKind::Artist, 3);
    assert!(
        matches!(
            msg,
            Message::Hotkey(HotkeyMessage::ArtistRatingUpdated(ref id, 3))
            if id == "ar1"
        ),
        "Artist kind must route to ArtistRatingUpdated"
    );
}

#[test]
fn rating_revert_message_routes_song_to_song_handler() {
    use nokkvi_data::types::ItemKind;

    use crate::app_message::{HotkeyMessage, Message};
    let msg = crate::Nokkvi::rating_revert_message("s1".to_string(), ItemKind::Song, 5);
    assert!(
        matches!(
            msg,
            Message::Hotkey(HotkeyMessage::SongRatingUpdated(ref id, 5))
            if id == "s1"
        ),
        "Song kind must route to SongRatingUpdated"
    );
}

#[test]
fn rating_revert_message_routes_playlist_to_its_own_handler() {
    use nokkvi_data::types::ItemKind;

    use crate::app_message::{HotkeyMessage, Message};
    let msg = crate::Nokkvi::rating_revert_message("pl1".to_string(), ItemKind::Playlist, 2);
    assert!(
        matches!(
            msg,
            Message::Hotkey(HotkeyMessage::PlaylistRatingUpdated(ref id, 2))
            if id == "pl1"
        ),
        "got {msg:?}"
    );
}

// ============================================================================
// #30 — confirmed star / rating writes replay the event the server no longer
// echoes to nokkvi (its requests carry the client unique id)
// ============================================================================

fn library_change_of(
    msg: crate::app_message::Message,
) -> crate::services::navidrome_sse::LibraryChange {
    match msg {
        crate::app_message::Message::LibraryChanged(change) => change,
        other => panic!("expected LibraryChanged, got {other:?}"),
    }
}

#[test]
fn confirmed_star_refreshes_the_starred_kind() {
    use nokkvi_data::types::ItemKind;

    use crate::services::navidrome_sse::LibraryChange;

    let msg = crate::Nokkvi::star_result_message(Ok(()), "a1".into(), ItemKind::Album, true);
    assert_eq!(
        library_change_of(msg),
        LibraryChange {
            album_ids: vec!["a1".into()],
            ..Default::default()
        }
    );
    // A playlist's goes to its own handler, which reloads only under a
    // sort the star can reorder (`playlist_favourites.rs`).
    let msg = crate::Nokkvi::star_result_message(Ok(()), "p1".into(), ItemKind::Playlist, false);
    assert!(
        matches!(
            msg,
            crate::app_message::Message::Hotkey(
                crate::app_message::HotkeyMessage::PlaylistAnnotated(ref id)
            ) if id == "p1"
        ),
        "got {msg:?}"
    );
}

#[test]
fn confirmed_rating_refreshes_the_rated_kind() {
    use nokkvi_data::types::ItemKind;

    use crate::services::navidrome_sse::LibraryChange;

    let msg = crate::Nokkvi::rating_result_message(Ok(()), "ar1".into(), ItemKind::Artist, 2);
    assert_eq!(
        library_change_of(msg),
        LibraryChange {
            artist_ids: vec!["ar1".into()],
            ..Default::default()
        }
    );
    let msg = crate::Nokkvi::rating_result_message(Ok(()), "s1".into(), ItemKind::Song, 0);
    assert_eq!(
        library_change_of(msg),
        LibraryChange {
            song_ids: vec!["s1".into()],
            ..Default::default()
        }
    );
}

/// A failed write's message: the error toast, then the message it chains.
/// The optimistic toast ("★ Starred", "⭐ Rated") is already on screen, so a
/// refused write has to say so.
fn error_toast_then(msg: crate::app_message::Message) -> (String, crate::app_message::Message) {
    use crate::app_message::{Message, ToastMessage};
    match msg {
        Message::Toast(ToastMessage::PushThen(toast, next)) => {
            assert_eq!(
                toast.level,
                nokkvi_data::types::toast::ToastLevel::Error,
                "{}",
                toast.message
            );
            (toast.message, *next)
        }
        other => panic!("expected an error toast, got {other:?}"),
    }
}

/// A failed write still reverts, toasts the error, and refreshes nothing.
#[test]
fn failed_star_reverts_instead_of_refreshing() {
    use nokkvi_data::types::ItemKind;

    let msg = crate::Nokkvi::star_result_message(
        Err(anyhow::anyhow!("Failed to star album: HTTP 500")),
        "a1".into(),
        ItemKind::Album,
        true,
    );
    let (text, msg) = error_toast_then(msg);
    assert_eq!(text, "Failed to star album: HTTP 500");
    assert!(
        matches!(
            msg,
            crate::app_message::Message::Hotkey(
                crate::app_message::HotkeyMessage::AlbumStarredStatusUpdated(ref id, false)
            ) if id == "a1"
        ),
        "got {msg:?}"
    );
}

#[test]
fn failed_rating_reverts_and_toasts_the_error() {
    use nokkvi_data::types::ItemKind;

    use crate::app_message::{HotkeyMessage, Message};
    let msg = crate::Nokkvi::rating_result_message(
        Err(anyhow::anyhow!("Failed to set rating: HTTP 500")),
        "s1".into(),
        ItemKind::Song,
        3,
    );
    let (text, msg) = error_toast_then(msg);
    assert_eq!(text, "Failed to set rating: HTTP 500");
    assert!(
        matches!(
            msg,
            Message::Hotkey(HotkeyMessage::SongRatingUpdated(ref id, 3)) if id == "s1"
        ),
        "got {msg:?}"
    );
}

/// The failed love lands as an error toast in the app, and the chained
/// revert puts the flag back.
#[test]
fn a_failed_love_shows_an_error_toast_and_restores_the_star() {
    use nokkvi_data::types::{ItemKind, toast::ToastLevel};
    let mut app = test_app();
    app.library.queue_songs = vec![make_queue_song("s1", "Song 1", "Artist", "Album")].into();
    let _ = app.update(crate::Nokkvi::starred_flag_message(
        "s1".into(),
        ItemKind::Song,
        true,
    ));
    assert!(app.library.queue_songs[0].starred);

    let failed = crate::Nokkvi::star_result_message(
        Err(anyhow::anyhow!("Failed to star song: HTTP 500")),
        "s1".into(),
        ItemKind::Song,
        true,
    );
    let (_, revert) = error_toast_then(failed);
    let failed = crate::Nokkvi::star_result_message(
        Err(anyhow::anyhow!("Failed to star song: HTTP 500")),
        "s1".into(),
        ItemKind::Song,
        true,
    );
    let _ = app.update(failed);
    assert!(
        app.toast
            .toasts
            .iter()
            .any(|t| t.level == ToastLevel::Error && t.message == "Failed to star song: HTTP 500"),
        "toasts: {:?}",
        app.toast
            .toasts
            .iter()
            .map(|t| &t.message)
            .collect::<Vec<_>>()
    );
    let _ = app.update(revert);
    assert!(!app.library.queue_songs[0].starred);
}

/// A list is laid out again when its rows may have changed, so a star, a rating
/// or a play touches only the lists that hold the song.
#[test]
fn a_star_leaves_the_lists_without_the_song_alone() {
    let mut app = similar_focused_over_a_queue();
    let song = make_song("s1", "Song 1", "Artist");
    expand_albums_with(&mut app, "a1", vec![song.clone()]);
    expand_playlists_with(&mut app, "p1", vec![song]);
    let revisions = |app: &crate::Nokkvi| {
        let without = [
            app.library.queue_songs.revision(),
            app.similar_songs.as_ref().unwrap().songs.revision(),
        ];
        let with = [
            app.albums_page.expansion.children.revision(),
            app.playlists_page.expansion.children.revision(),
        ];
        (without, with)
    };
    let changes: [fn(&mut crate::Nokkvi); 3] = [
        |app| {
            let _ = app.handle_song_starred_status_updated("s1".into(), true);
        },
        |app| {
            let _ = app.handle_song_rating_updated("s1".into(), 4);
        },
        |app| {
            let _ = app.handle_song_play_count_incremented("s1".into());
        },
    ];
    for change in changes {
        let before = revisions(&app);
        change(&mut app);
        let after = revisions(&app);
        assert_eq!(after.0, before.0);
        assert!(after.1.iter().zip(before.1).all(|(now, was)| *now != was));
    }
    let song = &app.albums_page.expansion.children[0];
    assert!(song.is_starred && song.rating == Some(4));
}

/// The row flips at once; the server must be told the same, or the next
/// reload turns it back.
#[test]
fn a_click_on_a_queue_rows_heart_and_stars_reaches_the_server() {
    use crate::{app_message::Message, views::QueueMessage};
    let mut session = crate::test_session::Session::start();
    session.queue(3, 0);
    let mut rows = Vec::clone(&session.app.library.queue_songs);
    rows[0].starred = true;
    session.app.library.queue_songs = rows.into();

    session.send(Message::Queue(QueueMessage::ClickToggleStar(1)));
    session.send(Message::Queue(QueueMessage::ClickToggleStar(0)));
    session.send(Message::Queue(QueueMessage::ClickSetRating(2, 4)));

    let ids = |call: &str| -> Vec<_> {
        let requests = session.asked(call);
        requests.iter().filter_map(|r| r.param("id")).collect()
    };
    assert_eq!(ids("star"), ["s1"], "a song without a heart gets one");
    assert_eq!(ids("unstar"), ["s0"], "a loved one loses it");
    assert_eq!(ids("setRating"), ["s2"]);
    let stars = session.asked("setRating")[0].param("rating");
    assert_eq!(stars.as_deref(), Some("4"));
}

#[test]
fn a_click_on_the_heart_of_an_open_albums_song_reaches_the_server() {
    use crate::{app_message::Message, views::AlbumsMessage};
    for (loved, call) in [(false, "star"), (true, "unstar")] {
        let mut session = crate::test_session::Session::start();
        seed_albums(&mut session.app, vec![make_album("a0", "Album", "Artist")]);
        let mut song = make_song("s7", "Song", "Artist");
        song.is_starred = loved;
        let open = &mut session.app.albums_page.expansion;
        open.expanded_id = Some("a0".to_owned());
        open.children = vec![song].into();

        session.send(Message::Albums(AlbumsMessage::ClickToggleStar(1)));

        let asked = session.asked(call);
        assert_eq!(asked.len(), 1, "{call}");
        assert_eq!(asked[0].param("id").as_deref(), Some("s7"), "{call}");
    }
}

/// A love writes the star, then five stars. What listens for changes hears of
/// the song once, after both: told of the star alone, the History read the old
/// rating back over the new one.
#[test]
fn a_loved_song_is_told_of_once_its_rating_is_written() {
    use crate::app_message::{HotkeyMessage, Message};
    for written in [true, false] {
        let mut session = crate::test_session::Session::answering(move |request| {
            let ok = r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#;
            let body = if written { ok } else { "no" };
            request.path.ends_with("setRating").then(|| body.to_owned())
        });
        let sent = session.send(Message::Hotkey(HotkeyMessage::SongLoved("s1".into())));
        let told: Vec<_> = (sent.iter())
            .filter_map(|message| match message {
                Message::LibraryChanged(change) => Some(change.song_ids.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(told, [["s1".to_owned()]], "written: {written}");
    }
}
