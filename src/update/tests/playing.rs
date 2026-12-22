//! What is playing (`Nokkvi::playing`, `update/components/playing.rs`) and
//! the features that name the playing item through it.

use crate::{
    state::{ActivePlayback, RadioPlaybackState},
    test_helpers::*,
    update::components::{Playing, PlayingSong},
};

/// A station playing, with the stream's ICY artist and title.
fn station(icy_artist: Option<&str>, icy_title: Option<&str>) -> ActivePlayback {
    ActivePlayback::Radio(RadioPlaybackState {
        station: nokkvi_data::types::radio_station::RadioStation {
            id: "r1".into(),
            name: "Night FM".into(),
            stream_url: "http://example.invalid/stream".into(),
            home_page_url: None,
            cover_art: None,
        },
        icy_artist: icy_artist.map(str::to_owned),
        icy_title: icy_title.map(str::to_owned),
        icy_url: None,
    })
}

/// A queue resting on "q1" (title "Queued", artist "Queue Artist"), as a
/// login restores it or a station leaves it, the tick's fields included.
fn app_with_a_queue_song() -> crate::Nokkvi {
    let mut app = test_app();
    let row = make_queue_song("q1", "Queued", "Queue Artist", "Album");
    app.queue_current.entry_id = Some(row.entry_id);
    app.library.queue_songs = vec![row].into();
    app.scrobble.tracked_song_id = Some("q1".into());
    app.playback.title = "Queued".into();
    app.playback.artist = "Queue Artist".into();
    app
}

// ============================================================================
// The one answer
// ============================================================================

#[test]
fn a_station_is_what_plays_while_the_tracker_keeps_the_queue_song() {
    let mut app = app_with_a_queue_song();
    app.active_playback = station(None, None);

    assert!(
        matches!(app.playing(), Playing::Station(radio) if radio.station.id == "r1"),
        "{:?}",
        app.playing()
    );
    assert_eq!(app.playing().song(), None);
    assert_eq!(
        app.queue_song().map(|song| song.song_id),
        Some("q1"),
        "the queue still rests on its song"
    );
}

#[test]
fn the_queue_song_is_what_plays_in_queue_mode() {
    let app = app_with_a_queue_song();

    assert_eq!(app.playing().song_id(), Some("q1"));
    assert_eq!(
        app.playing().song().and_then(|song| song.entry_id),
        app.queue_current.entry_id
    );
    assert!(matches!(app.playing(), Playing::Song(_)));
}

#[test]
fn nothing_plays_without_a_station_or_a_queue_song() {
    let app = test_app();

    assert_eq!(app.playing(), Playing::Nothing);
    assert_eq!(app.queue_song(), None);
}

#[test]
fn the_playing_row_is_found_by_its_entry_then_by_its_song() {
    let rows = vec![
        make_queue_song("a", "A", "X", "Y"),
        make_queue_song("b", "B", "X", "Y"),
        make_queue_song("a", "A", "X", "Y"),
    ];
    let song = |entry_id| PlayingSong {
        song_id: "a",
        entry_id,
    };

    assert_eq!(
        song(Some(rows[2].entry_id)).position_in(&rows),
        Some(2),
        "the second copy plays"
    );
    assert_eq!(
        song(None).position_in(&rows),
        Some(0),
        "no tick has named a row"
    );
    assert_eq!(
        song(Some(u64::MAX)).position_in(&rows),
        Some(0),
        "rows that predate the playing row"
    );
}

#[test]
fn a_stations_text_is_its_streams_track_or_its_name() {
    let mut app = app_with_a_queue_song();

    app.active_playback = station(Some("Stream Artist"), Some("Stream Title"));
    let text = app.playing_text();
    assert_eq!((text.title, text.artist), ("Stream Title", "Stream Artist"));

    app.active_playback = station(None, None);
    let text = app.playing_text();
    assert_eq!((text.title, text.artist), ("Night FM", ""));
}

#[test]
fn a_songs_text_is_the_ticks() {
    let app = app_with_a_queue_song();

    let text = app.playing_text();
    assert_eq!((text.title, text.artist), ("Queued", "Queue Artist"));
}

// ============================================================================
// Find Similar (Shift+S, the strip's entry)
// ============================================================================

/// A station has no song to find similar songs to; the queue song behind it
/// is not playing, so it is no seed either.
#[test]
fn find_similar_on_a_station_says_why_and_asks_for_nothing() {
    let mut app = app_with_a_queue_song();
    app.active_playback = station(Some("Stream Artist"), Some("Stream Title"));

    let _ = app.handle_find_similar_for_playing_track();

    let toast = app.toast.toasts.back().expect("a toast saying why");
    assert!(toast.message.contains("radio"), "{}", toast.message);
}

