//! Tests for common view-action component update handlers.

use crate::{View, state::ActivePlaylistContext, test_helpers::*};

fn make_playlist_ctx() -> ActivePlaylistContext {
    ActivePlaylistContext {
        id: "pl_42".to_string(),
        name: "Sunday Set".to_string(),
        comment: "weekend rotation".to_string(),
        song_count: 12,
        duration_secs: 2730.0,
        public: true,
        updated: "2026-05-28T10:00:00Z".to_string(),
        smart: Some(false),
        readonly: None,
        custom_cover: Some(false),
    }
}

// View Action Handlers (components.rs)
// ============================================================================

#[test]
fn handle_common_view_action_refresh_returns_task() {
    let app = test_app();

    let persist_fn = |_s, _m, _a| async { Ok(()) };

    let task = app.handle_common_view_action(
        crate::views::CommonViewAction::RefreshViewData,
        crate::app_message::Message::LoadAlbums,
        "albums",
        crate::widgets::view_header::SortMode::Name,
        true,
        persist_fn,
    );

    assert!(task.is_some(), "RefreshViewData should return a task");
}

#[test]
fn handle_common_view_action_navigate_and_search_returns_task() {
    let app = test_app();
    let persist_fn = |_s, _m, _a| async { Ok(()) };

    let task = app.handle_common_view_action(
        crate::views::CommonViewAction::NavigateAndFilter(
            View::Artists,
            nokkvi_data::types::filter::LibraryFilter::ArtistId {
                id: "Beatles".to_string(),
                name: "Beatles".to_string(),
            },
        ),
        crate::app_message::Message::LoadAlbums,
        "albums",
        crate::widgets::view_header::SortMode::Name,
        true,
        persist_fn,
    );

    assert!(
        task.is_some(),
        "NavigateAndFilter should be handled by common action handler"
    );
}

// ============================================================================
// guard_play_action / enter_new_playback_context
// ============================================================================
//
// Decomposed from a single helper after the 2026-05-12 regression where
// `QueueAction::PlaySong` cleared the loaded-playlist header. The guard now
// only handles the universal radio→queue transition;
// `enter_new_playback_context` carries the cleanup that must NOT run for
// in-queue plays.

#[test]
fn guard_play_action_preserves_active_playlist_info() {
    // Regression: clicking play on a song in the queue must keep the loaded
    // playlist header visible. The guard alone — which is all `PlaySong`
    // calls — must not touch `active_playlist_info`.
    let mut app = test_app();
    app.active_playlist_info = Some(make_playlist_ctx());

    app.guard_play_action();

    assert!(
        app.active_playlist_info.is_some(),
        "guard alone must preserve the loaded-playlist header — \
         clearing belongs in enter_new_playback_context"
    );
}

#[test]
fn enter_new_playback_context_clears_active_playlist_info() {
    // Queue-replacing plays (album / artist / playlist / song / batch /
    // roulette) call this helper after the guard to drop the previous
    // playlist context.
    let mut app = test_app();
    app.active_playlist_info = Some(make_playlist_ctx());
    app.library.start_progressive_queue_load(5);

    app.enter_new_playback_context();

    assert!(
        app.active_playlist_info.is_none(),
        "new-context entry must clear the playlist header"
    );
    assert!(
        app.library.queue_loading_total().is_none(),
        "new-context entry must cancel the in-progress queue load target"
    );
}

#[test]
fn clear_active_playlist_resets_strip_expansion() {
    // The read-only playlist strip's hover-expansion flag is transient: when
    // the active playlist clears, a stale expansion must not carry into the
    // next playlist (or render over an empty context).
    let mut app = test_app();
    app.active_playlist_info = Some(make_playlist_ctx());
    app.queue_page.playlist_strip_expanded = true;

    app.clear_active_playlist();

    assert!(
        app.active_playlist_info.is_none(),
        "clear drops the playlist context"
    );
    assert!(
        !app.queue_page.playlist_strip_expanded,
        "clear must collapse the playlist strip"
    );
}

#[test]
fn guard_play_action_transitions_radio_to_queue() {
    let mut app = test_app();
    seed_radio_playback(&mut app);

    app.guard_play_action();

    assert!(
        app.active_playback.is_queue(),
        "active radio must transition back to queue mode"
    );
}

// ============================================================================
// Batch play owns the play prologue (play_batch_task + Similar)
// ============================================================================

/// Radio playing, a loaded-playlist header, and a stale progressive-load
/// target: everything a queue-replacing play must reset.
fn radio_app_with_stale_context() -> crate::Nokkvi {
    let mut app = test_app();
    seed_radio_playback(&mut app);
    app.active_playlist_info = Some(make_playlist_ctx());
    app.library.start_progressive_queue_load(5);
    app
}

fn assert_batch_play_entered_new_context(app: &crate::Nokkvi, path: &str) {
    assert!(
        app.active_playback.is_queue(),
        "{path}: a batch play must transition active radio back to queue mode"
    );
    assert!(
        app.active_playlist_info.is_none(),
        "{path}: a batch play replaces the queue, so the playlist header must go"
    );
    assert!(
        app.library.queue_loading_total().is_none(),
        "{path}: a batch play must clear the stale progressive-load count"
    );
}

/// Enter on a multi-selection plays it from every full library view and adds
/// it from the split view's library pane, the same rule as Enter on one row.
const MULTI_SELECT_VIEWS: [View; 5] = [
    View::Albums,
    View::Artists,
    View::Genres,
    View::Playlists,
    View::Songs,
];

/// Seed two rows in `view`, select both, and return the view's Enter message.
fn select_two_rows(app: &mut crate::Nokkvi, view: View) -> crate::app_message::Message {
    use crate::{
        app_message::Message,
        views::{AlbumsMessage, ArtistsMessage, GenresMessage, PlaylistsMessage, SongsMessage},
        widgets::SlotListPageMessage,
    };
    let enter = SlotListPageMessage::ActivateCenter(false);
    let (common, message) = match view {
        View::Albums => {
            seed_albums(app, albums_indexed(2));
            (
                &mut app.albums_page.common,
                Message::Albums(AlbumsMessage::SlotList(enter)),
            )
        }
        View::Artists => {
            seed_artists(app, artists_indexed(2));
            (
                &mut app.artists_page.common,
                Message::Artists(ArtistsMessage::SlotList(enter)),
            )
        }
        View::Genres => {
            seed_genres(app, genres_indexed(2));
            (
                &mut app.genres_page.common,
                Message::Genres(GenresMessage::SlotList(enter)),
            )
        }
        View::Playlists => {
            app.library.playlists.set_from_vec(vec![
                make_test_playlist("p1", "Playlist 1"),
                make_test_playlist("p2", "Playlist 2"),
            ]);
            (
                &mut app.playlists_page.common,
                Message::Playlists(PlaylistsMessage::SlotList(enter)),
            )
        }
        View::Songs => {
            seed_songs(app, songs_indexed(2));
            (
                &mut app.songs_page.common,
                Message::Songs(SongsMessage::SlotList(enter)),
            )
        }
        other => panic!("{other:?} is not a multi-select library view"),
    };
    common.slot_list.selected_indices = [0usize, 1].into_iter().collect();
    message
}

