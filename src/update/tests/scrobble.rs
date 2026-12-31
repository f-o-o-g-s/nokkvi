//! Tests for scrobble submission latching, retry, and now-playing heartbeat.

use nokkvi_data::services::api::scrobble::ScrobbleError;

use crate::{app_message::PlaybackStateUpdate, test_helpers::*};

fn threshold_crossing_update(song_id: &str, pos: u32, dur: u32) -> PlaybackStateUpdate {
    PlaybackStateUpdate {
        position: pos,
        position_ms: pos.saturating_mul(1000),
        duration: dur,
        playing: true,
        paused: false,
        title: "Song".to_string(),
        artist: "Artist".to_string(),
        album: "Album".to_string(),
        art_url: None,
        cover: crate::services::mpris_art_writer::CoverFile::None,
        engine_on_item: true,
        engine_loaded: true,
        announced_row_gone: None,
        read_at: std::time::Instant::now(),
        random: false,
        repeat: false,
        repeat_queue: false,
        consume: false,
        current_index: Some(0),
        current_entry_id: Some(0),
        song_id: Some(song_id.to_string()),
        format_suffix: "flac".to_string(),
        sample_rate: 44100,
        current_stream_bit_perfect: false,
        bitrate: 1411,
        seekable: true,
        live_transcode: false,
        stream_origin: crate::state::StreamOrigin::OriginalFile,
        live_icy_metadata: None,
        bpm: None,
        seek_epoch: 0,
        next_track_epoch: 0,
        seek_failure: None,
        stream_lost: false,
        station_lost: false,
        autoplay_runway: None,
        queue_ran_out_epoch: 0,
        went_on_epoch: 0,
        last_cut_end: 0,
        stream_status: crate::state::StreamStatus::default(),
        station_id: None,
    }
}

