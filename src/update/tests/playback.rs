//! Tests for playback transport, modes, volume, and crossfade update handlers.

use crate::{app_message::PlaybackStateUpdate, state::StreamOrigin, test_helpers::*};

// ============================================================================
// Mode Flag Handlers (playback.rs)
// ============================================================================

#[test]
fn random_toggled_sets_flag() {
    let mut app = test_app();
    assert!(!app.modes.random);

    let _ = app.handle_random_toggled(true);
    assert!(app.modes.random);

    let _ = app.handle_random_toggled(false);
    assert!(!app.modes.random);
}

#[test]
fn repeat_toggled_sets_both_flags() {
    let mut app = test_app();
    assert!(!app.modes.repeat);
    assert!(!app.modes.repeat_queue);

    let _ = app.handle_repeat_toggled(true, false);
    assert!(app.modes.repeat);
    assert!(!app.modes.repeat_queue);

    let _ = app.handle_repeat_toggled(true, true);
    assert!(app.modes.repeat);
    assert!(app.modes.repeat_queue);

    let _ = app.handle_repeat_toggled(false, false);
    assert!(!app.modes.repeat);
    assert!(!app.modes.repeat_queue);
}

#[test]
fn consume_toggled_sets_flag() {
    let mut app = test_app();
    assert!(!app.modes.consume);

    let _ = app.handle_consume_toggled(true);
    assert!(app.modes.consume);

    let _ = app.handle_consume_toggled(false);
    assert!(!app.modes.consume);
}

// ============================================================================
// Playback State Machine (playback.rs)
// ============================================================================

pub(super) fn make_playback_update() -> PlaybackStateUpdate {
    PlaybackStateUpdate {
        position: 42,
        position_ms: 42_000,
        duration: 200,
        playing: true,
        paused: false,
        title: "Test Song".to_string(),
        artist: "Test Artist".to_string(),
        album: "Test Album".to_string(),
        art_url: None,
        cover: crate::services::mpris_art_writer::CoverFile::None,
        engine_on_item: true,
        engine_loaded: true,
        announced_row_gone: None,
        read_at: std::time::Instant::now(),
        random: true,
        repeat: false,
        repeat_queue: false,
        consume: false,
        current_index: Some(0),
        current_entry_id: Some(0),
        song_id: Some("song_1".to_string()),
        format_suffix: "flac".to_string(),
        sample_rate: 44100,
        current_stream_bit_perfect: false,
        bitrate: 1411,
        seekable: true,
        live_transcode: false,
        stream_origin: StreamOrigin::OriginalFile,
        live_icy_metadata: None,
        bpm: None,
        seek_epoch: 0,
        next_track_epoch: 0,
        seek_failure: None,
        stream_lost: false,
        autoplay_runway: None,
        queue_ran_out_epoch: 0,
        stream_status: crate::state::StreamStatus::default(),
        station_id: None,
    }
}

pub(super) fn radio_playing(id: &str) -> crate::state::ActivePlayback {
    crate::state::ActivePlayback::Radio(crate::state::RadioPlaybackState {
        station: nokkvi_data::types::radio_station::RadioStation {
            id: id.into(),
            name: id.into(),
            stream_url: format!("http://{id}"),
            home_page_url: None,
            cover_art: None,
        },
        icy_artist: None,
        icy_title: None,
        icy_url: None,
    })
}

/// Gap-2 guard: if the user switched stations between the tick being built
/// (`song_id` = the tick's station) and this update being processed, the stale
/// ICY must NOT be applied to the now-active station — no title, no art capture.
#[test]
fn radio_icy_dropped_when_station_switched_during_update_gap() {
    let mut app = test_app();
    app.active_playback = radio_playing("B"); // now playing B
    let mut update = make_playback_update();
    update.song_id = Some("A".into()); // tick was built for the PREVIOUS station A
    update.live_icy_metadata =
        Some("StreamTitle='Stale Artist - Stale Song';StreamUrl='http://stale/art.jpg';".into());

    let _ = app.handle_playback_state_updated(update);

    let crate::state::ActivePlayback::Radio(state) = &app.active_playback else {
        panic!("expected radio playback");
    };
    assert_eq!(state.icy_title, None, "stale ICY title must not apply to B");
    assert_eq!(state.icy_artist, None);
    assert!(
        app.artwork.radio_icy_captured.is_empty(),
        "no stale art capture for the switched-to station"
    );
}

/// Counterpart: when the tick's `song_id` matches the active station, the ICY
/// title/artist apply through the gate. The art-capture dedup record is written
/// only with a backend session (finding 8); `test_app` has none, so it stays
/// empty here — the title/artist path is what the matching gate governs.
#[test]
fn radio_icy_applied_when_station_matches_tick() {
    let mut app = test_app();
    app.active_playback = radio_playing("B");
    let mut update = make_playback_update();
    update.song_id = Some("B".into()); // tick matches the active station
    update.live_icy_metadata =
        Some("StreamTitle='Now Artist - Now Song';StreamUrl='http://now/art.jpg';".into());

    let _ = app.handle_playback_state_updated(update);

    let crate::state::ActivePlayback::Radio(state) = &app.active_playback else {
        panic!("expected radio playback");
    };
    assert_eq!(state.icy_title.as_deref(), Some("Now Song"));
    assert_eq!(state.icy_artist.as_deref(), Some("Now Artist"));
    assert!(
        app.artwork.radio_icy_captured.is_empty(),
        "no session ⇒ art capture not recorded (re-attempts once a session exists)"
    );
}

/// The ICY artist and title station "B" holds after ticks carrying `payloads`
/// in turn.
fn radio_icy_after(payloads: &[&str]) -> (Option<String>, Option<String>) {
    let mut app = test_app();
    app.active_playback = radio_playing("B");
    for payload in payloads {
        let mut update = make_playback_update();
        update.song_id = Some("B".into());
        update.live_icy_metadata = Some((*payload).to_string());
        let _ = app.handle_playback_state_updated(update);
    }
    let crate::state::ActivePlayback::Radio(state) = &app.active_playback else {
        panic!("expected radio playback");
    };
    (state.icy_artist.clone(), state.icy_title.clone())
}

/// A station that sends an empty title (talk, an ad break, one that never
/// names its tracks) has no title: MPRIS and the Discord status read a `None`
/// as "show the station's name". Stored as `Some("")`, MPRIS published a blank
/// title and the Discord status went away while the stream played.
#[test]
fn an_empty_radio_stream_title_is_no_title() {
    assert_eq!(radio_icy_after(&["StreamTitle='';"]), (None, None));
    assert_eq!(
        radio_icy_after(&["StreamTitle='';StreamUrl='http://now/art.jpg';"]),
        (None, None)
    );
    assert_eq!(radio_icy_after(&["StreamTitle='   ';"]), (None, None));
}

/// The title a station named before it went quiet does not linger.
#[test]
fn a_radio_stream_title_that_goes_empty_drops_the_last_one() {
    assert_eq!(
        radio_icy_after(&["StreamTitle='Now Artist - Now Song';", "StreamTitle='';"]),
        (None, None)
    );
}

/// Half a title keeps the half the station sent.
#[test]
fn a_radio_stream_title_missing_one_side_keeps_the_other() {
    assert_eq!(
        radio_icy_after(&["StreamTitle='Now Artist - ';"]),
        (Some("Now Artist".to_string()), None)
    );
    assert_eq!(
        radio_icy_after(&["StreamTitle=' - Now Song';"]),
        (None, Some("Now Song".to_string()))
    );
}

#[test]
fn playback_state_updated_maps_fields() {
    let mut app = test_app();
    let update = make_playback_update();

    let _ = app.handle_playback_state_updated(update);

    assert_eq!(app.playback.position, 42);
    assert_eq!(app.playback.duration, 200);
    assert!(app.playback.playing);
    assert!(!app.playback.paused);
    assert_eq!(app.playback.title, "Test Song");
    assert_eq!(app.playback.artist, "Test Artist");
    assert_eq!(app.playback.album, "Test Album");
    assert_eq!(app.playback.format_suffix, "flac");
    assert_eq!(app.playback.sample_rate, 44100);
    assert!(app.modes.random);
    assert!(!app.modes.repeat);
}

#[test]
fn playback_state_updated_detects_song_change() {
    let mut app = test_app();
    // Simulate first song playing
    app.scrobble.tracked_song_id = Some("old_song".to_string());
    app.scrobble.listening_time = 10.0;

    let update = make_playback_update(); // song_id = "song_1" (different)
    let _ = app.handle_playback_state_updated(update);

    // Scrobble state should be reset for new song
    assert_eq!(app.scrobble.tracked_song_id.as_deref(), Some("song_1"));
    assert_eq!(app.scrobble.listening_time, 0.0);
    assert!(!app.scrobble.submitted);
}

// ----------------------------------------------------------------------------
// Now-playing artwork warm seam (now_playing_artwork_to_warm)
//
// The MiniPlayer thumbnail (and the queue view's now-playing artwork tier) read
// the current track's album art from the large_artwork / album_art LRUs, which
// are warmed only by the slot-list VIEWPORT. When the playing track is filtered
// out of / scrolled away from the view, neither LRU holds its album_id and the
// thumbnail goes gray. `now_playing_artwork_to_warm()` names the album a
// song-change-driven warm must fetch to close that gap, independent of the
// viewport. These tests pin the predicate; the async fetch it gates needs
// `app_service`, so it is out of unit scope (asserted by reading the handler).
// ----------------------------------------------------------------------------

/// Build a throwaway image handle for seeding an artwork LRU. Contents are
/// irrelevant — the seam only checks album_id key membership.
fn blank_artwork_handle() -> iced::widget::image::Handle {
    iced::widget::image::Handle::from_bytes(vec![0u8; 64])
}

#[test]
fn now_playing_warm_needed_when_album_cold_in_both_lrus() {
    // The gray-box repro: playing track's album is in NEITHER LRU.
    let mut app = test_app();
    app.library.queue_songs = vec![make_queue_song("s1", "T", "A", "Alb")].into();
    app.scrobble.tracked_song_id = Some("s1".to_string());

    assert_eq!(
        app.now_playing_artwork_to_warm(),
        Some("album_s1".to_string()),
        "a now-playing album cached in neither LRU must be flagged for a warm"
    );
}

#[test]
fn now_playing_warm_skipped_when_large_artwork_cached() {
    let mut app = test_app();
    app.library.queue_songs = vec![make_queue_song("s1", "T", "A", "Alb")].into();
    app.scrobble.tracked_song_id = Some("s1".to_string());
    app.artwork
        .large_artwork
        .put("album_s1".to_string(), blank_artwork_handle());

    assert!(
        app.now_playing_artwork_to_warm().is_none(),
        "already-cached large art means no redundant warm"
    );
}

#[test]
fn now_playing_warm_skipped_when_only_mini_cached() {
    // CRITICAL discriminator: the mini-player paints the 80px album_art
    // fallback, so an album with only the mini cached is NOT a gray box. A
    // naive large-only gate would wrongly re-fetch here.
    let mut app = test_app();
    app.library.queue_songs = vec![make_queue_song("s1", "T", "A", "Alb")].into();
    app.scrobble.tracked_song_id = Some("s1".to_string());
    app.artwork
        .album_art
        .put("album_s1".to_string(), blank_artwork_handle());

    assert!(
        app.now_playing_artwork_to_warm().is_none(),
        "the 80px mini fallback already paints — warming again is wasted work"
    );
}

#[test]
fn now_playing_warm_none_for_radio_playback() {
    use crate::state::{ActivePlayback, RadioPlaybackState};

    let mut app = test_app();
    app.library.queue_songs = vec![make_queue_song("s1", "T", "A", "Alb")].into();
    app.scrobble.tracked_song_id = Some("s1".to_string());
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

    assert!(
        app.now_playing_artwork_to_warm().is_none(),
        "radio streams have no album-keyed art — never warm"
    );
}

#[test]
fn now_playing_warm_none_without_current_song() {
    let app = test_app();
    assert!(
        app.scrobble.tracked_song_id.is_none(),
        "precondition: no current song"
    );
    assert!(app.now_playing_artwork_to_warm().is_none());
}

#[test]
fn now_playing_warm_none_when_song_absent_from_queue() {
    // Guards against warming (or panicking) when tracked_song_id is not yet
    // projected into queue_songs.
    let mut app = test_app();
    app.library.queue_songs = vec![make_queue_song("s1", "T", "A", "Alb")].into();
    app.scrobble.tracked_song_id = Some("missing".to_string());

    assert!(app.now_playing_artwork_to_warm().is_none());
}

#[test]
fn song_change_resolves_new_cold_album_for_warm() {
    // Integration smoke: the warm seam composes with real post-song-change
    // handler state. After handle_playback_state_updated lands a new song,
    // tracked_song_id is the LANDED track (reset_for_new_song) and — with that
    // track's album cold in both LRUs — now_playing_artwork_to_warm() names that
    // album, the value the warm block dispatches on. (The async fetch needs
    // app_service, absent in test_app(), so the LRU stays cold; the per-predicate
    // resolution rules are pinned by the now_playing_warm_* unit tests above.)
    let mut app = test_app();
    app.library.queue_songs = vec![make_queue_song("song_1", "T", "A", "Alb")].into();
    app.scrobble.tracked_song_id = Some("old_song".to_string());

    let _ = app.handle_playback_state_updated(make_playback_update()); // song_id = "song_1"

    assert_eq!(app.scrobble.tracked_song_id.as_deref(), Some("song_1"));
    assert_eq!(
        app.now_playing_artwork_to_warm(),
        Some("album_song_1".to_string()),
        "after the song change the seam must name the NEW cold album"
    );
}

#[test]
fn focus_mirror_refreshes_on_same_index_entry_id_swap() {
    let mut app = test_app();
    // Prior queue recorded at index 0 with a now-stale entry_id (e.g. the
    // restored queue's reseeded id). A fresh queue swap (PlayGenre at index 0
    // when the prior queue was also at index 0) keeps the index unchanged but
    // allocates a new entry_id at that row.
    app.queue_current.index = Some(0);
    app.queue_current.entry_id = Some(99);
    app.scrobble.tracked_song_id = Some("song_1".to_string());

    let mut update = make_playback_update();
    update.current_index = Some(0);
    update.current_entry_id = Some(7);
    update.song_id = Some("song_1".to_string());

    let _ = app.handle_playback_state_updated(update);

    // The entry_id mirror that gates the now-playing breathing glow must track
    // the fresh row, not the stale prior value — otherwise the queue view's
    // `is_current` (entry_id AND song_id) fails and the now-playing row never
    // arms its glow + sheen until a real index change.
    assert_eq!(app.queue_current.entry_id, Some(7));
}

