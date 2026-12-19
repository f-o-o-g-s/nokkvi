//! The Now Playing card's stars: the song they are for
//! (`Nokkvi::cover_card_song`) and a press on one
//! (`Nokkvi::handle_rate_from_card`, `card_rating_change`).

use crate::{
    state::{ActivePlayback, RadioPlaybackState},
    test_helpers::*,
    update::components::CardRatingChange,
    widgets::cover_card::CardSong,
};

/// A queue of "a" (two stars), "b" and "a" again (four stars: the copies
/// differ here only so a test can tell which row was read), playing the
/// row `playing` names.
fn app_playing(playing: usize) -> crate::Nokkvi {
    let mut app = test_app();
    let mut rows = vec![
        make_queue_song("a", "Alpha", "Artist", "Album"),
        make_queue_song("b", "Beta", "Artist", "Album"),
        make_queue_song("a", "Alpha", "Artist", "Album"),
    ];
    rows[0].rating = Some(2);
    rows[2].rating = Some(4);
    rows[2].starred = true;
    app.queue_current.entry_id = Some(rows[playing].entry_id);
    app.scrobble.tracked_song_id = Some(rows[playing].id.clone());
    app.playback.title = rows[playing].title.clone();
    app.library.queue_songs = rows;
    app
}

fn toasts(app: &crate::Nokkvi) -> Vec<String> {
    app.toast
        .toasts
        .iter()
        .map(|toast| toast.message.clone())
        .collect()
}

#[test]
fn the_card_reads_the_playing_row() {
    let app = app_playing(2);
    assert_eq!(
        app.cover_card_song(),
        Some(CardSong {
            id: "a".into(),
            starred: true,
            rating: Some(4),
        }),
        "the second copy plays"
    );
    let app = app_playing(1);
    assert_eq!(
        app.cover_card_song().map(|song| song.rating),
        Some(Some(0)),
        "an unrated song has no stars"
    );
}

#[test]
fn a_song_whose_row_is_not_loaded_has_no_rating_yet() {
    let mut app = app_playing(0);
    app.library.queue_songs.clear();
    assert_eq!(
        app.cover_card_song(),
        Some(CardSong {
            id: "a".into(),
            starred: false,
            rating: None,
        })
    );
}

#[test]
fn a_station_or_nothing_has_no_card_song() {
    assert_eq!(test_app().cover_card_song(), None, "nothing queued");
    let mut app = app_playing(0);
    app.active_playback = ActivePlayback::Radio(RadioPlaybackState {
        station: nokkvi_data::types::radio_station::RadioStation {
            id: "r1".into(),
            name: "KEXP".into(),
            stream_url: "http://example.invalid/kexp".into(),
            home_page_url: None,
            cover_art: None,
        },
        icy_artist: None,
        icy_title: None,
        icy_url: None,
    });
    assert_eq!(
        app.cover_card_song(),
        None,
        "a station, a queue song behind it"
    );
}

#[test]
fn a_star_rates_the_playing_song_by_the_lists_rule() {
    let app = app_playing(2);
    assert_eq!(
        app.card_rating_change("a", 5),
        Some(CardRatingChange {
            current: 4,
            new: 5,
            plays: true,
            name: "Alpha".into(),
        })
    );
    assert_eq!(
        app.card_rating_change("a", 4).map(|change| change.new),
        Some(3),
        "the star the rating ends on takes one off"
    );
    let app = app_playing(1);
    assert_eq!(
        app.card_rating_change("b", 1).map(|change| change.new),
        Some(1)
    );
}

#[test]
fn rating_the_playing_song_toasts_nothing() {
    let mut app = app_playing(2);
    let _ = app.handle_rate_from_card("a".into(), 5);
    assert_eq!(
        toasts(&app),
        Vec::<String>::new(),
        "the stars fill under the pointer"
    );
}

#[test]
fn a_press_for_a_song_that_no_longer_plays_rates_it_and_names_it() {
    // The card drew "b"; "a" (the second copy) plays by the time the press
    // lands.
    let mut app = app_playing(2);
    assert_eq!(
        app.card_rating_change("b", 3),
        Some(CardRatingChange {
            current: 0,
            new: 3,
            plays: false,
            name: "Beta".into(),
        })
    );
    let _ = app.handle_rate_from_card("b".into(), 3);
    let toasts = toasts(&app);
    assert_eq!(toasts.len(), 1, "{toasts:?}");
    assert!(
        toasts[0].contains("Beta") && toasts[0].contains("3/5"),
        "{toasts:?}"
    );
}

#[test]
fn a_press_for_a_song_in_no_list_still_rates_it() {
    let app = app_playing(1);
    assert_eq!(
        app.card_rating_change("gone", 2),
        Some(CardRatingChange {
            current: 0,
            new: 2,
            plays: false,
            name: "the song".into(),
        })
    );
}

#[test]
fn star_zero_rates_nothing() {
    let app = app_playing(2);
    assert_eq!(app.card_rating_change("a", 0), None);
}
