//! What the clock shows from a seek's dispatch to its landing.
//!
//! These drive the real route (`handle_seek` with a shell attached), but
//! nothing runs the seek's task: each test plays the engine's part itself,
//! with a tick (`tick`) or an answer (`land`). The two at the end ask the
//! real engine.

use crate::{
    Nokkvi,
    app_message::{Message, PlaybackStateUpdate},
    test_helpers::*,
    update::tests::{
        library::test_app_with_shell,
        playback::{make_playback_update, radio_playing},
    },
    widgets::{
        PlayerBarMessage,
        progress_bar::{Motion, PlayId, Playhead},
    },
};

/// `song_1` playing on the queue's row 0, 10 s into 3:20, the clocks
/// settled there.
struct Fixture {
    app: Nokkvi,
    db_path: std::path::PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_file(&self.db_path) {
            eprintln!("{}: {e}", self.db_path.display());
        }
    }
}

async fn playing() -> Fixture {
    let (mut app, db_path) = test_app_with_shell().await;
    let _ = app.handle_playback_state_updated(tick(&app, 10));
    let mut fixture = Fixture { app, db_path };
    let app = &mut fixture.app;
    assert_eq!(clock(app), running(10.0), "precondition");
    app.scrobble.listening_time = 5.0;
    app.last_mpris_position_us = 10_000_000;
    fixture
}

/// A tick dispatched now, the engine `secs` into `song_1`.
fn tick(app: &Nokkvi, secs: u32) -> PlaybackStateUpdate {
    PlaybackStateUpdate {
        position: secs,
        position_ms: secs * 1000,
        seek_epoch: app.seek.epoch.current(),
        ..make_playback_update()
    }
}

/// The outstanding seek's answer: the engine stands at `landed`.
fn land(app: &mut Nokkvi, landed: f32) {
    let _ = app.handle_seek_applied(app.seek.epoch.current(), Some(landed));
}

/// The playhead, whichever play it is in.
fn clock(app: &Nokkvi) -> Playhead {
    Playhead {
        play: PlayId::default(),
        ..app.playhead()
    }
}

fn running(secs: f32) -> Playhead {
    Playhead {
        secs,
        motion: Motion::Running,
        play: PlayId::default(),
    }
}

fn resting(secs: f32) -> Playhead {
    Playhead {
        secs,
        motion: Motion::Resting,
        play: PlayId::default(),
    }
}

fn seeking(secs: f32) -> Playhead {
    Playhead {
        secs,
        motion: Motion::Seeking,
        play: PlayId::default(),
    }
}

/// The bug: let go of a dragged seek bar and the fill went back to the old
/// time until the engine had answered.
#[tokio::test]
async fn letting_go_of_the_seek_bar_moves_the_clock_in_the_same_update() {
    let mut fixture = playing().await;
    let app = &mut fixture.app;

    let _ = app.update(Message::PlayerBar(PlayerBarMessage::Seek(90.8)));

    assert_eq!(clock(app), seeking(90.8), "the bar");
    assert_eq!(app.playback.position, 90, "the times, `nokkvi status`");
    assert_eq!(app.scrobble.last_position, 90.8, "no credit for the jump");
    assert_eq!(app.scrobble.listening_time, 5.0);
}

/// A tick dispatched after the seek but read before the engine got to it
/// carries the current epoch. It keeps its place to itself and applies the
/// rest.
#[tokio::test]
async fn a_tick_read_before_the_seek_lands_leaves_the_clock_at_the_target() {
    let mut fixture = playing().await;
    let app = &mut fixture.app;
    let _ = app.handle_seek(90.8);
    app.playback.title = "Old".to_owned();
    app.playback.bitrate = 0;

    for secs in [10, 11] {
        let _ = app.handle_playback_state_updated(tick(app, secs));
        assert_eq!(clock(app), seeking(90.8), "tick at {secs}");
        assert_eq!(app.playback.position, 90, "tick at {secs}");
        assert_eq!(app.scrobble.last_position, 90.8, "tick at {secs}");
        assert_eq!(app.scrobble.listening_time, 5.0, "tick at {secs}");
    }
    assert_eq!(app.playback.title, "Test Song", "the rest still applies");
    assert_eq!(app.playback.bitrate, 1411);
}