#[test]
fn multi_select_enter_plays_from_every_full_library_view() {
    for view in MULTI_SELECT_VIEWS {
        let mut app = radio_app_with_stale_context();
        let enter = select_two_rows(&mut app, view);

        let _ = app.update(enter);

        assert_batch_play_entered_new_context(&app, &format!("{view:?} Enter on a selection"));
    }
}

#[test]
fn multi_select_enter_adds_from_the_split_view_library_pane() {
    for view in MULTI_SELECT_VIEWS {
        let mut app = radio_app_with_browsing_panel();
        let enter = select_two_rows(&mut app, view);

        let _ = app.update(enter);

        assert_add_left_playback_alone(&app, &format!("{view:?} Enter on a selection"));
    }
}

/// Expand an artist with a mixed discography in `app` and centre its first
/// section header; returns Enter on it.
fn enter_on_a_section_header(app: &mut crate::Nokkvi) -> crate::app_message::Message {
    use crate::{views::ArtistsMessage, widgets::SlotListPageMessage};

    seed_artists(app, vec![make_artist("ar1", "One")]);
    super::discography::albums_land(app, "ar1", super::discography::mixed());
    // Flattened: ar1, #Albums, …
    let total = app
        .artists_page
        .expansion
        .flattened_len(&app.library.artists);
    app.artists_page.common.handle_set_offset(1, total);
    crate::app_message::Message::Artists(ArtistsMessage::SlotList(
        SlotListPageMessage::ActivateCenter(false),
    ))
}

#[test]
fn enter_on_a_section_header_plays_from_the_artists_view() {
    let mut app = radio_app_with_stale_context();
    app.current_view = View::Artists;
    let enter = enter_on_a_section_header(&mut app);

    let _ = app.update(enter);

    assert_batch_play_entered_new_context(&app, "Enter on a section header");
}

#[test]
fn enter_on_a_section_header_adds_from_the_split_view_library_pane() {
    let mut app = radio_app_with_browsing_panel();
    let enter = enter_on_a_section_header(&mut app);

    let _ = app.update(enter);

    assert_add_left_playback_alone(&app, "Enter on a section header");
}

#[test]
fn albums_shuffle_play_batch_leaves_radio() {
    use crate::{views::AlbumsMessage, widgets::context_menu::LibraryContextEntry};

    let mut app = radio_app_with_stale_context();
    seed_albums(&mut app, vec![make_album("a1", "Album 1", "Artist")]);

    let _ = app.update(crate::app_message::Message::Albums(
        AlbumsMessage::ContextMenuAction(0, LibraryContextEntry::ShufflePlay),
    ));

    assert_batch_play_entered_new_context(&app, "Albums Shuffle Play");
}

#[test]
fn songs_shuffle_play_batch_leaves_radio() {
    use crate::{views::SongsMessage, widgets::context_menu::LibraryContextEntry};

    let mut app = radio_app_with_stale_context();
    seed_songs(&mut app, songs_indexed(2));

    let _ = app.update(crate::app_message::Message::Songs(
        SongsMessage::ContextMenuAction(0, LibraryContextEntry::ShufflePlay),
    ));

    assert_batch_play_entered_new_context(&app, "Songs Shuffle Play");
}

#[test]
fn artists_shuffle_play_batch_leaves_radio() {
    use crate::{views::ArtistsMessage, widgets::context_menu::LibraryContextEntry};

    let mut app = radio_app_with_stale_context();
    seed_artists(&mut app, vec![make_artist("ar1", "Artist 1")]);

    let _ = app.update(crate::app_message::Message::Artists(
        ArtistsMessage::ContextMenuAction(0, LibraryContextEntry::ShufflePlay),
    ));

    assert_batch_play_entered_new_context(&app, "Artists Shuffle Play");
}

#[test]
fn genres_shuffle_play_batch_leaves_radio() {
    use crate::{views::GenresMessage, widgets::context_menu::LibraryContextEntry};

    let mut app = radio_app_with_stale_context();
    seed_genres(&mut app, vec![make_genre("g1", "Ambient")]);

    let _ = app.update(crate::app_message::Message::Genres(
        GenresMessage::ContextMenuAction(0, LibraryContextEntry::ShufflePlay),
    ));

    assert_batch_play_entered_new_context(&app, "Genres Shuffle Play");
}

#[test]
fn playlists_shuffle_play_batch_leaves_radio() {
    use crate::{views::PlaylistsMessage, widgets::context_menu::LibraryContextEntry};

    let mut app = radio_app_with_stale_context();
    app.library
        .playlists
        .set_from_vec(vec![make_test_playlist("p1", "Playlist 1")]);

    let _ = app.update(crate::app_message::Message::Playlists(
        PlaylistsMessage::ContextMenuAction(0, LibraryContextEntry::ShufflePlay),
    ));

    assert_batch_play_entered_new_context(&app, "Playlists Shuffle Play");
}

#[test]
fn similar_replace_queue_with_all_found_leaves_radio() {
    use crate::{views::SimilarMessage, widgets::context_menu::LibraryContextEntry};

    let mut app = radio_app_with_stale_context();
    app.similar_songs = Some(crate::state::SimilarSongsState {
        songs: vec![make_song("s1", "Song 1", "Artist").into()],
        source: crate::state::SimilarSource::SimilarTo("Song 0".into()),
        loading: false,
    });

    let _ = app.update(crate::app_message::Message::Similar(
        SimilarMessage::ContextMenuAction(0, LibraryContextEntry::ReplaceQueueWithAllFound),
    ));

    assert_batch_play_entered_new_context(&app, "Similar Replace Queue With All Found");
}

// ============================================================================
// A failed queue play hands radio mode back while the station still streams
// ============================================================================

