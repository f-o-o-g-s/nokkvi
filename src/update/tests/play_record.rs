//! nokkvi's own play record, from the ticks and signals to the rows on disk.
//! The end rule itself is `state/play_recorder.rs`'s.

use nokkvi_data::{
    backend::playback_controller::StartedAgain,
    services::{play_record_store::PlayRecordStore, queue::slots::QueueOwner},
    types::{
        play_record::{Heard, HowEnded, PlayRow, RecordWrite},
        stats::{Period, PeriodKind},
    },
};

use super::{
    playback::{make_playback_update, radio_playing},
    sse_slot_guard,
};
use crate::{
    Nokkvi,
    app_message::{
        Message, PlayRecordMessage, PlaybackMessage, PlaybackStateUpdate, ScrobbleMessage,
    },
    state::ActivePlayback,
    test_helpers::home_app,
    test_session::Session,
    update::play_record::TEST_CLOCK_MS,
};

const START_MS: i64 = 1_700_000_000_000;

/// A tick of the queue song `id`, 200 seconds long, at second `at`.
fn tick(id: &str, at: u32) -> PlaybackStateUpdate {
    PlaybackStateUpdate {
        song_id: Some(id.to_owned()),
        title: format!("Title {id}"),
        artist: format!("Artist {id}"),
        album: format!("Album {id}"),
        position: at,
        position_ms: at * 1000,
        ..make_playback_update()
    }
}

/// A tick of the station `id`, whose clock says second `at`.
fn station_tick(id: &str, at: u32) -> PlaybackStateUpdate {
    PlaybackStateUpdate {
        song_id: Some(id.to_owned()),
        station_id: Some(id.to_owned()),
        position: at,
        position_ms: at * 1000,
        duration: 0,
        ..make_playback_update()
    }
}

/// The station `id` sounds from second `from` of its clock up to `to`.
fn sit(app: &mut Nokkvi, id: &str, from: u32, to: u32) {
    for at in from..=to {
        play(app, station_tick(id, at));
    }
}

fn stopped(tick: PlaybackStateUpdate) -> PlaybackStateUpdate {
    PlaybackStateUpdate {
        playing: false,
        paused: false,
        ..tick
    }
}

/// One second of the test's clock goes by, then the tick lands.
fn play(app: &mut Nokkvi, tick: PlaybackStateUpdate) {
    let now = TEST_CLOCK_MS.get().unwrap_or(START_MS) + 1000;
    TEST_CLOCK_MS.set(Some(now));
    let tick = PlaybackStateUpdate {
        seek_epoch: app.seek.epoch.current(),
        ..tick
    };
    let _ = app.handle_playback_state_updated(tick);
}

/// Hear `id` from second `from` up to `to`; `went_on` tracks ended before it.
fn hear(app: &mut Nokkvi, id: &str, from: u32, to: u32, went_on: u64) {
    for at in from..=to {
        let went_on_epoch = went_on;
        play(
            app,
            PlaybackStateUpdate {
                went_on_epoch,
                ..tick(id, at)
            },
        );
    }
}

fn started_again(app: &mut Nokkvi, id: &str, by_itself: bool) {
    let again = StartedAgain {
        song_id: id.to_owned(),
        by_itself,
        cut_short: false,
    };
    let _ = app.update(Message::Scrobble(ScrobbleMessage::SongStartedAgain(again)));
}

/// An app with a backend and a database of its own.
struct Desk {
    session: Session,
}

impl Desk {
    fn start() -> Self {
        TEST_CLOCK_MS.set(Some(START_MS));
        Self {
            session: Session::start(),
        }
    }

    fn with<T>(&mut self, act: impl FnOnce(&mut Nokkvi) -> T) -> T {
        let mut out = None;
        self.session.run(|app| {
            out = Some(act(app));
            iced::Task::none()
        });
        out.expect("it ran")
    }

