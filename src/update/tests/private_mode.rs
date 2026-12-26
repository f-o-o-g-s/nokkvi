//! Tests for private mode: nothing about what plays is reported while it is on,
//! and a play heard with it on stays private to its end.

use nokkvi_data::services::{
    api::scrobble::ScrobbleError,
    radio_scrobble::{ScrobbleTargets, ScrobbleTrack},
};

use super::playback::make_playback_update;
use crate::{
    app_message::{Message, PlaybackMessage, PlaybackStateUpdate, ScrobbleMessage},
    test_helpers::*,
    update::components::SessionEnd,
};

/// A playing queue tick of `song_id`.
fn tick(song_id: &str, pos: u32, dur: u32) -> PlaybackStateUpdate {
    PlaybackStateUpdate {
        position: pos,
        position_ms: pos.saturating_mul(1000),
        duration: dur,
        playing: true,
        title: format!("Title {song_id}"),
        artist: "Artist".to_string(),
        album: "Album".to_string(),
        current_index: Some(0),
        current_entry_id: Some(0),
        song_id: Some(song_id.to_string()),
        ..make_playback_update()
    }
}

/// A 200 s song `s1`, playing, one second short of its 50% scrobble threshold.
fn nearly_scrobbled() -> crate::Nokkvi {
    let mut app = test_app();
    app.settings.scrobbling_enabled = true;
    app.settings.scrobble_threshold = 0.5;
    app.playback.playing = true;
    app.playback.duration = 200;
    app.scrobble
        .reset_for_new_song(Some("s1".into()), 99.0, 200);
    app.scrobble.listening_time = 99.0;
    app
}

fn toggle(app: &mut crate::Nokkvi) {
    let _ = app.update(Message::Playback(PlaybackMessage::TogglePrivateMode));
}

fn play(app: &mut crate::Nokkvi, update: PlaybackStateUpdate) {
    let _ = app.handle_playback_state_updated(update);
}

// ---- the switch ----------------------------------------------------------

#[test]
fn it_starts_off_and_toggles() {
    let mut app = test_app();
    assert!(!app.private_mode.is_on());
    toggle(&mut app);
    assert!(app.private_mode.is_on());
    toggle(&mut app);
    assert!(!app.private_mode.is_on());
}

#[test]
fn each_way_says_what_happens() {
    let mut app = nearly_scrobbled();
    toggle(&mut app);
    let on = app.toast.toasts.back().expect("a toast").message.clone();
    assert!(on.contains("Private Mode on"), "{on}");
    toggle(&mut app);
    let off = app.toast.toasts.back().expect("a toast").message.clone();
    assert!(off.contains("next song"), "a song is still hidden: {off}");

    let mut app = test_app();
    toggle(&mut app);
    toggle(&mut app);
    let off = app.toast.toasts.back().expect("a toast").message.clone();
    assert!(!off.contains("next song"), "nothing was playing: {off}");
}

#[test]
fn it_outlives_a_logout_and_an_account_switch() {
    for end in [SessionEnd::Ended, SessionEnd::Parked] {
        let mut app = test_app();
        toggle(&mut app);
        let _ = app.reset_session_state(end);
        assert!(
            app.private_mode.is_on(),
            "turning itself off would report the next account's first song"
        );
    }
}

#[test]
fn a_session_end_forgets_the_now_playing_entry_of_its_server() {
    let mut app = nearly_scrobbled();
    app.scrobble.now_playing_song = Some("s1".into());
    let _ = app.reset_session_state(SessionEnd::Parked);
    assert_eq!(
        app.scrobble.now_playing_song, None,
        "the next server never heard of it"
    );
}

// ---- play submissions ----------------------------------------------------

/// The control: without private mode the same tick submits.
#[test]
fn off_a_threshold_crossing_submits() {
    let mut app = nearly_scrobbled();
    play(&mut app, tick("s1", 101, 200));
    assert!(app.scrobble.submission_in_flight);
}

#[test]
fn on_a_threshold_crossing_submits_nothing() {
    let mut app = nearly_scrobbled();
    toggle(&mut app);
    play(&mut app, tick("s1", 101, 200));
    assert!(!app.scrobble.submission_in_flight);
}

#[test]
fn turned_off_mid_song_the_song_stays_private() {
    let mut app = nearly_scrobbled();
    toggle(&mut app);
    toggle(&mut app);
    play(&mut app, tick("s1", 101, 200));
    assert!(!app.scrobble.submission_in_flight);
    assert!(app.hides_song("s1"));
}