#[test]
fn playback_state_updated_same_song_no_reset() {
    let mut app = test_app();
    app.scrobble.tracked_song_id = Some("song_1".to_string());
    app.scrobble.listening_time = 50.0;
    app.scrobble.last_position = 50.0;

    let mut update = make_playback_update();
    update.position = 55;
    update.song_id = Some("song_1".to_string()); // same song
    let _ = app.handle_playback_state_updated(update);

    // Listening time should accumulate, not reset
    assert!(app.scrobble.listening_time > 50.0);
}

#[test]
fn playback_state_tracks_listening_time_forward() {
    let mut app = test_app();
    app.scrobble.tracked_song_id = Some("song_1".to_string());
    app.scrobble.last_position = 10.0;
    app.scrobble.listening_time = 0.0;

    let mut update = make_playback_update();
    update.position = 15; // 5 second forward delta
    update.song_id = Some("song_1".to_string());
    let _ = app.handle_playback_state_updated(update);

    assert!((app.scrobble.listening_time - 5.0).abs() < 0.1);
    assert_eq!(app.scrobble.last_position, 15.0);
}

#[test]
fn playback_state_ignores_seek_for_listening_time() {
    let mut app = test_app();
    app.scrobble.tracked_song_id = Some("song_1".to_string());
    app.scrobble.last_position = 10.0;
    app.scrobble.listening_time = 5.0;

    // Big jump = seek, should not count
    let mut update = make_playback_update();
    update.position = 150; // 140 second jump
    update.song_id = Some("song_1".to_string());
    let _ = app.handle_playback_state_updated(update);

    // Listening time should NOT have increased by 140
    assert!(app.scrobble.listening_time < 10.0);
    // Position should still be updated for next delta
    assert_eq!(app.scrobble.last_position, 150.0);
}

// Volume Handlers (playback.rs) — toast-on-change unification
// ============================================================================

#[test]
fn volume_changed_sets_state_and_pushes_toast() {
    let mut app = test_app();
    assert!(app.toast.toasts.is_empty());

    let _ = app.handle_volume_changed(0.42);

    assert!((app.settings.volume - 0.42).abs() < f32::EPSILON);
    let last = app
        .toast
        .toasts
        .back()
        .expect("a volume toast should have been pushed");
    assert_eq!(last.message, "Volume: 42%");
    assert!(last.right_aligned, "volume toast is right-aligned");
}

#[test]
fn sfx_volume_changed_sets_state_and_pushes_toast() {
    let mut app = test_app();
    assert!(app.toast.toasts.is_empty());

    let _ = app.handle_sfx_volume_changed(0.7);

    assert!((app.settings.sfx_volume - 0.7).abs() < f32::EPSILON);
    let last = app
        .toast
        .toasts
        .back()
        .expect("an sfx volume toast should have been pushed");
    assert_eq!(last.message, "SFX Volume: 70%");
    assert!(last.right_aligned, "sfx volume toast is right-aligned");
}

/// The toast says the volume the slider and the Settings row show: 0.53 is a
/// hair under 53 percent in an f32, and cut off it read "52%".
#[test]
fn a_volume_toast_rounds_to_the_nearest_percent() {
    let mut app = test_app();
    for hundredths in 0..=100_u8 {
        let volume = f32::from(hundredths) / 100.0;
        let _ = app.handle_sfx_volume_changed(volume);
        let said = app.toast.toasts.back().map(|toast| toast.message.clone());
        assert_eq!(said, Some(format!("SFX Volume: {hundredths}%")));
        let _ = app.handle_volume_committed(volume);
        let said = app.toast.toasts.back().map(|toast| toast.message.clone());
        assert_eq!(said, Some(format!("Volume: {hundredths}%")));
    }
}

/// UI Sounds Volume is a Settings row, and the player bar's slider or the wheel
/// over the Now Playing card's key can move it while Settings is open.
#[test]
fn sfx_volume_changed_refreshes_its_settings_row() {
    let mut app = test_app();
    app.settings_page.config_dirty = false;

    let _ = app.handle_sfx_volume_changed(0.7);

    assert!(app.settings_page.config_dirty);
}

#[test]
fn volume_committed_sets_state_and_pushes_toast() {
    let mut app = test_app();
    assert!(app.toast.toasts.is_empty());

    let _ = app.handle_volume_committed(0.42);

    assert!((app.settings.volume - 0.42).abs() < f32::EPSILON);
    let last = app
        .toast
        .toasts
        .back()
        .expect("a volume toast should have been pushed");
    assert_eq!(last.message, "Volume: 42%");
    assert!(last.right_aligned, "volume toast is right-aligned");
}

fn volume_saved(app: &mut crate::Nokkvi, result: Result<(), &str>) {
    let _ = app.update(crate::app_message::Message::Playback(
        crate::app_message::PlaybackMessage::VolumeSaved(result.map_err(str::to_string)),
    ));
}

fn volume_save_warnings(app: &crate::Nokkvi) -> usize {
    app.toast
        .toasts
        .iter()
        .filter(|t| t.level == nokkvi_data::types::toast::ToastLevel::Warning)
        .count()
}

#[test]
fn volume_save_failure_warns_with_the_error() {
    // The committed volume must reach disk (see handle_volume_committed), so a
    // failed save has to say so instead of vanishing.
    let mut app = test_app();

    volume_saved(&mut app, Err("database is locked"));

    let last = app
        .toast
        .toasts
        .back()
        .expect("a failed volume save should push a toast");
    assert_eq!(last.level, nokkvi_data::types::toast::ToastLevel::Warning);
    assert!(
        last.message.contains("volume") && last.message.contains("database is locked"),
        "the warning names the volume and the error: {:?}",
        last.message
    );
}

#[test]
fn volume_save_failures_warn_once_per_run() {
    // Every wheel notch saves, so a stuck database would otherwise cover each
    // "Volume: N%" readout with the same warning.
    let mut app = test_app();

    volume_saved(&mut app, Err("database is locked"));
    volume_saved(&mut app, Err("database is locked"));
    assert_eq!(
        volume_save_warnings(&app),
        1,
        "a run of failures warns once"
    );

    volume_saved(&mut app, Ok(()));
    volume_saved(&mut app, Err("disk full"));
    assert_eq!(
        volume_save_warnings(&app),
        2,
        "a failure after a successful save starts a new run"
    );
}

#[test]
fn volume_save_success_is_silent() {
    let mut app = test_app();

    volume_saved(&mut app, Ok(()));

    assert!(app.toast.toasts.is_empty(), "a saved volume needs no toast");
}

#[test]
fn volume_committed_advances_throttle_inside_blocked_window() {
    // Pin the bug fix: VolumeCommitted must always advance the persist throttle
    // (and dispatch the persist task) even when VolumeChanged would be throttled.
    // Otherwise drag-release values within 500ms of the click-open value
    // never reach disk and are lost on next launch.
    let mut app = test_app();

    // First change opens the throttle window — persists.
    let _ = app.handle_volume_changed(0.30);
    let t1 = app
        .playback
        .volume_persist_throttle
        .expect("throttle should be set after first VolumeChanged");

    // Subsequent VolumeChanged within 500ms is blocked — throttle stays put.
    let _ = app.handle_volume_changed(0.50);
    let t1b = app
        .playback
        .volume_persist_throttle
        .expect("throttle still set");
    assert_eq!(
        t1, t1b,
        "VolumeChanged inside the 500ms window does NOT advance the throttle"
    );

    // VolumeCommitted MUST force-advance the throttle (force-persist semantics).
    let _ = app.handle_volume_committed(0.70);
    let t2 = app
        .playback
        .volume_persist_throttle
        .expect("throttle still set");
    assert!(
        t2 > t1,
        "VolumeCommitted advances throttle even inside the blocked window — \
         this is the slider-drag persistence fix"
    );

    // Final in-memory volume reflects the released value (not the blocked
    // intermediate change).
    assert!((app.settings.volume - 0.70).abs() < f32::EPSILON);
}

#[test]
fn volume_committed_sets_throttle_when_previously_unset() {
    // Even on the first event in a session (throttle = None), VolumeCommitted
    // sets the throttle so subsequent rapid VolumeChanged events get the
    // expected cooldown.
    let mut app = test_app();
    assert!(app.playback.volume_persist_throttle.is_none());

    let _ = app.handle_volume_committed(0.55);

    assert!(
        app.playback.volume_persist_throttle.is_some(),
        "VolumeCommitted seeds the throttle from the unset state"
    );
}

#[test]
fn sfx_volume_changed_clamps_above_one() {
    let mut app = test_app();
    let _ = app.handle_sfx_volume_changed(1.5);
    assert!((app.settings.sfx_volume - 1.0).abs() < f32::EPSILON);
    assert_eq!(
        app.toast.toasts.back().map(|t| t.message.as_str()),
        Some("SFX Volume: 100%")
    );
}

// ============================================================================
// Crossfade Toggle (playback.rs)
// ============================================================================

#[test]
fn crossfade_toggle_flips_state() {
    let mut app = test_app();
    // A fresh install has it on; start from off.
    app.settings.crossfade_enabled = false;

    let _ = app.handle_toggle_crossfade();
    assert!(
        app.settings.crossfade_enabled,
        "first toggle should enable crossfade"
    );

    let _ = app.handle_toggle_crossfade();
    assert!(
        !app.settings.crossfade_enabled,
        "second toggle should disable crossfade"
    );
}

#[test]
fn crossfade_toggle_from_enabled() {
    let mut app = test_app();
    app.settings.crossfade_enabled = true;

    let _ = app.handle_toggle_crossfade();
    assert!(
        !app.settings.crossfade_enabled,
        "toggle from enabled should disable"
    );
}

#[test]
fn enabling_crossfade_clears_bit_perfect() {
    use nokkvi_data::types::player_settings::BitPerfectMode;
    let mut app = test_app();
    // Mutually exclusive modes: enabling crossfade forces bit-perfect Off.
    app.settings.bit_perfect = BitPerfectMode::Relaxed;
    app.settings.crossfade_enabled = false;

    let _ = app.handle_toggle_crossfade();
    assert!(
        app.settings.crossfade_enabled,
        "toggle should enable crossfade"
    );
    assert_eq!(
        app.settings.bit_perfect,
        BitPerfectMode::Off,
        "enabling crossfade must turn bit-perfect off (exclusive modes)"
    );

    // Disabling crossfade leaves bit-perfect alone (stays Off here).
    let _ = app.handle_toggle_crossfade();
    assert!(
        !app.settings.crossfade_enabled,
        "toggle should disable crossfade"
    );
    assert_eq!(app.settings.bit_perfect, BitPerfectMode::Off);
}

#[test]
fn cycling_bit_perfect_walks_off_strict_relaxed_off() {
    use nokkvi_data::types::player_settings::BitPerfectMode;
    let mut app = test_app();
    app.settings.bit_perfect = BitPerfectMode::Off;

    let _ = app.handle_toggle_bit_perfect();
    assert_eq!(app.settings.bit_perfect, BitPerfectMode::Strict);

    let _ = app.handle_toggle_bit_perfect();
    assert_eq!(app.settings.bit_perfect, BitPerfectMode::Relaxed);

    let _ = app.handle_toggle_bit_perfect();
    assert_eq!(app.settings.bit_perfect, BitPerfectMode::Off);
}

#[test]
fn cycling_bit_perfect_to_non_off_clears_crossfade() {
    use nokkvi_data::types::player_settings::BitPerfectMode;
    let mut app = test_app();
    // Crossfade on; cycling bit-perfect to a non-Off mode must turn it off
    // (exclusive modes). Relaxed then runs its own same-rate crossfade.
    app.settings.crossfade_enabled = true;
    app.settings.bit_perfect = BitPerfectMode::Off;

    // Off -> Strict clears crossfade.
    let _ = app.handle_toggle_bit_perfect();
    assert_eq!(app.settings.bit_perfect, BitPerfectMode::Strict);
    assert!(
        !app.settings.crossfade_enabled,
        "switching to a non-Off bit-perfect mode must turn crossfade off"
    );

    // Strict -> Relaxed: crossfade stays off (already cleared).
    let _ = app.handle_toggle_bit_perfect();
    assert_eq!(app.settings.bit_perfect, BitPerfectMode::Relaxed);
    assert!(!app.settings.crossfade_enabled);

    // Relaxed -> Off: bit-perfect off; crossfade is NOT auto-re-enabled.
    let _ = app.handle_toggle_bit_perfect();
    assert_eq!(
        app.settings.bit_perfect,
        BitPerfectMode::Off,
        "three cycles return to Off"
    );
    assert!(
        !app.settings.crossfade_enabled,
        "cycling back to Off must not auto-re-enable crossfade"
    );
}

#[test]
fn device_rate_probe_applies_when_engaged_and_rate_matches() {
    use crate::state::BitPerfectStatus;
    let mut app = test_app();
    app.playback.bit_perfect_engaged = true;
    app.playback.sample_rate = 96_000;
    app.playback.bit_perfect_probe_generation = crate::state::StaleDropGen::at(3);
    app.playback.bit_perfect_status = BitPerfectStatus::Off;

    // Probe (current generation) came back with the device clocked at the track
    // rate → Verified, and any holder name is cleared (not meaningful when ok).
    let _ = app.handle_bit_perfect_device_rate_probed(3, 96_000, Some(96_000), Some("Zen".into()));
    assert_eq!(app.playback.bit_perfect_status, BitPerfectStatus::Verified);
    assert_eq!(app.playback.bit_perfect_holder, None);

    // A different device rate → Resampled, carrying the real device rate AND the
    // app holding it (for the inline `· Zen`).
    let _ = app.handle_bit_perfect_device_rate_probed(3, 96_000, Some(48_000), Some("Zen".into()));
    assert_eq!(
        app.playback.bit_perfect_status,
        BitPerfectStatus::Resampled {
            device_rate: 48_000
        }
    );
    assert_eq!(app.playback.bit_perfect_holder.as_deref(), Some("Zen"));
}

