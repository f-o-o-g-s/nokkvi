//! What Stats is worked out from, and the runs that do it.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::SeqCst},
};

use nokkvi_data::types::{
    day_picker::Month,
    history::{Day, HistorySource},
    stats::Period,
};

use crate::{
    View,
    app_message::{HistoryLoaderMessage, Message},
    state::{HistoryLoad, HistoryState},
    test_helpers::{history_day, history_of, history_time},
    test_session::Session,
    update::components::SessionEnd,
};

/// Row id, song, when.
type Row = (i64, &'static str, i64);

/// "old" was played before the log began, "clockless" once by a client without
/// a clock.
fn first_rows() -> Vec<Row> {
    vec![
        (4, "old", history_time(8)),
        (3, "clockless", history_time(7)),
        (2, "old", history_time(6)),
        (1, "clockless", 0),
    ]
}

/// A song as the server has it: its plays counted, and when the last was.
fn song(id: &str, plays: u32, last: i64) -> serde_json::Value {
    // As Navidrome writes it, down to parts of a second.
    let last = format!(
        "2025-12-{:02}T12:00:00.9Z",
        (last - history_time(1)) / 86_400 + 1
    );
    serde_json::json!({
        "id": id, "title": format!("Song {id}"), "artist": "Band", "artistId": "ar1",
        "album": "Record", "albumId": "a1", "duration": 100,
        "playCount": plays, "playDate": last,
    })
}

/// A server that goes through `steps` as the test moves the number on: the log
/// and the songs it has then.
fn server(steps: Vec<(Vec<Row>, Vec<serde_json::Value>)>) -> (Session, Arc<AtomicUsize>) {
    let step = Arc::new(AtomicUsize::new(0));
    let now = Arc::clone(&step);
    let mut session = Session::answering(move |request| {
        let (rows, songs) = steps.get(now.load(SeqCst))?;
        let answer: Vec<_> = match request.path.as_str() {
            "/api/scrobble" => (rows.iter())
                .map(|(id, song, at)| {
                    serde_json::json!({"id": id, "mediaFileId": song, "submissionTime": at})
                })
                .collect(),
            "/api/song" => (songs.iter())
                .filter(|song| {
                    let id = song["id"].as_str().unwrap_or_default();
                    request.query.split('&').any(|pair| pair == format!("id={id}"))
                })
                .cloned()
                .collect(),
            _ => return None,
        };
        Some(serde_json::Value::from(answer).to_string())
    });
    session.app.current_view = View::History;
    (session, step)
}

/// Send `message` and hand the app every answer of the history's reads.
fn settle(session: &mut Session, message: Message) {
    let mut next = session.send(message);
    while let Some(message) = next.pop() {
        if matches!(message, Message::HistoryLoader(_)) {
            next.extend(session.send(message));
        }
    }
}

fn before(history: &HistoryState, song: &str) -> Option<u32> {
    history.songs[song].before_log
}

#[test]
fn a_loaded_song_knows_its_plays_from_before_the_log() {
    let songs = vec![
        song("old", 5, history_time(8)),
        song("clockless", 2, history_time(7)),
    ];
    let (mut session, _) = server(vec![(first_rows(), songs)]);
    settle(&mut session, Message::LoadHistory);
    let history = &session.app.history;
    assert_eq!(before(history, "old"), Some(3));
    assert_eq!(
        before(history, "clockless"),
        Some(0),
        "both of its rows count"
    );
    let log = history.server_log().expect("the log");
    assert_eq!((log.plays.len(), log.songs_missing), (4, 0));
    assert_eq!(log.songs["old"].before_log, Some(3));
}

/// A play counted between the read of the log and that of its song: the song
/// must not pass for one heard before the log. The next look settles it.
#[test]
fn a_song_ahead_of_the_log_is_asked_for_again_with_it() {
    let songs = vec![
        song("old", 5, history_time(8)),
        song("clockless", 3, history_time(9)),
    ];
    let mut grown = first_rows();
    grown.insert(0, (5, "clockless", history_time(9)));
    let (mut session, step) = server(vec![(first_rows(), songs.clone()), (grown, songs)]);
    settle(&mut session, Message::LoadHistory);
    assert_eq!(before(&session.app.history, "clockless"), None);

    step.store(1, SeqCst);
    session.app.history.server_may_have_news();
    settle(&mut session, Message::NoOp);
    assert_eq!(before(&session.app.history, "clockless"), Some(0));
    let reads = |session: &Session| {
        let requests = session.server.requests().into_iter();
        requests.filter(|r| r.path == "/api/song").count()
    };
    let asked = reads(&session);
    session.app.history.server_may_have_news();
    settle(&mut session, Message::NoOp);
    assert_eq!(reads(&session), asked, "known now");
}

/// The log can lose rows, a play can reach it late: neither makes a song heard
/// before the log. A play counted here says nothing of it at all.
#[test]
fn the_smallest_answer_stands() {
    let songs = |count| vec![song("old", count, history_time(8))];
    let (mut session, step) = server(vec![(first_rows(), songs(2)), (first_rows(), songs(9))]);
    settle(&mut session, Message::LoadHistory);
    assert_eq!(before(&session.app.history, "old"), Some(0));
    let revision = session.app.history.log_revision();
    session.app.history.count_play("old");
    session
        .app
        .history
        .update_song("old", |song| song.starred = true);
    assert_eq!(session.app.history.log_revision(), revision);

    step.store(1, SeqCst);
    session.app.history.songs_changed(None);
    settle(&mut session, Message::NoOp);
    let history = &session.app.history;
    assert_eq!(history.songs["old"].song.play_count, Some(9), "read again");
    assert_eq!(before(history, "old"), Some(0));
    assert_eq!(history.log_revision(), revision, "the numbers are the same");
}

/// Song after song comes in; what is still to come is said.
#[test]
fn the_log_says_how_many_songs_it_waits_for() {
    let mut history = history_of(&[("s0", 9), ("s1", 9), ("s0", 8), ("gone", 7)]);
    let missing = |history: &HistoryState| history.server_log().map(|log| log.songs_missing);
    assert_eq!(missing(&history), Some(0));
    history.songs.remove("s0");
    history.songs.remove("gone");
    assert_eq!(missing(&history), Some(2));
    let revision = history.log_revision();
    history.take_asked_songs(vec!["gone".to_owned()], [].into());
    assert_eq!(missing(&history), Some(1), "the server lacks it");
    assert_ne!(history.log_revision(), revision);
    assert_eq!(
        HistoryState::default()
            .server_log()
            .map(|log| log.songs_missing),
        None
    );
}

/// Stats is of the server's log while the History shows ListenBrainz's.
#[test]
fn the_servers_log_is_found_beside_the_listens() {
    let mut history = history_of(&[("s0", 9), ("s1", 8)]);
    let revision = history.log_revision();
    history.show_source(HistorySource::ListenBrainz, 0);
    assert!(history.plays.is_empty());
    assert_eq!(history.server_log().map(|log| log.plays.len()), Some(2));
    assert_eq!(history.log_revision(), revision);
    assert_eq!(history.log_reach(), Some((history_day(8), history_day(9))));
    history.take_songs([].into());
    history.show_source(HistorySource::Server, 0);
    assert_eq!(history.log_revision(), revision);
}

const TODAY: Day = Day::new(2025, 12, 28);

fn with_log() -> Session {
    let mut session = Session::start();
    session.app.history = history_of(&[("s0", 9), ("s1", 9), ("s0", 8)]);
    session.app.stats.period = Period::Year(2025);
    session
}

/// Run what is due; the answers are not handed on.
fn due(session: &mut Session) -> Vec<Message> {
    session.run(|app| app.settle_stats(TODAY).unwrap_or_else(iced::Task::none))
}

fn plays_shown(session: &Session) -> Option<u32> {
    let (_, stats) = session.app.stats.shown.as_ref()?;
    Some(stats.totals.plays)
}

#[test]
fn the_numbers_are_worked_out_once_for_every_change() {
    let mut session = with_log();
    let answers = due(&mut session);
    assert_eq!(answers.len(), 1);
    assert!(due(&mut session).is_empty(), "one run at a time");
    // A play comes while it runs.
    session
        .app
        .history
        .take_log(history_of(&[("s0", 9), ("s1", 9), ("s0", 8), ("s1", 7)]).plays);
    for answer in answers {
        session.send(answer);
    }
    assert_eq!(plays_shown(&session), Some(3), "better than nothing");
    for answer in due(&mut session) {
        session.send(answer);
    }
    assert_eq!(plays_shown(&session), Some(4));
    assert!(due(&mut session).is_empty(), "nothing changed since");
    // Midnight is a change.
    let tomorrow = Day::new(2025, 12, 29);
    assert!(session.app.settle_stats(tomorrow).is_some());
}

#[test]
fn a_run_for_a_period_that_was_left_is_not_shown() {
    let mut session = with_log();
    let answers = due(&mut session);
    session.app.stats.period = Period::Month(Month::new(2025, 11));
    for answer in answers {
        session.send(answer);
    }
    assert_eq!(plays_shown(&session), None);
    for answer in due(&mut session) {
        session.send(answer);
    }
    assert_eq!(plays_shown(&session), Some(0), "November's");
}

#[test]
fn a_run_that_fails_is_not_tried_again_for_the_same_log() {
    let mut session = with_log();
    due(&mut session);
    let stamp = session.app.stats.run.expect("a run");
    session.send(Message::StatsWorkedOut(stamp, None));
    assert!(due(&mut session).is_empty());
    session.app.history.take_log(history_of(&[("s0", 9)]).plays);
    assert_eq!(due(&mut session).len(), 1);
}

#[test]
fn numbers_leave_with_their_log_and_their_account() {
    let mut session = with_log();
    for answer in due(&mut session) {
        session.send(answer);
    }
    let revision = session.app.history.log_revision();
    session.app.history.take_log(Arc::default());
    assert!(due(&mut session).is_empty());
    assert_eq!(plays_shown(&session), None, "a log that was emptied");

    let mut session = with_log();
    for answer in due(&mut session) {
        session.send(answer);
    }
    session.run(|app| app.reset_session_state(SessionEnd::Parked));
    assert_eq!(plays_shown(&session), None);
    // An old run's stamp fits no log of the next session.
    assert!(session.app.history.log_revision() > revision);
    assert_eq!(session.app.history.load, HistoryLoad::Idle);
}

/// Only the root's own state decides: a loader message of the History's is not
/// needed for a run.
#[test]
fn a_kept_log_is_worked_out_before_the_servers_is_here() {
    let mut session = with_log();
    let kept = history_of(&[("s0", 5)]);
    session.app.history = HistoryState::default();
    let generation = session.app.history.start_load();
    session.run(|app| {
        app.handle_history_loader(HistoryLoaderMessage::Kept {
            generation,
            kept: Some((kept.plays, kept.songs)),
        })
    });
    for answer in due(&mut session) {
        session.send(answer);
    }
    assert_eq!(plays_shown(&session), Some(1));
}

// ---- The view ----

#[test]
fn zero_opens_the_view() {
    let mut app = crate::test_helpers::home_app();
    let key = iced::keyboard::Key::Character("0".into());
    let modifiers = iced::keyboard::Modifiers::default();
    let _ = app.handle_raw_key_event(key, None, modifiers, iced::event::Status::Ignored);
    assert_eq!(app.current_view, View::Stats);
}

/// Entering the view asks for the log its numbers are of.
#[test]
fn opening_the_view_reads_the_log() {
    let (mut session, _) = server(vec![(first_rows(), vec![song("old", 5, history_time(8))])]);
    session.app.current_view = View::Albums;
    let open = crate::app_message::NavigationMessage::SwitchView(View::Stats);
    let mut next = session.send(Message::Navigation(open));
    while let Some(message) = next.pop() {
        if matches!(
            message,
            Message::HistoryLoader(_) | Message::StatsWorkedOut(..)
        ) {
            next.extend(session.send(message));
        }
    }
    assert_eq!(session.app.current_view, View::Stats);
    let log = session.app.history.server_log().expect("the log");
    assert_eq!(log.plays.len(), 4);
}

/// The History shows ListenBrainz's plays; the numbers are the server's.
#[test]
fn the_view_waits_for_the_servers_log_whatever_the_history_shows() {
    let mut app = crate::test_helpers::home_app();
    app.current_view = View::History;
    app.history = history_of(&[("s0", 9)]);
    app.history.listens_token = Some(1);
    let _ = app.update(Message::History(crate::views::HistoryMessage::PickSource(
        HistorySource::ListenBrainz,
    )));
    assert_eq!(app.history.source(), HistorySource::ListenBrainz);

    let _ = app.handle_switch_view(View::Stats);
    let _ = app.update(Message::NoOp);
    assert_eq!(app.history.source(), HistorySource::Server);
    // The pick stays, and is back with its view.
    let _ = app.handle_switch_view(View::History);
    let _ = app.update(Message::NoOp);
    assert_eq!(app.history.source(), HistorySource::ListenBrainz);
}