/// On a one-minute song a second is 23 px of a 1400 px bar: the landing's
/// part of a second stays until the clock's next second, or the fill steps
/// back to 1:30.0 and on to 1:31.
#[tokio::test]
async fn the_landing_keeps_its_part_of_a_second_until_the_next_one() {
    let mut fixture = playing().await;
    let app = &mut fixture.app;
    let _ = app.handle_seek(90.8);

    land(app, 90.799);
    assert_eq!(clock(app), running(90.799));
    assert_eq!(app.scrobble.last_position, 90.799);

    let _ = app.handle_playback_state_updated(tick(app, 90));
    assert_eq!(clock(app), running(90.799), "still second 90");
    let _ = app.handle_playback_state_updated(tick(app, 91));
    assert_eq!(clock(app), running(91.0));
    // Back in second 90 by another way (a lap): the old seek says nothing.
    let _ = app.handle_playback_state_updated(tick(app, 90));
    assert_eq!(clock(app), running(90.0));
}

/// The seconds heard around a seek are credited, the jump is not.
#[tokio::test]
async fn a_seek_costs_and_earns_no_listening_time() {
    let mut fixture = playing().await;
    let app = &mut fixture.app;
    let _ = app.handle_playback_state_updated(tick(app, 11));
    assert_eq!(app.scrobble.listening_time, 6.0);

    let _ = app.handle_seek(15.0);
    let _ = app.handle_playback_state_updated(tick(app, 11));
    let _ = app.handle_playback_state_updated(tick(app, 15));
    land(app, 15.0);
    let _ = app.handle_playback_state_updated(tick(app, 15));
    assert_eq!(app.scrobble.listening_time, 6.0, "4 s jumped, none heard");

    let _ = app.handle_playback_state_updated(tick(app, 16));
    let _ = app.handle_playback_state_updated(tick(app, 17));
    assert_eq!(app.scrobble.listening_time, 8.0, "and on from there");
}

/// The song ends or is skipped while a seek is out: the next one's clock is
/// its own, whichever tick tells of it.
#[tokio::test]
async fn the_next_song_takes_the_clock_from_a_seek_still_out() {
    let next_song = |update: PlaybackStateUpdate| PlaybackStateUpdate {
        song_id: Some("song_2".to_owned()),
        current_index: Some(1),
        current_entry_id: Some(1),
        ..update
    };
    let next_row = |update: PlaybackStateUpdate| PlaybackStateUpdate {
        current_index: Some(1),
        current_entry_id: Some(1),
        ..update
    };
    for (name, next) in [
        ("another song", &next_song as &dyn Fn(_) -> _),
        ("the same song on the next row", &next_row),
    ] {
        // A tick dispatched after the seek, and one from just before it.
        for current in [true, false] {
            let mut fixture = playing().await;
            let app = &mut fixture.app;
            let before = tick(app, 1);
            let _ = app.handle_seek(90.8);
            let update = if current { tick(app, 1) } else { before };
            let _ = app.handle_playback_state_updated(next(update));
            assert_eq!(clock(app), running(1.0), "{name}, current: {current}");

            let _ = app.handle_playback_state_updated(next(tick(app, 2)));
            assert_eq!(clock(app), running(2.0), "{name}, current: {current}");
            assert!(app.seek.in_flight(), "the answer can take seconds yet");

            land(app, 90.8);
            assert_eq!(clock(app), running(2.0), "{name}, current: {current}");
            assert!(!app.seek.in_flight());
        }
    }
}

/// The answer of a seek can hold the old song's time and still come after
/// the next one's first tick: a seek within the file reads its place under
/// the engine lock, and may then open the next track before it answers. (A
/// reopened transcode's is dropped with its song, and answers with the new
/// one's place.) No clock is waiting for it any more, so it moves none.
#[tokio::test]
async fn a_landing_after_its_song_is_gone_says_nothing() {
    type Leave = fn(&mut Nokkvi);
    let next_song: Leave = |app| {
        let update = PlaybackStateUpdate {
            song_id: Some("song_2".to_owned()),
            current_index: Some(1),
            current_entry_id: Some(1),
            ..tick(app, 0)
        };
        let _ = app.handle_playback_state_updated(update);
    };
    let started_again: Leave = |app| {
        let _ = app.handle_scrobble_song_started_again("song_1".to_owned());
        let _ = app.handle_playback_state_updated(tick(app, 0));
    };
    let station: Leave = |app| {
        let crate::state::ActivePlayback::Radio(radio) = radio_playing("r1") else {
            panic!("a station");
        };
        let _ = app.start_station(radio.station, "test");
    };
    for (name, leave) in [
        ("the next song", next_song),
        ("the same song again", started_again),
        ("a station", station),
    ] {
        for step in [false, true] {
            let mut fixture = playing().await;
            let app = &mut fixture.app;
            let _ = if step {
                app.handle_seek_relative(80.8)
            } else {
                app.handle_seek(90.8)
            };
            leave(app);
            app.last_mpris_position_us = 0;
            let base = app.scrobble.last_position;

            land(app, 90.8);

            let case = format!("{name}, step: {step}");
            assert_eq!(app.playhead().secs, 0.0, "{case}: the bar");
            assert_eq!(app.playback.position, 0, "{case}: the times");
            assert_eq!(app.scrobble.last_position, base, "{case}: the base");
            assert_eq!(app.last_mpris_position_us, 0, "{case}: MPRIS");
            assert!(!app.seek.in_flight(), "{case}: the next seek can go out");
        }
    }
}

