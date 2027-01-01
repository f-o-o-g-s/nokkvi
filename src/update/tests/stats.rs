//! What Stats is worked out from, and the runs that do it.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::SeqCst},
};

use nokkvi_data::types::{
    day_picker::Month,
    history::{Day, HistorySource},
    stats::{Period, PeriodKind, Ranked, Stats, sample, work_out},
};

use crate::{
    Nokkvi, View,
    app_message::{ContextMenuId, HistoryLoaderMessage, Message, NavigationMessage, OpenMenu},
    state::{
        HistoryLoad, HistoryState, PendingExpand, PeriodPick, StatsRow, StatsStamp, Tile, TopTab,
        bar_labels, bar_name, chart_title,
    },
    test_helpers::{Hand, history_day, history_of, history_time},
    test_session::{Session, ready},
    update::{components::SessionEnd, hotkeys::navigation::HorizontalArrowOwner},
    views::{PeriodBar, StatsMessage, StatsSizes},
    widgets::{
        SlotListPageMessage, base_slot_list_layout::ArtworkBleed, context_menu::LibraryContextEntry,
    },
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

/// A server whose history was switched off: plays still raise a song's count
/// and date, the log stands. Asking once per state of the log is enough.
#[test]
fn a_log_that_stands_still_asks_for_a_song_ahead_of_it_once() {
    let songs = vec![
        song("old", 5, history_time(9)),
        song("clockless", 2, history_time(7)),
    ];
    let mut grown = first_rows();
    grown.insert(0, (5, "clockless", history_time(8) + 60));
    let steps = vec![(first_rows(), songs.clone()), (grown, songs)];
    let (mut session, step) = server(steps);
    settle(&mut session, Message::LoadHistory);
    assert_eq!(before(&session.app.history, "old"), None);
    let news = |session: &mut Session| {
        let asked = session.server.requests().len();
        session.app.history.server_may_have_news();
        settle(session, Message::NoOp);
        let requests = session.server.requests();
        let reads = requests.iter().skip(asked);
        reads.filter(|r| r.path == "/api/song").count()
    };
    let revision = session.app.history.log_revision();
    for _ in 0..3 {
        assert_eq!(news(&mut session), 0, "the same log");
    }
    assert_eq!(session.app.history.log_revision(), revision);

    step.store(1, SeqCst);
    assert_eq!(news(&mut session), 1, "the log moved on");
    assert_eq!(news(&mut session), 0);
    assert_eq!(before(&session.app.history, "old"), None, "still ahead");
}

/// The same answer once more changes no number.
#[test]
fn an_answer_that_changes_nothing_leaves_the_numbers_alone() {
    let mut history = history_of(&[("s0", 9), ("s1", 8)]);
    let held = history.songs.clone();
    let ids = || vec!["s0".to_owned(), "s1".to_owned()];
    history.take_asked_songs(ids(), held.clone());
    let revision = history.log_revision();
    history.take_asked_songs(ids(), held.clone());
    assert_eq!(history.log_revision(), revision);
    // The server lost one of them, and gave the other another name.
    let mut other = held;
    other.remove("s1");
    let renamed = other.get_mut("s0").expect("held");
    Arc::make_mut(renamed).song.title = "Another".to_owned();
    history.take_asked_songs(vec!["s0".to_owned()], other);
    assert_ne!(history.log_revision(), revision);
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

pub(super) const TODAY: Day = Day::new(2025, 12, 28);

pub(super) fn with_log() -> Session {
    let mut session = Session::start();
    session.app.history = history_of(&[("s0", 9), ("s1", 9), ("s0", 8)]);
    session.app.stats.period = Period::Year(2025);
    // Where the user went, so it is not opened on another.
    (session.app.stats.opened, session.app.stats.stepped) = (true, true);
    session
}

/// Run what is due; the answers are not handed on. Without nokkvi's own
/// record, which is read beside the numbers.
fn due(session: &mut Session) -> Vec<Message> {
    let mut due = session.run(|app| app.settle_stats(TODAY).unwrap_or_else(iced::Task::none));
    due.retain(|message| !matches!(message, Message::PlayRecord(_)));
    due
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
    session.run(|app| app.settle_stats(tomorrow).unwrap_or_else(iced::Task::none));
    assert_eq!(session.app.stats.run.map(|run| run.today), Some(tomorrow));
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

// ---- The page ----

/// The Stats view with a made-up 2026 on show, or what `change` makes of it.
pub(super) fn page_of(change: impl FnOnce(&mut Stats)) -> Nokkvi {
    let mut app = crate::test_helpers::home_app();
    app.current_view = View::Stats;
    app.window.width = 1400.0;
    app.window.height = 1000.0;
    let log = sample::input();
    app.history.take_log(log.plays);
    app.history.take_songs(log.songs);
    app.history.load = HistoryLoad::Ready;
    app.stats.period = Period::Year(2026);
    (app.stats.opened, app.stats.stepped) = (true, true);
    let mut stats = sample::stats();
    change(&mut stats);
    let stamp = StatsStamp {
        period: app.stats.period,
        log_revision: app.history.log_revision(),
        today: sample::TODAY,
    };
    app.stats.run = Some(stamp);
    let _ = app.update(Message::StatsWorkedOut(stamp, Some(Arc::new(stats))));
    app
}

pub(super) fn page() -> Nokkvi {
    page_of(|_| {})
}

/// More songs than a list first shows.
pub(super) fn many_songs(stats: &mut Stats) {
    let first = stats.songs[0].clone();
    stats.songs = (0..25)
        .map(|place| Ranked {
            id: Some(format!("many {place}")),
            plays: 100 - place,
            ..first.clone()
        })
        .collect();
}

pub(super) fn at_cursor(app: &Nokkvi) -> Option<StatsRow> {
    let row = (app.stats_page.common).get_center_item_index(app.stats.rows.len())?;
    app.stats.rows.get(row).copied()
}

pub(super) fn go_to(app: &mut Nokkvi, row: StatsRow) {
    let row = app.stats.rows.iter().position(|it| *it == row).unwrap();
    let there = SlotListPageMessage::SetOffset(row, Default::default());
    let _ = app.update(Message::Stats(StatsMessage::SlotList(there)));
}

pub(super) fn press(app: &mut Nokkvi, message: StatsMessage) -> Vec<Message> {
    ready(app.update(Message::Stats(message)))
}

/// Enter, and every message it leads to handed on.
pub(super) fn enter(app: &mut Nokkvi) {
    let go = SlotListPageMessage::ActivateCenter(false);
    hand_on(app, StatsMessage::SlotList(go));
}

fn hand_on(app: &mut Nokkvi, message: StatsMessage) {
    let mut next = press(app, message);
    while !next.is_empty() {
        let message = next.remove(0);
        if matches!(message, Message::Navigation(_) | Message::History(_)) {
            next.extend(ready(app.update(message)));
        }
    }
}

pub(super) fn sideways(app: &mut Nokkvi, forward: bool) {
    let _ = app.handle_seek_step(forward);
}

#[test]
fn the_page_is_its_numbers_then_its_chart_then_its_lists() {
    let app = page();
    let songs = app.stats.top().len();
    assert!((1..=10).contains(&songs));
    let mut wanted = vec![
        StatsRow::Period,
        StatsRow::Tiles,
        StatsRow::Chart,
        StatsRow::MostPlayed,
    ];
    wanted.extend((0..songs).map(StatsRow::Top));
    wanted.extend([StatsRow::Hours, StatsRow::NewArtists]);
    let new = app.stats.stats().unwrap().new_artists.len();
    assert!((1..=5).contains(&new));
    wanted.extend((0..new).map(StatsRow::NewArtist));
    assert_eq!(app.stats.rows[..], wanted[..]);
}

#[test]
fn a_period_without_plays_says_so_and_keeps_its_bar() {
    let app = page_of(|stats| stats.totals.plays = 0);
    let rows = &app.stats.rows[..];
    assert!(matches!(rows, [StatsRow::Period]), "{rows:?}");
}

/// Songs of the log are still to come: no list is made of half of them.
#[test]
fn the_lists_wait_for_the_songs() {
    let mut app = page();
    app.history.load = HistoryLoad::Loading;
    app.stats.run_waits = true;
    let (stamp, stats) = app.stats.shown.clone().unwrap();
    app.stats.run = Some(stamp);
    let _ = app.update(Message::StatsWorkedOut(stamp, Some(stats)));
    assert!(app.stats.waits_for_songs);
    // Days and hours are known.
    use StatsRow::{Chart, Hours, MostPlayed, Period, Tiles};
    assert_eq!(
        app.stats.rows[..],
        [Period, Tiles, Chart, MostPlayed, Hours]
    );
    assert_eq!(
        app.stats.note_under(MostPlayed).as_deref(),
        Some("Loading...")
    );
}

#[test]
fn a_long_list_shows_ten_and_then_all() {
    let mut app = page_of(many_songs);
    let tops = |app: &Nokkvi| {
        let top = |row: &&StatsRow| matches!(row, StatsRow::Top(_));
        app.stats.rows.iter().filter(top).count()
    };
    assert_eq!(tops(&app), 10);
    go_to(&mut app, StatsRow::ShowMore);
    enter(&mut app);
    assert_eq!(tops(&app), 25);
    // On the first of those that came.
    assert_eq!(at_cursor(&app), Some(StatsRow::Top(10)));
    go_to(&mut app, StatsRow::ShowMore);
    enter(&mut app);
    assert_eq!(tops(&app), 10);
    assert_eq!(at_cursor(&app), Some(StatsRow::ShowMore));
}

#[test]
fn left_and_right_go_through_what_a_stop_holds() {
    let mut app = page();
    let newest = app.stats.bar_picked().expect("a bar with plays");
    go_to(&mut app, StatsRow::Chart);
    sideways(&mut app, false);
    assert_eq!(app.stats.bar_picked(), Some(newest - 1));
    sideways(&mut app, true);
    assert_eq!(app.stats.bar_picked(), Some(newest));

    go_to(&mut app, StatsRow::Tiles);
    sideways(&mut app, true);
    assert_eq!(app.stats.tile, Tile::Hours);

    go_to(&mut app, StatsRow::MostPlayed);
    sideways(&mut app, true);
    assert_eq!(app.stats.tab, TopTab::Artists);
    assert_eq!(at_cursor(&app), Some(StatsRow::MostPlayed));

    // The kinds and the arrows wait for Enter.
    go_to(&mut app, StatsRow::Period);
    sideways(&mut app, true);
    let all = PeriodPick::Kind(PeriodKind::AllTime);
    assert_eq!(app.stats.period_picked(), Some(all));
    assert_eq!(app.stats.period, Period::Year(2026));
    enter(&mut app);
    assert_eq!(app.stats.period, Period::AllTime);
}

/// On a row of a list the arrows seek, as in every list.
#[test]
fn a_song_leaves_left_and_right_to_the_player() {
    let mut app = page();
    let owner = |app: &Nokkvi| app.horizontal_arrow_owner();
    go_to(&mut app, StatsRow::Top(1));
    assert_eq!(owner(&app), HorizontalArrowOwner::View);
    go_to(&mut app, StatsRow::Chart);
    assert_eq!(owner(&app), HorizontalArrowOwner::StatsStop);
    app.current_view = View::Songs;
    assert_eq!(owner(&app), HorizontalArrowOwner::View);
}

/// The first click on a bar picks it, the second opens its days, and Escape
/// comes back to it.
#[test]
fn a_bar_opens_the_history_and_escape_comes_back() {
    let mut app = page();
    let bar = app.stats.bar_picked().unwrap() - 1;
    hand_on(&mut app, StatsMessage::PressBar(bar));
    assert_eq!(app.current_view, View::Stats);
    assert_eq!(at_cursor(&app), Some(StatsRow::Chart));
    let (from, to) = {
        let bar = &app.stats.stats().unwrap().bars[bar];
        (bar.from, bar.to)
    };
    let day = app.stats.newest_day(from, to).expect("a day with plays");
    let sent = press(&mut app, StatsMessage::PressBar(bar));
    let jump = format!("JumpToDay({day:?})");
    assert!(format!("{sent:?}").contains(&jump), "{sent:?}");
    assert_eq!(app.current_view, View::History);

    let _ = app.handle_back(false);
    assert_eq!(app.current_view, View::Stats);
    assert_eq!(at_cursor(&app), Some(StatsRow::Chart));
    assert_eq!(app.stats.bar_picked(), Some(bar));
}

#[test]
fn a_song_opens_its_plays_and_escape_comes_back() {
    let mut app = page();
    go_to(&mut app, StatsRow::Top(1));
    let id = app.stats.top()[1].id.clone();
    enter(&mut app);
    assert_eq!(app.current_view, View::History);
    let shown = app
        .history
        .one_song()
        .and_then(|of| of.whose.song().map(str::to_owned));
    assert_eq!(shown, id);

    let _ = app.handle_back(false);
    assert_eq!(app.current_view, View::Stats);
    assert_eq!(at_cursor(&app), Some(StatsRow::Top(1)));
    assert!(app.history.one_song().is_none(), "the whole history again");
}

#[test]
fn an_album_an_artist_and_a_genre_open_in_their_own_view() {
    for (tab, view) in [
        (TopTab::Artists, View::Artists),
        (TopTab::Albums, View::Albums),
        (TopTab::Genres, View::Genres),
    ] {
        let mut app = page();
        // Else one who isn't loaded is asked about first.
        app.settings.show_album_artists_only = false;
        let _ = press(&mut app, StatsMessage::PickTab(tab));
        go_to(&mut app, StatsRow::Top(1));
        let entry = app.stats.top()[1].clone();
        let sent = press(
            &mut app,
            StatsMessage::SlotList(SlotListPageMessage::ActivateCenter(false)),
        );
        let [Message::Navigation(NavigationMessage::Expand(expand))] = &sent[..] else {
            panic!("{sent:?}");
        };
        let named = match expand {
            PendingExpand::Artist { artist_id, .. } => artist_id == entry.id.as_ref().unwrap(),
            PendingExpand::Album { album_id, .. } => album_id == entry.id.as_ref().unwrap(),
            PendingExpand::Genre { genre_name, .. } => *genre_name == entry.name,
            PendingExpand::Song { .. } => false,
        };
        assert!(named, "{expand:?}");
        let _ = app.update(sent.into_iter().next().unwrap());
        assert_eq!(app.current_view, view);
        let _ = app.handle_back(false);
        assert_eq!(app.current_view, View::Stats, "back from {view:?}");
        assert_eq!(at_cursor(&app), Some(StatsRow::Top(1)));
    }
}

/// The way back is of the view Stats opened, not of one the user went to.
#[test]
fn a_switch_of_the_users_own_forgets_the_way_back() {
    let mut app = page();
    go_to(&mut app, StatsRow::Top(0));
    enter(&mut app);
    assert!(app.stats_return.is_some());
    let _ = app.handle_switch_view(View::Albums);
    let _ = app.handle_switch_view(View::History);
    assert!(app.stats_return.is_none());
    let _ = app.handle_back(false);
    assert_eq!(app.current_view, View::History);

    // One that comes between the click and what it opens.
    let mut app = page();
    let _ = press(&mut app, StatsMessage::PickTab(TopTab::Albums));
    go_to(&mut app, StatsRow::Top(0));
    let go = SlotListPageMessage::ActivateCenter(false);
    let _ = press(&mut app, StatsMessage::SlotList(go));
    let _ = app.handle_switch_view(View::Radios);
    let _ = app.handle_switch_view(View::Albums);
    assert!(app.stats_return.is_none());
}

/// Numbers that come again while the user is away leave the ring on its song,
/// wherever that is now.
#[test]
fn the_ring_stays_on_its_song() {
    let mut app = page_of(many_songs);
    go_to(&mut app, StatsRow::Top(3));
    let id = app.stats.top()[3].id.clone();
    let (stamp, stats) = app.stats.shown.clone().unwrap();
    let mut stats = (*stats).clone();
    stats.songs.swap(3, 5);
    app.stats.run = Some(stamp);
    let _ = app.update(Message::StatsWorkedOut(stamp, Some(Arc::new(stats))));
    assert_eq!(at_cursor(&app), Some(StatsRow::Top(5)));
    assert_eq!(app.stats.top()[5].id, id);
}

#[test]
fn a_tile_leads_to_its_list() {
    let mut app = page();
    hand_on(&mut app, StatsMessage::PressTile(Tile::Albums));
    assert_eq!(app.stats.tab, TopTab::Songs, "the first click picks");
    hand_on(&mut app, StatsMessage::PressTile(Tile::Albums));
    assert_eq!(app.stats.tab, TopTab::Albums);
    assert_eq!(at_cursor(&app), Some(StatsRow::MostPlayed));
}

#[test]
fn the_kind_of_period_is_kept_and_a_step_back_is_not() {
    let mut session = with_log();
    let today = history_day(20);
    let session_run = |session: &mut Session, pick| {
        session.run(|app| app.press_period(pick, today));
    };
    session_run(&mut session, PeriodPick::Kind(PeriodKind::Week));
    session.until("the setting is saved", |session| {
        session.saved().stats_period == PeriodKind::Week
    });
    let opened = Period::opening(PeriodKind::Week, today, Some(history_day(9)));
    assert_eq!(session.app.stats.period, opened);

    session.app.stats.period = Period::Year(2026);
    session.app.settings.stats_period = PeriodKind::Year;
    session_run(&mut session, PeriodPick::Earlier);
    assert_eq!(session.app.stats.period, Period::Year(2025));
    assert_eq!(session.app.settings.stats_period, PeriodKind::Year);
    // Away and back: the user's own pick stays.
    session.app.stats_off_screen();
    due(&mut session);
    assert_eq!(session.app.stats.period, Period::Year(2025));
    // Without one it opens on the period that holds the newest play.
    session.app.stats.stepped = false;
    session.app.stats.period = Period::Year(2020);
    session.app.stats_off_screen();
    due(&mut session);
    assert_eq!(session.app.stats.period, Period::Year(2025));
}

#[test]
fn the_cover_pane_speaks_of_the_row_at_the_cursor() {
    let mut app = page();
    let says = |app: &Nokkvi| app.stats.panel().expect("words").words.clone();
    assert_eq!(says(&app).title, "2026");
    go_to(&mut app, StatsRow::Chart);
    let month = app.stats.bar_picked().unwrap();
    let bar = app.stats.stats().unwrap().bars[month].clone();
    let words = says(&app);
    assert_eq!(words.title, "December 2026");
    assert!(words.subtitle.starts_with(&format!("{} play", bar.plays)));
    // Worked out from the songs' lengths, and it says so.
    assert!(words.subtitle.ends_with(" estimated hours"), "{words:?}");
    let album = bar.top_album.expect("an album");
    assert_eq!(words.facts[0], format!("Most played album: {}", album.name));
    assert_eq!(
        words.before.as_deref(),
        Some("Enter shows the month in History")
    );
    go_to(&mut app, StatsRow::Top(0));
    let (song, words) = (app.stats.top()[0].clone(), says(&app));
    assert_eq!((words.title, words.subtitle), (song.name, song.by));
    assert!(words.facts.iter().any(|fact| fact.contains("in 2026")));
}

/// What a click on the page's own rows sends.
#[tokio::test]
async fn the_pages_buttons_send_what_they_say() {
    let renderer = crate::test_helpers::software_renderer().await;
    let mut app = page();
    let _ = app.update(Message::NoOp);
    for (says, sends) in [
        ("Month", "PressPeriod(Kind(Month))"),
        ("All Time", "PressPeriod(Kind(AllTime))"),
        ("Artists", "PickTab(Artists)"),
        ("Genres", "PickTab(Genres)"),
        ("estimated hours", "PressTile(Hours)"),
    ] {
        let data = app.build_stats_view_data(false, ArtworkBleed::NONE);
        let view = app.stats_page.view(&data, None);
        let sent = Hand::new(&renderer, view, (1400.0, 900.0)).click_on(says);
        assert!(format!("{sent:?}").contains(sends), "{says}: {sent:?}");
    }
}

// ---- What a review found ----

fn menu_on(app: &mut Nokkvi, row: StatsRow) {
    let item_index = app.stats.rows.iter().position(|each| *each == row).unwrap();
    app.open_menu = Some(OpenMenu::Context {
        id: ContextMenuId::LibraryRow {
            view: View::Stats,
            item_index,
        },
        position: iced::Point::ORIGIN,
    });
}

fn menus_row(app: &Nokkvi) -> Option<StatsRow> {
    match app.open_menu {
        Some(OpenMenu::Context {
            id: ContextMenuId::LibraryRow { item_index, .. },
            ..
        }) => app.stats.rows.get(item_index).copied(),
        _ => None,
    }
}

/// An open row menu acts on the entry it was opened on, wherever that is by
/// now, and goes with it.
#[test]
fn an_open_menu_stays_with_its_entry() {
    let mut app = page_of(many_songs);
    let id = app.stats.top()[3].id.clone();
    menu_on(&mut app, StatsRow::Top(3));
    let work_out = |app: &mut Nokkvi, change: &dyn Fn(&mut Stats)| {
        let (stamp, stats) = app.stats.shown.clone().unwrap();
        let mut stats = (*stats).clone();
        change(&mut stats);
        app.stats.run = Some(stamp);
        let _ = app.update(Message::StatsWorkedOut(stamp, Some(Arc::new(stats))));
    };
    work_out(&mut app, &|stats| stats.songs.swap(3, 4));
    assert_eq!(menus_row(&app), Some(StatsRow::Top(4)));
    assert_eq!(app.stats.top()[4].id, id);
    work_out(&mut app, &|stats| {
        stats.songs.remove(4);
    });
    assert!(app.open_menu.is_none(), "over another song");
}

/// Bare ground of a row that holds several things puts the ring there and
/// presses none of them, the ring there already or not.
#[tokio::test]
async fn bare_ground_presses_nothing() {
    let renderer = crate::test_helpers::software_renderer().await;
    let mut app = page();
    let _ = app.update(Message::NoOp);
    // The period bar has no words of its own: between its chips and the arrows.
    go_to(&mut app, StatsRow::Period);
    let data = app.build_stats_view_data(false, ArtworkBleed::NONE);
    let view = app.stats_page.view(&data, None);
    let sent = Hand::new(&renderer, view, (1400.0, 2000.0)).across(Some("All Time"));
    assert!(format!("{sent:?}").contains("SetOffset"), "{sent:?}");
    for (row, says) in [
        (StatsRow::Chart, "Plays by Month"),
        (StatsRow::MostPlayed, "Most Played"),
        (StatsRow::Hours, "When You Listen"),
    ] {
        go_to(&mut app, row);
        let data = app.build_stats_view_data(false, ArtworkBleed::NONE);
        let view = app.stats_page.view(&data, None);
        let sent = Hand::new(&renderer, view, (1400.0, 2000.0)).click_on(says);
        assert!(
            format!("{sent:?}").contains("SetOffset"),
            "{says}: {sent:?}"
        );
    }
}

/// Songs that couldn't be read are not on their way.
#[test]
fn a_failed_read_of_the_songs_ends_the_wait() {
    let mut app = page();
    app.stats.run_waits = true;
    let (stamp, stats) = app.stats.shown.clone().unwrap();
    app.stats.run = Some(stamp);
    app.history.load = HistoryLoad::Loading;
    let _ = app.update(Message::StatsWorkedOut(stamp, Some(stats)));
    assert!(app.stats.waits_for_songs);
    app.history.load = HistoryLoad::Failed;
    let _ = app.settle_stats(TODAY);
    assert!(!app.stats.waits_for_songs);
    assert!(app.stats.rows.contains(&StatsRow::Top(0)));
}

/// The log at hand as the page opens can be an old one: until the reading has
/// ended the period goes with what comes in.
#[test]
fn the_page_opens_on_what_the_first_read_brings() {
    let monday = Day::new(2025, 12, 15);
    let opens = |acts: bool, news: bool| {
        let mut session = with_log();
        session.app.settings.stats_period = PeriodKind::Week;
        (session.app.stats.opened, session.app.stats.stepped) = (false, false);
        session.app.history.load = HistoryLoad::Ready;
        session.app.history.news_running = news;
        session.run(|app| app.settle_stats(monday).unwrap_or_else(iced::Task::none));
        assert_eq!(
            session.app.stats.period,
            Period::holding(PeriodKind::Week, history_day(9))
        );
        if acts {
            let _ = session
                .app
                .handle_stats(StatsMessage::PickTab(TopTab::Albums));
        }
        session.app.history.news_running = false;
        let mut plays = (*history_of(&[("s0", 9)]).server_plays()).to_vec();
        plays.extend(history_of(&[("s0", 15)]).server_plays().to_vec());
        plays.sort_by_key(|play| std::cmp::Reverse(play.at));
        session.app.history.take_log(Arc::new(plays));
        session.run(|app| app.settle_stats(monday).unwrap_or_else(iced::Task::none));
        session.app.stats.period == Period::holding(PeriodKind::Week, monday)
    };
    assert!(opens(false, true), "the news was still to come");
    assert!(!opens(false, false), "a play heard while the page is read");
    assert!(!opens(true, true), "somebody is at work in it");
}

/// The lists of a period stay while a few of its songs are read, whatever
/// reads them.
#[test]
fn a_refresh_leaves_the_lists_on_show() {
    let mut session = with_log();
    let lists = |session: &mut Session| {
        for message in due(session) {
            if let Message::StatsWorkedOut(stamp, stats) = message {
                let _ = session.app.handle_stats_worked_out(stamp, stats);
            }
        }
        !session.app.stats.waits_for_songs
    };
    assert!(lists(&mut session));
    session.app.history.load = HistoryLoad::Loading;
    let more = history_of(&[("new", 9), ("s0", 9), ("s1", 9), ("s0", 8)]);
    session
        .app
        .history
        .take_log(Arc::new(more.server_plays().to_vec()));
    assert!(lists(&mut session), "one new song missing");
    session.app.stats.show_period(Period::AllTime);
    assert!(!lists(&mut session), "a period with no lists yet");
}

/// A menu's Show Plays leads back like Enter does.
#[test]
fn escape_comes_back_from_a_menus_show_plays() {
    let mut app = page();
    let row = app
        .stats
        .rows
        .iter()
        .position(|row| *row == StatsRow::Top(2));
    let pick = StatsMessage::ContextMenuAction(row.unwrap(), LibraryContextEntry::ShowPlays);
    let _ = app.update(Message::Stats(pick));
    assert_eq!(app.current_view, View::History);
    let _ = app.handle_back(false);
    assert_eq!(app.current_view, View::Stats);
    assert_eq!(at_cursor(&app), Some(StatsRow::Top(2)));
    // One that opens nothing leaves no way back behind.
    let pick = StatsMessage::ContextMenuAction(row.unwrap(), LibraryContextEntry::GetInfo);
    let _ = app.update(Message::Stats(pick));
    assert!(app.stats.leaving.is_none());
}

/// An arrow that led to the last period leaves the ring on the other one.
#[test]
fn at_the_first_period_the_ring_goes_to_the_other_arrow() {
    let mut app = page();
    let today = TODAY;
    app.stats.period = Period::Month(Month::of(today));
    go_to(&mut app, StatsRow::Period);
    let reach = app.history.log_reach().expect("plays");
    while app.stats.period.earlier(reach.0).is_some() {
        let _ = app.press_period(PeriodPick::Earlier, today);
    }
    assert_eq!(app.stats.period_picked(), Some(PeriodPick::Later));
    while app.stats.period.later(today).is_some() {
        let _ = app.press_period(PeriodPick::Later, today);
    }
    assert_eq!(app.stats.period_picked(), Some(PeriodPick::Earlier));
}

/// Beside the History with ListenBrainz's plays on show the numbers go on with
/// the server's log, and the History's rows are left alone.
#[test]
fn beside_listenbrainzs_plays_the_servers_log_goes_on() {
    let first = vec![(1, "s0", history_time(8))];
    let then = vec![(2, "s1", history_time(9)), (1, "s0", history_time(8))];
    let songs = || {
        vec![
            song("s0", 1, history_time(8)),
            song("s1", 1, history_time(9)),
        ]
    };
    let (mut session, step) = server(vec![(first, songs()), (then, songs())]);
    let layout = nokkvi_data::types::pane_layout::PaneLayout::parse("row(50, stats, history)");
    session.app.layout.set_layout(&layout.expect("a layout"));
    session.app.window.width = 1600.0;
    session.app.window.height = 900.0;
    session.app.current_view = View::Stats;
    settle(&mut session, Message::LoadHistory);
    assert_eq!(session.app.history.server_load(), HistoryLoad::Ready);
    session
        .app
        .history
        .show_source(HistorySource::ListenBrainz, 0);
    session.app.history.listens_token = Some(1);
    session.app.settings.history_source = HistorySource::ListenBrainz;
    session.app.history.load = HistoryLoad::Ready;
    assert_eq!(session.app.history.server_plays().len(), 1);

    step.store(1, SeqCst);
    session.app.history.server_may_have_news();
    settle(&mut session, Message::NoOp);
    assert_eq!(session.app.history.source(), HistorySource::ListenBrainz);
    assert_eq!(session.app.history.server_plays().len(), 2);
    assert!(session.app.history.server_song("s1").is_some());
    assert!(!session.app.history.server_reads());

    // A Refresh of the numbers reads their log.
    session
        .run(|app| app.handle_stats(StatsMessage::SlotList(SlotListPageMessage::RefreshViewData)));
    assert_eq!(session.app.history.source(), HistorySource::Server);
}

// ---- What a tester found ----

/// While a span runs, the one before is counted up to the same day, and the
/// words say so, the short ones of a narrow tile too.
#[test]
fn a_running_span_says_what_it_is_compared_with() {
    let totals = nokkvi_data::types::stats::Totals {
        plays: 98,
        before: Some(330),
        ..Default::default()
    };
    let says = |period, is_running| Tile::Plays.says(&totals, period, is_running);
    let days = Period::Days {
        from: Day::new(2026, 3, 2),
        to: Day::new(2026, 3, 15),
    };
    assert_eq!(
        says(days, true),
        [
            "plays, 330 by then in the 14 days before",
            "plays, 330 by then",
            "plays"
        ]
    );
    assert_eq!(says(days, false), ["plays, 330 before", "plays"]);
    let week = Period::holding(PeriodKind::Week, Day::new(2026, 3, 2));
    assert_eq!(
        says(week, true),
        ["plays, 330 by now last week", "plays, 330 by then", "plays"]
    );
    assert_eq!(
        says(week, false),
        ["plays, 330 the week before", "plays, 330 before", "plays"]
    );
}

#[test]
fn few_minutes_are_said_in_minutes() {
    let says = |seconds: u64| {
        let app = page_of(|stats| stats.totals.seconds = seconds);
        let totals = &app.stats.stats().unwrap().totals;
        let words = app.stats.panel().expect("words").words.subtitle.clone();
        let tile = Tile::Hours.says(totals, app.stats.period, true);
        (Tile::Hours.figure(totals), tile[0].clone(), words)
    };
    for (seconds, figure, unit) in [
        (20, "~1", "estimated minute"),
        (79, "~1", "estimated minute"),
        (200, "~3", "estimated minutes"),
        (3_599, "~60", "estimated minutes"),
        (3_600, "~1.0", "estimated hours"),
        (40_000, "~11", "estimated hours"),
    ] {
        let (number, tile, words) = says(seconds);
        assert_eq!((&number[..], &tile[..]), (figure, unit), "{seconds}");
        assert!(words.ends_with(&format!(", {figure} {unit}")), "{words}");
    }
}

/// The names of a kind stand in one place, so the arrows do too, and in a
/// narrow page they are still there.
#[tokio::test]
async fn both_arrows_stay_in_their_place() {
    let renderer = crate::test_helpers::software_renderer().await;
    let sent_at = |app: &Nokkvi, width: f32| {
        let data = app.build_stats_view_data(false, ArtworkBleed::NONE);
        let view = app.stats_page.view(&data, None);
        let mut hand = Hand::new(&renderer, view, (width, 900.0));
        format!("{:?}", hand.across(Some("Month")))
    };
    let mut app = page();
    let weeks = [Day::new(2026, 12, 20), Day::new(2026, 11, 29)];
    let long = Period::holding(PeriodKind::Week, Day::new(2025, 12, 30));
    let periods = (weeks
        .map(|day| Period::holding(PeriodKind::Week, day))
        .into_iter())
    .chain([long, Period::Month(Month::new(2026, 9))]);
    for period in periods {
        app.stats.period = period;
        for width in [420.0, 480.0, 564.0, 1400.0] {
            let sent = sent_at(&app, width);
            for arrow in ["Earlier", "Later"] {
                assert!(
                    sent.contains(arrow),
                    "{arrow} at {width}: {period:?} {sent}"
                );
            }
        }
    }
    let sizes = StatsSizes::of(&crate::widgets::list_view::list_metrics(
        app.list_scale(),
        app.settings.list_row_height,
        app.settings.list_spacing,
    ));
    let places = weeks.map(|day| {
        app.stats.period = Period::holding(PeriodKind::Week, day);
        PeriodBar::new(&app.stats, &sizes, None, 1400.0).name_width
    });
    assert_eq!(places[0], places[1]);

    // The narrower, the shorter, and cut only after that.
    app.stats.period = Period::holding(PeriodKind::Week, Day::new(2026, 12, 30));
    let mut names: Vec<String> = (300..1000)
        .rev()
        .map(|width| PeriodBar::new(&app.stats, &sizes, None, width as f32).name)
        .collect();
    names.dedup();
    assert_eq!(
        names,
        ["Dec 27 to Jan 2, 2027", "Dec 27 to Jan 2", "Dec 27-Jan 2"]
    );
}

#[tokio::test]
async fn all_time_says_since_when() {
    let renderer = crate::test_helpers::software_renderer().await;
    let mut app = page();
    app.stats.period = Period::AllTime;
    let _ = app.update(Message::NoOp);
    let first = app.history.log_reach().expect("plays").0;
    let says = format!("Since {}", nokkvi_data::types::stats::long_date(first));
    let data = app.build_stats_view_data(false, ArtworkBleed::NONE);
    let view = app.stats_page.view(&data, None);
    let _ = Hand::new(&renderer, view, (1400.0, 900.0)).click_on(&says);
}

/// An artist without albums of their own is in no list of album artists: their
/// plays open instead, and Escape comes back.
#[test]
fn a_guest_artist_opens_as_their_plays() {
    for has_albums in [true, false] {
        let mut session = Session::answering(move |request| {
            (request.path.starts_with("/api/artist/")).then(|| {
                let own = serde_json::json!({"artist": {"albumCount": 1, "songCount": 2},
                    "albumartist": {"albumCount": u32::from(has_albums)}});
                serde_json::json!({"id": "x", "name": "X", "stats": own}).to_string()
            })
        });
        let made = page();
        let shell = session.app.app_service.take();
        session.app = made;
        session.app.app_service = shell;
        session.app.settings.show_album_artists_only = true;
        let _ = press(&mut session.app, StatsMessage::PickTab(TopTab::Artists));
        go_to(&mut session.app, StatsRow::Top(1));
        let artist = session.app.stats.top()[1].clone();
        let toasts = session.app.toast.toasts.len();
        let go = SlotListPageMessage::ActivateCenter(false);
        let sent = session.send(Message::Stats(StatsMessage::SlotList(go)));
        let found = (sent.into_iter())
            .find(|message| matches!(message, Message::Stats(StatsMessage::OpenArtist(_))));
        let sent = ready(session.app.update(found.expect("the server's answer")));
        if has_albums {
            assert!(
                matches!(
                    &sent[..],
                    [Message::Navigation(NavigationMessage::Expand(_))]
                ),
                "{sent:?}"
            );
            continue;
        }
        let app = &mut session.app;
        assert_eq!(app.current_view, View::History);
        let theirs = |play: &&nokkvi_data::types::history::Play| {
            let song = play
                .track
                .song_id()
                .and_then(|id| app.history.server_song(id));
            song.is_some_and(|song| {
                song.artists
                    .iter()
                    .any(|it| Some(&it.id) == artist.id.as_ref())
            })
        };
        let all = app.history.server_plays().iter().filter(theirs).count();
        let shown = app.history.rows.iter().filter(|row| row.play().is_some());
        assert_eq!(shown.count(), all);
        assert!(all >= artist.plays as usize && all < app.history.server_plays().len());
        assert_eq!(app.history.one_song().expect("theirs").title, artist.name);
        assert_eq!(app.toast.toasts.len(), toasts);
        let _ = app.handle_back(false);
        assert_eq!(app.current_view, View::Stats);
        assert_eq!(at_cursor(app), Some(StatsRow::Top(1)));
        assert!(app.history.one_song().is_none());
    }
}

// ---- What a bar stands for ----

/// `period` on `today` over a log with a play on each of `days`, the ring on
/// bar `bar` of its chart.
fn on_bar(days: &[Day], period: Period, today: Day, bar: usize) -> Nokkvi {
    let song = sample::song("tea", "Green Tea", "Trio", "Kettle", 200);
    let plays = days
        .iter()
        .map(|day| (sample::at(*day, 9, 0), "tea".to_owned()));
    let log = sample::log_of(plays, vec![song]);
    let mut app = page_of(|stats| *stats = work_out(&log, period, today));
    app.stats.period = period;
    if let Some((stamp, _)) = &mut app.stats.shown {
        stamp.period = period;
    }
    go_to(&mut app, StatsRow::Chart);
    app.stats.bar = Some(bar);
    let _ = app.settle_stats(today);
    app
}

/// What the chart says of its bar `bar`: heading, name, both labels, and the
/// cover pane's title and word about Enter.
fn said(app: &Nokkvi, bar: usize) -> [String; 6] {
    let stats = app.stats.stats().expect("numbers");
    let (period, one) = (app.stats.period, &stats.bars[bar]);
    let (label, short) = bar_labels(one, stats.span, period);
    let words = &app.stats.panel().expect("a panel").words;
    [
        chart_title(stats.span).to_owned(),
        bar_name(one, stats.span, period),
        label,
        short,
        words.title.clone(),
        words.before.clone().unwrap_or_default(),
    ]
}

/// The first and the last bar are cut to the days there are: one that covers a
/// day or a month is what the others are all the same.
#[tokio::test]
async fn a_bar_cut_short_is_called_what_the_others_are() {
    const MONTH: &str = "Enter shows the month in History";
    const YEAR: &str = "Enter shows the year in History";
    let new_year = Day::new(2027, 1, 1);

    // On the 1st the newest month has a single day.
    let log = [Day::new(2026, 11, 20), new_year];
    let app = on_bar(&log, Period::AllTime, new_year, 2);
    let name = "January 2027";
    let january = ["Plays by Month", name, "Jan 27", "J", name, MONTH];
    assert_eq!(said(&app, 2), january);
    // The page's own words are those.
    let renderer = crate::test_helpers::software_renderer().await;
    let data = app.build_stats_view_data(false, ArtworkBleed::NONE);
    let view = app.stats_page.view(&data, None);
    let mut hand = Hand::new(&renderer, view, (1400.0, 2000.0));
    let _ = hand.click_on("Plays by Month");
    let _ = hand.click_on("January 2027: 1 play");

    // So has the whole log on its first day.
    let app = on_bar(&[new_year], Period::AllTime, new_year, 0);
    assert_eq!(said(&app, 0), january);

    // By years, from a December to a January.
    let log = [Day::new(2023, 12, 5), Day::new(2025, 6, 1), new_year];
    for (bar, year, short) in [(0, "2023", "23"), (4, "2027", "27")] {
        let app = on_bar(&log, Period::AllTime, new_year, bar);
        let says = ["Plays by Year", year, year, short, year, YEAR];
        assert_eq!(said(&app, bar), says);
    }

    // Days of one's own from a 31st on, by month.
    let from = Day::new(2026, 1, 31);
    let to = Day::new(2026, 6, 1);
    for (bar, day, name, label) in [
        (0, from, "January 2026", "Jan 26"),
        (5, to, "June 2026", "Jun 26"),
    ] {
        let app = on_bar(&[from, to], Period::Days { from, to }, new_year, bar);
        let one = &app.stats.stats().expect("numbers").bars[bar];
        assert_eq!((one.from, one.to), (day, day), "precondition");
        let says = ["Plays by Month", name, label, "J", name, MONTH];
        assert_eq!(said(&app, bar), says);
    }

    // And by day a day is a day.
    let to = Day::new(2026, 2, 2);
    let app = on_bar(&[from, to], Period::Days { from, to }, new_year, 0);
    let says = said(&app, 0);
    assert_eq!(says[..3], ["Plays by Day", "January 31, 2026", "31"]);
    assert_eq!(says[5], "Enter shows the day in History");
}