fn radio_app() -> crate::Nokkvi {
    let mut app = test_app();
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

// ============================================================================
// I23 — submission latches on confirmed success, not on intent
// ============================================================================

#[test]
fn submit_dispatch_does_not_latch_submitted_on_intent() {
    let mut app = test_app();
    // Same song already tracked; nearly all of it listened (200s track, 50%
    // default threshold crossed). The tick pushes a Submit.
    app.scrobble.tracked_song_id = Some("s".to_string());
    app.scrobble.current_song_duration = 200;
    app.scrobble.last_position = 100.0;
    app.scrobble.listening_time = 105.0;
    app.scrobble.submitted = false;
    app.scrobble.submission_in_flight = false;
    app.settings.scrobble_threshold = 0.5;

    let _ = app.handle_playback_state_updated(threshold_crossing_update("s", 101, 200));

    // Intent must NOT latch `submitted`; only a confirmed result may. The
    // in-flight guard is raised so further ticks do not spam duplicate GETs.
    assert!(
        !app.scrobble.submitted,
        "submitted must not latch on submission intent"
    );
    assert!(
        app.scrobble.submission_in_flight,
        "in-flight guard must be raised while a submission is pending"
    );
}

#[test]
fn failed_submission_leaves_retryable() {
    let mut app = test_app();
    app.scrobble.submitted = false;
    app.scrobble.submission_in_flight = true;

    let _ = app.handle_scrobble_submission_result(
        app.scrobble.play.current(),
        Err(ScrobbleError::Failed("boom".to_string())),
    );

    assert!(
        !app.scrobble.submitted,
        "a failed submission must not latch submitted"
    );
    assert!(
        !app.scrobble.submission_in_flight,
        "a failed submission must clear the in-flight guard so the next tick retries"
    );
}

/// Navidrome answers a dead credential with a failed envelope; the scrobble
/// used to read that as success. A rejected session now drops to login, and
/// the in-flight latch stays up so the dead session is not asked again
/// (`reset_session_state` clears it for the next login).
#[test]
fn a_scrobble_rejected_by_the_session_goes_to_login() {
    let msg = crate::Nokkvi::scrobble_submission_message(0, Err(ScrobbleError::SessionRejected));
    assert!(
        matches!(msg, crate::app_message::Message::SessionExpired),
        "got {msg:?}"
    );
    let msg = crate::Nokkvi::now_playing_error_message(ScrobbleError::SessionRejected);
    assert!(
        matches!(msg, crate::app_message::Message::SessionExpired),
        "the now-playing heartbeat too, got {msg:?}"
    );
}

/// A scrobble the server refused (a failed envelope that is not a dead
/// session) gets the same answer every time: it is not sent again for this
/// play, where a retryable failure is.
#[test]
fn a_refused_scrobble_is_not_sent_again_for_this_play() {
    let mut app = test_app();
    app.scrobble.submitted = false;
    app.scrobble.submission_in_flight = true;

    let _ = app.handle_scrobble_submission_result(
        app.scrobble.play.current(),
        Err(ScrobbleError::Refused("scrobble: Song not found".into())),
    );

    assert!(!app.scrobble.submitted, "a refusal is not a confirmed play");
    assert!(
        app.scrobble.submission_in_flight,
        "the latch stays up, so the next tick does not ask again"
    );
    assert!(!app.scrobble.should_scrobble(200, 0.0));
}

#[test]
fn successful_submission_latches_submitted() {
    let mut app = test_app();
    app.scrobble.submitted = false;
    app.scrobble.submission_in_flight = true;

    let _ = app.handle_scrobble_submission_result(
        app.scrobble.play.current(),
        Ok(app.scrobbled_song("s".into())),
    );

    assert!(
        app.scrobble.submitted,
        "a confirmed submission must latch submitted"
    );
    assert!(
        !app.scrobble.submission_in_flight,
        "a confirmed submission must clear the in-flight guard"
    );
}

// ============================================================================
// A submission's answer belongs to the play it was sent for
// ============================================================================

/// The play before (here a lap of the same song, so the song id cannot tell
/// them apart) is submitted at the change, and the server accepts it once the
/// new play is tracked. Read as the tracked play's answer, it marked the new
/// play submitted, and that play was never scrobbled.
#[test]
fn an_answer_for_the_play_before_does_not_mark_the_new_play_submitted() {
    let mut app = test_app();
    app.settings.scrobbling_enabled = true;
    app.settings.scrobble_threshold = 0.5;
    app.playback.playing = true;
    app.playback.duration = 200;
    app.scrobble
        .reset_for_new_song(Some("a".to_string()), 0.0, 200);
    let play_before = app.scrobble.play.current();
    let _ = app.handle_scrobble_song_started_again("a".to_string());
    app.scrobble.listening_time = 150.0;

    let _ = app.handle_scrobble_submission_result(play_before, Ok(app.scrobbled_song("a".into())));

    assert!(
        !app.scrobble.submitted,
        "the new play is still owed its own scrobble"
    );
    assert!(app.scrobble.should_scrobble(200, 0.5));

    let _ = app.handle_scrobble_submission_result(
        app.scrobble.play.current(),
        Ok(app.scrobbled_song("a".into())),
    );
    assert!(app.scrobble.submitted, "its own answer marks it");
}

/// The submission a song change or a new play of the same song owes the
/// play before carries THAT play's number: read after the tracker moved on,
/// its answer would be taken for the new play's again.
#[test]
fn the_play_befores_submission_carries_its_own_number() {
    use crate::app_message::ScrobbleMessage;

    let mut app = test_app();
    app.scrobble
        .reset_for_new_song(Some("a".to_string()), 0.0, 200);
    let play_before = app.scrobble.play.current();

    let submit = app.track_new_play(Some("a".into()), Some("b".into()), 0.0, 180);

    assert!(
        matches!(
            &submit,
            Some(ScrobbleMessage::Submit { song_id, play }) if song_id == "a" && *play == play_before
        ),
        "got {submit:?}"
    );
    assert!(!app.scrobble.play.accepts(play_before), "b is a new play");
    assert_eq!(app.scrobble.tracked_song_id.as_deref(), Some("b"));
    assert!(
        app.track_new_play(None, Some("c".into()), 0.0, 180)
            .is_none(),
        "nothing owed, nothing sent"
    );
}

/// Stop, then Play: the tick's length can read 0 by then (and a station's
/// always does), and a play judged against 0 is never submitted. The play
/// before is judged against the tracked song's own length, so one still
/// owed (the server was failing) goes out when the song starts again.
#[test]
fn a_play_owed_at_a_start_by_hand_is_judged_by_the_songs_own_length() {
    let mut app = test_app();
    app.settings.scrobbling_enabled = true;
    app.settings.scrobble_threshold = 0.5;
    app.scrobble
        .reset_for_new_song(Some("a".to_string()), 0.0, 200);
    app.scrobble.listening_time = 150.0;
    app.playback.duration = 0;

    assert!(app.finished_lap_submits());
    let _ = app.handle_scrobble_song_started_again("a".to_string());
    assert_eq!(
        app.scrobble.current_song_duration, 200,
        "the new play keeps the song's length"
    );
}

/// A late failure for the play before must not reopen the new play's
/// in-flight guard: its own submission is still out, and the next tick would
/// send it a second time.
#[test]
fn a_failure_for_the_play_before_leaves_the_new_plays_guard_up() {
    let mut app = test_app();
    app.scrobble
        .reset_for_new_song(Some("a".to_string()), 0.0, 200);
    let play_before = app.scrobble.play.current();
    app.scrobble
        .reset_for_new_song(Some("b".to_string()), 0.0, 200);
    app.scrobble.submission_in_flight = true;

    let _ = app.handle_scrobble_submission_result(
        play_before,
        Err(ScrobbleError::Failed("HTTP 500".into())),
    );

    assert!(
        app.scrobble.submission_in_flight,
        "the new play's submission is still out"
    );
}

/// An accepted scrobble for a play already left still counted on the server,
/// so what follows a confirmed play (the lists' play count, the rating
/// reminder) follows it.
#[test]
fn an_accepted_play_already_left_still_counts_locally() {
    use crate::app_message::{HotkeyMessage, Message};
    let mut app = test_app();
    app.settings.rating_reminder_enabled = true;
    app.library.queue_songs = vec![make_queue_song("a", "Title", "Artist", "Album")].into();
    app.scrobble
        .reset_for_new_song(Some("a".to_string()), 0.0, 200);
    let play_before = app.scrobble.play.current();
    app.scrobble
        .reset_for_new_song(Some("b".to_string()), 0.0, 200);

    let sent = crate::test_session::ready(
        app.handle_scrobble_submission_result(play_before, Ok(app.scrobbled_song("a".into()))),
    );

    let counted = |m: &Message| matches!(m, Message::Hotkey(HotkeyMessage::SongPlayCountIncremented(id)) if id == "a");
    assert!(sent.iter().any(counted), "{sent:?}");
    assert_eq!(app.last_reminded_song_id.as_deref(), Some("a"));
}

// ============================================================================
// I24 — now-playing heartbeat (resume re-emit + periodic refresh)
// ============================================================================

/// A tick of song `s` at `pos` with the transport as given.
fn transport_tick(pos: u32, playing: bool, paused: bool) -> PlaybackStateUpdate {
    PlaybackStateUpdate {
        playing,
        paused,
        ..threshold_crossing_update("s", pos, 200)
    }
}

/// The heartbeat ends at a pause, and a now-playing that comes due while
/// paused is not sent. The first tick that hears the song again arms a new
/// one, whichever control resumed it: the Play button, MPRIS and the `play`
/// verb go through `handle_play`, which armed nothing, so a song paused in
/// its first two seconds was never announced.
#[test]
fn the_tick_that_hears_a_song_again_rearms_now_playing() {
    let mut app = test_app();
    app.settings.scrobbling_enabled = true;
    let _ = app.handle_playback_state_updated(transport_tick(10, true, false));
    let playing = app.scrobble.now_playing_timer_id;

    let _ = app.handle_playback_state_updated(transport_tick(11, true, false));
    assert_eq!(
        app.scrobble.now_playing_timer_id, playing,
        "a song that keeps playing arms nothing"
    );

    let _ = app.handle_pause();
    let _ = app.handle_playback_state_updated(transport_tick(11, true, true));
    assert_eq!(
        app.scrobble.now_playing_timer_id, playing,
        "nor does a pause"
    );

    let _ = app.handle_play();
    let _ = app.handle_playback_state_updated(transport_tick(11, true, false));
    assert!(
        app.scrobble.now_playing_timer_id > playing,
        "the resume is announced"
    );

    // Stop, then the same song from stopped.
    let resumed = app.scrobble.now_playing_timer_id;
    let _ = app.handle_stop();
    let _ = app.handle_playback_state_updated(transport_tick(0, false, false));
    let _ = app.handle_playback_state_updated(transport_tick(0, true, false));
    assert!(app.scrobble.now_playing_timer_id > resumed);
}

/// A song change arms its own now-playing: the tick that brings it arms
/// once, not twice.
#[test]
fn a_song_change_that_starts_playback_arms_once() {
    let mut app = test_app();
    app.settings.scrobbling_enabled = true;
    let before = app.scrobble.now_playing_timer_id;

    let _ = app.handle_playback_state_updated(transport_tick(0, true, false));

    assert_eq!(app.scrobble.now_playing_timer_id, before + 1);
}

#[test]
fn now_playing_refresh_rearms_when_live() {
    let mut app = test_app();
    app.settings.scrobbling_enabled = true;
    app.scrobble.now_playing_timer_id = 7;
    app.playback.playing = true;
    app.playback.paused = false;
    // active_playback defaults to Queue.

    let _ = app.handle_scrobble_now_playing_refresh(7, "s".to_string());
    // A live refresh re-arms — the timer generation advances.
    assert!(
        app.scrobble.now_playing_timer_id > 7,
        "a live heartbeat must re-arm (bump the timer generation)"
    );
}

#[test]
fn now_playing_refresh_noop_when_stale() {
    let mut app = test_app();
    app.settings.scrobbling_enabled = true;
    app.scrobble.now_playing_timer_id = 7;
    app.playback.playing = true;
    app.playback.paused = false;

    // Stale generation (a song change already bumped the id).
    let _ = app.handle_scrobble_now_playing_refresh(6, "s".to_string());
    assert_eq!(
        app.scrobble.now_playing_timer_id, 7,
        "a stale heartbeat must be a no-op (no re-arm)"
    );
}

#[test]
fn now_playing_refresh_noop_when_paused() {
    let mut app = test_app();
    app.settings.scrobbling_enabled = true;
    app.scrobble.now_playing_timer_id = 7;
    app.playback.playing = true;
    app.playback.paused = true;

    let _ = app.handle_scrobble_now_playing_refresh(7, "s".to_string());
    assert_eq!(
        app.scrobble.now_playing_timer_id, 7,
        "a paused heartbeat must be a no-op (no re-arm)"
    );
}

#[test]
fn now_playing_refresh_noop_when_radio() {
    let mut app = radio_app();
    app.settings.scrobbling_enabled = true;
    app.scrobble.now_playing_timer_id = 7;
    app.playback.playing = true;
    app.playback.paused = false;

    let _ = app.handle_scrobble_now_playing_refresh(7, "s".to_string());
    assert_eq!(
        app.scrobble.now_playing_timer_id, 7,
        "radio playback must not heartbeat now-playing (no re-arm)"
    );
}

// ============================================================================
// A station plays: the queue song the tracker still names is not announced
// ============================================================================

/// The tracker keeps the last queue song through a station (its listening
/// time is still that song's). Resuming the paused station once armed a
/// now-playing for it, and the server showed a song nobody was hearing.
#[test]
fn resuming_a_station_arms_no_now_playing_for_the_queue_song() {
    let mut app = radio_app();
    app.settings.scrobbling_enabled = true;
    app.scrobble.tracked_song_id = Some("s".to_string());
    app.scrobble.now_playing_timer_id = 5;
    app.playback.playing = true;
    app.playback.paused = true;
    let _ = app.handle_playback_state_updated(transport_tick(0, true, true));

    let _ = app.handle_toggle_play();
    let _ = app.handle_playback_state_updated(transport_tick(0, true, false));

    assert!(app.playback.playing && !app.playback.paused, "it resumes");
    assert_eq!(
        app.scrobble.now_playing_timer_id, 5,
        "a station's resume arms nothing for the queue song"
    );
}

/// A now-playing waits out its debounce. A station started meanwhile owns
/// the engine by the time it is due, so nothing is sent or recorded.
#[test]
fn a_now_playing_that_comes_due_under_a_station_is_not_sent() {
    let mut app = test_app();
    app.settings.scrobbling_enabled = true;
    app.scrobble.tracked_song_id = Some("s".to_string());
    let _ = app.arm_now_playing("s".to_string());
    let armed = app.scrobble.now_playing_timer_id;
    app.active_playback = radio_app().active_playback;

    let _ = app.handle_scrobble_now_playing(armed, "s".to_string());

    assert_eq!(
        app.scrobble.now_playing_song, None,
        "the queue song is not announced while a station plays"
    );
}

/// A now-playing waits out its debounce, and the song can be stopped or
/// paused inside it. Nothing plays then, so nothing is announced: a song
/// stopped within two seconds of starting once showed as playing on the
/// server. A resume arms its own.
#[test]
fn a_now_playing_that_comes_due_with_nothing_playing_is_not_sent() {
    let mut app = test_app();
    app.settings.scrobbling_enabled = true;
    app.scrobble.tracked_song_id = Some("s".to_string());
    app.playback.playing = true;

    let _ = app.arm_now_playing("s".to_string());
    let armed = app.scrobble.now_playing_timer_id;
    let _ = app.handle_stop();
    let _ = app.handle_scrobble_now_playing(armed, "s".to_string());
    assert_eq!(app.scrobble.now_playing_song, None, "stopped");

    app.playback.playing = true;
    app.playback.paused = true;
    let _ = app.handle_scrobble_now_playing(armed, "s".to_string());
    assert_eq!(app.scrobble.now_playing_song, None, "paused");

    app.playback.paused = false;
    let _ = app.handle_scrobble_now_playing(armed, "s".to_string());
    assert_eq!(
        app.scrobble.now_playing_song.as_deref(),
        Some("s"),
        "the control: a playing song is announced"
    );
}

// ============================================================================
// The same song starts again: a lap (repeat-one, a one-song queue under
// Repeat, the same song queued twice in a row) or a start by hand (the
// playing row clicked again, Play after Stop). One signal, one handler.
// ============================================================================

/// A song heard past its threshold whose submission is still owed (the
/// server was failing) and a lap signal naming ANOTHER song: the seconds on
/// the clock are the tracked song's, so the play must not go out under the
/// other id, and the tracker stays where it is for the tick's song change.
#[test]
fn a_lap_signal_for_another_song_credits_and_resets_nothing() {
    let mut app = test_app();
    app.settings.scrobbling_enabled = true;
    app.settings.scrobble_threshold = 0.5;
    app.playback.playing = true;
    app.playback.duration = 200;
    app.scrobble
        .reset_for_new_song(Some("a".to_string()), 150.0, 200);
    app.scrobble.listening_time = 150.0;
    assert!(
        app.finished_lap_submits(),
        "the control: a lap of a submits"
    );
    let timer = app.scrobble.now_playing_timer_id;

    let _ = app.handle_scrobble_song_started_again("b".to_string());

    assert_eq!(
        app.scrobble.tracked_song_id.as_deref(),
        Some("a"),
        "the tracker still names the song it timed"
    );
    assert!(
        (app.scrobble.listening_time - 150.0).abs() < f32::EPSILON,
        "its seconds are kept for the song change to judge"
    );
    assert_eq!(
        app.scrobble.now_playing_timer_id, timer,
        "nothing is announced for a lap that is not this song's"
    );
    assert_eq!(
        app.finished_song_to_submit().as_deref(),
        Some("a"),
        "the song change submits the play under its own id"
    );
}

/// A lap of the tracked song is a new play: fresh seconds, a fresh
/// submission latch, a new now-playing.
#[test]
fn a_lap_of_the_tracked_song_starts_a_new_play() {
    let mut app = test_app();
    app.settings.scrobbling_enabled = true;
    app.playback.playing = true;
    app.playback.duration = 200;
    app.scrobble
        .reset_for_new_song(Some("a".to_string()), 199.0, 200);
    app.scrobble.listening_time = 199.0;
    app.scrobble.submitted = true;
    let timer = app.scrobble.now_playing_timer_id;

    let _ = app.handle_scrobble_song_started_again("a".to_string());

    assert!(!app.scrobble.submitted, "the next lap can be submitted");
    assert!(app.scrobble.listening_time.abs() < f32::EPSILON);
    assert!(app.scrobble.now_playing_timer_id > timer);
}

/// A song restored at login is tracked before anything names its length,
/// and a play that starts from stopped is told ahead of its first tick. The
/// tick fills the length in: left at 0, a play still owed at the song change
/// (the server was failing) was never submitted.
#[test]
fn a_play_tracked_without_a_length_takes_it_from_the_tick() {
    let mut app = test_app();
    app.settings.scrobbling_enabled = true;
    app.settings.scrobble_threshold = 0.5;
    let _ = app.handle_initialize_scrobble_state(Some("s".to_string()));
    assert_eq!(app.scrobble.current_song_duration, 0, "seeded with none");

    let _ = app.handle_scrobble_song_started_again("s".to_string());
    assert_eq!(
        app.scrobble.current_song_duration, 0,
        "the first Play comes before any tick"
    );
    let _ = app.handle_playback_state_updated(threshold_crossing_update("s", 1, 200));
    assert_eq!(app.scrobble.current_song_duration, 200);

    app.scrobble.listening_time = 150.0;
    assert_eq!(
        app.finished_song_to_submit().as_deref(),
        Some("s"),
        "the song change can now submit it"
    );
}

/// The 80% prep latch reopens on a song or queue-row change, and a lap is
/// neither. Left shut after a lap joined gaplessly, the lap after it was
/// never prepared and ended in a stop and a fresh load. It reopens at the
/// first tick that reads the new lap: a tick read before the join can land
/// after the lap signal, and its position is still past the prep point.
#[test]
fn a_lap_reopens_the_next_track_prep_latch_at_its_first_tick() {
    let mut app = test_app();
    app.playback.playing = true;
    app.playback.duration = 200;
    app.scrobble
        .reset_for_new_song(Some("a".to_string()), 199.0, 200);
    // The row the ticks name is already the current one: no row change.
    app.queue_current.index = Some(0);
    app.queue_current.entry_id = Some(0);
    app.engine.gapless_preparing = true;

    let _ = app.handle_scrobble_song_started_again("a".to_string());
    let _ = app.handle_playback_state_updated(threshold_crossing_update("a", 199, 200));
    assert!(
        app.engine.gapless_preparing,
        "a tick from before the join prepares nothing for the lap after next"
    );

    let _ = app.handle_playback_state_updated(threshold_crossing_update("a", 0, 200));
    assert!(
        !app.engine.gapless_preparing,
        "the new lap's first tick reopens the latch"
    );
    let _ = app.handle_playback_state_updated(threshold_crossing_update("a", 170, 200));
    assert!(
        !app.engine.lap_reopens_prep,
        "it reopens once: the prep at 80% stays latched"
    );
}

// ============================================================================
// Radio scrobble tick handler — gating (code-review #12: handler TDD gap)
// ============================================================================

/// A radio app with enabled radio scrobbling and an ICY-tracked track.
fn radio_app_playing(artist: &str, title: &str) -> crate::Nokkvi {
    let mut app = radio_app();
    app.settings.radio_scrobbling_enabled = true;
    app.settings.radio_now_playing_enabled = true;
    // A real threshold so a single tick doesn't instantly scrobble (which would
    // mask the now-playing-dispatch assertions; the test default is 0).
    app.settings.radio_scrobble_threshold_secs = 60;
    if let crate::state::ActivePlayback::Radio(r) = &mut app.active_playback {
        r.icy_artist = Some(artist.to_string());
        r.icy_title = Some(title.to_string());
    }
    app
}

#[test]
fn radio_tick_disabled_clears_tracking_and_dispatches_nothing() {
    let mut app = radio_app_playing("A", "B");
    app.radio_scrobble.observe("A", "B", 1); // pre-existing tracking
    app.settings.radio_scrobbling_enabled = false;

    let mut tasks = Vec::new();
    app.handle_radio_scrobble_tick(true, false, &mut tasks);

    assert_eq!(
        app.radio_scrobble.current_key(),
        None,
        "disabling radio scrobbling must clear tracking"
    );
    assert!(tasks.is_empty(), "disabled → no dispatch");
}

#[test]
fn radio_tick_clears_tracking_on_queue_playback() {
    let mut app = radio_app_playing("A", "B");
    app.radio_scrobble.observe("A", "B", 1);
    app.active_playback = crate::state::ActivePlayback::Queue;

    let mut tasks = Vec::new();
    app.handle_radio_scrobble_tick(true, false, &mut tasks);

    assert_eq!(
        app.radio_scrobble.current_key(),
        None,
        "leaving radio must clear tracking"
    );
    assert!(tasks.is_empty(), "queue playback → no radio dispatch");
}

#[test]
fn radio_tick_tracks_and_now_plays_on_change_when_active() {
    let mut app = radio_app_playing("Artist", "Song");

    let mut tasks = Vec::new();
    app.handle_radio_scrobble_tick(true, false, &mut tasks);

    assert_eq!(
        app.radio_scrobble.current_key(),
        Some(("Artist", "Song")),
        "an active radio tick must track the ICY track"
    );
    assert!(
        !tasks.is_empty(),
        "a genuine track change while playing must dispatch now-playing"
    );
}

#[test]
fn radio_tick_paused_tracks_but_does_not_now_play() {
    let mut app = radio_app_playing("Artist", "Song");

    let mut tasks = Vec::new();
    app.handle_radio_scrobble_tick(false, true, &mut tasks); // paused

    assert_eq!(
        app.radio_scrobble.current_key(),
        Some(("Artist", "Song")),
        "observe still tracks the track while paused"
    );
    assert!(
        tasks.is_empty(),
        "paused → no now-playing dispatch (timer accrues nothing)"
    );
}

#[test]
fn radio_tick_now_playing_toggle_suppresses_dispatch() {
    let mut app = radio_app_playing("Artist", "Song");
    app.settings.radio_now_playing_enabled = false;

    let mut tasks = Vec::new();
    app.handle_radio_scrobble_tick(true, false, &mut tasks);

    assert!(
        tasks.is_empty(),
        "now-playing toggle off → no dispatch even on a track change"
    );
}

#[test]
fn radio_tick_title_only_icy_is_skipped() {
    let mut app = radio_app_playing("Artist", "Song");
    // Station emits a separator-less title (no artist) → not scrobbleable.
    if let crate::state::ActivePlayback::Radio(r) = &mut app.active_playback {
        r.icy_artist = None;
        r.icy_title = Some("Just A Station ID".to_string());
    }

    let mut tasks = Vec::new();
    app.handle_radio_scrobble_tick(true, false, &mut tasks);

    assert!(tasks.is_empty(), "title-only ICY → nothing dispatched");
}

// ============================================================================
// #30 — the client-id header stops the scrobble echo, so the UI refreshes
// the lists the echo used to refresh
// ============================================================================

/// The submission reads the album and artist ids off the loaded row (queue
/// first, then the Songs view), so a consume that drops the row before the
/// server answers can't lose them.
#[test]
fn scrobbled_song_reads_ids_from_the_loaded_row() {
    use crate::app_message::ScrobbledSong;

    let mut app = test_app();
    app.library.queue_songs = vec![make_queue_song("q1", "One", "Artist", "Album")].into();
    let mut song = make_song("s1", "Two", "Artist");
    song.album_id = Some("al-s1".into());
    song.artist_id = Some("ar-s1".into());
    seed_songs(&mut app, vec![song]);

    assert_eq!(
        app.scrobbled_song("q1".into()),
        ScrobbledSong {
            song_id: "q1".into(),
            album_id: Some(app.library.queue_songs[0].album_id.clone()),
            artist_id: Some("artist_q1".into()),
        }
    );
    assert_eq!(
        app.scrobbled_song("s1".into()),
        ScrobbledSong {
            song_id: "s1".into(),
            album_id: Some("al-s1".into()),
            artist_id: Some("ar-s1".into()),
        }
    );
    assert_eq!(
        app.scrobbled_song("gone".into()),
        ScrobbledSong {
            song_id: "gone".into(),
            album_id: None,
            artist_id: None,
        }
    );
}

/// A confirmed scrobble reloads the Albums, Artists and Songs lists (play
/// counts, last played, Most Played / Recently Played order), as Navidrome's
/// `refreshResource` echo did before nokkvi tagged its requests.
#[test]
fn confirmed_scrobble_refreshes_the_lists_it_changed() {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    seed_albums(&mut app, vec![make_album("a0", "Album 0", "Artist")]);
    seed_artists(&mut app, vec![make_artist("ar0", "Artist 0")]);
    seed_songs(&mut app, vec![make_song("s0", "Song 0", "Artist")]);
    seed_genres(&mut app, vec![make_genre("g0", "Genre 0")]);
    app.library.queue_songs = vec![make_queue_song("q1", "One", "Artist", "Album")].into();
    app.scrobble.submission_in_flight = true;

    let scrobbled = app.scrobbled_song("q1".into());
    let _ = app.handle_scrobble_submission_result(app.scrobble.play.current(), Ok(scrobbled));

    assert!(app.library.albums.is_loading(), "album play count changed");
    assert!(
        app.library.artists.is_loading(),
        "artist play count changed"
    );
    assert!(app.library.songs.is_loading(), "song play count changed");
    assert!(
        !app.library.genres.is_loading(),
        "a scrobble names no genre"
    );
}

/// A failed submission changed nothing on the server, so nothing reloads.
#[test]
fn failed_scrobble_refreshes_nothing() {
    // Signed in: on the login screen no list reloads anyway.
    let mut app = home_app();
    seed_albums(&mut app, vec![make_album("a0", "Album 0", "Artist")]);
    seed_songs(&mut app, vec![make_song("s0", "Song 0", "Artist")]);
    app.scrobble.submission_in_flight = true;

    let _ = app.handle_scrobble_submission_result(
        app.scrobble.play.current(),
        Err(ScrobbleError::Failed("HTTP 500".into())),
    );

    assert!(!app.library.albums.is_loading());
    assert!(!app.library.songs.is_loading());
}

/// The one warning a dropped Last.fm session raises: it names Last.fm and
/// says how to get it back.
fn assert_single_lastfm_reconnect_warning(app: &crate::Nokkvi) {
    let warnings: Vec<_> = app
        .toast
        .toasts
        .iter()
        .filter(|t| t.level == nokkvi_data::types::toast::ToastLevel::Warning)
        .collect();
    assert_eq!(warnings.len(), 1, "expected one warning, got {warnings:?}");
    assert!(warnings[0].message.contains("Last.fm"));
    assert!(warnings[0].message.contains("Connect Last.fm"));
}

fn dropped_lastfm_session_outcome() -> crate::app_message::RadioSubmitOutcome {
    crate::app_message::RadioSubmitOutcome {
        listenbrainz: Some(Ok(())),
        lastfm: Some(Err("Last.fm error 9: Invalid session key".to_string())),
        lastfm_session_dropped: true,
    }
}

#[test]
fn dropped_lastfm_session_warns_from_a_radio_submit() {
    let mut app = test_app();

    let _ = app.handle_radio_submit_result(
        "Fresh Moods".to_string(),
        "Melian".to_string(),
        dropped_lastfm_session_outcome(),
    );

    assert_single_lastfm_reconnect_warning(&app);
}

#[test]
fn dropped_lastfm_session_warns_from_a_radio_now_playing() {
    let mut app = test_app();

    let _ = app.handle_radio_result(dropped_lastfm_session_outcome());

    assert_single_lastfm_reconnect_warning(&app);
}

/// Ordinary radio-scrobble failures stay log-only: a flaky network must not
/// toast every 30 s keep-alive.
#[test]
fn radio_failures_without_a_dropped_session_stay_quiet() {
    let mut app = test_app();
    let failed = crate::app_message::RadioSubmitOutcome {
        listenbrainz: Some(Err("timeout".to_string())),
        lastfm: Some(Err("Last.fm request failed".to_string())),
        lastfm_session_dropped: false,
    };

    let _ = app.handle_radio_result(failed.clone());
    let _ = app.handle_radio_submit_result("A".to_string(), "T".to_string(), failed);

    assert!(app.toast.toasts.is_empty(), "got {:?}", app.toast.toasts);
}

// ---- a tick describes one item ----------------------------------------------

/// A tick built for a station can land after the switch back to the queue (a
/// play from a list, a click on a queue row). It names no queue song: the
/// tracked play keeps its seconds, and nothing is announced under the
/// station's id.
#[test]
fn a_station_tick_in_queue_mode_is_no_song_change() {
    let mut app = test_app();
    app.settings.scrobbling_enabled = true;
    app.scrobble
        .reset_for_new_song(Some("a".to_string()), 0.0, 200);
    app.scrobble.listening_time = 100.0;
    let armed = app.scrobble.now_playing_timer_id;
    let play = app.scrobble.play.current();

    let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
        title: "Station".to_string(),
        song_id: Some("st".to_string()),
        station_id: Some("st".to_string()),
        ..super::playback::make_playback_update()
    });

    assert_eq!(app.scrobble.tracked_song_id.as_deref(), Some("a"));
    assert!((app.scrobble.listening_time - 100.0).abs() < f32::EPSILON);
    assert_eq!(
        app.scrobble.play.current(),
        play,
        "the tracked play goes on"
    );
    assert_eq!(
        app.scrobble.now_playing_timer_id, armed,
        "nothing is announced for a station"
    );
    assert!(!app.scrobble.heard, "the queue's song is not what sounds");

    // A now-playing of the queue's song that comes due meanwhile is not sent:
    // the station the play left still sounds.
    let _ = app.handle_scrobble_now_playing(armed, "a".to_string());
    assert_eq!(app.scrobble.now_playing_song, None);
}