#[test]
fn device_rate_probe_ignored_when_not_engaged() {
    use crate::state::BitPerfectStatus;
    let mut app = test_app();
    // Mode no longer engaged (e.g. toggled off since the probe was dispatched).
    app.playback.bit_perfect_engaged = false;
    app.playback.sample_rate = 96_000;
    app.playback.bit_perfect_status = BitPerfectStatus::Off;

    let _ = app.handle_bit_perfect_device_rate_probed(0, 96_000, Some(96_000), None);
    assert_eq!(
        app.playback.bit_perfect_status,
        BitPerfectStatus::Off,
        "a probe result must not resurrect the badge once the mode is off"
    );
}

#[test]
fn device_rate_probe_ignored_when_track_rate_changed() {
    use crate::state::BitPerfectStatus;
    let mut app = test_app();
    app.playback.bit_perfect_engaged = true;
    // The track changed (now 44.1k) after a 96k probe was dispatched.
    app.playback.sample_rate = 44_100;
    app.playback.bit_perfect_status = BitPerfectStatus::Unknown;

    let _ = app.handle_bit_perfect_device_rate_probed(0, 96_000, Some(96_000), None);
    assert_eq!(
        app.playback.bit_perfect_status,
        BitPerfectStatus::Unknown,
        "a stale probe (track rate changed) must not relabel the current track"
    );
}

#[test]
fn unreadable_probe_holds_at_unknown_for_one_grace_probe_then_settles_unverifiable() {
    use crate::state::BitPerfectStatus;
    let mut app = test_app();
    app.playback.bit_perfect_engaged = true;
    app.playback.sample_rate = 96_000;
    app.playback.bit_perfect_probe_generation = crate::state::StaleDropGen::at(5);
    // Fresh after a transition: hidden, grace streak reset.
    app.playback.bit_perfect_status = BitPerfectStatus::Unknown;
    app.playback.bit_perfect_unverifiable_streak = 0;

    // First probe right after the switch reads nothing (PipeWire is still
    // opening the hardware PCM). Hold at the hidden Unknown — no false flash.
    let _ = app.handle_bit_perfect_device_rate_probed(5, 96_000, None, None);
    assert_eq!(
        app.playback.bit_perfect_status,
        BitPerfectStatus::Unknown,
        "the first unreadable probe after a transition must not flash UNVERIFIED"
    );

    // Still unreadable on the next probe → settle to Unverifiable (genuine
    // Bluetooth / idle).
    let _ = app.handle_bit_perfect_device_rate_probed(5, 96_000, None, None);
    assert_eq!(
        app.playback.bit_perfect_status,
        BitPerfectStatus::Unverifiable,
        "a persistently unreadable sink settles to UNVERIFIED past the grace"
    );
}

#[test]
fn a_readable_probe_resets_the_unverifiable_grace_streak() {
    use crate::state::BitPerfectStatus;
    let mut app = test_app();
    app.playback.bit_perfect_engaged = true;
    app.playback.sample_rate = 96_000;
    app.playback.bit_perfect_probe_generation = crate::state::StaleDropGen::at(7);
    app.playback.bit_perfect_status = BitPerfectStatus::Unknown;

    // One unreadable probe builds the streak partway.
    let _ = app.handle_bit_perfect_device_rate_probed(7, 96_000, None, None);
    assert_eq!(app.playback.bit_perfect_unverifiable_streak, 1);

    // A good reading verifies AND zeroes the streak.
    let _ = app.handle_bit_perfect_device_rate_probed(7, 96_000, Some(96_000), None);
    assert_eq!(app.playback.bit_perfect_status, BitPerfectStatus::Verified);
    assert_eq!(app.playback.bit_perfect_unverifiable_streak, 0);

    // So a later single unreadable blip falls back to the hidden Unknown for the
    // grace window — it does NOT flip straight to UNVERIFIED.
    let _ = app.handle_bit_perfect_device_rate_probed(7, 96_000, None, None);
    assert_eq!(
        app.playback.bit_perfect_status,
        BitPerfectStatus::Unknown,
        "a single blip after verifying must re-earn the grace, not jump to UNVERIFIED"
    );
}

#[test]
fn settings_load_keeps_crossfade_when_bit_perfect_off() {
    // The load handler mirrors every theme atomic: serialize with the other
    // theme-mutating tests (THEME_MODE_LOCK).
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    use nokkvi_data::types::player_settings::{BitPerfectMode, LivePlayerSettings};
    let mut app = test_app();
    // The shipped default: crossfade on, bit-perfect off. Loading it leaves both
    // exactly as stored — no reconcile.
    let _ = app.handle_player_settings_loaded(LivePlayerSettings {
        crossfade_enabled: true,
        bit_perfect: BitPerfectMode::Off,
        ..Default::default()
    });
    assert!(
        app.settings.crossfade_enabled,
        "a crossfade-only config must survive a settings load untouched"
    );
    assert_eq!(app.settings.bit_perfect, BitPerfectMode::Off);
}

#[test]
fn settings_load_reconciles_both_on_bit_perfect_wins() {
    // The load handler mirrors every theme atomic: serialize with the other
    // theme-mutating tests (THEME_MODE_LOCK).
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    use nokkvi_data::types::player_settings::{BitPerfectMode, LivePlayerSettings};
    let mut app = test_app();
    // Crossfade and bit-perfect are mutually exclusive. A hand-edited / pre-
    // migration config with both on reconciles crossfade OFF on load (bit-perfect
    // wins, the non-default opt-in).
    let _ = app.handle_player_settings_loaded(LivePlayerSettings {
        crossfade_enabled: true,
        bit_perfect: BitPerfectMode::Relaxed,
        ..Default::default()
    });
    assert!(
        !app.settings.crossfade_enabled,
        "a both-on config must reconcile crossfade off"
    );
    assert_eq!(
        app.settings.bit_perfect,
        BitPerfectMode::Relaxed,
        "bit-perfect wins the reconciliation"
    );
}

#[test]
fn settings_load_keeps_crossfade_when_bit_perfect_off_after_migration() {
    // The load handler mirrors every theme atomic: serialize with the other
    // theme-mutating tests (THEME_MODE_LOCK).
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    use nokkvi_data::types::player_settings::{BitPerfectMode, LivePlayerSettings};
    let mut app = test_app();
    // The common case: crossfade on, bit-perfect Off → both survive untouched.
    let _ = app.handle_player_settings_loaded(LivePlayerSettings {
        crossfade_enabled: true,
        bit_perfect: BitPerfectMode::Off,
        ..Default::default()
    });
    assert!(app.settings.crossfade_enabled);
    assert_eq!(app.settings.bit_perfect, BitPerfectMode::Off);
}

#[test]
fn stale_out_of_order_probe_does_not_clobber_a_fresher_result() {
    use crate::state::BitPerfectStatus;
    let mut app = test_app();
    app.playback.bit_perfect_engaged = true;
    app.playback.sample_rate = 96_000;
    // The latest dispatched probe is generation 5; a fresher probe already set
    // Verified.
    app.playback.bit_perfect_probe_generation = crate::state::StaleDropGen::at(5);
    app.playback.bit_perfect_status = BitPerfectStatus::Verified;

    // An OLDER probe (generation 4, caught the device mid-reclock → 48k) lands
    // late. It must be ignored, not overwrite the fresher Verified.
    let _ = app.handle_bit_perfect_device_rate_probed(4, 96_000, Some(48_000), None);
    assert_eq!(
        app.playback.bit_perfect_status,
        BitPerfectStatus::Verified,
        "an out-of-order stale probe must not clobber the latest result"
    );
}

// ============================================================================
// Settings Sub-List Escape: Search & Escape Behaviour
// ============================================================================
//
// The old description-footer tests assumed a 2-level drill-down +
// settings-panel footer. The persistent-sidebar redesign retired both, and
// the footer's text is gone. These tests focus on the surviving behaviours: search
// is ignored from inside a sub-list, and Escape on an active search clears
// the search without exiting settings.

#[test]
fn settings_escape_active_search_clears_search() {
    use crate::views::settings::{SettingsAction, SettingsMessage};

    let mut page = crate::views::SettingsPage::new();
    let data = make_settings_view_data();

    // 1. Type a search query — search becomes active.
    let _ = page.update(SettingsMessage::SearchChanged("scrobbl".to_string()), &data);
    assert!(page.search_active, "search should be active after typing");
    assert_eq!(page.search_query, "scrobbl");

    // 2. Escape clears the active search without exiting settings.
    let action = page.update(SettingsMessage::Escape, &data);
    assert!(
        matches!(action, SettingsAction::None),
        "Escape with active search should clear search, not exit"
    );
    assert!(!page.search_active, "search should be deactivated");
    assert!(
        page.search_query.is_empty(),
        "search query should be cleared"
    );
}

#[test]
fn settings_search_from_sub_list_is_noop() {
    use crate::views::settings::{SettingsMessage, SettingsTab};

    let mut page = crate::views::SettingsPage::new();
    let data = make_settings_view_data();

    // 1. Land on Visualizer with its entries cached, then open the
    //    color sub-list by activating the first ColorArray item.
    page.active_category = SettingsTab::Visualizer;
    page.refresh_entries(&data);
    let color_idx = page
        .cached_entries
        .iter()
        .position(|e| {
            matches!(e, crate::views::settings::items::SettingsEntry::Item(item)
                if matches!(item.value, crate::views::settings::items::SettingValue::ColorArray(_)))
        })
        .expect("Visualizer should have a ColorArray entry");
    let total = page.cached_entries.len();
    page.slot_list.set_offset(color_idx, total);
    let _ = page.update(SettingsMessage::EditActivate, &data);
    assert!(page.sub_list.is_some(), "should be in sub-list");

    // 2. Capture current cache size.
    let entries_before = page.cached_entries.len();

    // 3. SearchChanged routes through the sub-list handler while a
    //    sub-list is open — must NOT mutate the parent search query or
    //    rebuild the cached entries.
    let _ = page.update(SettingsMessage::SearchChanged("test".to_string()), &data);

    assert!(page.sub_list.is_some(), "sub-list should remain open");
    assert_eq!(
        page.cached_entries.len(),
        entries_before,
        "entries should not change during sub-list search"
    );
    assert!(
        page.search_query.is_empty(),
        "search_query should not be modified while in sub-list"
    );
}

/// Find the cached-entry index of the row with `key`, set the slot-list center
/// to it, and return that index. Mirrors the focus-then-activate flow.
#[cfg(test)]
fn focus_settings_key(page: &mut crate::views::SettingsPage, key: &str) {
    let idx = page
        .cached_entries
        .iter()
        .position(|e| {
            matches!(e, crate::views::settings::items::SettingsEntry::Item(item)
                if item.key.as_ref() == key)
        })
        .unwrap_or_else(|| panic!("settings entries should contain key {key}"));
    let total = page.cached_entries.len();
    page.slot_list.set_offset(idx, total);
}

#[test]
fn settings_edit_activate_default_playlist_returns_picker_action() {
    use crate::views::settings::{SettingsAction, SettingsMessage, SettingsTab};

    let mut page = crate::views::SettingsPage::new();
    let data = make_settings_view_data();

    page.active_category = SettingsTab::Playback;
    page.refresh_entries(&data);
    focus_settings_key(&mut page, "general.default_playlist_name");

    let action = page.update(SettingsMessage::EditActivate, &data);
    assert!(
        matches!(action, SettingsAction::OpenDefaultPlaylistPicker),
        "Enter on default-playlist row should open the picker, got {action:?}"
    );
}

#[test]
fn settings_edit_activate_local_music_path_returns_text_input() {
    use crate::views::settings::{SettingsAction, SettingsMessage, SettingsTab};

    let mut page = crate::views::SettingsPage::new();
    let data = make_settings_view_data();

    page.active_category = SettingsTab::General;
    page.refresh_entries(&data);
    focus_settings_key(&mut page, "general.local_music_path");

    let action = page.update(SettingsMessage::EditActivate, &data);
    assert!(
        matches!(action, SettingsAction::OpenTextInput { ref key, .. }
            if key == "general.local_music_path"),
        "Enter on local-music-path row should open the text input dialog, got {action:?}"
    );
}

#[test]
fn settings_edit_activate_font_family_opens_font_sub_list() {
    use crate::views::settings::{SettingsAction, SettingsMessage, SettingsTab};

    let mut page = crate::views::SettingsPage::new();
    let data = make_settings_view_data();

    page.active_category = SettingsTab::Interface;
    page.refresh_entries(&data);
    focus_settings_key(&mut page, "font_family");

    let action = page.update(SettingsMessage::EditActivate, &data);
    assert!(
        matches!(action, SettingsAction::None),
        "Font picker activation returns None and mutates state, got {action:?}"
    );
    assert!(
        page.font_sub_list.is_some(),
        "font picker sub-list should open after activating the font_family row"
    );
}

/// Three synthetic theme rows for the theme-picker handler tests. Built
/// in-memory (no disk read) so the apply/search/escape behavior is
/// deterministic regardless of whether the test env has seeded theme files.
fn make_theme_rows() -> Vec<crate::views::settings::ThemeRow> {
    use iced::Color;

    use crate::views::settings::{ThemePreviewColors, ThemeRow};

    let mk = |stem: &str, name: &str, active: bool| ThemeRow {
        stem: stem.to_string(),
        display_name: name.to_string(),
        is_builtin: true,
        is_active: active,
        preview: ThemePreviewColors {
            bg: Color::BLACK,
            fg: Color::WHITE,
            accent: Color::from_rgb(0.2, 0.6, 0.8),
        },
    };

    vec![
        mk("alpha", "Alpha", false),
        mk("bravo", "Bravo", true),
        mk("charlie", "Charlie", false),
    ]
}