#[test]
fn the_song_after_a_hidden_one_is_reported() {
    let mut app = nearly_scrobbled();
    toggle(&mut app);
    toggle(&mut app);
    play(&mut app, tick("s2", 0, 200));
    assert!(!app.hides_song("s2"));
    app.scrobble.listening_time = 99.0;
    app.scrobble.last_position = 99.0;
    play(&mut app, tick("s2", 101, 200));
    assert!(app.scrobble.submission_in_flight);
}

/// The song-change fallback asks too.
#[test]
fn a_hidden_song_is_not_submitted_as_it_ends() {
    let mut app = nearly_scrobbled();
    app.scrobble.listening_time = 150.0;
    let before = finished_song_submits(&app);
    assert!(before, "the control: heard past its threshold");
    toggle(&mut app);
    toggle(&mut app);
    assert!(!finished_song_submits(&app));
}

/// Whether a change away from the tracked song would submit it.
fn finished_song_submits(app: &crate::Nokkvi) -> bool {
    app.finished_song_to_submit().is_some()
}

/// Songs that come and go while it is on all stay private, and only the one
/// playing as it goes off is held back.
#[test]
fn a_hidden_song_played_again_later_is_reported() {
    let mut app = nearly_scrobbled();
    toggle(&mut app);
    play(&mut app, tick("s2", 0, 200));
    assert!(app.hides_song("s2"));
    toggle(&mut app);
    play(&mut app, tick("s1", 0, 200));
    assert!(!app.hides_song("s1"));
    play(&mut app, tick("s2", 0, 200));
    assert!(
        !app.hides_song("s2"),
        "a later play of the hidden song is a new play"
    );
}

/// A submission that failed before the switch went on is not retried while it
/// is on.
#[test]
fn a_retry_does_not_leave_while_on() {
    let mut app = nearly_scrobbled();
    play(&mut app, tick("s1", 101, 200));
    assert!(app.scrobble.submission_in_flight);
    toggle(&mut app);
    let _ = app.handle_scrobble_submission_result(
        app.scrobble.play.current(),
        Err(ScrobbleError::Failed("offline".into())),
    );
    assert!(!app.scrobble.submission_in_flight);
    play(&mut app, tick("s1", 102, 200));
    assert!(!app.scrobble.submission_in_flight);
}

#[test]
fn a_queued_submission_is_dropped_once_it_is_on() {
    let mut app = nearly_scrobbled();
    assert!(app.reports_song("s1"));
    toggle(&mut app);
    assert!(!app.reports_song("s1"));
    assert!(!app.reports_song("another"), "on hides every song");
}

/// The gates where a request is sent, with a backend to send through: the
/// message may have waited in the queue while private mode went on.
#[tokio::test]
async fn the_senders_ask_again() {
    let (mut app, path) = super::library::test_app_with_shell().await;
    app.settings.scrobbling_enabled = true;
    app.playback.playing = true;
    app.scrobble.reset_for_new_song(Some("s1".into()), 0.0, 200);
    let track = || ScrobbleTrack::from_clean("A".into(), "B".into(), None);
    let targets = ScrobbleTargets {
        listenbrainz: true,
        lastfm: true,
    };
    let sent = |app: &mut crate::Nokkvi| {
        let timer = app.scrobble.now_playing_timer_id;
        [
            app.handle_scrobble_submit("s1".into(), app.scrobble.play.current())
                .units(),
            app.handle_scrobble_now_playing(timer, "s1".into()).units(),
            app.handle_radio_now_playing(track()).units(),
            app.handle_radio_submit(track(), 1, targets).units(),
        ]
    };
    assert_eq!(sent(&mut app), [1, 1, 1, 1], "off: each one sends");
    let _ = app.handle_toggle_private_mode();
    assert_eq!(sent(&mut app), [0, 0, 0, 0]);
    let _ = std::fs::remove_file(path);
}

/// A title heard in private is dropped at the senders too, off or on.
#[tokio::test]
async fn the_radio_senders_drop_the_held_title() {
    let (mut app, path) = super::library::test_app_with_shell().await;
    app.active_playback = radio_app("A", "B").active_playback;
    app.playback.playing = true;
    toggle(&mut app);
    toggle(&mut app);
    let track = |title: &str| ScrobbleTrack::from_clean("A".into(), title.into(), None);
    assert_eq!(app.handle_radio_now_playing(track("B")).units(), 0);
    assert_eq!(app.handle_radio_now_playing(track("C")).units(), 1);
    let _ = std::fs::remove_file(path);
}