/// A skip moves the queue before its decoder is built, so for a moment the
/// queue names a song the engine is not on. It is not heard yet: no seconds
/// count for it and it is not announced until it sounds.
#[test]
fn a_song_the_engine_is_not_on_yet_is_not_heard() {
    let mut app = test_app();
    app.settings.scrobbling_enabled = true;
    let at = |position: u32, engine_on_item: bool| PlaybackStateUpdate {
        position,
        position_ms: position * 1000,
        engine_on_item,
        ..super::playback::make_playback_update()
    };
    let _ = app.handle_playback_state_updated(at(5, false));
    let _ = app.handle_playback_state_updated(at(8, false));
    assert!(!app.scrobble.heard);
    assert!(
        app.scrobble.listening_time.abs() < f32::EPSILON,
        "seconds of the song before are not this one's"
    );
    let armed = app.scrobble.now_playing_timer_id;
    let _ = app.handle_scrobble_now_playing(armed, "song_1".to_string());
    assert_eq!(app.scrobble.now_playing_song, None, "not announced yet");

    let _ = app.handle_playback_state_updated(at(9, true));
    assert!(app.scrobble.heard);
    assert!((app.scrobble.listening_time - 1.0).abs() < f32::EPSILON);
    let rearmed = app.scrobble.now_playing_timer_id;
    assert!(
        rearmed > armed,
        "the tick that hears it arms its now-playing"
    );
    let _ = app.handle_scrobble_now_playing(rearmed, "song_1".to_string());
    assert_eq!(app.scrobble.now_playing_song.as_deref(), Some("song_1"));
}