fn station_failure(app: &mut crate::Nokkvi, attempt: u64) {
    let _ = app.update(crate::app_message::Message::Playback(
        crate::app_message::PlaybackMessage::QueuePlayFailedOnStation { attempt },
    ));
}

#[test]
fn guard_remembers_the_station_it_leaves() {
    let mut app = test_app();
    seed_radio_playback(&mut app);
    let before = app.playback.play_attempt.current();

    app.guard_play_action();

    assert_eq!(app.playback.play_attempt.current(), before + 1);
    assert_eq!(
        app.playback
            .station_left_for_play
            .as_ref()
            .map(|left| left.radio.station.id.as_str()),
        Some("r1")
    );
}

#[test]
fn failed_batch_play_on_a_live_station_restores_radio() {
    let mut app = test_app();
    seed_radio_playback(&mut app);
    let _ = app.play_batch_task(nokkvi_data::types::batch::BatchPayload::new(), false);
    assert!(
        app.active_playback.is_queue(),
        "setup: the play left radio mode"
    );

    let attempt = app.playback.play_attempt.current();
    station_failure(&mut app, attempt);

    assert!(
        app.active_playback.is_radio(),
        "the play failed and the station never stopped, so radio mode comes back"
    );
}

#[test]
fn failed_play_restores_nothing_after_a_newer_play() {
    // A newer play is in flight; its outcome, not the stale failure, decides.
    let mut app = test_app();
    seed_radio_playback(&mut app);
    let _ = app.play_batch_task(nokkvi_data::types::batch::BatchPayload::new(), false);
    let failed_attempt = app.playback.play_attempt.current();
    app.guard_play_action();

    station_failure(&mut app, failed_attempt);

    assert!(app.active_playback.is_queue());
}

#[test]
fn failed_play_keeps_a_station_started_since() {
    let mut app = test_app();
    seed_radio_playback(&mut app);
    let _ = app.play_batch_task(nokkvi_data::types::batch::BatchPayload::new(), false);
    let attempt = app.playback.play_attempt.current();
    let mut other = app
        .playback
        .station_left_for_play
        .clone()
        .expect("setup: the guard remembered the station")
        .radio;
    other.station.id = "r2".into();
    app.active_playback = crate::state::ActivePlayback::Radio(other);

    station_failure(&mut app, attempt);

    assert_eq!(
        app.active_playback.radio_station().map(|s| s.id.as_str()),
        Some("r2"),
        "the station the user switched to stays"
    );
}

#[test]
fn failed_play_restores_nothing_when_an_older_play_left_the_station() {
    // Play A left the station and may still be resolving; play B started in
    // queue mode and failed fast. B did not leave the station, so it must
    // not bring it back: A's outcome decides.
    let mut app = test_app();
    seed_radio_playback(&mut app);
    app.guard_play_action(); // play A
    let _ = app.play_batch_task(nokkvi_data::types::batch::BatchPayload::new(), false);
    let play_b = app.playback.play_attempt.current();

    station_failure(&mut app, play_b);

    assert!(app.active_playback.is_queue());
}

/// Album and artist Enter must leave the station in the play's own guard,
/// or a failure of that play could not hand radio mode back.
fn assert_the_play_itself_left_the_station(app: &crate::Nokkvi, path: &str) {
    assert_eq!(
        app.playback
            .station_left_for_play
            .as_ref()
            .map(|left| left.attempt),
        Some(app.playback.play_attempt.current()),
        "{path}: the play's own guard must be the one that left the station"
    );
}

#[test]
fn album_enter_leaves_the_station_in_its_own_play() {
    use crate::{views::AlbumsMessage, widgets::SlotListPageMessage};
    let mut app = test_app();
    seed_radio_playback(&mut app);
    seed_albums(&mut app, vec![make_album("a1", "Album 1", "Artist")]);

    let _ = app.update(crate::app_message::Message::Albums(
        AlbumsMessage::SlotList(SlotListPageMessage::ActivateCenter(false)),
    ));

    assert_the_play_itself_left_the_station(&app, "Albums");
}

#[test]
fn artist_enter_leaves_the_station_in_its_own_play() {
    use crate::{views::ArtistsMessage, widgets::SlotListPageMessage};
    let mut app = test_app();
    seed_radio_playback(&mut app);
    seed_artists(&mut app, vec![make_artist("ar1", "Artist 1")]);

    let _ = app.update(crate::app_message::Message::Artists(
        ArtistsMessage::SlotList(SlotListPageMessage::ActivateCenter(false)),
    ));

    assert_the_play_itself_left_the_station(&app, "Artists");
}

#[test]
fn entity_play_on_a_missing_row_keeps_radio() {
    let mut app = test_app();
    seed_radio_playback(&mut app);

    let _ = app.play_entity_task(
        |app| &app.library.albums,
        "3",
        "album",
        |album| album.id.clone(),
        |_shell, _id| async { Ok(()) },
    );

    assert!(
        app.active_playback.is_radio(),
        "nothing played, so radio stays"
    );
}

#[test]
fn logout_forgets_the_station_left_for_play() {
    // A pre-logout play that fails afterwards must not bring back a station
    // from the previous session.
    let _sse = super::sse_slot_guard();
    let mut app = test_app();
    seed_radio_playback(&mut app);
    let _ = app.play_batch_task(nokkvi_data::types::batch::BatchPayload::new(), false);
    let attempt = app.playback.play_attempt.current();

    let _ = app.reset_session_state(crate::update::components::SessionEnd::Ended);
    station_failure(&mut app, attempt);

    assert!(app.playback.station_left_for_play.is_none());
    assert!(!app.active_playback.is_radio());
}

#[test]
fn queue_play_failure_hands_radio_back_only_when_the_station_is_still_on() {
    use crate::app_message::{Message, PlaybackMessage, ToastMessage};

    let e = anyhow::anyhow!("nothing to play");
    match crate::Nokkvi::queue_play_failure_message(&e, "Failed to play batch", Some(7)) {
        Message::Toast(ToastMessage::PushThen(toast, next)) => {
            assert_eq!(toast.message, "Failed to play batch: nothing to play");
            assert!(matches!(
                *next,
                Message::Playback(PlaybackMessage::QueuePlayFailedOnStation { attempt: 7 })
            ));
        }
        other => panic!("expected the error toast, then the radio hand-back: {other:?}"),
    }
    assert!(matches!(
        crate::Nokkvi::queue_play_failure_message(&e, "Failed to play batch", None),
        Message::Toast(ToastMessage::Push(_))
    ));
}