#[test]
fn scrobbling_off_reports_nothing_either_way() {
    let mut app = nearly_scrobbled();
    app.settings.scrobbling_enabled = false;
    assert!(!app.reports_song("s1"));
    toggle(&mut app);
    assert!(!app.reports_song("s1"));
    assert!(
        !app.settings.scrobbling_enabled,
        "private mode masks the settings and never edits them"
    );
}

#[test]
fn a_repeat_one_lap_after_it_went_off_is_a_new_play() {
    let mut app = nearly_scrobbled();
    toggle(&mut app);
    let _ = app.handle_scrobble_song_started_again("s1".into());
    assert!(app.hides_song("s1"), "still on");
    toggle(&mut app);
    assert!(app.hides_song("s1"));
    let _ = app.handle_scrobble_song_started_again("s1".into());
    assert!(!app.hides_song("s1"));
}

/// A station in between does not hand the private song back: its listening
/// time is still there, and starting a station tells the tracker nothing.
#[test]
fn a_radio_detour_keeps_the_song_private() {
    for off_before_the_station in [true, false] {
        let mut app = nearly_scrobbled();
        app.scrobble.listening_time = 150.0;
        toggle(&mut app);
        play(&mut app, tick("s1", 100, 200));
        if off_before_the_station {
            toggle(&mut app);
        }
        app.active_playback = radio_app("A", "B").active_playback;
        app.observe_private_play();
        if !off_before_the_station {
            toggle(&mut app);
        }
        app.observe_private_play();
        assert!(!app.reports_song("s1"), "a resumed station announces it");
        app.active_playback = crate::state::ActivePlayback::Queue;
        assert!(!finished_song_submits(&app), "B played next");
        play(&mut app, tick("s1", 101, 200));
        assert!(!app.scrobble.submission_in_flight, "A played on");
        play(&mut app, tick("s2", 0, 200));
        assert!(app.reports_song("s2"));
    }
}

/// A song that came and went while it was on is marked by its ticks alone:
/// the switch was flipped on another song and goes off on a station.
#[test]
fn the_tick_marks_the_song_it_plays() {
    let mut app = nearly_scrobbled();
    toggle(&mut app);
    play(&mut app, tick("s2", 0, 200));
    app.active_playback = radio_app("A", "B").active_playback;
    toggle(&mut app);
    assert!(!app.reports_song("s2"));
}

/// A lap signal that names another song than the one tracked leaves the
/// tracker alone: the seconds on the clock stay the private song's, and the
/// next song starts unmarked at its own first tick.
#[test]
fn a_lap_reported_for_another_song_takes_no_private_seconds() {
    let mut app = nearly_scrobbled();
    app.scrobble.listening_time = 150.0;
    assert!(app.finished_lap_submits(), "the control");
    toggle(&mut app);
    toggle(&mut app);
    assert!(!app.finished_lap_submits());
    let _ = app.handle_scrobble_song_started_again("s2".into());
    assert!(
        app.hides_song("s1"),
        "s1 is still the tracked, private play"
    );
    assert!(!finished_song_submits(&app));
    play(&mut app, tick("s2", 0, 200));
    assert!(app.reports_song("s2"));
}

/// After an account switch the cued song starts on its own seconds.
#[test]
fn the_song_cued_by_the_next_session_is_no_private_play() {
    let mut app = nearly_scrobbled();
    toggle(&mut app);
    play(&mut app, tick("s1", 100, 200));
    app.playback.playing = false;
    let _ = app.handle_initialize_scrobble_state(Some("cued".into()));
    assert_eq!(app.scrobble.listening_time, 0.0);
    toggle(&mut app);
    assert!(app.reports_song("cued"));

    let mut app = nearly_scrobbled();
    let _ = app.handle_initialize_scrobble_state(Some("s1".into()));
    assert_eq!(
        app.scrobble.listening_time, 99.0,
        "the same song, resumed after a re-login, keeps its seconds"
    );
}