/// Open the theme picker on `page` with the given rows, centered on `center_idx`.
fn open_theme_picker(
    page: &mut crate::views::SettingsPage,
    rows: Vec<crate::views::settings::ThemeRow>,
    center_idx: usize,
) {
    use crate::{views::settings::ThemeSubListState, widgets::SlotListView};

    let total = rows.len();
    let mut slot_list = SlotListView::new();
    slot_list.set_offset(center_idx, total);
    page.theme_sub_list = Some(ThemeSubListState {
        filtered_rows: rows.clone(),
        all_rows: rows,
        search_query: String::new(),
        slot_list,
        parent_offset: 0,
    });
}

#[test]
fn settings_edit_activate_browse_themes_opens_theme_sub_list() {
    use crate::views::settings::{SettingsAction, SettingsMessage, SettingsTab};

    let mut page = crate::views::SettingsPage::new();
    let data = make_settings_view_data();

    page.active_category = SettingsTab::Theme;
    page.refresh_entries(&data);
    focus_settings_key(&mut page, "__theme_picker");

    let action = page.update(SettingsMessage::EditActivate, &data);
    assert!(
        matches!(action, SettingsAction::None),
        "Theme picker activation returns None and mutates state, got {action:?}"
    );
    assert!(
        page.theme_sub_list.is_some(),
        "theme picker sub-list should open after activating the Browse Themes row"
    );
}

#[test]
fn theme_sub_list_activate_returns_applypreset_for_centered_row() {
    use crate::views::settings::{SettingsAction, SettingsMessage};

    let mut page = crate::views::SettingsPage::new();
    let data = make_settings_view_data();

    // Center on "Bravo" (index 1) — NOT the first row, so a filtered/positional
    // bug would surface the wrong theme.
    open_theme_picker(&mut page, make_theme_rows(), 1);

    let action = page.update(SettingsMessage::EditActivate, &data);
    assert!(
        matches!(
            action,
            SettingsAction::ApplyPreset { ref stem, ref display_name }
                if stem == "bravo" && display_name == "Bravo"
        ),
        "centered row activate should apply that row's theme by stem, got {action:?}"
    );
    assert!(
        page.theme_sub_list.is_none(),
        "activating a theme should close the picker"
    );
}

#[test]
fn theme_sub_list_search_filters_rows() {
    use crate::views::settings::SettingsMessage;

    let mut page = crate::views::SettingsPage::new();
    let data = make_settings_view_data();

    open_theme_picker(&mut page, make_theme_rows(), 0);

    let _ = page.update(
        SettingsMessage::SubListSearchChanged("char".to_string()),
        &data,
    );

    let tsw = page
        .theme_sub_list
        .as_ref()
        .expect("theme picker stays open while searching");
    assert_eq!(tsw.search_query, "char");
    assert_eq!(
        tsw.filtered_rows.len(),
        1,
        "only Charlie matches the query 'char'"
    );
    assert_eq!(tsw.filtered_rows[0].stem, "charlie");
}

#[test]
fn theme_sub_list_escape_closes_picker() {
    use crate::views::settings::{SettingsAction, SettingsMessage};

    let mut page = crate::views::SettingsPage::new();
    let data = make_settings_view_data();

    open_theme_picker(&mut page, make_theme_rows(), 0);

    let action = page.update(SettingsMessage::Escape, &data);
    assert!(matches!(action, SettingsAction::None));
    assert!(
        page.theme_sub_list.is_none(),
        "Escape should close the theme picker"
    );
}

#[test]
fn theme_sub_list_nav_moves_cursor() {
    use crate::views::settings::SettingsMessage;

    let mut page = crate::views::SettingsPage::new();
    let data = make_settings_view_data();

    open_theme_picker(&mut page, make_theme_rows(), 0);

    let offset = |p: &crate::views::SettingsPage| {
        p.theme_sub_list
            .as_ref()
            .expect("picker open")
            .slot_list
            .viewport_offset
    };

    let _ = page.update(SettingsMessage::SlotListDown, &data);
    assert_eq!(offset(&page), 1, "Down moves the picker cursor down one");
    let _ = page.update(SettingsMessage::SlotListDown, &data);
    assert_eq!(offset(&page), 2);
    let _ = page.update(SettingsMessage::SlotListUp, &data);
    assert_eq!(offset(&page), 1, "Up moves it back");
}

#[test]
fn theme_sub_list_click_recenters_then_activates() {
    use crate::views::settings::{SettingsAction, SettingsMessage};

    let mut page = crate::views::SettingsPage::new();
    let data = make_settings_view_data();

    // Start centered on index 0; a non-center click recenters (no apply yet).
    open_theme_picker(&mut page, make_theme_rows(), 0);

    let click = page.update(SettingsMessage::SlotListClickItem(2), &data);
    assert!(
        matches!(click, SettingsAction::None),
        "clicking a non-center row recenters without applying, got {click:?}"
    );
    assert!(
        page.theme_sub_list.is_some(),
        "the picker stays open after a recenter click"
    );

    // A second activate on the now-centered row applies that theme.
    let action = page.update(SettingsMessage::EditActivate, &data);
    assert!(
        matches!(
            action,
            SettingsAction::ApplyPreset { ref stem, .. } if stem == "charlie"
        ),
        "activate after recenter should apply the clicked theme, got {action:?}"
    );
}

#[test]
fn font_sub_list_search_filters_after_rename() {
    use crate::{
        views::settings::{FontRow, FontSubListState, SettingsMessage},
        widgets::SlotListView,
    };

    // Guards the shared `SubListSearchChanged` rename: the FONT picker's search
    // must still filter after the variant was renamed from `FontSearchChanged`.
    let mut page = crate::views::SettingsPage::new();
    let data = make_settings_view_data();

    let fonts = FontRow::rows(
        vec!["DejaVu Sans Mono".to_string(), "Arial".to_string()],
        Some("Noto Sans".to_string()),
    );
    page.font_sub_list = Some(FontSubListState {
        filtered_fonts: fonts.clone(),
        all_fonts: fonts,
        search_query: String::new(),
        slot_list: SlotListView::new(),
        parent_offset: 0,
    });

    let _ = page.update(
        SettingsMessage::SubListSearchChanged("mono".to_string()),
        &data,
    );

    let fsw = page
        .font_sub_list
        .as_ref()
        .expect("font picker stays open while searching");
    assert_eq!(fsw.search_query, "mono");
    assert_eq!(
        fsw.filtered_fonts,
        vec![FontRow::family("DejaVu Sans Mono".to_string())],
        "case-insensitive substring filter keeps only the mono font"
    );
}

#[test]
fn font_picker_stores_the_built_in_and_system_choices_by_value() {
    use crate::{
        views::{
            SettingsAction,
            settings::{FontRow, FontSubListState, SettingsMessage},
        },
        widgets::SlotListView,
    };

    // Rows lead with the built-in font, then the System Font, then the families;
    // selecting one stores its value, never its label.
    let rows = FontRow::rows(vec!["Arial".to_string()], Some("Noto Sans".to_string()));
    let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(
        labels,
        vec!["Built-in (Fira Sans)", "System Font (Noto Sans)", "Arial"]
    );

    let data = make_settings_view_data();
    for (offset, expected) in [(0, ""), (1, "system"), (2, "Arial")] {
        let mut page = crate::views::SettingsPage::new();
        let mut slot_list = SlotListView::new();
        slot_list.set_offset(offset, rows.len());
        page.font_sub_list = Some(FontSubListState {
            filtered_fonts: rows.clone(),
            all_fonts: rows.clone(),
            search_query: String::new(),
            slot_list,
            parent_offset: 0,
        });
        let action = page.update(SettingsMessage::EditActivate, &data);
        match action {
            SettingsAction::WriteFontFamily(family) => assert_eq!(family, expected),
            other => panic!("row {offset} should write the font family, got {other:?}"),
        }
        assert!(page.font_sub_list.is_none(), "selecting closes the picker");
    }

    // Without a fontconfig answer there is no System Font row.
    let rows = FontRow::rows(vec!["Arial".to_string()], None);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].value, "");
}

#[test]
fn settings_nav_routes_to_theme_picker_not_background() {
    use crate::views::settings::SettingsMessage;

    // Regression: the nav fast path in `handle_settings` must skip when the
    // theme picker is open, or Up/Down scrolls the dimmed background list
    // instead of moving the picker cursor.
    let mut app = test_app();
    let _ = app.handle_switch_view(crate::View::Settings);
    assert!(
        !app.settings_page.cached_entries.is_empty(),
        "entering Settings populates the entry cache (so the fast-path guard's \
         non-empty check is satisfied and only the picker check can gate it)"
    );

    open_theme_picker(&mut app.settings_page, make_theme_rows(), 0);
    let bg_offset_before = app.settings_page.slot_list.viewport_offset;

    let _ = app.handle_settings(SettingsMessage::SlotListDown);

    let tsw = app
        .settings_page
        .theme_sub_list
        .as_ref()
        .expect("picker stays open");
    assert_eq!(
        tsw.slot_list.viewport_offset, 1,
        "nav must move the theme picker cursor"
    );
    assert_eq!(
        app.settings_page.slot_list.viewport_offset, bg_offset_before,
        "the dimmed background settings list must NOT scroll while the picker is open"
    );
}

// ============================================================================
// I22 — song-change fallback uses the finished song's own duration
// ============================================================================

#[test]
fn song_change_scrobbles_short_prev_before_long_next() {
    let mut app = test_app();
    // Previous song "A": 30s long, listened 27s (>= 90%), not yet submitted.
    app.scrobble.tracked_song_id = Some("A".to_string());
    app.scrobble.current_song_duration = 30;
    app.scrobble.listening_time = 27.0;
    app.scrobble.submitted = false;
    app.scrobble.submission_in_flight = false;
    app.settings.scrobble_threshold = 0.9;
    app.playback.duration = 30;

    // Capture the eligibility decision for A against ITS OWN duration BEFORE
    // the handler overwrites playback.duration with B's 360s. This is the
    // observable contract: A (27/30s) was eligible.
    let a_eligible = app
        .scrobble
        .should_scrobble(app.scrobble.current_song_duration, 0.9);
    assert!(a_eligible, "short previous song A should be eligible");

    let mut update = make_playback_update();
    update.song_id = Some("B".to_string());
    update.duration = 360;
    let _ = app.handle_playback_state_updated(update);

    // The fallback ran and reset for B (tracked_song_id advanced). Had the
    // fallback used the clobbered playback.duration (360s), A would have been
    // judged against 360*0.9 and dropped; current_song_duration pins it to 30.
    assert_eq!(app.scrobble.tracked_song_id.as_deref(), Some("B"));
    assert_eq!(app.scrobble.current_song_duration, 360);
}

// ============================================================================
// N13 — small forward seeks credit no listening time
// ============================================================================

#[test]
fn small_forward_seek_does_not_credit_listening_time() {
    let mut app = test_app();
    app.scrobble.tracked_song_id = Some("song_1".to_string());
    app.scrobble.last_position = 10.0;
    app.scrobble.listening_time = 5.0;

    // 8s forward seek — UNDER the old 10s magnitude window, so the heuristic
    // alone would have credited it.
    let _ = app.handle_seek(18.0);
    assert_eq!(
        app.scrobble.last_position, 18.0,
        "handle_seek must advance last_position to the seek target"
    );

    // Post-seek tick at the new position.
    let mut update = make_playback_update();
    update.position = 18;
    update.song_id = Some("song_1".to_string());
    let _ = app.handle_playback_state_updated(update);

    assert!(
        (app.scrobble.listening_time - 5.0).abs() < 0.1,
        "an 8s forward seek must credit no listening time (stays ~5.0)"
    );
    assert_eq!(app.scrobble.last_position, 18.0);
}

// ============================================================================
// I16 — stale ticks do not revert optimistic mode toggles
// ============================================================================

#[test]
fn stale_tick_does_not_revert_optimistic_random() {
    let mut app = home_app();
    let before = app.modes.random;
    let _ = app.handle_toggle_random();
    assert_eq!(app.modes.random, !before, "optimistic flip");

    // A tick whose snapshot predates the commit carries the OLD value.
    let mut update = make_playback_update();
    update.random = before;
    let _ = app.handle_playback_state_updated(update);
    assert_eq!(
        app.modes.random, !before,
        "stale in-flight tick must not revert the optimistic toggle"
    );

    // Commit lands → gate clears → modes hold.
    let _ = app.handle_random_toggled(!before);
    assert_eq!(app.modes.random, !before);
    assert_eq!(app.pending_mode_commits, 0, "gate released after commit");
}

#[test]
fn stale_tick_does_not_revert_optimistic_consume() {
    let mut app = home_app();
    let before = app.modes.consume;
    let _ = app.handle_toggle_consume();
    assert_eq!(app.modes.consume, !before);

    let mut update = make_playback_update();
    update.consume = before;
    let _ = app.handle_playback_state_updated(update);
    assert_eq!(
        app.modes.consume, !before,
        "stale tick must not revert optimistic consume"
    );

    let _ = app.handle_consume_toggled(!before);
    assert_eq!(app.modes.consume, !before);
}

#[test]
fn stale_tick_does_not_revert_optimistic_repeat() {
    let mut app = home_app();
    // off -> repeat one
    let _ = app.handle_toggle_repeat();
    assert!(app.modes.repeat);
    assert!(!app.modes.repeat_queue);

    // Stale tick reporting repeat off.
    let mut update = make_playback_update();
    update.repeat = false;
    update.repeat_queue = false;
    let _ = app.handle_playback_state_updated(update);
    assert!(
        app.modes.repeat,
        "stale tick must not revert optimistic repeat"
    );

    let _ = app.handle_repeat_toggled(true, false);
    assert!(app.modes.repeat);
    assert_eq!(app.pending_mode_commits, 0);
}

/// The optimistic repeat flip steps the same cycle as the backend's
/// `cycle_repeat` (`RepeatMode::next`), from every mode, so the button never
/// shows a mode the commit then reverts.
#[test]
fn optimistic_repeat_cycle_matches_the_backend_cycle() {
    use nokkvi_data::types::queue::RepeatMode;

    for mode in [RepeatMode::None, RepeatMode::Track, RepeatMode::Playlist] {
        let mut app = home_app();
        app.modes.set_repeat_mode(mode);
        let _ = app.handle_toggle_repeat();
        assert_eq!(app.modes.repeat_mode(), mode.next(), "cycle from {mode:?}");
    }
}