// ============================================================================
// Queue replacements stop a running Songs progressive load
// ============================================================================

/// A Songs "play all" whose remaining pages are still being appended.
fn app_with_running_songs_load() -> (crate::Nokkvi, u64) {
    let mut app = test_app();
    let chain = app.library.start_progressive_queue_load(500);
    (app, chain)
}

#[test]
fn batch_play_stops_a_running_songs_load() {
    use crate::{views::AlbumsMessage, widgets::context_menu::LibraryContextEntry};

    let (mut app, chain) = app_with_running_songs_load();
    seed_albums(&mut app, vec![make_album("a1", "Album 1", "Artist")]);

    let _ = app.update(crate::app_message::Message::Albums(
        AlbumsMessage::ContextMenuAction(0, LibraryContextEntry::ShufflePlay),
    ));

    assert!(
        !app.library.progressive_queue_generation.is_current(chain),
        "the album replaced the queue, so the Songs pages must stop appending"
    );
}

#[test]
fn clear_queue_stops_a_running_songs_load() {
    let (mut app, chain) = app_with_running_songs_load();

    let _ = app.clear_queue_action();

    assert!(!app.library.progressive_queue_generation.is_current(chain));
    assert!(app.library.queue_loading_total().is_none());
    assert!(
        app.library.queue_loading_target.is_none(),
        "a synchronous cancel drops the target itself, not just its generation"
    );
}

/// A test app with a real visualizer whose feed gate is closed, so its FFT
/// worker leaves a pending reset in place for the test to read.
fn app_with_idle_visualizer() -> crate::Nokkvi {
    let mut app = test_app();
    let viz = crate::widgets::visualizer::Visualizer::new(
        192,
        app.visualizer_config.clone(),
        app.milkdrop.shared.clone(),
    );
    viz.set_feed_active(false);
    app.visualizer = Some(viz);
    app
}

fn visualizer_reset_pending(app: &crate::Nokkvi) -> bool {
    app.visualizer.as_ref().expect("visualizer").reset_pending()
}

/// Clear Queue under a playing station clears only the queue: the station
/// stays the active playback and its bars keep running. Whether the engine
/// stops is the backend's call (`AppService::clear_queue`), so the handler
/// must not clear the visualizer ahead of that verdict.
#[test]
fn clear_queue_under_a_station_leaves_the_station_and_its_visualizer() {
    let mut app = app_with_idle_visualizer();
    let station = nokkvi_data::types::radio_station::RadioStation {
        id: "r1".into(),
        name: "KEXP".into(),
        stream_url: "http://example.invalid/kexp".into(),
        home_page_url: None,
        cover_art: None,
    };
    app.active_playback = crate::state::ActivePlayback::Radio(crate::state::RadioPlaybackState {
        station: station.clone(),
        icy_artist: None,
        icy_title: None,
        icy_url: None,
    });

    let _ = app.clear_queue_action();

    assert_eq!(
        app.active_playback.radio_station(),
        Some(&station),
        "clearing the queue must not leave radio mode"
    );
    assert!(
        !visualizer_reset_pending(&app),
        "the station is still playing, so its bars must not be cleared"
    );
}

/// The backend stopped the engine: the bars clear, as on Stop.
#[test]
fn queue_cleared_with_the_engine_stopped_resets_the_visualizer() {
    let mut app = app_with_idle_visualizer();

    let _ = app.update(crate::app_message::Message::QueueLoader(
        crate::app_message::QueueLoaderMessage::Cleared(
            nokkvi_data::services::playback::ClearQueueOutcome::EngineStopped,
        ),
    ));

    assert!(visualizer_reset_pending(&app));
}

/// The backend left a station playing: the bars keep running.
#[test]
fn queue_cleared_with_the_station_kept_leaves_the_visualizer() {
    let mut app = app_with_idle_visualizer();

    let _ = app.update(crate::app_message::Message::QueueLoader(
        crate::app_message::QueueLoaderMessage::Cleared(
            nokkvi_data::services::playback::ClearQueueOutcome::StationKept,
        ),
    ));

    assert!(!visualizer_reset_pending(&app));
}

#[test]
fn starting_a_queue_pull_keeps_the_songs_load_running() {
    // A pull with no saved queue, or a failed one, replaces nothing; the
    // pull stops the load inside AppService::pull_queue, right before it
    // replaces the queue, and only then.
    let (app, chain) = app_with_running_songs_load();

    let _ = app.pull_queue_task();

    assert!(app.library.progressive_queue_generation.is_current(chain));
    assert_eq!(app.library.queue_loading_total(), Some(500));
}

#[test]
fn a_stopped_chains_count_leaves_the_header() {
    // A pull stops the chain from its async task with a bare bump: nothing
    // clears the target, so the header must stop showing it on its own.
    let (app, _chain) = app_with_running_songs_load();

    let _ = app.library.progressive_queue_generation.bump();

    assert_eq!(app.library.queue_loading_total(), None);
}

#[test]
fn genre_roulette_stops_a_running_songs_load() {
    let (mut app, chain) = app_with_running_songs_load();
    seed_genres(&mut app, vec![make_genre("g1", "Ambient")]);

    let _ = app.roulette_settle_play(View::Genres, 0, 1);

    assert!(!app.library.progressive_queue_generation.is_current(chain));
    assert!(app.library.queue_loading_total().is_none());
}

#[test]
fn artist_roulette_stops_a_running_songs_load() {
    let (mut app, chain) = app_with_running_songs_load();
    seed_artists(&mut app, vec![make_artist("ar1", "Artist 1")]);

    let _ = app.roulette_settle_play(View::Artists, 0, 1);

    assert!(!app.library.progressive_queue_generation.is_current(chain));
}

#[test]
fn in_queue_play_keeps_the_songs_load_running() {
    // Playing a row of the queue only moves the cursor: the chain is still
    // filling this same queue and must keep going.
    use crate::{views::QueueMessage, widgets::SlotListPageMessage};

    let (mut app, chain) = app_with_running_songs_load();
    app.library.queue_songs = vec![make_queue_song("s1", "One", "Artist", "Album")];

    let _ = app.update(crate::app_message::Message::Queue(QueueMessage::SlotList(
        SlotListPageMessage::ActivateCenter(false),
    )));

    assert!(app.library.progressive_queue_generation.is_current(chain));
    assert_eq!(app.library.queue_loading_total(), Some(500));
}