#[test]
fn find_similar_seeds_from_the_playing_queue_song() {
    let app = app_with_a_queue_song();

    let ask = app.find_similar_for_playing();

    assert!(
        matches!(
            ask,
            Ok(crate::app_message::FindMessage::Similar { ref id, ref seed_name })
                if id == "q1" && seed_name == "Queued"
        ),
        "{ask:?}"
    );
}

// ============================================================================
// Top Songs (Shift+T, the strip's entry)
// ============================================================================

/// The strip shows the stream's artist, so Top Songs asks for that name (a
/// station's ICY artist names no library artist, so no id).
#[test]
fn top_songs_on_a_station_asks_for_the_streams_artist() {
    let mut app = app_with_a_queue_song();
    app.active_playback = station(Some("Stream Artist"), Some("Stream Title"));
    // The station's tick: its name as the title, no artist.
    app.playback.title = "Night FM".into();
    app.playback.artist = String::new();

    let _ = app.handle_find_top_songs_for_playing_track();

    assert!(app.toast.toasts.is_empty(), "{:?}", app.toast.toasts);
    let ask = app.top_songs_for_playing();
    assert!(
        matches!(
            ask,
            Ok(crate::app_message::FindMessage::TopSongs { ref artist_name, artist_id: None })
                if artist_name == "Stream Artist"
        ),
        "{ask:?}"
    );
}

#[test]
fn top_songs_on_a_station_without_an_artist_says_so() {
    let mut app = app_with_a_queue_song();
    app.active_playback = station(None, Some("Stream Title"));

    assert!(app.top_songs_for_playing().is_err());
}

#[test]
fn top_songs_for_a_queue_song_asks_by_its_artist_id() {
    let app = app_with_a_queue_song();

    let ask = app.top_songs_for_playing();
    assert!(
        matches!(
            ask,
            Ok(crate::app_message::FindMessage::TopSongs { ref artist_name, artist_id: Some(ref id) })
                if artist_name == "Queue Artist" && id == "artist_q1"
        ),
        "{ask:?}"
    );
}

// ============================================================================
// Copy Track Info (the strip's click and menu entry)
// ============================================================================

#[test]
fn copy_track_info_on_a_station_copies_the_streams_track() {
    let mut app = app_with_a_queue_song();
    app.active_playback = station(Some("Stream Artist"), Some("Stream Title"));
    app.playback.title = "Night FM".into();
    app.playback.artist = String::new();

    assert_eq!(app.copy_track_info_text(), "Stream Artist — Stream Title");
}

#[test]
fn copy_track_info_on_a_station_naming_no_track_copies_its_name() {
    let mut app = app_with_a_queue_song();
    app.active_playback = station(None, None);
    app.playback.title = "Night FM".into();
    app.playback.artist = String::new();

    assert_eq!(app.copy_track_info_text(), "Night FM");
}

#[test]
fn copy_track_info_copies_the_queue_songs_artist_and_title() {
    let app = app_with_a_queue_song();

    assert_eq!(app.copy_track_info_text(), "Queue Artist — Queued");
}

// ============================================================================
// Shift+C: centre the playing item
// ============================================================================

/// Twenty queue rows `q0..q19`, with row 15 a second copy of row 3's song.
fn queue_with_a_song_queued_twice() -> crate::Nokkvi {
    let mut app = test_app();
    app.current_view = crate::View::Queue;
    app.library.queue_songs = (0..20)
        .map(|i| make_queue_song(&format!("q{i}"), &format!("T{i}"), "Artist", "Album"))
        .collect();
    app.library.queue_songs[15].id = "q3".into();
    app
}

fn radio_station(id: &str) -> nokkvi_data::types::radio_station::RadioStation {
    nokkvi_data::types::radio_station::RadioStation {
        id: id.into(),
        name: format!("Station {id}"),
        stream_url: format!("http://example.invalid/{id}"),
        home_page_url: None,
        cover_art: None,
    }
}

#[test]
fn centring_the_queue_finds_the_copy_that_plays() {
    let mut app = queue_with_a_song_queued_twice();
    app.scrobble.tracked_song_id = Some("q3".into());
    app.queue_current.entry_id = Some(app.library.queue_songs[15].entry_id);

    let _ = app.handle_center_on_playing();

    assert_eq!(app.queue_page.common.slot_list.viewport_offset, 15);
}

/// The Queue view shows the queue's own song while a station plays (its
/// cover, its playing row), so its Shift+C centres that row too.
#[test]
fn centring_the_queue_over_a_station_centres_the_queues_row() {
    let mut app = queue_with_a_song_queued_twice();
    app.scrobble.tracked_song_id = Some("q12".into());
    app.active_playback = station(None, None);

    let _ = app.handle_center_on_playing();

    assert_eq!(app.queue_page.common.slot_list.viewport_offset, 12);
}