/// Nobody is logged in, so `shell_task` drops the commit and no result ever
/// comes back to lower the gate: raised here, it kept the mode buttons off the
/// backend's modes for the whole next session (`nokkvi shuffle` on the login
/// screen, then a login).
#[test]
fn mode_changes_before_a_login_do_nothing_and_leave_the_gate_down() {
    use nokkvi_data::types::queue::RepeatMode;

    let mut app = test_app();
    assert_eq!(app.screen, crate::Screen::Login);

    let _ = app.handle_toggle_random();
    let _ = app.handle_toggle_repeat();
    let _ = app.handle_set_repeat_mode(RepeatMode::Playlist);
    let _ = app.handle_toggle_consume();

    assert_eq!(app.pending_mode_commits, 0);
    assert!(!app.modes.random && !app.modes.consume);
    assert_eq!(app.modes.repeat_mode(), RepeatMode::None);
    assert!(app.toast.toasts.is_empty(), "{:?}", app.toast.toasts);

    // The session that follows shows the modes the backend plays by.
    app.screen = crate::Screen::Home;
    let mut update = make_playback_update();
    update.random = true;
    update.consume = true;
    let _ = app.handle_playback_state_updated(update);
    assert!(app.modes.random && app.modes.consume);
}

// ============================================================================
// I26 — mode toggles are no-ops during radio playback
// ============================================================================

fn radio_test_app() -> crate::Nokkvi {
    let mut app = home_app();
    let station = nokkvi_data::types::radio_station::RadioStation {
        id: "r".into(),
        name: "n".into(),
        stream_url: "u".into(),
        home_page_url: None,
        cover_art: None,
    };
    app.active_playback = crate::state::ActivePlayback::Radio(crate::state::RadioPlaybackState {
        station,
        icy_artist: None,
        icy_title: None,
        icy_url: None,
    });
    app
}

#[test]
fn radio_active_mode_toggles_are_noops() {
    let mut app = radio_test_app();
    let random = app.modes.random;
    let repeat = app.modes.repeat;
    let repeat_queue = app.modes.repeat_queue;
    let consume = app.modes.consume;

    let _ = app.handle_toggle_random();
    let _ = app.handle_toggle_repeat();
    let _ = app.handle_toggle_consume();

    assert_eq!(app.modes.random, random, "shuffle unchanged during radio");
    assert_eq!(app.modes.repeat, repeat, "repeat unchanged during radio");
    assert_eq!(app.modes.repeat_queue, repeat_queue);
    assert_eq!(app.modes.consume, consume, "consume unchanged during radio");
    // Radio no-ops must NOT leak a pending commit count.
    assert_eq!(
        app.pending_mode_commits, 0,
        "radio no-op must not bump the mode-commit gate"
    );
}

#[test]
fn non_radio_mode_toggles_still_flip() {
    let mut app = home_app();
    let random = app.modes.random;
    let consume = app.modes.consume;

    let _ = app.handle_toggle_random();
    let _ = app.handle_toggle_repeat();
    let _ = app.handle_toggle_consume();

    assert_eq!(app.modes.random, !random, "shuffle flips off radio");
    assert!(app.modes.repeat, "repeat advances off radio");
    assert_eq!(app.modes.consume, !consume, "consume flips off radio");
}

// ============================================================================
// I15 — cold-start toggle_play does not optimistically assert Playing
// ============================================================================

#[test]
fn toggle_play_does_not_show_playing_when_cold_start_cannot_start() {
    let mut app = test_app();
    // Cold start: nothing loaded, but a queue exists so we pass the empty guard.
    app.playback.playing = false;
    app.playback.paused = false;
    app.library.queue_songs = vec![make_queue_song("q1", "T", "A", "Al")].into();

    let _ = app.handle_toggle_play();

    assert!(
        !app.playback.playing,
        "cold-start toggle must not optimistically assert Playing on a no-op path"
    );
}

#[test]
fn toggle_play_resume_of_paused_track_flips_playing() {
    let mut app = test_app();
    // Paused, loaded track: resume keeps instant optimistic feedback.
    app.playback.playing = true;
    app.playback.paused = true;

    let _ = app.handle_toggle_play();

    assert!(
        app.playback.playing,
        "resuming a paused track keeps the optimistic Playing flip"
    );
    assert!(!app.playback.paused);
}

// ============================================================================
// Previous: rewind-on-previous (opt-in restart vs step-back), Tier A #1
// ============================================================================
//
// `settings.rewind_on_previous` (off by default, mirrors fooyin) gates whether
// Previous restarts the current track once it has played past
// `PREV_RESTART_THRESHOLD_SECS`. The observable hook is `scrobble.last_position`:
// a restart routes through `handle_seek(0.0)`, which advances `last_position`
// to 0.0 synchronously before returning the task; the step-back path calls
// `shell.previous()` and never touches it. So `last_position == 0.0` means
// "restarted" and an untouched sentinel means "stepped back". (`app_service`
// is None in tests, so the async `shell_task` is a no-op — only the
// synchronous decision is observable, which is exactly what we pin.)

#[test]
fn prev_track_restarts_current_when_enabled_and_past_threshold() {
    let mut app = test_app();
    app.settings.rewind_on_previous = true;
    // A track that has played well past the restart threshold.
    app.playback.position = 8;
    // Sentinel distinct from the restart target (0.0).
    app.scrobble.last_position = 99.0;

    let _ = app.handle_prev_track();

    assert_eq!(
        app.scrobble.last_position, 0.0,
        "with the setting on, Previous past the threshold restarts the current track (seek to 0)"
    );
}

#[test]
fn prev_track_setting_off_always_steps_back() {
    let mut app = test_app();
    // Default is OFF (fooyin default): even past the threshold, Previous steps
    // back and must never restart-seek.
    assert!(
        !app.settings.rewind_on_previous,
        "rewind_on_previous must default to off"
    );
    app.playback.position = 8;
    app.scrobble.last_position = 99.0;

    let _ = app.handle_prev_track();

    assert_eq!(
        app.scrobble.last_position, 99.0,
        "with the setting off, Previous steps back regardless of position (no restart-seek)"
    );
}

#[test]
fn prev_track_steps_back_when_within_threshold() {
    let mut app = test_app();
    app.settings.rewind_on_previous = true;
    // Within the first few seconds, Previous steps to the previous track even
    // when the setting is on.
    app.playback.position = 1;
    app.scrobble.last_position = 99.0;

    let _ = app.handle_prev_track();

    assert_eq!(
        app.scrobble.last_position, 99.0,
        "Previous within the threshold steps back and must NOT seek (last_position untouched)"
    );
}

#[test]
fn prev_track_radio_ignores_restart_when_enabled() {
    let mut app = radio_test_app();
    app.settings.rewind_on_previous = true;
    // Even with the setting on and past the threshold, radio Previous cycles
    // stations — never restart-seeks.
    app.playback.position = 8;
    app.scrobble.last_position = 99.0;

    let _ = app.handle_prev_track();

    assert_eq!(
        app.scrobble.last_position, 99.0,
        "radio Previous must cycle stations, not restart-seek, regardless of position"
    );
}

// ============================================================================
// Seek arbitration: one in flight, the rest merged; stale ticks dropped
// ============================================================================
//
// `test_app()` has no `app_service`, so `dispatch_seek` returns before touching
// the cluster (`shell_task` would drop the task and nothing would ever clear
// the in-flight flag). These tests therefore drive the cluster and the
// `SeekApplied` / tick-gate handlers directly, which is where every observable
// state mutation lives.

#[test]
fn seek_applied_publishes_the_landed_position() {
    let mut app = test_app();
    app.playback.position = 10;
    app.scrobble.last_position = 10.0;
    let _ = app.seek.request(crate::state::SeekRequest::Relative(32.5));
    let epoch = app.seek.epoch.current();

    let _ = app.handle_seek_applied(app.seek.epoch.current(), Some(42.5));

    assert_eq!(
        app.playback.position, 42,
        "the bar jumps to the landed position without waiting for a tick"
    );
    assert_eq!(
        app.scrobble.last_position, 42.5,
        "the anti-seek-fraud base moves to where the seek actually landed"
    );
    assert!(
        !app.seek.in_flight(),
        "the landed seek is no longer in flight"
    );
    assert_eq!(
        app.seek.epoch.current(),
        epoch.wrapping_add(1),
        "a landed seek bumps the epoch so a mid-seek tick can't overwrite it"
    );
}

#[test]
fn seek_applied_error_clears_the_flag_without_moving_the_clock() {
    let mut app = test_app();
    app.playback.position = 10;
    app.scrobble.last_position = 10.0;

    let _ = app.handle_seek_applied(app.seek.epoch.current(), None);

    assert_eq!(app.playback.position, 10, "a failed seek moves no clock");
    assert_eq!(app.scrobble.last_position, 10.0);
    assert!(
        !app.seek.in_flight(),
        "a backend error must not wedge the in-flight flag"
    );
}

#[test]
fn a_tick_from_an_older_seek_epoch_keeps_its_position_to_itself() {
    let mut app = test_app();
    app.scrobble.tracked_song_id = Some("song_1".to_string());
    app.scrobble.last_position = 42.0;
    app.scrobble.listening_time = 5.0;
    app.playback.position = 42;
    app.playback.title = "Old Song".to_string();
    app.playback.duration = 100;

    // This update was built before the seek that bumped the epoch.
    let mut update = make_playback_update();
    update.position = 90;
    update.song_id = Some("song_1".to_string());
    update.seek_epoch = app.seek.epoch.current();
    app.seek.epoch.bump();

    let _ = app.handle_playback_state_updated(update);

    assert_eq!(
        app.playback.position, 42,
        "a pre-seek tick must not drag the clock back"
    );
    assert_eq!(
        app.scrobble.listening_time, 5.0,
        "a pre-seek tick credits no listening time"
    );
    // A held seek key bumps the epoch faster than ticks arrive, so a gate on
    // the WHOLE update would freeze every one of these on the old track.
    assert_eq!(
        app.playback.title, "Test Song",
        "everything that isn't position-derived still applies"
    );
    assert_eq!(app.playback.duration, 200, "the duration still applies");
    assert!(app.playback.playing, "the play state still applies");
}

#[test]
fn a_tick_from_the_current_seek_epoch_applies() {
    let mut app = test_app();
    app.scrobble.tracked_song_id = Some("song_1".to_string());
    app.playback.position = 42;
    app.seek.epoch = crate::state::StaleDropGen::at(7);

    let mut update = make_playback_update();
    update.position = 90;
    update.song_id = Some("song_1".to_string());
    update.seek_epoch = 7;

    let _ = app.handle_playback_state_updated(update);

    assert_eq!(app.playback.position, 90, "a current-epoch tick applies");
}

#[test]
fn a_small_backward_seek_credits_no_listening_time() {
    // The hole the seek epoch closes: a tick computed BEFORE a backward seek
    // and delivered after it reads `old_pos - target` — a positive delta under
    // the 10 s backstop — and used to credit it.
    let mut app = test_app();
    app.scrobble.tracked_song_id = Some("song_1".to_string());
    app.scrobble.listening_time = 5.0;
    app.playback.position = 100;

    // A 5 s rewind from 1:40. `handle_seek` writes the target to the base.
    let _ = app.handle_seek(95.0);
    let stale_epoch = app.seek.epoch.current();
    app.seek.epoch.bump();

    // The pre-seek tick, still reporting 1:40, lands after the seek.
    let mut update = make_playback_update();
    update.position = 100;
    update.song_id = Some("song_1".to_string());
    update.seek_epoch = stale_epoch;

    let _ = app.handle_playback_state_updated(update);

    assert_eq!(
        app.scrobble.listening_time, 5.0,
        "the 5 s a backward seek skipped over must not be credited as listened"
    );
}

#[test]
fn no_listening_time_is_credited_while_a_seek_is_in_flight() {
    // A tick can land between the engine finishing a seek and `SeekApplied`
    // arriving — same epoch, but the base is still the pre-seek one.
    let mut app = test_app();
    app.scrobble.tracked_song_id = Some("song_1".to_string());
    app.scrobble.last_position = 42.0;
    app.scrobble.listening_time = 5.0;
    assert_eq!(
        app.seek.request(crate::state::SeekRequest::Relative(5.0)),
        Some(crate::state::SeekRequest::Relative(5.0))
    );
    assert!(app.seek.in_flight());

    let mut update = make_playback_update();
    update.position = 47;
    update.song_id = Some("song_1".to_string());
    update.seek_epoch = app.seek.epoch.current();

    let _ = app.handle_playback_state_updated(update);

    assert_eq!(
        app.scrobble.listening_time, 5.0,
        "a tick delivered while a seek is outstanding credits nothing"
    );
    assert_eq!(
        app.scrobble.last_position, 47.0,
        "it still resyncs the base so the next tick's delta is honest"
    );
}

#[test]
fn seek_relative_does_nothing_during_radio_playback() {
    let mut app = test_app();
    app.active_playback = radio_playing("station_1");
    app.playback.position = 30;
    app.scrobble.last_position = 30.0;

    let _ = app.handle_seek_relative(5.0);

    assert!(
        !app.seek.in_flight(),
        "a seek key during radio is a silent no-op, not a queued request"
    );
    assert_eq!(app.playback.position, 30);
    assert_eq!(app.scrobble.last_position, 30.0);
}

#[test]
fn reset_session_state_clears_an_outstanding_seek() {
    let mut app = test_app();
    assert_eq!(
        app.seek.request(crate::state::SeekRequest::Relative(5.0)),
        Some(crate::state::SeekRequest::Relative(5.0))
    );
    assert_eq!(
        app.seek.request(crate::state::SeekRequest::Relative(5.0)),
        None
    );
    let epoch = app.seek.epoch.current();

    let _ = app.reset_session_state(crate::update::components::SessionEnd::Ended);

    assert!(!app.seek.in_flight());
    assert_eq!(app.seek.queued(), None);
    assert_eq!(
        app.seek.epoch.current(),
        epoch.wrapping_add(1),
        "the epoch bump is what strands a logout-crossing SeekApplied"
    );
}