/// Enter set to Append and Play, a running Songs load, a station on air.
fn append_and_play_app() -> (crate::Nokkvi, u64) {
    let (mut app, chain) = app_with_running_songs_load();
    app.settings.enter_behavior = nokkvi_data::types::player_settings::EnterBehavior::AppendAndPlay;
    seed_radio_playback(&mut app);
    (app, chain)
}

fn assert_append_kept_the_load(app: &crate::Nokkvi, chain: u64, path: &str) {
    assert!(
        app.library.progressive_queue_generation.is_current(chain),
        "{path}: Append and Play only appends, so the Songs load must keep going"
    );
    assert_eq!(app.library.queue_loading_total(), Some(500), "{path}");
    assert!(
        app.active_playback.is_queue(),
        "{path}: Append and Play starts queue playback, so it leaves radio mode"
    );
}

#[test]
fn append_and_play_keeps_the_songs_load_running_in_every_view() {
    use crate::{
        app_message::Message,
        views::{AlbumsMessage, ArtistsMessage, GenresMessage, PlaylistsMessage, SongsMessage},
        widgets::SlotListPageMessage::ActivateCenter,
    };

    let (mut app, chain) = append_and_play_app();
    seed_albums(&mut app, vec![make_album("a1", "Album 1", "Artist")]);
    let _ = app.update(Message::Albums(AlbumsMessage::SlotList(ActivateCenter(
        false,
    ))));
    assert_append_kept_the_load(&app, chain, "Albums");

    let (mut app, chain) = append_and_play_app();
    seed_artists(&mut app, vec![make_artist("ar1", "Artist 1")]);
    let _ = app.update(Message::Artists(ArtistsMessage::SlotList(ActivateCenter(
        false,
    ))));
    assert_append_kept_the_load(&app, chain, "Artists");

    let (mut app, chain) = append_and_play_app();
    seed_genres(&mut app, vec![make_genre("g1", "Ambient")]);
    let _ = app.update(Message::Genres(GenresMessage::SlotList(ActivateCenter(
        false,
    ))));
    assert_append_kept_the_load(&app, chain, "Genres");

    let (mut app, chain) = append_and_play_app();
    app.library
        .playlists
        .set_from_vec(vec![make_test_playlist("p1", "Playlist 1")]);
    let _ = app.update(Message::Playlists(PlaylistsMessage::SlotList(
        ActivateCenter(false),
    )));
    assert_append_kept_the_load(&app, chain, "Playlists");

    let (mut app, chain) = append_and_play_app();
    seed_songs(&mut app, songs_indexed(1));
    let _ = app.update(Message::Songs(SongsMessage::SlotList(ActivateCenter(
        false,
    ))));
    assert_append_kept_the_load(&app, chain, "Songs");
}

#[test]
fn stale_chain_done_leaves_the_newer_loads_count() {
    let (mut app, stale_chain) = app_with_running_songs_load();
    let _newer_chain = app.library.start_progressive_queue_load(50);

    let _ = app.update(crate::app_message::Message::ProgressiveQueueDone {
        generation: stale_chain,
    });

    assert_eq!(
        app.library.queue_loading_total(),
        Some(50),
        "a superseded chain finishing must not clear the running chain's count"
    );
}

#[test]
fn logout_stops_a_running_songs_load() {
    // The chain's in-flight task holds a clone of the counter; a fresh
    // counter would leave that clone current and let the page append.
    let _sse = super::sse_slot_guard();
    let (mut app, chain) = app_with_running_songs_load();
    let task_copy = app.library.progressive_queue_generation.clone();

    let _ = app.reset_session_state(crate::update::components::SessionEnd::Ended);

    assert!(!task_copy.is_current(chain));
    let next_chain = app.library.progressive_queue_generation.bump();
    assert!(
        task_copy.is_current(next_chain) && next_chain > chain,
        "the new session keeps counting on the same counter, never reusing a generation"
    );
}

// ============================================================================
// Browsing-panel Enter adds to the queue: radio and the header stay put
// ============================================================================

/// Split view open, a station streaming, a playlist header on the queue.
fn radio_app_with_browsing_panel() -> crate::Nokkvi {
    let mut app = test_app();
    app.browsing_panel = Some(crate::views::BrowsingPanel::new());
    seed_radio_playback(&mut app);
    app.active_playlist_info = Some(make_playlist_ctx());
    app
}

fn assert_add_left_playback_alone(app: &crate::Nokkvi, path: &str) {
    assert!(
        app.active_playback.is_radio(),
        "{path}: adding to the queue must not leave radio mode while the station plays"
    );
    assert!(
        app.active_playlist_info.is_some(),
        "{path}: adding to the queue must keep the playlist header, like Add to Queue does"
    );
}

fn activate_center(msg: crate::app_message::Message, app: &mut crate::Nokkvi) {
    let _ = app.update(msg);
}

#[test]
fn browsing_panel_albums_enter_adds_without_leaving_radio() {
    use crate::{views::AlbumsMessage, widgets::SlotListPageMessage};
    let mut app = radio_app_with_browsing_panel();
    seed_albums(&mut app, vec![make_album("a1", "Album 1", "Artist")]);
    activate_center(
        crate::app_message::Message::Albums(AlbumsMessage::SlotList(
            SlotListPageMessage::ActivateCenter(false),
        )),
        &mut app,
    );
    assert_add_left_playback_alone(&app, "Albums");
}

#[test]
fn browsing_panel_artists_enter_adds_without_leaving_radio() {
    use crate::{views::ArtistsMessage, widgets::SlotListPageMessage};
    let mut app = radio_app_with_browsing_panel();
    seed_artists(&mut app, vec![make_artist("ar1", "Artist 1")]);
    activate_center(
        crate::app_message::Message::Artists(ArtistsMessage::SlotList(
            SlotListPageMessage::ActivateCenter(false),
        )),
        &mut app,
    );
    assert_add_left_playback_alone(&app, "Artists");
}

#[test]
fn browsing_panel_genres_enter_adds_without_leaving_radio() {
    use crate::{views::GenresMessage, widgets::SlotListPageMessage};
    let mut app = radio_app_with_browsing_panel();
    seed_genres(&mut app, vec![make_genre("g1", "Ambient")]);
    activate_center(
        crate::app_message::Message::Genres(GenresMessage::SlotList(
            SlotListPageMessage::ActivateCenter(false),
        )),
        &mut app,
    );
    assert_add_left_playback_alone(&app, "Genres");
}