/// A held key must not flip it on every repeat.
#[test]
fn a_held_hotkey_flips_it_once() {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    let raw = |repeat| {
        Message::RawKeyEvent(
            iced::keyboard::Key::Character("p".into()),
            None,
            iced::keyboard::Modifiers::CTRL,
            iced::event::Status::Ignored,
            repeat,
            None,
        )
    };
    let _ = app.update(raw(false));
    assert!(app.private_mode.is_on());
    for _ in 0..5 {
        let _ = app.update(raw(true));
    }
    assert!(app.private_mode.is_on(), "repeats are dropped");
    let _ = app.update(raw(false));
    assert!(!app.private_mode.is_on(), "the next press is not");
}

// ---- now playing ---------------------------------------------------------

#[test]
fn turning_it_on_ends_the_now_playing_heartbeat() {
    let mut app = nearly_scrobbled();
    app.scrobble.now_playing_timer_id = 7;
    toggle(&mut app);
    assert!(app.scrobble.now_playing_timer_id > 7);
    let current = app.scrobble.now_playing_timer_id;
    let _ = app.handle_scrobble_now_playing_refresh(current, "s1".into());
    assert_eq!(
        app.scrobble.now_playing_timer_id, current,
        "a heartbeat must not re-arm while it is on"
    );
}

/// A timer armed before the session ended still fires: it must not announce
/// the old session's song to the next server.
#[test]
fn a_session_end_ends_the_now_playing_timer() {
    let mut app = nearly_scrobbled();
    let armed = app.scrobble.now_playing_timer_id;
    let _ = app.reset_session_state(SessionEnd::Parked);
    let _ = app.handle_scrobble_now_playing(armed, "s1".into());
    assert_eq!(app.scrobble.now_playing_song, None);
}

#[test]
fn a_now_playing_is_announced_only_off() {
    let mut app = nearly_scrobbled();
    app.scrobble.now_playing_timer_id = 3;
    let _ = app.update(Message::Scrobble(ScrobbleMessage::NowPlaying(
        3,
        "s1".into(),
    )));
    assert_eq!(app.scrobble.now_playing_song.as_deref(), Some("s1"));

    let mut app = nearly_scrobbled();
    toggle(&mut app);
    let timer = app.scrobble.now_playing_timer_id;
    let _ = app.update(Message::Scrobble(ScrobbleMessage::NowPlaying(
        timer,
        "s1".into(),
    )));
    assert_eq!(app.scrobble.now_playing_song, None);
}

#[test]
fn turning_it_on_withdraws_what_was_announced_once() {
    let mut app = nearly_scrobbled();
    app.scrobble.now_playing_song = Some("s1".into());
    app.open_subsonic_extensions = Some(["playbackReport".to_string()].into_iter().collect());
    assert_eq!(app.now_playing_to_withdraw().as_deref(), Some("s1"));
    toggle(&mut app);
    assert_eq!(app.now_playing_to_withdraw(), None, "withdrawn already");
}

#[test]
fn nothing_is_withdrawn_that_was_never_announced() {
    let mut app = nearly_scrobbled();
    app.open_subsonic_extensions = Some(["playbackReport".to_string()].into_iter().collect());
    assert_eq!(
        app.now_playing_to_withdraw(),
        None,
        "a stopped report of a song the server never heard of would report it"
    );
}

#[test]
fn a_server_without_the_extension_is_asked_nothing() {
    for extensions in [None, Some(std::collections::HashSet::new())] {
        let mut app = nearly_scrobbled();
        app.scrobble.now_playing_song = Some("s1".into());
        app.open_subsonic_extensions = extensions;
        assert_eq!(app.now_playing_to_withdraw(), None);
    }
}

#[test]
fn a_rejected_session_on_the_withdrawal_goes_to_login() {
    assert!(matches!(
        crate::Nokkvi::now_playing_withdrawn_message(Err(ScrobbleError::SessionRejected)),
        Message::SessionExpired
    ));
    assert!(matches!(
        crate::Nokkvi::now_playing_withdrawn_message(Err(ScrobbleError::Failed("x".into()))),
        Message::Scrobble(ScrobbleMessage::NowPlayingWithdrawn(Err(_)))
    ));
}

// ---- radio ---------------------------------------------------------------