#[test]
fn a_seek_result_from_a_cleared_session_is_ignored() {
    // Logout bumps the epoch and clears the cluster while the task is still in
    // flight; the shell it captured outlives the logout, so the result lands.
    let mut app = test_app();
    app.playback.position = 10;
    app.playback.playing = true;
    app.scrobble.last_position = 10.0;
    let stale_epoch = app.seek.epoch.current();
    app.seek.reset_for_session();

    // A later session puts a real seek in flight.
    assert_eq!(
        app.seek.request(crate::state::SeekRequest::Relative(5.0)),
        Some(crate::state::SeekRequest::Relative(5.0))
    );

    let _ = app.handle_seek_applied(stale_epoch, Some(180.0));

    assert_eq!(
        app.playback.position, 10,
        "a dead session's seek writes no clock"
    );
    assert_eq!(app.scrobble.last_position, 10.0);
    assert!(
        app.seek.in_flight(),
        "it must not clear the in-flight flag the LIVE seek is holding"
    );
}

#[test]
fn a_landed_seek_stores_the_whole_second_floor_for_the_tick_heuristic() {
    // `push_mpris_state` infers `Seeked` from the jump against this value, so
    // storing the floor the clock write landed on is what keeps the next tick
    // from announcing the same seek a second time.
    //
    // NOTE: the D-Bus emit itself is not observable here — `test_app()` has no
    // `mpris_connection` — so the "don't re-announce the same second" half of
    // `handle_seek_applied` is read-verified only.
    let mut app = test_app();
    app.playback.playing = true;
    app.last_mpris_position_us = 0;
    let _ = app.seek.request(crate::state::SeekRequest::Relative(5.0));

    let _ = app.handle_seek_applied(app.seek.epoch.current(), Some(42.5));

    assert_eq!(
        app.last_mpris_position_us, 42_000_000,
        "the whole-second floor, not the exact microseconds, is what the tick compares"
    );
}

#[test]
fn loaded_settings_carry_the_seek_step_into_the_cluster() {
    // The load handler mirrors every theme atomic: serialize with the other
    // theme-mutating tests (THEME_MODE_LOCK).
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = test_app();
    assert_eq!(
        app.settings.seek_step_secs, 5,
        "the keys jump 5 s until the persisted settings land"
    );

    let _ = app.handle_player_settings_loaded(
        nokkvi_data::types::player_settings::LivePlayerSettings {
            seek_step_secs: 12,
            ..Default::default()
        },
    );

    assert_eq!(
        app.settings.seek_step_secs, 12,
        "the Seek Step setting must reach the cluster the seek keys read"
    );
}

// `self.settings` is the only copy of each persisted setting: the live
// controls write it directly, so it is current between reloads.

#[test]
fn volume_change_updates_the_settings() {
    let mut app = test_app();
    let _ = app.handle_volume_changed(0.42);
    assert!((app.settings.volume - 0.42).abs() < f32::EPSILON);
}

#[test]
fn sound_effects_toggle_updates_the_settings() {
    let mut app = test_app();
    let before = app.settings.sound_effects_enabled;
    let _ = app.handle_toggle_sound_effects();
    assert_eq!(app.settings.sound_effects_enabled, !before);
}

#[test]
fn sfx_volume_change_updates_the_settings() {
    let mut app = test_app();
    let _ = app.handle_sfx_volume_changed(0.25);
    assert!((app.settings.sfx_volume - 0.25).abs() < f32::EPSILON);
}

// ============================================================================
// Gapless prep latch
// ============================================================================

/// A tick past 80% of the track (170 s of 200 s) on the queue's `song_1`.
fn tick_past_80_percent(next_track_epoch: u64) -> PlaybackStateUpdate {
    PlaybackStateUpdate {
        position: 170,
        position_ms: 170_000,
        next_track_epoch,
        ..make_playback_update()
    }
}

/// Bug 4: a queue edit after 80% of the track throws the prepared next track
/// away (`reset_next_track`, which moves the engine's next-track epoch).
/// The latch must reopen on the next tick, so the 80% trigger's prep gets
/// through again; otherwise the next transition is a hard cut.
#[test]
fn a_next_track_reset_after_the_prep_reopens_the_gapless_latch() {
    let mut app = test_app();
    let _ = app.handle_playback_state_updated(tick_past_80_percent(3));
    let _ = app.handle_prepare_next_for_gapless();
    assert!(
        app.engine.gapless_preparing,
        "precondition: the prep went out"
    );

    // Same epoch: the latch holds, one prep per transition.
    let _ = app.handle_playback_state_updated(tick_past_80_percent(3));
    assert!(
        app.engine.gapless_preparing,
        "an unchanged epoch must not re-trigger the prep"
    );

    // The queue edit's reset moved the epoch.
    let _ = app.handle_playback_state_updated(tick_past_80_percent(4));
    assert!(
        !app.engine.gapless_preparing,
        "the latch must reopen once the prepared track was thrown away"
    );
    let _ = app.handle_prepare_next_for_gapless();
    assert!(app.engine.gapless_preparing, "the re-prep goes out");
}

// ============================================================================
// MPRIS: a tick only publishes metadata for the item playing now
// ============================================================================

#[test]
fn a_queue_tick_matches_queue_playback_only() {
    use crate::update::playback::tick_matches_active_item;
    let mut app = test_app();
    assert!(tick_matches_active_item(None, &app.active_playback));
    // Built under the queue, landing after a switch to radio: its art and
    // title are the old song's.
    seed_radio_playback(&mut app);
    assert!(!tick_matches_active_item(None, &app.active_playback));
}

#[test]
fn a_radio_tick_matches_its_own_station_only() {
    use crate::update::playback::tick_matches_active_item;
    let mut app = test_app();
    // Built for a station, landing after a switch back to the queue.
    assert!(!tick_matches_active_item(Some("r1"), &app.active_playback));
    seed_radio_playback(&mut app);
    assert!(tick_matches_active_item(Some("r1"), &app.active_playback));
    // Built for another station, landing after a station change.
    assert!(!tick_matches_active_item(Some("r0"), &app.active_playback));
}

// ============================================================================
// A song the server transcodes on the fly (no length, no seeking)
// ============================================================================

fn live_transcode_tick() -> PlaybackStateUpdate {
    PlaybackStateUpdate {
        seekable: false,
        live_transcode: true,
        stream_origin: StreamOrigin::Transcode,
        ..make_playback_update()
    }
}

/// The slider, the capsule, MPRIS and Previous's rewind all reach
/// `handle_seek`. On a track the engine can't seek it refuses up front (the
/// engine would refuse too) and says why, instead of dispatching a seek that
/// silently does nothing.
#[test]
fn a_seek_on_a_live_transcode_is_refused_with_a_toast() {
    let mut app = test_app();
    let _ = app.handle_playback_state_updated(live_transcode_tick());
    app.scrobble.last_position = -7.0;
    let toasts_before = app.toast.toasts.len();

    let _ = app.handle_seek(30.0);

    assert_eq!(app.scrobble.last_position, -7.0, "the seek was dispatched");
    assert!(!app.seek_available());
    assert!(app.toast.toasts.len() > toasts_before, "no toast said why");
}

/// A seekable track's tick turns seeking back on.
#[test]
fn a_seekable_tick_makes_seeking_available_again() {
    let mut app = test_app();
    let _ = app.handle_playback_state_updated(live_transcode_tick());
    let _ = app.handle_playback_state_updated(make_playback_update());

    assert!(app.seek_available());
    let _ = app.handle_seek(30.0);
    assert_eq!(app.scrobble.last_position, 30.0);
}

/// A server transcode is lossy whatever the file on disk is, so the
/// now-playing badge never calls it bit-perfect.
#[test]
fn a_live_transcode_never_shows_the_bit_perfect_badge() {
    let mut app = test_app();
    let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
        current_stream_bit_perfect: true,
        ..live_transcode_tick()
    });
    assert!(!app.playback.bit_perfect_engaged);

    let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
        current_stream_bit_perfect: true,
        ..make_playback_update()
    });
    assert!(
        app.playback.bit_perfect_engaged,
        "control: the same stream from the file is bit-perfect"
    );
}

/// The format label names what plays: a transcode's own codec, not the
/// extension of the file the server transcoded.
#[test]
fn a_live_transcode_is_labelled_with_its_own_codec() {
    use crate::update::playback::song_format_label;
    assert_eq!(
        song_format_label("/m/a/01.flac", Some("opus"), StreamOrigin::Transcode),
        "opus"
    );
    assert_eq!(
        song_format_label("/m/a/01.flac", Some("flac"), StreamOrigin::OriginalFile),
        "flac"
    );
    assert_eq!(
        song_format_label("/m/a/01.FLAC", None, StreamOrigin::Transcode),
        "flac"
    );
    assert_eq!(song_format_label("", None, StreamOrigin::OriginalFile), "");
}

/// With rewind-on-previous on, Previous on a song the server transcodes on
/// the fly can't rewind it, so it steps back as it does within the
/// threshold: no "can't seek" toast and no dead button.
#[test]
fn prev_track_steps_back_on_a_live_transcode_instead_of_rewinding() {
    let mut app = test_app();
    let _ = app.handle_playback_state_updated(live_transcode_tick());
    app.settings.rewind_on_previous = true;
    app.playback.position = 8;
    app.scrobble.last_position = 99.0;
    let toasts_before = app.toast.toasts.len();

    let _ = app.handle_prev_track();

    assert_eq!(app.scrobble.last_position, 99.0, "no rewind seek");
    assert_eq!(
        app.toast.toasts.len(),
        toasts_before,
        "Previous stepped back; it must not refuse a rewind"
    );
}

/// The tick of a transcode nokkvi asked for on a server that honours
/// `timeOffset`: the engine seeks it by opening it again at an offset, so it
/// reports it seekable although it arrives without a length.
fn reopenable_transcode_tick() -> PlaybackStateUpdate {
    PlaybackStateUpdate {
        seekable: true,
        ..live_transcode_tick()
    }
}

/// A transcode the engine can reopen at an offset seeks like a file: the
/// slider's seek is dispatched (its anti-seek-fraud guard written) with no
/// toast, and the seek bar keeps its handle.
#[test]
fn a_transcode_the_engine_reopens_seeks_from_the_slider_without_a_toast() {
    let mut app = test_app();
    let _ = app.handle_playback_state_updated(reopenable_transcode_tick());
    let toasts_before = app.toast.toasts.len();

    let _ = app.handle_seek(30.0);

    assert!(app.seek_available(), "the seek bar keeps its handle");
    assert_eq!(app.scrobble.last_position, 30.0, "the seek was dispatched");
    assert_eq!(app.toast.toasts.len(), toasts_before, "no refusal toast");
}

/// With rewind-on-previous on, Previous rewinds such a transcode past the
/// threshold, as it does a file.
#[test]
fn prev_track_rewinds_a_transcode_the_engine_reopens() {
    let mut app = test_app();
    let _ = app.handle_playback_state_updated(reopenable_transcode_tick());
    app.settings.rewind_on_previous = true;
    app.playback.position = 8;
    app.scrobble.last_position = 99.0;

    let _ = app.handle_prev_track();

    assert_eq!(app.scrobble.last_position, 0.0, "the rewind seek went out");
}

/// A seek whose reopen failed (a busy server, the network) left the old
/// stream playing; the next tick says so once, as a warning, in plain words.
#[test]
fn a_failed_reopen_says_so_once_as_a_warning() {
    use nokkvi_data::{audio::engine::SeekFailure, types::toast::ToastLevel};
    let mut app = test_app();
    let before = app.toast.toasts.len();

    let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
        seek_failure: Some(SeekFailure::Busy),
        ..reopenable_transcode_tick()
    });
    let after_failure = app.toast.toasts.len();
    let _ = app.handle_playback_state_updated(reopenable_transcode_tick());

    assert_eq!(after_failure, before + 1, "one toast");
    assert_eq!(app.toast.toasts.len(), after_failure, "said once");
    let toast = app.toast.toasts.back().expect("the toast");
    assert_eq!(toast.level, ToastLevel::Warning);
    assert_eq!(
        toast.message,
        "Couldn't seek: the server is busy. Try again in a few seconds."
    );
}

/// Each kind of failed seek reads as one plain sentence, never the
/// decoder's or the server's own text.
#[test]
fn each_failed_seek_says_one_plain_sentence() {
    use nokkvi_data::audio::engine::SeekFailure;
    for (failure, text) in [
        (
            SeekFailure::Busy,
            "Couldn't seek: the server is busy. Try again in a few seconds.",
        ),
        (
            SeekFailure::NoAnswer,
            "Couldn't seek: the server didn't answer.",
        ),
        (SeekFailure::Other, "Couldn't seek in this song."),
    ] {
        let mut app = test_app();
        let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
            seek_failure: Some(failure),
            ..reopenable_transcode_tick()
        });
        let toast = app.toast.toasts.back().expect("the toast");
        assert_eq!(toast.message, text, "{failure:?}");
    }
}

// ============================================================================
// The stream's origin: the song's own file, a transcode, or not known
// ============================================================================

/// A queue song as the server lists it: its path and its file size (0 when
/// the server sent none).
fn listed_song(path: &str, size: u64) -> nokkvi_data::types::song::Song {
    nokkvi_data::types::song::Song {
        id: "song_1".to_string(),
        path: path.to_string(),
        size,
        ..Default::default()
    }
}

/// The stream URL nokkvi builds for the queue song `id`, as the engine
/// holds it for the track it plays.
fn stream_url_of(id: &str) -> String {
    nokkvi_data::services::playback::StreamSession::new(
        "http://server".to_string(),
        "u=nk&t=token&s=salt".to_string(),
    )
    .expect("a server and a credential make a session")
    .stream_url(&nokkvi_data::types::song::Song {
        id: id.to_string(),
        ..Default::default()
    })
}

/// The tick `handle_tick` builds for `song` while the engine reports
/// `stream` under `source` for the queue's track (`None` for both while a
/// skip's decoder builds), on a stream built bit-perfect.
fn tick_with(
    song: &nokkvi_data::types::song::Song,
    source: Option<&str>,
    stream: Option<nokkvi_data::audio::StreamFacts>,
) -> PlaybackStateUpdate {
    use crate::update::playback::queue_song_format;
    let live_transcode = stream
        .as_ref()
        .is_some_and(|stream| stream.delivery == nokkvi_data::audio::StreamDelivery::Unsized);
    let (format_suffix, stream_origin) = queue_song_format(song, source, stream.as_ref());
    PlaybackStateUpdate {
        format_suffix,
        stream_origin,
        live_transcode,
        seekable: !live_transcode,
        current_stream_bit_perfect: true,
        ..make_playback_update()
    }
}