#[test]
fn browsing_panel_playlists_enter_adds_without_leaving_radio() {
    use crate::{views::PlaylistsMessage, widgets::SlotListPageMessage};
    let mut app = radio_app_with_browsing_panel();
    app.library
        .playlists
        .set_from_vec(vec![make_test_playlist("p1", "Playlist 1")]);
    activate_center(
        crate::app_message::Message::Playlists(PlaylistsMessage::SlotList(
            SlotListPageMessage::ActivateCenter(false),
        )),
        &mut app,
    );
    assert_add_left_playback_alone(&app, "Playlists");
}

#[test]
fn browsing_panel_songs_enter_adds_without_leaving_radio() {
    use crate::{views::SongsMessage, widgets::SlotListPageMessage};
    let mut app = radio_app_with_browsing_panel();
    seed_songs(&mut app, songs_indexed(1));
    activate_center(
        crate::app_message::Message::Songs(SongsMessage::SlotList(
            SlotListPageMessage::ActivateCenter(false),
        )),
        &mut app,
    );
    assert_add_left_playback_alone(&app, "Songs");
}

#[test]
fn enter_in_a_full_library_view_plays_even_with_the_panel_left_open() {
    // The split view renders only on the Queue view; the panel survives a
    // switch to another view. Enter in the full Albums view must play.
    use crate::{views::AlbumsMessage, widgets::SlotListPageMessage};
    let mut app = radio_app_with_browsing_panel();
    app.current_view = View::Albums;
    seed_albums(&mut app, vec![make_album("a1", "Album 1", "Artist")]);

    activate_center(
        crate::app_message::Message::Albums(AlbumsMessage::SlotList(
            SlotListPageMessage::ActivateCenter(false),
        )),
        &mut app,
    );

    assert!(
        app.active_playback.is_queue(),
        "a full-view Enter is a play, so it leaves radio mode"
    );
    assert!(
        app.active_playlist_info.is_none(),
        "a full-view Enter replaces the queue"
    );
}

#[test]
fn browsing_panel_album_track_enter_adds_without_leaving_radio() {
    use crate::{views::AlbumsMessage, widgets::SlotListPageMessage};
    let mut app = radio_app_with_browsing_panel();
    seed_albums(&mut app, vec![make_album("a1", "Album 1", "Artist")]);
    expand_albums_with(&mut app, "a1", vec![make_song("t1", "Track", "Artist")]);
    app.albums_page.common.slot_list.selected_offset = Some(1);
    activate_center(
        crate::app_message::Message::Albums(AlbumsMessage::SlotList(
            SlotListPageMessage::ActivateCenter(false),
        )),
        &mut app,
    );
    assert_add_left_playback_alone(&app, "Albums track");
}

#[test]
fn browsing_panel_artist_album_enter_adds_without_leaving_radio() {
    use crate::{views::ArtistsMessage, widgets::SlotListPageMessage};
    let mut app = radio_app_with_browsing_panel();
    seed_artists(&mut app, vec![make_artist("ar1", "Artist 1")]);
    expand_artists_with(
        &mut app,
        "ar1",
        vec![make_album("a1", "Album 1", "Artist 1")],
    );
    app.artists_page.common.slot_list.selected_offset = Some(1);
    activate_center(
        crate::app_message::Message::Artists(ArtistsMessage::SlotList(
            SlotListPageMessage::ActivateCenter(false),
        )),
        &mut app,
    );
    assert_add_left_playback_alone(&app, "Artists album");
}

#[test]
fn browsing_panel_genre_album_enter_adds_without_leaving_radio() {
    use crate::{views::GenresMessage, widgets::SlotListPageMessage};
    let mut app = radio_app_with_browsing_panel();
    seed_genres(&mut app, vec![make_genre("g1", "Ambient")]);
    expand_genres_with(&mut app, "g1", vec![make_album("a1", "Album 1", "Artist")]);
    app.genres_page.common.slot_list.selected_offset = Some(1);
    activate_center(
        crate::app_message::Message::Genres(GenresMessage::SlotList(
            SlotListPageMessage::ActivateCenter(false),
        )),
        &mut app,
    );
    assert_add_left_playback_alone(&app, "Genres album");
}

// ============================================================================
// redirect_play_to_queue_in_browsing_panel (components.rs)
// ============================================================================

#[test]
fn redirect_play_returns_none_when_browsing_panel_closed() {
    // Single-pane play actions must NOT be redirected — the caller proceeds
    // to its normal "replace queue" play flow.
    let mut app = test_app();
    assert!(app.browsing_panel.is_none());

    let mut add_fired = false;
    let mut insert_fired = false;
    let task = app.redirect_play_to_queue_in_browsing_panel(
        View::Albums,
        |_app| {
            add_fired = true;
            iced::Task::none()
        },
        |_app, _pos| {
            insert_fired = true;
            iced::Task::none()
        },
    );

    assert!(task.is_none(), "no redirect without browsing panel");
    assert!(!add_fired, "add closure must not fire when closed");
    assert!(!insert_fired, "insert closure must not fire when closed");
}

#[test]
fn redirect_play_invokes_add_when_no_pending_insert() {
    // Browsing panel open, no drag-drop position → append branch.
    let mut app = test_app();
    app.browsing_panel = Some(crate::views::BrowsingPanel::new());
    app.cross_pane_drag.pending_queue_insert_position = None;

    let mut add_fired = false;
    let mut insert_fired = false;
    let task = app.redirect_play_to_queue_in_browsing_panel(
        View::Albums,
        |_app| {
            add_fired = true;
            iced::Task::none()
        },
        |_app, _pos| {
            insert_fired = true;
            iced::Task::none()
        },
    );

    assert!(task.is_some(), "browsing-panel redirect must return Some");
    assert!(
        add_fired,
        "add closure must run when no insert position pending"
    );
    assert!(!insert_fired, "insert closure must NOT run");
}

// ============================================================================
// find_current_rating (components.rs)
// ============================================================================

#[test]
fn find_current_rating_returns_zero_on_miss() {
    // Optimistic rating updates need the prior value to revert on API
    // failure. When the id isn't in the slice, the helper must return 0
    // (the prior contract before the lookup was lifted from 4 inline sites).
    use crate::Nokkvi;

    let mut song = make_song("s1", "Song 1", "Artist");
    song.rating = Some(4);
    let items = vec![song];

    let rating = Nokkvi::find_current_rating(&items, "missing-id", |s| s.id.as_str(), |s| s.rating);

    assert_eq!(
        rating, 0,
        "miss must default to 0 — the inline `.unwrap_or(0)` contract"
    );
}