/// A radio app playing `artist` - `title` with radio scrobbling on.
fn radio_app(artist: &str, title: &str) -> crate::Nokkvi {
    let mut app = test_app();
    app.settings.radio_scrobbling_enabled = true;
    app.settings.radio_now_playing_enabled = true;
    app.settings.radio_scrobble_threshold_secs = 60;
    app.playback.playing = true;
    app.active_playback = crate::state::ActivePlayback::Radio(crate::state::RadioPlaybackState {
        station: nokkvi_data::types::radio_station::RadioStation {
            id: "r".into(),
            name: "n".into(),
            stream_url: "u".into(),
            home_page_url: None,
            cover_art: None,
        },
        icy_artist: None,
        icy_title: None,
        icy_url: None,
    });
    set_title(&mut app, artist, title);
    app
}

fn set_title(app: &mut crate::Nokkvi, artist: &str, title: &str) {
    if let crate::state::ActivePlayback::Radio(r) = &mut app.active_playback {
        r.icy_artist = Some(artist.to_string());
        r.icy_title = Some(title.to_string());
    }
}

/// One radio pass of the tick: what plays is observed, then radio scrobbling.
fn radio_tick(app: &mut crate::Nokkvi) -> usize {
    let mut tasks = Vec::new();
    app.observe_private_play();
    app.handle_radio_scrobble_tick(true, false, &mut tasks);
    tasks.len()
}

#[test]
fn off_a_radio_title_is_tracked_and_announced() {
    let mut app = radio_app("A", "B");
    assert_eq!(radio_tick(&mut app), 1);
    assert_eq!(app.radio_scrobble.current_key(), Some(("A", "B")));
}

#[test]
fn on_radio_keeps_no_tracking_and_announces_nothing() {
    let mut app = radio_app("A", "B");
    radio_tick(&mut app);
    toggle(&mut app);
    assert_eq!(app.radio_scrobble.current_key(), None, "dropped at once");
    assert_eq!(radio_tick(&mut app), 0);
    set_title(&mut app, "C", "D");
    assert_eq!(radio_tick(&mut app), 0);
    assert_eq!(app.radio_scrobble.current_key(), None);
}

#[test]
fn off_again_radio_reports_from_the_next_title() {
    let mut app = radio_app("A", "B");
    toggle(&mut app);
    radio_tick(&mut app);
    toggle(&mut app);
    assert_eq!(radio_tick(&mut app), 0, "the title heard in private");
    assert_eq!(app.radio_scrobble.current_key(), None);
    set_title(&mut app, "C", "D");
    assert_eq!(radio_tick(&mut app), 1);
    assert_eq!(app.radio_scrobble.current_key(), Some(("C", "D")));
}

#[test]
fn a_held_radio_title_hides_no_queue_song() {
    let mut app = radio_app("A", "B");
    app.settings.scrobbling_enabled = true;
    toggle(&mut app);
    toggle(&mut app);
    app.active_playback = crate::state::ActivePlayback::Queue;
    play(&mut app, tick("s1", 0, 200));
    assert!(app.reports_song("s1"));
    assert!(!app.hides_current_play());
}

/// A station's promo, a title with no artist or an empty one between two
/// showings of the same track is no new track (the tracker keeps it too).
#[test]
fn an_interlude_does_not_hand_the_title_back() {
    let mut app = radio_app("A", "B");
    toggle(&mut app);
    radio_tick(&mut app);
    toggle(&mut app);
    for (artist, title) in [(None, Some("Station promo")), (None, None)] {
        if let crate::state::ActivePlayback::Radio(r) = &mut app.active_playback {
            r.icy_artist = artist;
            r.icy_title = title.map(str::to_string);
        }
        assert_eq!(radio_tick(&mut app), 0);
        set_title(&mut app, "A", "B");
        assert_eq!(radio_tick(&mut app), 0, "back after {title:?}");
        assert_eq!(app.radio_scrobble.current_key(), None);
    }
}

/// Turned off before the station named what it was playing: that is the title
/// the first one names.
#[test]
fn the_first_title_after_an_early_off_is_the_one_heard() {
    let mut app = radio_app("", "");
    if let crate::state::ActivePlayback::Radio(r) = &mut app.active_playback {
        (r.icy_artist, r.icy_title) = (None, None);
    }
    toggle(&mut app);
    radio_tick(&mut app);
    toggle(&mut app);
    radio_tick(&mut app);
    set_title(&mut app, "A", "B");
    assert_eq!(radio_tick(&mut app), 0);
    set_title(&mut app, "C", "D");
    assert_eq!(radio_tick(&mut app), 1);
}

#[test]
fn another_station_lets_go_of_the_held_title() {
    let mut app = radio_app("A", "B");
    toggle(&mut app);
    toggle(&mut app);
    if let crate::state::ActivePlayback::Radio(r) = &mut app.active_playback {
        r.station.id = "other".into();
    }
    assert_eq!(radio_tick(&mut app), 1, "its own title, heard now");
}