#[test]
fn centring_radios_finds_the_station_with_no_queue_song() {
    let mut app = test_app();
    app.current_view = crate::View::Radios;
    app.library.radio_stations = (0..20).map(|i| radio_station(&format!("r{i}"))).collect();
    app.active_playback = station(None, None);
    if let ActivePlayback::Radio(radio) = &mut app.active_playback {
        radio.station = radio_station("r9");
    }

    let _ = app.handle_center_on_playing();

    assert!(app.toast.toasts.is_empty(), "{:?}", app.toast.toasts);
    assert_eq!(app.radios_page.common.slot_list.viewport_offset, 9);
}

/// A station is in no library list, and the queue song behind it is not
/// playing: Albums stays where it is, its open album included.
#[test]
fn centring_a_library_view_over_a_station_moves_nothing() {
    let mut app = test_app();
    app.current_view = crate::View::Albums;
    seed_albums(&mut app, albums_indexed(20));
    let mut row = make_queue_song("q1", "Queued", "Queue Artist", "Album");
    row.album_id = app.library.albums[9].id.clone();
    app.library.queue_songs = vec![row].into();
    app.scrobble.tracked_song_id = Some("q1".into());
    app.active_playback = station(None, None);

    let _ = app.handle_center_on_playing();

    assert_eq!(app.albums_page.common.slot_list.viewport_offset, 0);
}

/// Twenty artists `ar0..ar19` and a queue song credited to "Artist 9 & Guest"
/// whose row names `ar9` as its artist.
fn artists_and_a_song_by_ar9() -> crate::Nokkvi {
    let mut app = test_app();
    app.current_view = crate::View::Artists;
    seed_artists(&mut app, artists_indexed(20));
    let mut row = make_queue_song("q1", "Queued", "Artist 9 & Guest", "Album");
    row.artist_id = "ar9".into();
    app.library.queue_songs = vec![row].into();
    app.scrobble.tracked_song_id = Some("q1".into());
    app
}

/// A credit naming two artists is no artist's name: the row's artist id is.
#[test]
fn centring_artists_finds_a_shared_credits_artist_in_the_loaded_list() {
    let mut app = artists_and_a_song_by_ar9();
    app.artists_page.common.search_query = "artist".into();

    let _ = app.handle_center_on_playing();

    assert_eq!(app.artists_page.common.slot_list.viewport_offset, 9);
    assert_eq!(app.library.artists.len(), 20, "no reload from the top");
    assert_eq!(app.artists_page.common.search_query, "artist");
}

/// Two artists can share a name; the id tells them apart.
#[test]
fn centring_artists_tells_two_artists_of_one_name_apart() {
    let mut app = artists_and_a_song_by_ar9();
    app.library.queue_songs[0].artist = "Artist 9".into();
    let mut namesake = make_artist("ar3", "Artist 9");
    namesake.searchable_lower = "artist 9".into();
    app.library.artists[3] = namesake;

    let _ = app.handle_center_on_playing();

    assert_eq!(app.artists_page.common.slot_list.viewport_offset, 9);
}

// ============================================================================
// The tracker is the scrobbler's own
// ============================================================================

/// `ScrobbleState::tracked_song_id` keeps the last queue song while a station
/// plays and through a logout, which the scrobbler needs and a feature that
/// names the playing item must not see. Outside the scrobbler (its state, its
/// handlers, private mode's hiding of the tracked play, and the tick that
/// feeds it) the playing item is read through `Nokkvi::playing()`, the queue's
/// own song through `Nokkvi::queue_song()`: six fixes through 2026-12-01 were
/// a reader that took the tracker for "what plays".
#[test]
fn the_tracked_song_is_the_scrobblers_own() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let tests = src.join("update").join("tests");
    let scrobblers = [
        src.join("state").join("scrobble.rs"),
        src.join("update").join("scrobbling.rs"),
        src.join("update").join("private_mode.rs"),
        src.join("update").join("playback.rs"),
        src.join("update").join("components").join("playing.rs"),
    ];
    let mut stray = Vec::new();
    let mut dirs = vec![src.clone()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path != tests {
                    dirs.push(path);
                }
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") || scrobblers.contains(&path) {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for (i, line) in text.lines().enumerate() {
                let code = line.trim_start();
                if !code.starts_with("//") && code.contains("tracked_song_id") {
                    stray.push(format!(
                        "{}:{}",
                        path.strip_prefix(&src).unwrap().display(),
                        i + 1
                    ));
                }
            }
        }
    }
    assert!(
        stray.is_empty(),
        "read what plays through Nokkvi::playing() (or the queue's song through \
         Nokkvi::queue_song()), not the scrobble tracker: {stray:?}"
    );
}