/// [`tick_with`] for an engine on `song` itself, its stream sent with
/// `codec` and `byte_len` (a live transcode, without a length, when
/// `live_transcode`).
fn tick_for(
    song: &nokkvi_data::types::song::Song,
    codec: Option<&str>,
    live_transcode: bool,
    byte_len: Option<u64>,
) -> PlaybackStateUpdate {
    use nokkvi_data::audio::{StreamDelivery, StreamFacts};
    let stream = StreamFacts {
        delivery: if live_transcode {
            StreamDelivery::Unsized
        } else {
            StreamDelivery::Sized
        },
        byte_len,
        codec: codec.map(str::to_string),
        offset_secs: 0,
    };
    tick_with(song, Some(&stream_url_of(&song.id)), Some(stream))
}

/// Navidrome serves a transcode that is finished in its cache like a file:
/// sized, in ranges. Its length is not the song's file size, so the label
/// names the codec that plays, not the song's `.flac`, and the badge stays
/// off.
#[test]
fn a_cached_transcode_of_a_flac_song_shows_its_codec_and_no_badge() {
    let mut app = test_app();
    let song = listed_song("/m/a/01.flac", 31_000_000);

    let _ = app.handle_playback_state_updated(tick_for(&song, Some("mp3"), false, Some(4_100_000)));

    assert_eq!(app.playback.format_suffix, "mp3");
    assert!(!app.playback.bit_perfect_engaged);
}

/// A re-encode to the song's own codec (a 320 kbps MP3 capped to 128) is
/// still a transcode: its label stays true, but it never shows the badge.
#[test]
fn a_same_codec_reencode_never_shows_the_badge() {
    let mut app = test_app();
    let song = listed_song("/m/a/01.mp3", 9_600_000);

    let _ = app.handle_playback_state_updated(tick_for(&song, Some("mp3"), false, Some(3_800_000)));

    assert_eq!(app.playback.format_suffix, "mp3");
    assert!(!app.playback.bit_perfect_engaged);
}

/// The control: the song's own file arrives at exactly its file size, so
/// it keeps its suffix and the badge.
#[test]
fn the_songs_own_file_keeps_its_label_and_the_badge() {
    let mut app = test_app();
    let song = listed_song("/m/a/01.flac", 31_000_000);

    let _ =
        app.handle_playback_state_updated(tick_for(&song, Some("flac"), false, Some(31_000_000)));

    assert_eq!(app.playback.format_suffix, "flac");
    assert!(app.playback.bit_perfect_engaged);
}

/// The song's own file keeps its suffix whatever Symphonia names the codec
/// inside it: PCM or ADPCM in a WAV, ALAC, AAC or FLAC in an MP4, Vorbis or
/// Opus in an Ogg.
#[test]
fn the_songs_own_file_keeps_its_suffix_whatever_its_codec() {
    for (path, codec) in [
        ("/m/a/01.wav", "pcm_s24le"),
        ("/m/a/01.wav", "adpcm_ms"),
        ("/m/a/01.aif", "pcm_s16be"),
        ("/m/a/01.m4a", "alac"),
        ("/m/a/01.m4a", "aac"),
        ("/m/a/01.mp4", "flac"),
        ("/m/a/01.ogg", "vorbis"),
        ("/m/a/01.ogg", "opus"),
    ] {
        let mut app = test_app();
        let song = listed_song(path, 12_345_678);

        let _ = app.handle_playback_state_updated(tick_for(
            &song,
            Some(codec),
            false,
            Some(12_345_678),
        ));

        let suffix = path.rsplit('.').next().unwrap_or_default();
        assert_eq!(app.playback.format_suffix, suffix, "{path} holding {codec}");
        assert!(app.playback.bit_perfect_engaged, "{path} holding {codec}");
    }
}

/// A transcode into a codec the song's container can also hold is still a
/// transcode: an Ogg Vorbis song sent as Opus, an M4A sent as ADTS AAC, a
/// WebM or MKA sent as anything. Its length (or its lack of one) gives it
/// away, so the label names the codec, not the song's container.
#[test]
fn a_transcode_within_the_songs_container_family_shows_its_codec() {
    for (path, codec, live_transcode, byte_len) in [
        ("/m/a/01.ogg", "opus", false, Some(3_000_000)),
        ("/m/a/01.ogg", "opus", true, None),
        ("/m/a/01.m4a", "aac", false, Some(7_000_000)),
        ("/m/a/01.webm", "mp3", false, Some(4_000_000)),
        ("/m/a/01.mka", "flac", false, Some(20_000_000)),
        ("/m/a/01.mka", "opus", true, None),
    ] {
        let mut app = test_app();
        let song = listed_song(path, 25_000_000);

        let _ = app.handle_playback_state_updated(tick_for(
            &song,
            Some(codec),
            live_transcode,
            byte_len,
        ));

        assert_eq!(app.playback.format_suffix, codec, "{path} sent as {codec}");
        assert!(!app.playback.bit_perfect_engaged, "{path} sent as {codec}");
    }
}

/// Without the song's file size (a server that sent none) a length proves
/// nothing either way, so the badge stays off; the label then goes by
/// whether the codec belongs to the suffix's container, and an ALAC `.m4a`
/// keeps its suffix.
#[test]
fn an_unknown_file_size_never_shows_the_badge() {
    let mut app = test_app();
    let song = listed_song("/m/a/01.m4a", 0);

    let _ =
        app.handle_playback_state_updated(tick_for(&song, Some("alac"), false, Some(31_000_000)));

    assert_eq!(app.playback.format_suffix, "m4a");
    assert!(!app.playback.bit_perfect_engaged);
}

/// While a skip's decoder builds the engine knows nothing of the target,
/// and what sounds is still the outgoing track that earned the badge. The
/// label shows the song's suffix and the badge holds with its verdict (the
/// probe countdown runs on as on any tick of the same track) until the
/// target is judged at the fire. It used to blink off on every Relaxed
/// crossfade skip between two files.
#[test]
fn a_pending_tick_keeps_an_engaged_badge_and_its_verdict() {
    let mut app = test_app();
    let song = listed_song("/m/a/01.flac", 31_000_000);
    let _ =
        app.handle_playback_state_updated(tick_for(&song, Some("flac"), false, Some(31_000_000)));
    assert!(
        app.playback.bit_perfect_engaged,
        "precondition: the file has the badge"
    );
    app.playback.bit_perfect_status = crate::state::BitPerfectStatus::Verified;
    let probe_ticks = app.playback.bit_perfect_probe_ticks;

    let _ = app.handle_playback_state_updated(tick_with(&song, None, None));

    assert_eq!(app.playback.format_suffix, "flac");
    assert!(app.playback.bit_perfect_engaged, "the badge blinked off");
    assert_eq!(
        app.playback.bit_perfect_status,
        crate::state::BitPerfectStatus::Verified
    );
    assert_eq!(
        app.playback.bit_perfect_probe_ticks,
        probe_ticks - 1,
        "the countdown runs on, neither reset nor frozen"
    );
}

/// A pending tick can also be the first to carry a new track's rate (a
/// hard load landing between the tick's engine and queue reads). The held
/// badge still treats that as a transition: the old verdict is cleared and
/// the device is probed at once, not up to a second later.
#[test]
fn a_pending_tick_with_a_new_rate_clears_the_verdict_and_re_probes() {
    let mut app = test_app();
    let song = listed_song("/m/a/01.flac", 31_000_000);
    let _ =
        app.handle_playback_state_updated(tick_for(&song, Some("flac"), false, Some(31_000_000)));
    app.playback.bit_perfect_status = crate::state::BitPerfectStatus::Verified;
    app.playback.bit_perfect_probe_ticks = 3;

    let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
        sample_rate: 96_000,
        ..tick_with(&song, None, None)
    });

    assert!(app.playback.bit_perfect_engaged);
    assert_eq!(
        app.playback.bit_perfect_status,
        crate::state::BitPerfectStatus::Unknown,
        "the old rate's verdict survived the change"
    );
    assert!(
        app.playback.bit_perfect_probe_ticks > 3,
        "no probe went out for the new rate"
    );
}

/// A pending tick only holds a verdict an earlier tick earned: it never
/// turns the badge on, from a cold start or after a transcode.
#[test]
fn a_pending_tick_never_engages_the_badge() {
    let mut app = test_app();
    let song = listed_song("/m/a/01.flac", 31_000_000);

    let _ = app.handle_playback_state_updated(tick_with(&song, None, None));
    assert!(!app.playback.bit_perfect_engaged, "from a cold start");

    let _ = app.handle_playback_state_updated(tick_for(&song, Some("mp3"), false, Some(4_100_000)));
    let _ = app.handle_playback_state_updated(tick_with(&song, None, None));
    assert!(!app.playback.bit_perfect_engaged, "after a transcode");
}

/// A held badge still goes off when playback stops during the wait.
#[test]
fn a_pending_tick_drops_the_badge_when_playback_stops() {
    let mut app = test_app();
    let song = listed_song("/m/a/01.flac", 31_000_000);
    let _ =
        app.handle_playback_state_updated(tick_for(&song, Some("flac"), false, Some(31_000_000)));

    let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
        playing: false,
        ..tick_with(&song, None, None)
    });

    assert!(!app.playback.bit_perfect_engaged);
}

/// An auto crossfade's finalize moves the engine to the next song a moment
/// before the queue follows, so a tick in between pairs the next song's
/// stream with this song. It must not judge this song by it (an "mp3" label
/// on a FLAC, the badge dropping and coming back): it holds the verdict
/// until the queue catches up.
#[test]
fn a_tick_whose_engine_already_names_the_next_song_holds_the_verdict() {
    use nokkvi_data::audio::{StreamDelivery, StreamFacts};
    let mut app = test_app();
    let song = listed_song("/m/a/01.flac", 31_000_000);
    let _ =
        app.handle_playback_state_updated(tick_for(&song, Some("flac"), false, Some(31_000_000)));
    assert!(
        app.playback.bit_perfect_engaged,
        "precondition: the file has the badge"
    );
    let next_song = StreamFacts {
        delivery: StreamDelivery::Sized,
        byte_len: Some(4_100_000),
        codec: Some("mp3".to_string()),
        offset_secs: 0,
    };

    let _ = app.handle_playback_state_updated(tick_with(
        &song,
        Some(&stream_url_of("song_2")),
        Some(next_song),
    ));

    assert_eq!(app.playback.format_suffix, "flac");
    assert!(app.playback.bit_perfect_engaged, "the badge dropped");
}

/// With the origin unknown, a codec that belongs to the suffix's container
/// keeps the suffix, so no untranscoded file is mislabelled: PCM and ADPCM
/// in WAV and AIFF, every codec Symphonia reads from MP4, Vorbis, Opus and
/// FLAC in Ogg, anything in Matroska or WebM, and a codec-named suffix.
#[test]
fn with_the_origin_unknown_a_codec_in_the_suffixs_container_keeps_the_suffix() {
    use crate::update::playback::song_format_label;
    for (suffix, codecs) in [
        (
            "wav",
            &[
                "pcm_s16le",
                "pcm_s24le",
                "pcm_f32le",
                "pcm_mulaw",
                "adpcm_ms",
                "adpcm_ima_wav",
            ][..],
        ),
        ("wave", &["pcm_s16le"][..]),
        ("aif", &["pcm_s16be", "pcm_s24be"][..]),
        ("aiff", &["pcm_s16be", "pcm_alaw"][..]),
        ("aifc", &["pcm_s16le", "adpcm_ima_qt"][..]),
        (
            "m4a",
            &["aac", "alac", "mp3", "flac", "opus", "pcm_s16be"][..],
        ),
        ("m4b", &["aac", "alac"][..]),
        (
            "mp4",
            &["aac", "alac", "mp3", "flac", "opus", "pcm_s24le"][..],
        ),
        ("ogg", &["vorbis", "opus", "flac"][..]),
        ("oga", &["vorbis", "opus", "flac"][..]),
        ("mka", &["flac", "opus", "vorbis", "aac", "pcm_s16le"][..]),
        ("mkv", &["opus"][..]),
        ("webm", &["opus", "vorbis"][..]),
        ("flac", &["flac"][..]),
        ("mp3", &["mp3"][..]),
        ("mp2", &["mp2"][..]),
        ("opus", &["opus"][..]),
        ("aac", &["aac"][..]),
    ] {
        for codec in codecs {
            let path = format!("/m/a/01.{suffix}");
            assert_eq!(
                song_format_label(&path, Some(codec), StreamOrigin::Unknown),
                suffix,
                "{suffix} holding {codec}"
            );
        }
    }
}

/// With the origin unknown, a codec no file of that suffix holds can only
/// be a transcode: the label names the codec.
#[test]
fn with_the_origin_unknown_a_codec_outside_the_suffixs_container_names_the_codec() {
    use crate::update::playback::song_format_label;
    for (suffix, codec) in [
        ("flac", "mp3"),
        ("flac", "opus"),
        ("mp3", "opus"),
        ("opus", "vorbis"),
        ("wav", "mp3"),
        ("aiff", "flac"),
        ("m4a", "vorbis"),
        ("ogg", "mp3"),
        ("ogg", "aac"),
        ("ape", "opus"),
        ("dsf", "mp3"),
    ] {
        let path = format!("/m/a/01.{suffix}");
        assert_eq!(
            song_format_label(&path, Some(codec), StreamOrigin::Unknown),
            codec,
            "{suffix} sent as {codec}"
        );
    }
}

// ============================================================================
// Next / Previous: a failed load is not the end of the queue
// ============================================================================

/// The toast a transport result message pushes, if it pushes one.
fn pushed_toast(message: crate::app_message::Message) -> Option<nokkvi_data::types::toast::Toast> {
    match message {
        crate::app_message::Message::Toast(crate::app_message::ToastMessage::Push(toast)) => {
            Some(toast)
        }
        _ => None,
    }
}