#[test]
fn a_stopped_station_holds_nothing_back() {
    let mut app = radio_app("A", "B");
    app.playback.playing = false;
    toggle(&mut app);
    toggle(&mut app);
    assert!(!app.hides_current_play());
}

// ---- Discord -------------------------------------------------------------

fn discord_tick(app: &mut crate::Nokkvi) {
    app.observe_private_play();
    let _ = app.sync_discord_presence(Some("s1"), "Album", 200, Some(10), true, true, false);
}

#[test]
fn turning_it_on_clears_the_discord_status_at_once() {
    let mut app = nearly_scrobbled();
    app.settings.discord_presence = true;
    app.playback.title = "T".into();
    discord_tick(&mut app);
    assert!(app.discord.is_running());
    toggle(&mut app);
    assert!(!app.discord.is_running(), "no tick in between");
    discord_tick(&mut app);
    assert!(!app.discord.is_running());
}

#[test]
fn the_discord_status_returns_with_the_next_song() {
    let mut app = nearly_scrobbled();
    app.settings.discord_presence = true;
    app.playback.title = "T".into();
    toggle(&mut app);
    discord_tick(&mut app);
    toggle(&mut app);
    discord_tick(&mut app);
    assert!(!app.discord.is_running(), "the song heard in private");
    play(&mut app, tick("s2", 1, 200));
    assert!(app.discord.is_running());
}

#[test]
fn on_discord_asks_the_server_for_no_cover() {
    let mut app = nearly_scrobbled();
    app.settings.discord_presence = true;
    app.library.queue_songs = vec![make_queue_song("s1", "T", "A", "Al")].into();
    toggle(&mut app);
    let first = app.sync_discord_presence(Some("s1"), "Al", 180, Some(5), true, true, false);
    let second = app.sync_discord_presence(Some("s1"), "Al", 180, Some(6), true, true, false);
    assert!(first.is_none() && second.is_none());
}

// ---- rating reminder -----------------------------------------------------

#[test]
fn no_rating_reminder_for_a_private_play() {
    let mut app = nearly_scrobbled();
    app.settings.rating_reminder_enabled = true;
    app.library.queue_songs = vec![make_queue_song("s1", "T", "A", "Al")].into();
    assert!(app.should_send_rating_reminder("s1"));
    toggle(&mut app);
    assert!(!app.should_send_rating_reminder("s1"));
    toggle(&mut app);
    assert!(!app.should_send_rating_reminder("s1"), "to its end");
}

// ---- no way around the gate ----------------------------------------------

/// Every request that reports a play is sent by a function that asks private
/// mode first: a new sender, or one that lost its gate, fails here.
#[test]
fn every_sender_of_a_play_asks_private_mode() {
    const SENDS: [&str; 4] = [
        "send_scrobble(",
        "send_stopped(",
        ".radio_scrobble_now_playing(",
        ".radio_scrobble_submit(",
    ];
    /// What a gated sender's body holds. The withdrawal is the switch's own.
    const GATES: [&str; 3] = [
        ".reports_song(",
        ".hides_radio_track(",
        "fn withdraw_now_playing_task(",
    ];
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let tests = src.join("update").join("tests");
    let mut stray = Vec::new();
    let mut found = 0;
    let mut dirs = vec![src];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path != tests {
                    dirs.push(path);
                }
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let lines: Vec<&str> = text.lines().collect();
            for (i, line) in lines.iter().enumerate() {
                if line.trim_start().starts_with("//") || !SENDS.iter().any(|s| line.contains(s)) {
                    continue;
                }
                found += 1;
                let start = lines[..i]
                    .iter()
                    .rposition(|l| {
                        l.trim_start().starts_with("pub(crate) fn ")
                            || l.trim_start().starts_with("fn ")
                    })
                    .unwrap_or(0);
                let gated = lines[start..i].iter().any(|l| {
                    !l.trim_start().starts_with("//") && GATES.iter().any(|g| l.contains(g))
                });
                if !gated {
                    stray.push(format!("{}:{}", path.display(), i + 1));
                }
            }
        }
    }
    assert_eq!(found, 5, "the senders this test knows");
    assert!(
        stray.is_empty(),
        "sent without asking private mode: {stray:?}"
    );
}