    /// The rows on disk, once every write noted so far is done.
    fn rows(&self) -> Vec<PlayRow> {
        let owner = QueueOwner::new(&self.session.server.base_url, "tester");
        self.session.ask(async |shell| {
            shell.play_record().flush().await.expect("written");
            let store = PlayRecordStore::new(shell.storage().session_view(), &owner);
            store.rows().expect("readable")
        })
    }

    /// Song or station, seconds, where it was left, how it ended.
    fn short(&self) -> Vec<(String, u32, u32, Option<HowEnded>)> {
        let rows = self.rows().into_iter();
        rows.map(|row| {
            let what = match row.what {
                Heard::Song { id, .. } => id,
                Heard::Radio { station } => station,
            };
            (what, row.seconds, row.left_at, row.ended)
        })
        .collect()
    }
}

fn row(
    what: &str,
    seconds: u32,
    left_at: u32,
    ended: HowEnded,
) -> (String, u32, u32, Option<HowEnded>) {
    (what.to_owned(), seconds, left_at, Some(ended))
}

use HowEnded::{Finished, Skipped, Stopped};

#[test]
fn a_skip_and_a_natural_end_are_kept_in_the_songs_own_words_scrobbling_off() {
    let mut desk = Desk::start();
    desk.with(|app| {
        app.settings.scrobbling_enabled = false;
        hear(app, "a", 0, 5, 0);
        hear(app, "b", 0, 199, 0);
        // The end of b moved the count; c is skipped after it.
        hear(app, "c", 0, 7, 1);
        hear(app, "d", 0, 0, 1);
    });
    assert_eq!(
        desk.short(),
        [
            row("a", 5, 5, Skipped),
            row("b", 199, 200, Finished),
            row("c", 7, 7, Skipped)
        ]
    );
    let first = desk.rows().remove(0);
    assert_eq!(
        first.what,
        Heard::Song {
            id: "a".into(),
            title: "Title a".into(),
            artist: "Artist a".into(),
            album: "Album a".into(),
            length: 200,
        }
    );
    // The tick at 0 names it, the one a second later has heard it.
    assert_eq!(first.started_ms, START_MS + 1000);
}

#[test]
fn a_lap_is_finished_and_a_start_by_hand_is_stopped() {
    let mut desk = Desk::start();
    desk.with(|app| {
        hear(app, "a", 0, 199, 0);
        started_again(app, "a", true);
        hear(app, "a", 0, 30, 1);
        // About another song than the one tracked: nothing ends.
        started_again(app, "x", true);
        hear(app, "a", 31, 40, 1);
        started_again(app, "a", false);
        hear(app, "a", 0, 50, 1);
        hear(app, "b", 0, 0, 1);
    });
    assert_eq!(
        desk.short(),
        [
            row("a", 199, 200, Finished),
            row("a", 40, 40, Stopped),
            row("a", 50, 50, Skipped)
        ]
    );
}

#[test]
fn a_song_whose_sound_stopped_early_is_stopped_there() {
    let mut desk = Desk::start();
    desk.with(|app| {
        hear(app, "a", 0, 61, 0);
        let cut = |id, at| PlaybackStateUpdate {
            went_on_epoch: 1,
            last_cut_end: 1,
            ..tick(id, at)
        };
        for at in 0..=3 {
            play(app, cut("b", at));
        }
        play(app, cut("c", 0));
        // A lap says it itself.
        for at in 1..=70 {
            play(app, cut("c", at));
        }
        let again = StartedAgain {
            song_id: "c".to_owned(),
            by_itself: true,
            cut_short: true,
        };
        let _ = app.update(Message::Scrobble(ScrobbleMessage::SongStartedAgain(again)));
        play(app, cut("c", 0));
    });
    assert_eq!(
        desk.short(),
        [
            row("a", 61, 61, Stopped),
            row("b", 3, 3, Skipped),
            row("c", 70, 70, Stopped)
        ]
    );
}