/// A place asked for in one song is not a place in the next.
#[tokio::test]
async fn a_seek_still_waiting_behind_another_goes_with_its_song() {
    let mut fixture = playing().await;
    let app = &mut fixture.app;
    let _ = app.handle_seek(30.0);
    let _ = app.handle_seek(90.8);

    let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
        song_id: Some("song_2".to_owned()),
        current_entry_id: Some(1),
        ..tick(app, 0)
    });
    land(app, 0.2);

    assert!(!app.seek.in_flight(), "nothing is sent after it");
    assert_eq!(clock(app), running(0.0));
}

/// The same song starting over is no row change: the backend says so.
#[tokio::test]
async fn a_lap_takes_the_clock_from_a_seek_still_out() {
    let mut fixture = playing().await;
    let app = &mut fixture.app;
    let _ = app.handle_seek(90.8);

    let _ = app.handle_scrobble_song_started_again("song_1".to_owned());
    let _ = app.handle_playback_state_updated(tick(app, 0));

    assert_eq!(clock(app), running(0.0));
}

#[tokio::test]
async fn a_station_takes_the_clock_from_a_seek_still_out() {
    let mut fixture = playing().await;
    let app = &mut fixture.app;
    let _ = app.handle_seek(90.8);

    let crate::state::ActivePlayback::Radio(radio) = radio_playing("r1") else {
        panic!("a station");
    };
    let _ = app.start_station(radio.station, "test");
    assert_eq!(app.playhead().secs, 0.0);
    assert_ne!(app.playhead().motion, Motion::Seeking);

    let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
        song_id: Some("r1".to_owned()),
        station_id: Some("r1".to_owned()),
        duration: 0,
        ..tick(app, 3)
    });
    assert_eq!(clock(app), running(3.0));
}

/// `nokkvi seek 900` on a 3:20 song asks for its end: the engine takes a
/// place well past the playing song for one in another song, and drops it.
#[tokio::test]
async fn a_seek_past_the_end_goes_to_the_end() {
    let mut fixture = playing().await;
    let app = &mut fixture.app;
    let _ = app.handle_seek(900.0);
    assert_eq!(clock(app), seeking(200.0));
    assert_eq!(app.seek.target(), Some(200.0), "what goes out");
    assert_eq!(app.scrobble.last_position, 200.0);
}

/// The styles without a handle seek on the press and again on the release:
/// the press landing must not pull the bar back to where it was pressed.
#[tokio::test]
async fn a_landing_with_another_place_waiting_shows_the_one_waiting() {
    let mut fixture = playing().await;
    let app = &mut fixture.app;
    let _ = app.handle_seek(30.0);
    assert_eq!(clock(app), seeking(30.0));
    let _ = app.handle_seek(90.8);
    assert_eq!(clock(app), seeking(90.8), "the release, at once");

    land(app, 30.0);
    assert_eq!(clock(app), seeking(90.8), "the press landed");
    assert!(app.seek.in_flight(), "the release is on its way");
    assert_eq!(
        app.last_mpris_position_us, 10_000_000,
        "no `Seeked` for a place already left"
    );
    let _ = app.handle_playback_state_updated(tick(app, 30));
    assert_eq!(clock(app), seeking(90.8));

    land(app, 90.8);
    assert_eq!(clock(app), running(90.8));
    assert!(!app.seek.in_flight());
}