/// `submission=true` is what makes the server count a play; `false` only says
/// what plays now. The lists' play count follows the server's answer.
#[test]
fn a_finished_play_is_counted_by_the_server_and_in_the_lists() {
    use crate::app_message::{HotkeyMessage, Message, ScrobbleMessage};
    let mut session = crate::test_session::Session::start();
    session.queue(1, 0);
    session.app.settings.scrobbling_enabled = true;
    let play = session.app.scrobble.play.current();

    let answers = session.follow(Message::Scrobble(ScrobbleMessage::Submit {
        song_id: "s0".to_owned(),
        play,
    }));

    let sent = session.asked("scrobble");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].param("id").as_deref(), Some("s0"));
    assert_eq!(sent[0].param("submission").as_deref(), Some("true"));
    let counted = |m: &Message| matches!(m, Message::Hotkey(HotkeyMessage::SongPlayCountIncremented(id)) if id == "s0");
    assert!(answers.iter().any(counted), "{answers:?}");
}

/// The song before is judged by its own length: measured against the six
/// minutes that follow it, a 30-second song never counts.
#[test]
fn a_short_song_heard_to_its_end_is_submitted_when_a_long_one_follows() {
    use crate::app_message::{Message, ScrobbleMessage};
    let mut app = home_app();
    app.settings.scrobbling_enabled = true;
    app.settings.scrobble_threshold = 0.9;
    app.scrobble.tracked_song_id = Some("short".to_owned());
    app.scrobble.current_song_duration = 30;
    app.scrobble.listening_time = 27.0;
    app.playback.duration = 30;

    let long = threshold_crossing_update("long", 0, 360);
    let sent = crate::test_session::ready(app.handle_playback_state_updated(long));

    let submitted = |m: &Message| {
        matches!(m, Message::Scrobble(ScrobbleMessage::Submit { song_id, .. })
            if song_id == "short")
    };
    assert!(sent.iter().any(submitted), "{sent:?}");
    assert_eq!(app.scrobble.tracked_song_id.as_deref(), Some("long"));
    assert_eq!(app.scrobble.current_song_duration, 360);
}