/// The engine goes on "playing" a station whose stream died.
#[test]
fn a_dead_station_is_not_heard() {
    let mut desk = Desk::start();
    desk.with(|app| {
        app.active_playback = radio_playing("one");
        sit(app, "one", 1, 21);
        for _ in 0..3600 {
            play(app, station_tick("one", 21));
        }
        play(app, stopped(station_tick("one", 0)));
    });
    assert_eq!(desk.short(), [row("one", 20, 0, Stopped)]);
}

#[test]
fn the_last_song_and_a_stopped_one_and_a_landed_seek() {
    let mut desk = Desk::start();
    desk.with(|app| {
        hear(app, "a", 0, 10, 0);
        // One nobody waits for (its song is gone) moves nothing.
        let _ = app.handle_seek_applied(app.seek.epoch.current(), Some(199.0));
        let _ = app.handle_seek(150.4);
        let _ = app.handle_seek_applied(app.seek.epoch.current(), Some(150.4));
        play(app, stopped(tick("a", 0)));
    });
    assert_eq!(desk.short(), [("a".to_owned(), 10, 150, None)]);
    desk.with(|app| {
        hear(app, "b", 0, 199, 0);
        // The queue ran out: nothing is current any more.
        let over = PlaybackStateUpdate {
            song_id: None,
            went_on_epoch: 1,
            ..stopped(tick("b", 0))
        };
        play(app, over);
    });
    assert_eq!(
        desk.short(),
        [row("a", 10, 150, Stopped), row("b", 199, 200, Finished)]
    );
}

#[test]
fn a_station_is_one_row_and_stops_the_song_before_it() {
    let mut desk = Desk::start();
    desk.with(|app| {
        hear(app, "a", 0, 10, 0);
        app.active_playback = radio_playing("one");
        // It connects for a while, and is paused in the middle.
        let connecting = || PlaybackStateUpdate {
            engine_on_item: false,
            ..station_tick("one", 0)
        };
        let paused = || PlaybackStateUpdate {
            playing: false,
            paused: true,
            ..station_tick("one", 11)
        };
        for _ in 0..5 {
            play(app, connecting());
        }
        // Its first seconds only fill it up.
        sit(app, "one", 0, 0);
        sit(app, "one", 1, 11);
        for _ in 0..30 {
            play(app, paused());
        }
        sit(app, "one", 12, 21);
        // Another one connects: its first ticks still hear the one before.
        app.active_playback = radio_playing("two");
        play(app, station_tick("one", 22));
        sit(app, "two", 1, 6);
        app.active_playback = ActivePlayback::Queue;
        // The station is still sounding until the song has the engine.
        play(app, station_tick("two", 7));
        hear(app, "b", 0, 3, 0);
        hear(app, "c", 0, 0, 0);
    });
    assert_eq!(
        desk.short(),
        [
            row("a", 10, 10, Stopped),
            row("one", 20, 0, Stopped),
            row("two", 5, 0, Stopped),
            row("b", 3, 3, Skipped),
        ]
    );
}

#[test]
fn private_mode_takes_the_running_songs_row_and_keeps_the_ones_before() {
    let mut desk = Desk::start();
    desk.with(|app| {
        hear(app, "a", 0, 9, 0);
        hear(app, "b", 0, 70, 0);
    });
    assert_eq!(desk.short().len(), 2, "b is written after a minute");
    desk.with(|app| {
        let _ = app.handle_toggle_private_mode();
    });
    assert_eq!(desk.short(), [row("a", 9, 9, Skipped)], "deleted at once");
    desk.with(|app| {
        hear(app, "b", 71, 75, 0);
        let _ = app.handle_toggle_private_mode();
        // Off again, b stays private to its end.
        hear(app, "b", 76, 199, 0);
        hear(app, "c", 0, 4, 1);
        hear(app, "d", 0, 0, 1);
    });
    assert_eq!(
        desk.short(),
        [row("a", 9, 9, Skipped), row("c", 4, 4, Skipped)]
    );
}