/// A key pressed during a drag's seek waits its turn, as it always has: the
/// clock moves by it when it lands.
#[tokio::test]
async fn a_step_waiting_behind_a_seek_moves_the_clock_when_it_lands() {
    let mut fixture = playing().await;
    let app = &mut fixture.app;
    let _ = app.handle_seek(30.0);
    let _ = app.handle_seek_relative(5.0);
    assert_eq!(clock(app), seeking(30.0));

    land(app, 30.0);
    assert_eq!(clock(app), resting(30.0));
    assert!(app.seek.in_flight(), "the step is on its way");
    land(app, 35.1);
    assert_eq!(clock(app), running(35.1));
}

/// A held key's steps name no place, so the ticks keep the clock meanwhile
/// (this one read the engine after the step, ahead of its answer) and each
/// landing is exact. The fill rests until the answer.
#[tokio::test]
async fn the_ticks_keep_the_clock_under_a_step() {
    let mut fixture = playing().await;
    let app = &mut fixture.app;
    let _ = app.handle_seek_relative(5.0);
    assert_eq!(clock(app), resting(10.0));
    let _ = app.handle_playback_state_updated(tick(app, 15));
    assert_eq!(clock(app), resting(15.0));
    land(app, 15.3);
    assert_eq!(clock(app), running(15.3));
}

/// The place a seek left the last song at is nothing to the next one, also
/// where both clocks read the same second.
#[tokio::test]
async fn the_next_song_starts_at_its_own_second() {
    let mut fixture = playing().await;
    let app = &mut fixture.app;
    let _ = app.handle_seek(0.8);
    land(app, 0.8);
    assert_eq!(clock(app), running(0.8), "precondition");

    let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
        song_id: Some("song_2".to_owned()),
        current_index: Some(1),
        current_entry_id: Some(1),
        ..tick(app, 0)
    });
    assert_eq!(clock(app), running(0.0));
}

/// A refused seek answers with the place the engine never left; one that
/// errors has no answer, and the next tick has.
#[tokio::test]
async fn a_seek_that_moved_nothing_gives_the_clock_back() {
    let mut fixture = playing().await;
    let app = &mut fixture.app;
    let _ = app.handle_seek(90.8);
    land(app, 12.3);
    assert_eq!(clock(app), running(12.3), "refused");
    assert_eq!(app.playback.position, 12);

    // The tick a failure asks for finds the target's own second.
    let _ = app.handle_seek(90.8);
    let _ = app.handle_seek_applied(app.seek.epoch.current(), None);
    assert_ne!(app.playhead().motion, Motion::Seeking);
    let _ = app.handle_playback_state_updated(tick(app, 90));
    assert_eq!(clock(app), running(90.0), "failed");
}

#[tokio::test]
async fn a_seek_while_paused_lands_and_stays() {
    let mut fixture = playing().await;
    let app = &mut fixture.app;
    let paused = |app: &Nokkvi, secs| PlaybackStateUpdate {
        playing: false,
        paused: true,
        ..tick(app, secs)
    };
    let _ = app.handle_playback_state_updated(paused(app, 10));
    assert_eq!(clock(app), resting(10.0));

    let _ = app.handle_seek(90.8);
    let _ = app.handle_playback_state_updated(paused(app, 10));
    assert_eq!(clock(app), seeking(90.8));
    land(app, 90.8);
    assert_eq!(clock(app), resting(90.8));
    let _ = app.handle_playback_state_updated(paused(app, 90));
    assert_eq!(clock(app), resting(90.8));
}

/// A Stop during a seek that waits for the server (a reopened transcode):
/// the stopped clock is 0, not the target.
#[tokio::test]
async fn a_stop_takes_the_clock_from_a_seek_still_out() {
    let mut fixture = playing().await;
    let app = &mut fixture.app;
    let _ = app.handle_seek(90.8);
    let _ = app.handle_stop();
    let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
        playing: false,
        ..tick(app, 0)
    });
    assert_eq!(clock(app), resting(0.0));
}

/// Stop during a drag on a slow stream, the release still waiting behind the
/// press: it is not sent, or it would show on the stopped clock, and move
/// the song a Play has started since.
#[tokio::test]
async fn a_stop_drops_a_place_still_waiting() {
    let stopped = |app: &Nokkvi| PlaybackStateUpdate {
        playing: false,
        ..tick(app, 0)
    };
    // The press answers before the engine gets to the Stop.
    let mut fixture = playing().await;
    let app = &mut fixture.app;
    let _ = app.handle_seek(30.0);
    let _ = app.handle_seek(90.8);
    let _ = app.handle_stop();
    land(app, 30.0);
    assert!(!app.seek.in_flight(), "nothing goes into the next Play");
    assert_eq!(app.playback.position, 90, "no hop to the press");
    let _ = app.handle_playback_state_updated(stopped(app));
    assert_eq!(clock(app), resting(0.0));

    // Or after, and the stop came by a tick (the queue ended).
    let mut fixture = playing().await;
    let app = &mut fixture.app;
    let _ = app.handle_seek(30.0);
    let _ = app.handle_seek(90.8);
    let _ = app.handle_playback_state_updated(stopped(app));
    assert_eq!(clock(app), resting(0.0));
    land(app, 30.0);
    assert!(!app.seek.in_flight(), "nothing goes into the next Play");
    assert_eq!(clock(app), resting(0.0), "no flash");
}