#[test]
fn find_current_rating_returns_rating_on_hit() {
    use crate::Nokkvi;

    let mut song = make_song("s1", "Song 1", "Artist");
    song.rating = Some(4);
    let items = vec![song, make_song("s2", "Song 2", "Artist")];

    let rating = Nokkvi::find_current_rating(&items, "s1", |s| s.id.as_str(), |s| s.rating);

    assert_eq!(rating, 4, "hit must return the item's rating");
}

#[test]
fn find_current_rating_unrated_item_returns_zero() {
    // Item is found but its rating is None → still 0 (the `.and_then` →
    // `.unwrap_or(0)` chain in the original).
    use crate::Nokkvi;

    let song = make_song("s1", "Song 1", "Artist"); // rating defaults to None
    let items = vec![song];

    let rating = Nokkvi::find_current_rating(&items, "s1", |s| s.id.as_str(), |s| s.rating);

    assert_eq!(rating, 0, "unrated item must yield 0 — same as miss");
}

// ============================================================================
// play_batch_task (components.rs)
// ============================================================================

#[test]
fn play_batch_task_clears_active_playlist() {
    // play_batch_task replaces the queue → the loaded-playlist header must
    // be cleared so it doesn't outlive the playlist it was named after.
    let mut app = test_app();
    app.active_playlist_info = Some(make_playlist_ctx());

    let payload = nokkvi_data::types::batch::BatchPayload::new().with_item(
        nokkvi_data::types::batch::BatchItem::Album("a1".to_string()),
    );
    let _task = app.play_batch_task(payload, false);

    assert!(
        app.active_playlist_info.is_none(),
        "play_batch_task must clear active_playlist_info — the queue is being replaced"
    );
}

/// The plain-activate (Enter/click) shuffle directive resolves from the
/// `enter_shuffle` setting, with `force_shuffle` (Ctrl+Enter) overriding it and
/// `anchored` selecting AnchorFirst. This is the observable seam the play
/// handlers consult (the wrapper directive itself is closure-buried).
#[test]
fn activate_shuffle_directive_resolves_from_setting_and_force() {
    use nokkvi_data::types::OneShotShuffle;

    let mut app = test_app();

    // Setting off, no force → linear.
    app.settings.enter_shuffle = false;
    assert_eq!(
        app.activate_shuffle_directive(false, false),
        OneShotShuffle::None
    );
    assert_eq!(
        app.activate_shuffle_directive(false, true),
        OneShotShuffle::None
    );

    // Setting off, force (Ctrl+Enter) → always Full, even on a clicked track
    // (explicit surfaces are unanchored — Q4).
    assert_eq!(
        app.activate_shuffle_directive(true, false),
        OneShotShuffle::Full
    );
    assert_eq!(
        app.activate_shuffle_directive(true, true),
        OneShotShuffle::Full
    );

    // Setting on → plain activate shuffles.
    app.settings.enter_shuffle = true;
    assert_eq!(
        app.activate_shuffle_directive(false, false),
        OneShotShuffle::Full
    );
    assert_eq!(
        app.activate_shuffle_directive(false, true),
        OneShotShuffle::AnchorFirst
    );
}

#[test]
fn redirect_play_invokes_insert_and_consumes_position() {
    // Browsing panel open with a drag-drop position → insert branch, AND
    // the position is consumed via `take()` so the next play sees None.
    let mut app = test_app();
    app.browsing_panel = Some(crate::views::BrowsingPanel::new());
    app.cross_pane_drag.pending_queue_insert_position = Some(3);

    let mut add_fired = false;
    let mut received_pos: Option<usize> = None;
    let task = app.redirect_play_to_queue_in_browsing_panel(
        View::Albums,
        |_app| {
            add_fired = true;
            iced::Task::none()
        },
        |_app, pos| {
            received_pos = Some(pos);
            iced::Task::none()
        },
    );

    assert!(task.is_some(), "browsing-panel redirect must return Some");
    assert!(!add_fired, "add closure must NOT run");
    assert_eq!(
        received_pos,
        Some(3),
        "insert closure receives the position"
    );
    assert!(
        app.cross_pane_drag.pending_queue_insert_position.is_none(),
        "pending_queue_insert_position must be consumed via take()"
    );
}

// ============================================================================
// PlayPlaylistFromTrack prologue (I9 — update/playlists.rs)
// ============================================================================
//
// The from-track play arm must run the same prologue as its album sibling
// (`AlbumsAction::PlayAlbumFromTrack`): `guard_play_action()` (radio→queue
// transition) then `enter_new_playback_context()` (clears a
// stale `queue_loading_target`), BEFORE it sets `active_playlist_info`.

fn make_test_playlist(id: &str, name: &str) -> nokkvi_data::backend::playlists::PlaylistUIViewData {
    nokkvi_data::backend::playlists::PlaylistUIViewData {
        is_starred: false,
        rating: None,
        id: id.to_string(),
        name: name.to_string(),
        comment: String::new(),
        duration: 0.0,
        song_count: 1,
        owner_name: String::new(),
        public: false,
        updated_at: String::new(),
        artwork_album_ids: vec![],
        uploaded_image: None,
        is_smart: false,
        rules: None,
        evaluated_at: None,
        is_file_backed: false,
        sync: false,
        owner_id: String::new(),
        searchable_lower: name.to_lowercase(),
        image: Default::default(),
    }
}

/// Seed one playlist `p1` expanded with one child track and center the
/// playlists slot list on the child so `ActivateCenter` resolves to
/// `PlayPlaylistFromTrack("p1", 0)`. Flattened layout is `[p1=0, t1=1]`;
/// `selected_offset = Some(1)` forces the effective center onto the child.
fn seed_expanded_playlist_centered_on_child(app: &mut crate::Nokkvi) {
    app.library
        .playlists
        .append_page(vec![make_test_playlist("p1", "Playlist One")], 1);
    expand_playlists_with(app, "p1", vec![make_song("t1", "Track One", "Artist")]);
    app.playlists_page.common.slot_list.selected_offset = Some(1);
}

fn activate_center_on_playlists(app: &mut crate::Nokkvi) {
    use crate::{views::PlaylistsMessage, widgets::SlotListPageMessage};
    let _ = app.update(crate::app_message::Message::Playlists(
        PlaylistsMessage::SlotList(SlotListPageMessage::ActivateCenter(false)),
    ));
}