#[test]
fn private_mode_on_a_station_closes_what_was_heard_before_it() {
    let mut desk = Desk::start();
    desk.with(|app| {
        hear(app, "a", 0, 9, 0);
        app.active_playback = radio_playing("one");
        sit(app, "one", 1, 9);
        let _ = app.handle_toggle_private_mode();
        sit(app, "one", 10, 39);
    });
    let public = [row("one", 8, 0, Stopped)];
    let song = ("a".to_owned(), 9, 9, None);
    assert_eq!(
        desk.short(),
        [song, public[0].clone()],
        "a was heard before"
    );
    desk.with(|app| {
        let _ = app.handle_toggle_private_mode();
        // Another station: the held track is let go.
        app.active_playback = radio_playing("two");
        sit(app, "two", 1, 5);
        play(app, stopped(station_tick("two", 0)));
        app.active_playback = ActivePlayback::Queue;
        hear(app, "b", 0, 0, 0);
    });
    assert_eq!(
        desk.short(),
        [
            row("a", 9, 9, Stopped),
            public[0].clone(),
            row("two", 4, 0, Stopped)
        ]
    );
}

#[test]
fn switched_off_it_closes_what_runs_and_keeps_nothing_new() {
    let mut desk = Desk::start();
    desk.with(|app| {
        hear(app, "a", 0, 9, 0);
        app.settings.keep_listening_time = false;
        hear(app, "a", 10, 90, 0);
        hear(app, "b", 0, 90, 0);
        app.active_playback = radio_playing("one");
        sit(app, "one", 1, 90);
    });
    assert_eq!(desk.short(), [row("a", 9, 9, Stopped)]);
}

/// The setting closes the running song's row, but the song still plays: Private
/// Mode takes every row it has left.
#[test]
fn private_mode_takes_the_rows_the_setting_closed_too() {
    let mut desk = Desk::start();
    desk.with(|app| {
        hear(app, "a", 0, 9, 0);
        hear(app, "b", 0, 40, 0);
        app.settings.keep_listening_time = false;
        hear(app, "b", 41, 50, 0);
        app.settings.keep_listening_time = true;
        hear(app, "b", 51, 60, 0);
        app.settings.keep_listening_time = false;
        hear(app, "b", 61, 70, 0);
    });
    assert_eq!(
        desk.short(),
        [
            row("a", 9, 9, Skipped),
            row("b", 40, 40, Stopped),
            row("b", 10, 60, Stopped)
        ]
    );
    desk.with(|app| {
        let _ = app.handle_toggle_private_mode();
    });
    assert_eq!(desk.short(), [row("a", 9, 9, Skipped)], "deleted at once");

    // Played on to its end before the switch, it keeps its row.
    let mut desk = Desk::start();
    desk.with(|app| {
        hear(app, "a", 0, 40, 0);
        app.settings.keep_listening_time = false;
        hear(app, "a", 41, 50, 0);
        hear(app, "b", 0, 5, 1);
        let _ = app.handle_toggle_private_mode();
        hear(app, "b", 6, 9, 1);
    });
    assert_eq!(desk.short(), [row("a", 40, 40, Stopped)]);
}

#[test]
fn quit_and_logout_write_what_plays() {
    let _slot = sse_slot_guard();
    for quit in [true, false] {
        let mut desk = Desk::start();
        desk.with(|app| hear(app, "a", 0, 9, 0));
        assert_eq!(desk.short(), []);
        // Without `rows`' own flush: the shutdown and the teardown do it.
        desk.session.run(|app| {
            if quit {
                app.handle_quit_app()
            } else {
                app.reset_session_state(crate::update::components::SessionEnd::Ended)
            }
        });
        let owner = QueueOwner::new(&desk.session.server.base_url, "tester");
        let storage = desk.session.shell.storage().session_view();
        let rows = PlayRecordStore::new(storage, &owner).rows().unwrap();
        assert_eq!(rows.len(), 1, "quit: {quit}");
        assert_eq!((rows[0].seconds, rows[0].ended), (9, Some(Stopped)));
        assert!(desk.session.app.play_recorder.take_writes().is_empty());
    }
}