/// Both clocks read 0:00 here, so the second alone does not tell.
#[tokio::test]
async fn a_stop_and_a_restart_start_at_their_own_second() {
    let at_the_top = |app: &mut Nokkvi| {
        let _ = app.handle_seek(0.8);
        land(app, 0.8);
        assert_eq!(clock(app), running(0.8), "precondition");
    };
    let mut fixture = playing().await;
    let app = &mut fixture.app;
    at_the_top(app);
    let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
        playing: false,
        ..tick(app, 0)
    });
    assert_eq!(clock(app), resting(0.0), "stopped");

    let mut fixture = playing().await;
    let app = &mut fixture.app;
    at_the_top(app);
    let _ = app.handle_scrobble_song_started_again("song_1".to_owned());
    let _ = app.handle_playback_state_updated(tick(app, 0));
    assert_eq!(clock(app), running(0.0), "started again");
}

#[tokio::test]
async fn a_logout_forgets_the_seek_and_its_clock() {
    let mut fixture = playing().await;
    let app = &mut fixture.app;
    let _ = app.handle_seek(0.8);
    let sent_under = app.seek.epoch.current();
    let _ = app.reset_session_state(crate::update::components::SessionEnd::Ended);
    assert_eq!(clock(app), resting(0.0));
    let _ = app.handle_seek_applied(sent_under, Some(0.8));
    assert_eq!(clock(app), resting(0.0), "the late answer");
}

#[tokio::test]
async fn a_seek_that_cannot_be_sent_moves_no_clock() {
    let mut fixture = playing().await;
    let app = &mut fixture.app;
    app.playback.seekable = false;
    let _ = app.handle_seek(90.8);
    assert_eq!(clock(app), running(10.0), "a live transcode");

    app.playback.seekable = true;
    app.active_playback = radio_playing("r1");
    let _ = app.handle_seek(90.8);
    assert_eq!(clock(app), running(10.0), "a station");

    // Without a session no answer would ever free the clock.
    let mut bare = test_app();
    let _ = bare.handle_seek(90.8);
    assert_eq!(bare.playhead(), resting(0.0));
}

/// MPRIS hears of each seek once: at its landing, or, where that takes long
/// enough for a tick to get between (a reopened transcode), at that tick.
/// `last_mpris_position_us` is what both ends compare against, so a value
/// the landing leaves alone is a signal not sent twice.
#[tokio::test]
async fn mpris_is_told_of_a_seek_once() {
    let mut fixture = playing().await;
    let app = &mut fixture.app;

    // Under two seconds, which the tick's own inference is blind to.
    let _ = app.handle_seek(11.6);
    assert_eq!(app.last_mpris_position_us, 10_000_000);
    let _ = app.handle_playback_state_updated(tick(app, 10));
    assert_eq!(app.last_mpris_position_us, 11_000_000, "a slow one");
    land(app, 11.6);
    let _ = app.handle_playback_state_updated(tick(app, 11));
    assert_eq!(app.last_mpris_position_us, 11_000_000);

    let _ = app.handle_seek(90.8);
    land(app, 90.8);
    assert_eq!(app.last_mpris_position_us, 90_000_000, "a quick one");
}

/// Previous asks the clock whether to restart the song, so it sees the place
/// the user just picked.
#[tokio::test]
async fn previous_reads_the_place_just_asked_for() {
    let mut fixture = playing().await;
    let app = &mut fixture.app;
    app.settings.rewind_on_previous = true;

    let _ = app.handle_seek(2.0);
    let _ = app.handle_prev_track();
    assert_eq!(clock(app), seeking(2.0), "steps back, no rewind");

    let _ = app.handle_seek(90.0);
    let _ = app.handle_prev_track();
    assert_eq!(clock(app), seeking(0.0), "rewinds");
}