/// A Next whose song failed to load (the server's transcode limit, live:
/// HTTP 429) says why, as Enter does, instead of claiming the queue ended.
#[test]
fn a_next_that_failed_to_load_says_why_not_no_next_track() {
    use nokkvi_data::{audio::ServerBusy, types::toast::ToastLevel};
    let busy = anyhow::Error::new(ServerBusy {
        message: Some("too many concurrent transcodes, please retry shortly".to_owned()),
    })
    .context("Failed to load the next song");

    let toast = pushed_toast(crate::update::playback::next_track_result_message(
        Err(busy),
        false,
        false,
    ))
    .expect("a toast");

    assert_eq!(toast.level, ToastLevel::Error);
    assert_eq!(
        toast.message,
        "Failed to play song: the server is busy. Try again in a few seconds."
    );
}

/// The real end of the queue still says so, and a Next that moved the
/// queue refreshes it (reloads it under consume).
#[test]
fn the_end_of_the_queue_still_says_no_next_track() {
    use nokkvi_data::types::toast::ToastLevel;
    let toast = pushed_toast(crate::update::playback::next_track_result_message(
        Ok(false),
        false,
        false,
    ))
    .expect("a toast");
    assert_eq!(toast.level, ToastLevel::Info);
    assert_eq!(toast.message, "No next track");

    // Consume took the last song: the rows load again, and it still says so.
    let message = crate::update::playback::next_track_result_message(Ok(false), true, false);
    assert!(matches!(
        message,
        crate::app_message::Message::Playback(crate::app_message::PlaybackMessage::QueueRanOut)
    ));
    let mut app = test_app();
    let _ = app.update(message);
    let said = app.toast.toasts.back().map(|toast| toast.message.as_str());
    assert_eq!(said, Some("No next track"));

    assert!(matches!(
        crate::update::playback::next_track_result_message(Ok(true), true, true),
        crate::app_message::Message::LoadQueue
    ));
    assert!(matches!(
        crate::update::playback::next_track_result_message(Ok(true), false, false),
        crate::app_message::Message::Playback(crate::app_message::PlaybackMessage::Tick)
    ));
}

/// A Previous whose song failed to load says why too, instead of passing
/// for a step back that happened.
#[test]
fn a_previous_that_failed_to_load_says_why() {
    use nokkvi_data::types::toast::ToastLevel;
    let failed = anyhow::anyhow!("the server refused the stream (HTTP 500 Internal Server Error)");

    let toast = pushed_toast(crate::update::playback::prev_track_result_message(
        Err(failed),
        false,
    ))
    .expect("a toast");

    assert_eq!(toast.level, ToastLevel::Error);
    assert_eq!(
        toast.message,
        "Failed to play song: the server refused the stream (HTTP 500 Internal Server Error)"
    );
}

/// A failed play says the server's state in plain words wherever it comes
/// from: busy, no answer, or the error itself.
#[test]
fn a_failed_play_names_a_busy_or_silent_server_in_plain_words() {
    use nokkvi_data::audio::{NoAnswer, ServerBusy};
    let busy = anyhow::Error::new(ServerBusy { message: None });
    let silent = anyhow::Error::new(NoAnswer("connection refused".to_owned()))
        .context("Failed to open the stream connection");
    let other = anyhow::anyhow!("Cannot play - source is empty");

    assert_eq!(
        crate::update::playback::play_failure_text(&busy),
        "the server is busy. Try again in a few seconds."
    );
    assert_eq!(
        crate::update::playback::play_failure_text(&silent),
        "the server didn't answer."
    );
    assert_eq!(
        crate::update::playback::play_failure_text(&other),
        "Cannot play - source is empty"
    );
}

/// A requested transcode whose stream dropped and could not be resumed
/// ended its song early; the next tick says so once, as a warning, instead
/// of the silent skip it was.
#[test]
fn a_lost_stream_says_so_once() {
    use nokkvi_data::types::toast::ToastLevel;
    let mut app = test_app();
    let before = app.toast.toasts.len();

    let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
        stream_lost: true,
        ..reopenable_transcode_tick()
    });
    let after_loss = app.toast.toasts.len();
    let _ = app.handle_playback_state_updated(reopenable_transcode_tick());

    assert_eq!(after_loss, before + 1, "one toast");
    assert_eq!(app.toast.toasts.len(), after_loss, "said once");
    let toast = app.toast.toasts.back().expect("the toast");
    assert_eq!(toast.level, ToastLevel::Warning);
    assert_eq!(toast.message, "The server stopped sending this song.");
}

// ============================================================================
// A refused seek says why: the server chose the format, or can't seek it
// ============================================================================

/// The refusal toast of a seek on a live transcode, by whether nokkvi asked
/// for that transcode.
fn refusal_toast(requested_transcode: bool) -> nokkvi_data::types::toast::Toast {
    let mut app = test_app();
    let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
        stream_status: crate::state::StreamStatus {
            requested_transcode,
            ..crate::state::StreamStatus::default()
        },
        ..live_transcode_tick()
    });
    let _ = app.handle_seek(30.0);
    app.toast.toasts.back().cloned().expect("the refusal toast")
}

/// A transcode the server forced on its own (a transcoding set on nokkvi's
/// player in Navidrome) can't be reopened by nokkvi: the toast names the
/// server's choice.
#[test]
fn a_refused_seek_on_a_transcode_the_server_chose_says_so() {
    assert_eq!(
        refusal_toast(false).message,
        "Can't seek: your server is choosing this song's format"
    );
}

/// A smaller copy nokkvi asked for, on a server without `transcodeOffset`:
/// the toast says this server can't seek in it.
#[test]
fn a_refused_seek_on_a_smaller_copy_says_this_server_cant() {
    assert_eq!(
        refusal_toast(true).message,
        "Can't seek in a smaller copy on this server"
    );
}

// ============================================================================
// The bar while a station and a song change places
// ============================================================================

/// The queue rests on "Resting" (240 s) while station `r1` plays.
fn station_over_a_resting_song() -> crate::Nokkvi {
    let mut app = test_app();
    let mut row = crate::test_helpers::make_queue_song("s1", "Resting", "Band", "Record");
    row.duration_seconds = 240;
    app.queue_current.entry_id = Some(row.entry_id);
    app.library.queue_songs = vec![row].into();
    app.scrobble.tracked_song_id = Some("s1".into());
    app.active_playback = radio_playing("r1");
    let _ = app.handle_playback_state_updated(station_tick(true));
    app
}

/// A tick of station `r1`; `engine_on_item` false while it still connects.
fn station_tick(engine_on_item: bool) -> PlaybackStateUpdate {
    PlaybackStateUpdate {
        position: 33,
        duration: 0,
        title: "r1".into(),
        artist: String::new(),
        album: String::new(),
        format_suffix: "mp3".into(),
        song_id: Some("r1".into()),
        station_id: Some("r1".into()),
        engine_on_item,
        ..make_playback_update()
    }
}

fn assert_the_bar_shows_the_resting_song(app: &crate::Nokkvi) {
    assert_eq!(app.playback.title, "Resting");
    assert_eq!(app.playback.artist, "Band");
    assert_eq!(app.playback.album, "Record");
    assert_eq!((app.playback.position, app.playback.duration), (0, 240));
    assert_eq!(app.playback.format_suffix, "");
}

#[test]
fn leaving_a_station_names_the_song_whose_cover_and_stars_the_bar_shows() {
    let mut app = station_over_a_resting_song();

    app.guard_play_action();
    assert_the_bar_shows_the_resting_song(&app);

    // The station sounds on until the play reaches the engine.
    let _ = app.handle_playback_state_updated(station_tick(true));
    assert_the_bar_shows_the_resting_song(&app);
}

#[test]
fn leaving_a_station_for_an_empty_queue_drops_the_stations_name() {
    let mut app = station_over_a_resting_song();
    app.library.queue_songs = Vec::new().into();
    app.scrobble.tracked_song_id = None;

    app.guard_play_action();

    assert_eq!(app.playback.title, "Not Playing");
    assert_eq!((app.playback.position, app.playback.duration), (0, 0));
}

#[test]
fn a_station_that_still_connects_shows_no_time_of_the_song_before() {
    let mut app = test_app();
    let _ = app.handle_playback_state_updated(make_playback_update());
    assert_eq!((app.playback.position, app.playback.duration), (42, 200));

    let station = radio_playing("r1").radio_station().unwrap().clone();
    let _ = app.start_station(station, "play the station");
    assert_eq!((app.playback.position, app.playback.duration), (0, 0));

    // A tick of the old song, then one read before the engine moved over.
    for tick in [make_playback_update(), station_tick(false)] {
        let _ = app.handle_playback_state_updated(tick);
        assert_eq!((app.playback.position, app.playback.duration), (0, 0));
        assert_eq!(app.playback.format_suffix, "");
    }

    let _ = app.handle_playback_state_updated(station_tick(true));
    assert_eq!(app.playback.position, 33);
    assert_eq!(app.playback.format_suffix, "mp3");
}

// ============================================================================
// What the controls ask the player for
// ============================================================================

mod asked_of_the_player {
    use nokkvi_data::{audio::engine::PlaybackState, types::radio_station::RadioStation};

    use super::super::ipc::verb;
    use crate::{
        app_message::{Message, PlaybackMessage},
        services::{mpris::MprisEvent, tray::TrayEvent},
        test_helpers::seed_radio_playback,
        test_session::Session,
        views::QueueMessage,
        widgets::SlotListPageMessage,
    };

    #[test]
    fn next_plays_the_next_song_from_every_control() {
        for (control, next) in [
            ("nokkvi next", verb("next", serde_json::Value::Null)),
            ("the media key", Message::Mpris(MprisEvent::Next)),
            ("the tray", Message::Tray(TrayEvent::Next)),
        ] {
            let mut session = Session::start();
            session.queue(3, 1);
            session.follow(next);
            assert_eq!(session.streamed(), ["s2"], "{control}");
        }
    }

    #[test]
    fn stop_stops_the_engine_from_every_control() {
        for (control, stop) in [
            ("nokkvi stop", verb("stop", serde_json::Value::Null)),
            ("the media key", Message::Mpris(MprisEvent::Stop)),
            ("the player bar", Message::Playback(PlaybackMessage::Stop)),
        ] {
            let mut session = Session::start();
            let engine = session.shell.playback().audio_engine();
            engine.blocking_lock().force_playing_for_test();
            session.send(stop);
            let engine = engine.blocking_lock();
            assert!(!engine.playing(), "{control}");
            // Not paused either: a pause keeps the place.
            assert_eq!(engine.state(), PlaybackState::Stopped, "{control}");
        }
    }

    #[test]
    fn play_after_a_stop_starts_the_song_the_engine_holds() {
        let mut session = Session::start();
        session.queue(3, 0);
        let click = SlotListPageMessage::ClickPlay(1);
        session.send(Message::Queue(QueueMessage::SlotList(click)));
        assert_eq!(session.streamed(), ["s1"], "precondition");
        let asked = session.asked("stream").len();
        // What the tick after that play reports.
        session.app.playback.engine_loaded = true;

        session.send(Message::Playback(PlaybackMessage::Play));

        assert!(session.asked("stream").len() > asked, "s1 starts again");
        assert_eq!(session.streamed(), ["s1"]);
    }

    #[test]
    fn next_and_previous_on_a_station_tune_to_its_neighbours() {
        for (press, neighbour) in [
            (PlaybackMessage::NextTrack, 2),
            (PlaybackMessage::PrevTrack, 0),
        ] {
            let mut session = Session::start();
            let stations = ["a", "b", "c"].map(|id| RadioStation {
                id: id.to_owned(),
                name: id.to_owned(),
                stream_url: format!("{}/station/{id}", session.server.base_url),
                home_page_url: None,
                cover_art: None,
            });
            seed_radio_playback(&mut session.app);
            if let crate::state::ActivePlayback::Radio(radio) = &mut session.app.active_playback {
                radio.station = stations[1].clone();
            }
            session.app.library.radio_stations = stations.to_vec().into();

            session.send(Message::Playback(press));

            let engine = session.shell.playback().audio_engine();
            let tuned_to = engine.blocking_lock().source().to_owned();
            assert_eq!(tuned_to, stations[neighbour].stream_url);
        }
    }
}

/// The Repeat button's three states, as the backend answers each press:
/// off, this song, the whole queue.
#[test]
fn repeat_one_and_repeat_queue_show_as_themselves() {
    use crate::{Message, app_message::PlaybackMessage};

    let mut app = test_app();
    for (song, queue) in [(true, false), (false, true), (false, false)] {
        let _ = app.update(Message::Playback(PlaybackMessage::RepeatToggled(
            song, queue,
        )));
        assert_eq!((app.modes.repeat, app.modes.repeat_queue), (song, queue));
    }
}

/// At launch each view takes the sort saved for it, not a neighbour's.
#[test]
fn every_view_takes_its_own_saved_sort_at_launch() {
    use nokkvi_data::types::{
        queue::{QueueSortPreferences, SortPreferences},
        queue_sort_mode::QueueSortMode,
        sort_mode::SortMode,
    };

    let mut app = test_app();
    let saved = nokkvi_data::types::view_preferences::AllViewPreferences {
        albums: SortPreferences::new(SortMode::AlbumArtist, true),
        artists: SortPreferences::new(SortMode::SongCount, false),
        songs: SortPreferences::new(SortMode::Bpm, true),
        genres: SortPreferences::new(SortMode::AlbumCount, false),
        playlists: SortPreferences::new(SortMode::Duration, true),
        queue: QueueSortPreferences::new(QueueSortMode::Rating, false),
    };
    let _ = app.handle_view_preferences_loaded(saved);

    let shown = [
        &app.albums_page.common,
        &app.artists_page.common,
        &app.songs_page.common,
        &app.genres_page.common,
        &app.playlists_page.common,
    ]
    .map(|page| (page.current_sort_mode, page.sort_ascending));
    assert_eq!(
        shown,
        [
            (SortMode::AlbumArtist, true),
            (SortMode::SongCount, false),
            (SortMode::Bpm, true),
            (SortMode::AlbumCount, false),
            (SortMode::Duration, true),
        ]
    );
    assert_eq!(app.queue_page.queue_sort_mode, QueueSortMode::Rating);
    assert!(!app.queue_page.common.sort_ascending);
}
