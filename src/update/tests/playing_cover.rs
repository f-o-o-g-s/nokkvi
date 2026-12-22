//! A song change asks for the landed song's cover at full size wherever the
//! playing cover is drawn: a Now Playing or Browsing Art pane, Theater Mode,
//! the queue's own artwork panel.
//!
//! The ask goes out on the tick that names the new song, and that tick's
//! row (`current_entry_id`) is the one to read: the queue's row mirror
//! (`queue_current`) was refreshed only further down the same tick, so the
//! ask looked the cover up under the row before, found the previous song's
//! cover cached and sent nothing (2026-12-16: a Browsing Art pane on a
//! crossfade into Black Tambourine kept the 80 px thumbnail). The queue's
//! reload usually covered for it, by loading its centred row after
//! auto-follow had moved the centre onto the new song.
//!
//! `loading_large_artwork` is the observable: the last cover a load started
//! for (tests have no backend, so nothing is fetched).

use nokkvi_data::types::pane_layout::PaneLayout;

use crate::{Nokkvi, View, app_message::PlaybackStateUpdate, test_helpers::*};

/// `rows` in the queue, the first one playing with its cover cached at full
/// size, as it is once a panel has shown it.
fn first_row_playing(
    app: &mut Nokkvi,
    rows: Vec<nokkvi_data::backend::queue::QueueSongUIViewData>,
) {
    let first = &rows[0];
    app.scrobble.tracked_song_id = Some(first.id.clone());
    app.queue_current.index = Some(0);
    app.queue_current.entry_id = Some(first.entry_id);
    app.artwork.large_artwork.put(
        first.album_id.clone(),
        iced::widget::image::Handle::from_bytes(vec![0u8; 64]),
    );
    app.library.queue_songs = rows.into();
}

/// Two queued songs on two albums: "a" (Rain 1), then "b" (For Ex-Lovers
/// Only).
fn two_rows() -> Vec<nokkvi_data::backend::queue::QueueSongUIViewData> {
    vec![
        make_queue_song("a", "Rain 1", "Shinichi Atobe", "Rain"),
        make_queue_song(
            "b",
            "For Ex-Lovers Only",
            "Black Tambourine",
            "Complete Recordings",
        ),
    ]
}

/// The tick that lands on the queue's row `index` (a crossfade's completion,
/// a skip, a click).
fn tick_onto(app: &Nokkvi, index: usize) -> PlaybackStateUpdate {
    let row = &app.library.queue_songs[index];
    PlaybackStateUpdate {
        current_index: Some(index),
        current_entry_id: Some(row.entry_id),
        song_id: Some(row.id.clone()),
        ..super::playback::make_playback_update()
    }
}

/// An app on the Queue showing the pane layout `spec` in a 1920 x 1080
/// window.
fn app_showing(spec: &str) -> Nokkvi {
    app_showing_at(spec, 1920.0, 1080.0)
}

/// [`app_showing`] in a `width` x `height` window.
fn app_showing_at(spec: &str, width: f32, height: f32) -> Nokkvi {
    let mut app = home_app();
    app.current_view = View::Queue;
    app.sync_main_view();
    let _ = app.handle_window_resized(width, height);
    let _ = app.apply_pane_layout(&PaneLayout::parse(spec).expect("a layout spec"));
    settle(&mut app);
    app
}

#[test]
fn a_song_change_asks_for_the_landed_songs_cover_on_a_playing_pane() {
    for (spec, width, height) in [
        // The owner's narrow layout in a window its width, less its Metadata
        // Strip pane (a global flag): the Browsing Art pane over the queue
        // follows the playing song.
        (
            "col(square, browsing-art, col(7.4, player-bar, under(main, nav), line), line)",
            520.0,
            1000.0,
        ),
        ("row(60, main, now-playing)", 1920.0, 1080.0),
    ] {
        let mut app = app_showing_at(spec, width, height);
        assert!(
            app.playing_art_panel_on_screen(),
            "{spec}: the cover pane is drawn"
        );
        first_row_playing(&mut app, two_rows());

        let _ = app.handle_playback_state_updated(tick_onto(&app, 1));

        assert_eq!(
            app.artwork.loading_large_artwork.as_deref(),
            Some("album_b"),
            "{spec}: the landed song's cover, not the one it left"
        );
    }
}

/// The previous song's cover not cached yet: the ask went out, for it.
#[test]
fn a_song_change_never_asks_for_the_previous_songs_cover() {
    let mut app = app_showing("row(60, main, now-playing)");
    first_row_playing(&mut app, two_rows());
    app.artwork.large_artwork.pop(&"album_a".to_owned());

    let _ = app.handle_playback_state_updated(tick_onto(&app, 1));

    assert_eq!(
        app.artwork.loading_large_artwork.as_deref(),
        Some("album_b")
    );
}

/// The queue's own artwork panel locks to the playing cover, so it needs it
/// at full size whatever row is centred: with auto-follow off, or a follow
/// a click left suppressed, the reload's centred-row load asks for another
/// song's cover.
#[test]
fn a_song_change_asks_for_the_landed_songs_cover_on_the_queues_own_panel() {
    let mut app = home_app();
    app.current_view = View::Queue;
    let _ = app.handle_window_resized(1920.0, 1080.0);
    settle(&mut app);
    assert!(
        app.queue_artwork_on_screen(),
        "the classic queue draws its panel"
    );
    first_row_playing(&mut app, two_rows());

    let _ = app.handle_playback_state_updated(tick_onto(&app, 1));

    assert_eq!(
        app.artwork.loading_large_artwork.as_deref(),
        Some("album_b")
    );
}

/// A queue in a pane beside other panes draws no cover, and with no other
/// surface showing the playing song nothing is asked for.
#[test]
fn a_song_change_asks_for_nothing_where_no_surface_draws_the_playing_cover() {
    let mut app = app_showing("row(60, main, albums)");
    assert!(!app.queue_artwork_on_screen());
    assert!(!app.playing_art_panel_on_screen());
    first_row_playing(&mut app, two_rows());

    let _ = app.handle_playback_state_updated(tick_onto(&app, 1));

    assert_eq!(app.artwork.loading_large_artwork, None);
}

/// The row mirror names the tick's row once the tick is handled, a song
/// change or not.
#[test]
fn the_tick_leaves_the_row_mirror_on_its_row() {
    let mut app = app_showing("row(60, main, now-playing)");
    first_row_playing(&mut app, two_rows());
    let landed = app.library.queue_songs[1].entry_id;

    let _ = app.handle_playback_state_updated(tick_onto(&app, 1));

    assert_eq!(app.queue_current.index, Some(1));
    assert_eq!(app.queue_current.entry_id, Some(landed));
    assert_eq!(app.current_queue_song_cover_key(), Some("album_b"));
}