/// The bars end a drag when the row changes under it, so the playhead names
/// the play it is in: a new row or lap is another one, and nothing else is.
#[tokio::test]
async fn the_playhead_names_the_play_it_is_in() {
    let mut fixture = playing().await;
    let app = &mut fixture.app;
    let first = app.playhead().play;
    assert_eq!(first.row, Some(0));

    let _ = app.handle_seek(90.8);
    land(app, 90.8);
    let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
        paused: true,
        playing: false,
        ..tick(app, 91)
    });
    assert_eq!(app.playhead().play, first, "a seek and a pause");

    let _ = app.handle_scrobble_song_started_again("song_1".to_owned());
    let lap = app.playhead().play;
    assert_eq!(lap.row, first.row, "a lap keeps its row");
    assert_ne!(lap, first);

    let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
        song_id: Some("song_2".to_owned()),
        current_index: Some(1),
        current_entry_id: Some(1),
        ..tick(app, 0)
    });
    assert_eq!(app.playhead().play.row, Some(1));

    let crate::state::ActivePlayback::Radio(radio) = radio_playing("r1") else {
        panic!("a station");
    };
    let _ = app.start_station(radio.station, "test");
    assert_eq!(app.playhead().play.row, None, "a station is no queue row");
}

/// A seek into bytes not loaded yet holds the engine, so no tick comes until
/// it lands. A desktop that asks for `Position` meanwhile gets the place the
/// bar shows. `Seeked` still goes out once, with the landing.
#[tokio::test]
async fn mpris_position_is_the_target_at_once() {
    use crate::services::mpris::{MprisCommand, MprisConnection};

    let mut fixture = playing().await;
    let app = &mut fixture.app;
    let (conn, sent) = MprisConnection::test_pair();
    app.mpris_connection = Some(conn);
    let heard = || {
        let (mut position, mut seeked) = (None, Vec::new());
        for command in sent.try_iter() {
            match command {
                MprisCommand::SetPosition(us) => position = Some(us),
                MprisCommand::Seeked(us) => seeked.push(us),
                _ => {}
            }
        }
        (position.map(|us| us / 100_000), seeked)
    };

    let _ = app.handle_seek(30.0);
    assert_eq!(heard(), (Some(300), vec![]), "the press");
    let _ = app.handle_seek(90.5);
    assert_eq!(heard(), (Some(905), vec![]), "the release, still waiting");
    land(app, 30.0);
    assert_eq!(heard(), (Some(905), vec![]), "the press landed");
    land(app, 90.5);
    assert_eq!(heard(), (Some(905), vec![90_500_000]), "the release landed");

    // A step names no place until it lands.
    let _ = app.handle_seek_relative(5.0);
    assert_eq!(heard(), (None, vec![]));
}

#[test]
fn a_seek_step_keeps_its_direction() {
    use crate::{app_message::PlaybackMessage, state::SeekRequest, test_session::Session};
    for step in [-10.0, 10.0] {
        let mut session = Session::start();
        session.queue(1, 0);
        session.run(|app| {
            let task = app.update(Message::Playback(PlaybackMessage::SeekRelative(step)));
            assert_eq!(app.seek.awaited(), Some(SeekRequest::Relative(step)));
            task
        });
    }
}

/// Every seek goes to the player, and a step goes the way it was asked to:
/// what comes back is where the player then stands. A song whose skip is
/// still loading takes a seek without sound.
#[test]
fn the_player_is_asked_for_each_seek() {
    use crate::{app_message::PlaybackMessage, test_session::Session};
    let mut session = Session::start();
    session.queue(1, 0);
    let engine = session.shell.playback().audio_engine();
    let step = |by| Message::Playback(PlaybackMessage::SeekRelative(by));
    session.ask(async |_| engine.lock().await.plan_skip_fade().await);
    for (seek, lands) in [
        (Message::PlayerBar(PlayerBarMessage::Seek(60.0)), 60.0),
        (step(-10.0), 50.0),
        (step(5.0), 55.0),
    ] {
        let asked = format!("{seek:?}");
        let sent = session.send(seek);
        let landed = sent.into_iter().find_map(|message| match message {
            Message::Playback(PlaybackMessage::SeekApplied { epoch, landed }) => {
                Some((epoch, landed))
            }
            _ => None,
        });
        let (epoch, landed) = landed.unwrap_or_else(|| panic!("{asked}: no answer"));
        assert_eq!(landed, Some(lands), "{asked}");
        assert_eq!(engine.blocking_lock().position() as f32, lands * 1000.0);
        let _ = session.app.handle_seek_applied(epoch, landed);
    }
}