#[test]
fn the_page_reads_the_running_play_too_and_a_clear_starts_it_over() {
    let mut desk = Desk::start();
    desk.with(|app| {
        hear(app, "a", 0, 9, 0);
        hear(app, "b", 0, 6, 0);
        app.stats.period = Period::AllTime;
    });
    let read = desk
        .session
        .run(|app| app.read_play_record(Period::AllTime));
    let [Message::PlayRecord(answer)] = &read[..] else {
        panic!("{read:?}");
    };
    let answer = answer.clone();
    // It lands only while its period is on show.
    desk.with(|app| {
        app.stats.period =
            Period::holding(PeriodKind::Year, nokkvi_data::types::history::Day::today());
        let _ = app.handle_play_record(answer.clone());
        assert_eq!(app.stats.own_record(), None);
        app.stats.period = Period::AllTime;
        let _ = app.handle_play_record(answer);
        let record = app.stats.own_record().expect("shown");
        assert_eq!((record.heard, record.plays, record.skipped), (15, 2, 1));
        // Another period, whose own numbers can't be read.
        app.stats.period = Period::Year(2020);
        let failed = PlayRecordMessage::AddedUp {
            period: app.stats.period,
            record: Err("damaged".to_owned()),
        };
        let _ = app.handle_play_record(failed);
        assert_eq!(app.stats.own_record(), None, "not another period's");
        app.stats.period = Period::AllTime;
        assert!(app.stats.own_record().is_some());
    });

    let cleared = desk.session.run(Nokkvi::clear_play_record);
    let [Message::PlayRecord(PlayRecordMessage::Cleared(Ok(())))] = &cleared[..] else {
        panic!("{cleared:?}");
    };
    assert_eq!(desk.short(), []);
    desk.with(|app| {
        hear(app, "b", 7, 10, 0);
        hear(app, "c", 0, 0, 0);
    });
    assert_eq!(desk.short(), [row("b", 4, 10, Skipped)]);
}

#[test]
fn a_tick_writes_without_being_asked() {
    let mut desk = Desk::start();
    let update = tick("a", 0);
    desk.session
        .send(Message::Playback(PlaybackMessage::PlaybackStateUpdated(
            Box::new(update),
        )));
    desk.with(|app| {
        hear(app, "a", 1, 9, 0);
        hear(app, "b", 0, 0, 0);
    });
    let owner = QueueOwner::new(&desk.session.server.base_url, "tester");
    desk.session.until("the row is on disk", |session| {
        let storage = session.shell.storage().session_view();
        PlayRecordStore::new(storage, &owner).rows().unwrap().len() == 1
    });
}

/// The twin of `every_sender_of_a_play_asks_private_mode`: whatever tells the
/// recorder of heard seconds asks first.
#[test]
fn every_heard_second_asks_private_mode() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    let mut dirs = vec![src.join("update"), src.join("services"), src.join("views")];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                if !path.ends_with("tests") {
                    dirs.push(path);
                }
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            for (tells, asks) in [
                (".heard_song(", ".hides_song("),
                (".station_tick(", ".hides_current_play("),
            ] {
                for (at, _) in text.match_indices(tells) {
                    let body = &text[text[..at].rfind("fn ").unwrap_or(0)..at];
                    let file = path.file_name().unwrap().to_string_lossy().into_owned();
                    found.push((file, body.contains(asks)));
                }
            }
        }
    }
    found.sort();
    let here = "play_record.rs".to_owned();
    assert_eq!(found, [(here.clone(), true), (here, true)]);
}

/// The recorder's writes for an app without a backend go nowhere, and pile up
/// nowhere.
#[test]
fn without_a_session_nothing_piles_up() {
    let mut app = home_app();
    hear(&mut app, "a", 0, 9, 0);
    hear(&mut app, "b", 0, 0, 0);
    let left: Vec<RecordWrite> = app.play_recorder.take_writes();
    assert_eq!(left, []);
}