#[test]
fn play_playlist_from_track_transitions_radio_to_queue() {
    use crate::state::{ActivePlayback, RadioPlaybackState};

    let mut app = test_app();
    seed_expanded_playlist_centered_on_child(&mut app);
    app.active_playback = ActivePlayback::Radio(RadioPlaybackState {
        station: nokkvi_data::types::radio_station::RadioStation {
            id: "r1".into(),
            name: "Test".into(),
            stream_url: "http://example.invalid/stream".into(),
            home_page_url: None,
            cover_art: None,
        },
        icy_artist: None,
        icy_title: None,
        icy_url: None,
    });

    activate_center_on_playlists(&mut app);

    assert!(
        app.active_playback.is_queue(),
        "playing a playlist from a track must transition active radio back to queue mode \
         (guard_play_action prologue)"
    );
}

#[test]
fn play_playlist_from_track_clears_stale_queue_loading_target() {
    let mut app = test_app();
    seed_expanded_playlist_centered_on_child(&mut app);
    app.library.start_progressive_queue_load(5);

    activate_center_on_playlists(&mut app);

    assert!(
        app.library.queue_loading_total().is_none(),
        "playing a playlist from a track must clear the stale queue_loading_target \
         (enter_new_playback_context prologue)"
    );
}

#[test]
fn play_playlist_from_track_during_edit_proceeds_and_sets_banner() {
    use nokkvi_data::types::playlist_edit::PlaylistEditState;

    use crate::state::PlaylistEditorState;

    let mut app = test_app();
    seed_expanded_playlist_centered_on_child(&mut app);
    app.active_playlist_info = Some(make_playlist_ctx());
    app.playlist_editor = Some(PlaylistEditorState::new(PlaylistEditState::new(
        "pl_42".into(),
        "Sunday Set".into(),
        String::new(),
        false,
        Vec::new(),
    )));

    activate_center_on_playlists(&mut app);

    // The editor's buffer is decoupled from the queue, so a play is no longer
    // blocked during an edit — it proceeds and re-points the banner at the played
    // playlist, exactly like the no-edit case.
    assert_eq!(
        app.active_playlist_info.as_ref().map(|ctx| ctx.id.as_str()),
        Some("p1"),
        "an edit-mode from-track play now proceeds and sets the banner to the played playlist"
    );
}

#[test]
fn play_playlist_from_track_sets_active_playlist_info_when_unblocked() {
    // Regression guard on the prologue ordering: enter_new_playback_context()
    // NULLs active_playlist_info, so it MUST run before the set+persist. A
    // normal (no-radio / no-edit) play must end with the banner pointing at the
    // played playlist — reversing the order would leave it None.
    let mut app = test_app();
    seed_expanded_playlist_centered_on_child(&mut app);

    activate_center_on_playlists(&mut app);

    assert_eq!(
        app.active_playlist_info.as_ref().map(|ctx| ctx.id.as_str()),
        Some("p1"),
        "an unblocked from-track play must set the banner to the played playlist \
         (set+persist runs after enter_new_playback_context)"
    );
}

// Queue-add toasts count the songs a batch resolved to
// ============================================================================

#[test]
fn queue_add_toasts_count_songs_with_the_right_plural() {
    // A whole playlist or album is one batch item, so the old toast read
    // "Added 1 items to queue" for any number of songs.
    use crate::update::components::{songs_added_text, songs_inserted_text};
    assert_eq!(songs_added_text(1), "Added 1 song to queue");
    assert_eq!(songs_added_text(12), "Added 12 songs to queue");
    // The position is the 0-based drop slot, shown 1-based.
    assert_eq!(songs_inserted_text(1, 0), "Inserted 1 song at position 1");
    assert_eq!(songs_inserted_text(7, 4), "Inserted 7 songs at position 5");
}

// Text-input focus (widgets::focus_text_input)
// ============================================================================

/// iced 0.15 focuses a text input without moving its caret, and a field the
/// view rebuilt with text in it (a view switch, a reopened login screen)
/// starts with the caret at the front, so `/` and then typing landed before
/// the query. Focus reaches a text input only through the `widgets` helpers,
/// which also move the caret to the end. Two bare focus calls stay:
/// `unfocus_all`'s sentinel (no input to put a caret in) and the rules
/// editor's JSON `text_editor`, whose caret lives in app state and survives a
/// rebuild.
#[test]
fn text_inputs_take_focus_with_the_caret_at_the_end() {
    const NEEDLE: &str = concat!("operation::", "focus");
    const ALLOWED: [&str; 2] = [
        "operation::focus(\"__unfocus_all__\")",
        "operation::focus(RULES_JSON_EDITOR_ID)",
    ];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let src = root.join("src");
    // The helpers' home, and this file, whose allow-list quotes the calls.
    let skipped = [src.join("widgets").join("mod.rs"), root.join(file!())];
    let mut stray = Vec::new();
    let mut dirs = vec![src];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") || skipped.contains(&path) {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for (i, line) in text.lines().enumerate() {
                let code = line.trim_start();
                if code.starts_with("//")
                    || !code.contains(NEEDLE)
                    || ALLOWED.iter().any(|allowed| code.contains(allowed))
                {
                    continue;
                }
                stray.push(format!("{}:{}: {code}", path.display(), i + 1));
            }
        }
    }
    stray.sort();
    assert!(
        stray.is_empty(),
        "focus text inputs through widgets::focus_text_input / \
         focus_adjacent_text_input:\n{}",
        stray.join("\n")
    );
}

/// The queue-replacing play prologue (`guard_play_action` +
/// `enter_new_playback_context`, the attempt bookkeeping and the radio
/// hand-back on failure) lives in `queue_play_task` / `queue_play_task_with`
/// alone. Fifteen handlers once copied the first two lines and lost the rest;
/// the next copy would drift again.
#[test]
fn the_play_prologue_is_not_copied() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let home = src.join("update").join("components").join("mod.rs");
    let tests = src.join("update").join("tests");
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
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if path.extension().is_none_or(|e| e != "rs")
                || path == home
                || name.starts_with("tests_")
            {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            // Clear Queue cancels the progressive load without playing.
            let clears_queue = path.ends_with("hotkeys/queue.rs");
            for (i, line) in text.lines().enumerate() {
                if line.trim_start().starts_with("//") {
                    continue;
                }
                let copied = line.contains(".enter_new_playback_context()")
                    || (!clears_queue && line.contains(".cancel_progressive_queue_load()"));
                if copied {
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
        "the play prologue is copied outside queue_play_task: {stray:?}"
    );
}
