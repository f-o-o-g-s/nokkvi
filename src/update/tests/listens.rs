//! ListenBrainz's plays in the History view: which log is on show, the pages
//! that come in at its ends, and what a play without a library song does.

use std::{collections::HashMap, time::Duration};

use nokkvi_data::{
    backend::listens::{ListensRead, MonthCount},
    services::listenbrainz_history::{ListensError, ListensPage},
    types::{
        day_picker::{DayPicker, DayPickerMessage, Month, MonthPlays, MonthState},
        history::{Day, HistorySource, ListenText, Play, PlayId, PlayTrack},
        history_rows::HistoryRow,
        library_lists::LibraryList,
    },
    utils::noun::Noun,
};

use crate::{
    Nokkvi, View,
    app_message::{HistoryLoaderMessage, Message, OpenMenu},
    state::{HistoryLoad, ListensAim},
    test_helpers::{history_day, history_of, history_time, home_app},
    test_session::{Session, ready},
    views::{HistoryAction, HistoryMessage, history::listens_trouble},
    widgets::{
        SlotListPageMessage,
        context_menu::LibraryContextEntry,
        month_menu::DayMenu,
        view_header::{Counted, ToolbarRoom},
    },
};

/// The server's log has s0; ListenBrainz's plays are in words alone. A token is
/// set and ListenBrainz picked, with no answer yet.
fn picked() -> Nokkvi {
    let mut app = home_app();
    app.current_view = View::History;
    app.window.width = 1000.0;
    app.window.height = 800.0;
    app.history = history_of(&[("s0", 9)]);
    app.history.listens_token = Some(1);
    app.resync_slot_counts();
    let _ = app.update(pick(HistorySource::ListenBrainz));
    app
}

fn pick(source: HistorySource) -> Message {
    Message::History(HistoryMessage::PickSource(source))
}

fn slot(message: SlotListPageMessage) -> Message {
    Message::History(HistoryMessage::SlotList(message))
}

fn listen(title: &str, at: i64) -> Play {
    Play {
        id: PlayId::Listen {
            at,
            msid: title.to_owned(),
        },
        at,
        track: PlayTrack::Unmatched(ListenText {
            title: title.to_owned(),
            artist: "Singer".to_owned(),
            ..ListenText::default()
        }),
    }
}

/// `count` listens of `day`, a minute apart, the newest first.
fn listens(day: i64, count: i64) -> Vec<Play> {
    let play = |n| listen(&format!("{day}.{n}"), history_time(day) - n * 60);
    (0..count).map(play).collect()
}

/// The answer to the read for `aim`, of listens that run from the 1st to the
/// 28th.
fn page(app: &Nokkvi, aim: ListensAim, plays: Vec<Play>, reached_end: bool) -> Message {
    let read = ListensRead {
        page: ListensPage {
            plays,
            reached_end,
            whole: Some((history_time(1), history_time(28))),
        },
        songs: HashMap::new(),
        session_ended: false,
    };
    answer(app, aim, Ok(read))
}

fn answer(app: &Nokkvi, aim: ListensAim, result: Result<ListensRead, ListensError>) -> Message {
    Message::HistoryLoader(HistoryLoaderMessage::Listens {
        generation: app.history.generation.current(),
        aim,
        result,
    })
}

/// ListenBrainz on show with 100 of the newest listens, more to come.
fn showing() -> Nokkvi {
    let mut app = picked();
    let first = page(&app, ListensAim::Newest, listens(28, 100), false);
    let _ = app.update(first);
    app
}

fn title(app: &Nokkvi, row: usize) -> Option<String> {
    Some(app.history.words_at(row)?.title.clone())
}

fn first_row(app: &Nokkvi) -> Option<usize> {
    let slots = &app.history_page.common.slot_list;
    match slots.list() {
        Some(list) => Some(list.viewport().visible_items().start),
        None => slots.slot_to_item_index(0, app.history.rows.len()),
    }
}

fn aim(app: &mut Nokkvi, row: usize) {
    let total = app.history.rows.len();
    app.history_page.common.handle_centre_offset(row, total);
}

/// The menu's source, and what the plays on show are counted as.
fn toolbar(app: &Nokkvi) -> (Option<HistorySource>, bool) {
    let data = app.history_toolbar_data(ToolbarRoom::line(1200.0, 38.0));
    (data.source, data.whole)
}

fn empty_text(app: &Nokkvi) -> String {
    let data = app.build_history_view_data(true, Default::default());
    app.history_page.empty_text(&data)
}

fn said(app: &Nokkvi) -> Vec<&str> {
    app.toast
        .toasts
        .iter()
        .map(|t| t.message.as_str())
        .collect()
}

/// Without a token the view says nothing of ListenBrainz, picked or not.
#[test]
fn without_a_token_there_is_only_the_server() {
    let mut app = picked();
    assert_eq!(toolbar(&app).0, Some(HistorySource::ListenBrainz));
    let _ = app.take_listens_token(None);
    assert_eq!(toolbar(&app).0, None);
    assert_eq!(app.history.source(), HistorySource::Server);
    assert_eq!(app.history.plays.len(), 1, "the server's log is back");
    let _ = app.update(Message::NoOp);
    assert_eq!(app.history.source(), HistorySource::Server, "and stays");
    // The pick waits for the next token, whose listens are read anew.
    assert_eq!(app.settings.history_source, HistorySource::ListenBrainz);
    let _ = app.take_listens_token(Some(2));
    let _ = app.update(Message::NoOp);
    assert_eq!(app.history.source(), HistorySource::ListenBrainz);
    assert_eq!(app.history.listens.reading, Some(ListensAim::Newest));
}

/// Another token can be another user's: what the last one read goes.
#[test]
fn another_token_forgets_the_listens() {
    for on_show in [true, false] {
        let mut app = showing();
        if !on_show {
            let _ = app.update(pick(HistorySource::Server));
        }
        let _ = app.take_listens_token(Some(2));
        let _ = app.update(pick(HistorySource::Server));
        let _ = app.update(pick(HistorySource::ListenBrainz));
        assert!(app.history.plays.is_empty(), "on show: {on_show}");
    }
}

/// The same with the server's log not read yet: showing it starts its load,
/// which goes straight back to ListenBrainz. The view then reads the new
/// user's, and none of the old one's stay under them.
#[test]
fn another_token_forgets_the_listens_before_the_servers_log_was_read() {
    for load in [HistoryLoad::Idle, HistoryLoad::Failed] {
        let mut app = home_app();
        app.current_view = View::History;
        app.history.listens_token = Some(1);
        app.settings.history_source = HistorySource::ListenBrainz;
        app.history.load = load;
        let _ = app.update(Message::NoOp);
        assert_eq!(app.history.source(), HistorySource::ListenBrainz);
        let first = page(&app, ListensAim::Newest, listens(28, 100), false);
        let _ = app.update(first.clone());
        assert_eq!(app.history.plays.len(), 100, "precondition");

        let _ = app.take_listens_token(Some(2));
        let _ = app.update(Message::NoOp);
        assert_eq!(app.history.source(), HistorySource::ListenBrainz);
        assert!(app.history.plays.is_empty(), "{load:?}: the old user's");
        assert!(app.history.rows.is_empty());
        assert_eq!(app.history.listens.reading, Some(ListensAim::Newest));
        // One of the old user's still on its way.
        let _ = app.update(first);
        assert!(app.history.plays.is_empty(), "{load:?}: a late one");
        let theirs = page(&app, ListensAim::Newest, listens(27, 3), true);
        let _ = app.update(theirs);
        assert_eq!(app.history.plays.len(), 3);
    }
}

/// A pick is saved, and each log is as it was left on coming back.
#[test]
fn the_picked_source_is_saved_and_each_keeps_its_plays() {
    let mut session = Session::start();
    assert_eq!(session.saved().history_source, HistorySource::Server);
    session.send(pick(HistorySource::ListenBrainz));
    session.until("the source is saved", |s| {
        s.saved().history_source == HistorySource::ListenBrainz
    });

    let mut app = showing();
    let _ = app.update(pick(HistorySource::Server));
    assert_eq!(app.history.plays[0].track.song_id(), Some("s0"));
    let _ = app.update(pick(HistorySource::ListenBrainz));
    assert_eq!(app.history.plays.len(), 100);
}

/// An answer that was on its way when the source changed lands in neither.
#[test]
fn a_late_answer_reaches_neither_log() {
    let mut app = picked();
    let late = page(&app, ListensAim::Newest, listens(28, 3), true);
    let _ = app.update(pick(HistorySource::Server));
    let _ = app.update(late.clone());
    assert_eq!(app.history.plays.len(), 1);
    let _ = app.update(pick(HistorySource::ListenBrainz));
    let _ = app.update(late.clone());
    assert!(app.history.plays.is_empty());
    assert_eq!(app.history.load, HistoryLoad::Loading, "read again");

    let _ = app.reset_session_state(crate::update::components::SessionEnd::Ended);
    let _ = app.update(late);
    assert!(app.history.plays.is_empty());
    assert_eq!(app.history.source(), HistorySource::Server);
    assert_eq!(app.history.listens_token, None);
}

/// The kept file is the server's log: listens never write over it.
#[test]
fn listens_are_not_kept_as_the_servers_log() {
    let mut app = showing();
    assert!(app.history.unsaved, "precondition: there is news");
    let _ = app.keep_history_task();
    assert!(app.history.unsaved, "it took them for the server's");
}

/// Near its end the list reads on, from the oldest it holds, once at a time and
/// not for a search.
#[test]
fn the_list_reads_on_as_it_runs_out() {
    let mut app = showing();
    // The day, and its plays.
    let rows = 1 + app.history.plays.len();
    assert_eq!(app.history.listens.reading, None, "100 are enough up here");
    let search = |text: &str| slot(SlotListPageMessage::SearchQueryChanged(text.to_owned()));
    let _ = app.update(search("28.9"));
    assert_eq!(app.history.listens.reading, None, "a search reads nothing");
    let _ = app.update(search(""));

    aim(&mut app, rows - 5);
    let _ = app.update(Message::NoOp);
    assert_eq!(app.history.listens.reading, Some(ListensAim::Older));
    let more = page(&app, ListensAim::Older, listens(27, 2), true);
    let _ = app.update(more);
    assert_eq!(app.history.plays.len(), 102);
    assert_eq!(title(&app, rows - 5).as_deref(), Some("28.95"), "in place");
    assert_eq!(app.history.listens.reading, None, "there are no more");
    assert!(toolbar(&app).1);
}

/// A day far back is read and leads the view; the newer days then come in above
/// it, which moves nothing on screen, and don't pull the next ones in.
#[test]
fn a_far_day_is_read_and_stays_put_as_newer_ones_come() {
    for as_list in [false, true] {
        let mut app = showing();
        (app.settings.library_lists).set(LibraryList::History, as_list);
        app.resync_slot_counts();
        let day = history_day(10);
        let _ = app.update(Message::History(HistoryMessage::JumpToDay(day)));
        assert_eq!(app.history.listens.reading, Some(ListensAim::Day(day)));
        assert!(app.history.filling, "the count says it loads");
        assert_eq!(app.history.plays.len(), 100, "the rows stay until then");

        let far = page(&app, ListensAim::Day(day), listens(10, 100), false);
        let _ = app.update(far);
        assert_eq!(first_row(&app), Some(0), "as a list: {as_list}");
        assert_eq!(title(&app, 1).as_deref(), Some("10.0"));
        assert_eq!(app.history.listens.reading, Some(ListensAim::Newer));

        let newer = page(&app, ListensAim::Newer, listens(11, 100), false);
        let _ = app.update(newer);
        assert_eq!(app.history.plays.len(), 200);
        assert_eq!(first_row(&app), Some(101), "as a list: {as_list}");
        assert_eq!(title(&app, 102).as_deref(), Some("10.0"));
        assert_eq!(app.history.listens.reading, None);
    }
}

/// A day that is held is gone to at once.
#[test]
fn a_held_day_is_not_read_again() {
    let mut app = showing();
    let day = history_day(28);
    aim(&mut app, 30);
    let _ = app.update(Message::History(HistoryMessage::JumpToDay(day)));
    assert_eq!(app.history.listens.reading, None);
    assert_eq!(app.history_page.common.slot_list.cursor(), 1);
}

/// The calendar reaches over all the listens there are and has a month counted
/// by ListenBrainz; under a search it has the days found.
#[test]
fn the_calendar_reaches_past_the_listens_held() {
    let mut app = showing();
    let days = |app: &Nokkvi| (app.history_toolbar_data(ToolbarRoom::line(1200.0, 38.0))).days;
    assert_eq!(days(&app), Some((history_day(1), history_day(28))));
    let month = Month::of(history_day(1));
    let count =
        |app: &mut Nokkvi| ready(app.update(Message::History(HistoryMessage::CountMonth(month))));

    let opened = {
        let toolbar = app.history_toolbar_data(ToolbarRoom::line(1200.0, 38.0));
        let menu = crate::views::history::calendar(&toolbar);
        (menu.on_open_change)(Some(iced::Rectangle::default()))
    };
    let mut next = vec![Message::History(opened)];
    while let Some(message) = next.pop() {
        next.extend(ready(app.update(message)));
    }
    let on_the_2nd = |app: &Nokkvi| match &app.open_menu {
        Some(OpenMenu::Days { days, .. }) => days.picker.plays().on(2),
        other => panic!("no calendar: {other:?}"),
    };
    let _ = count(&mut app);
    assert_eq!(on_the_2nd(&app), None, "not known here");
    let mut plays = MonthPlays::default();
    plays.add(2, 7);
    let counted = |result| month_answer(Some(1), month, result);
    let _ = app.update(counted(Ok(plays)));
    assert_eq!(on_the_2nd(&app), Some(7));
    let _ = app.update(Message::DayPicker(DayPickerMessage::Counted(month, None)));
    let _ = app.update(counted(Err(ListensError::ServerDown(502))));
    assert_eq!(on_the_2nd(&app), None);

    let _ = app.update(slot(SlotListPageMessage::SearchQueryChanged("28.5".into())));
    assert_eq!(days(&app), Some((history_day(28), history_day(28))));
    // Its calendar, opened under the search, is counted from the rows.
    let _ = count(&mut app);
    assert_eq!(on_the_2nd(&app), Some(0));
}

fn month_answer(
    token: Option<u64>,
    month: Month,
    result: Result<MonthPlays, ListensError>,
) -> Message {
    let whole = |plays| MonthCount { plays, rest: None };
    Message::HistoryLoader(HistoryLoaderMessage::Month {
        token,
        month,
        result: result.map(whole),
    })
}

/// [`showing`] with a backend, whose ListenBrainz token nobody set: a count it
/// is asked for fails at once.
fn showing_with_a_backend() -> Session {
    let mut session = Session::start();
    let shell = session.app.app_service.take();
    session.app = showing();
    session.app.app_service = shell;
    session
}

/// The calendar over the twelve years up to the 28th, opened by hand: its first
/// ask is not out yet.
fn open_calendar(app: &mut Nokkvi) {
    let last = history_day(28);
    let first = Day::new(last.year - 12, 1, 1);
    app.open_menu = Some(OpenMenu::Days {
        view: View::History,
        trigger_bounds: iced::Rectangle::default(),
        days: Box::new(DayMenu {
            picker: DayPicker::new(first, last, None),
            on_pick: |_, _| Message::NoOp,
            on_ask: |month| Message::History(HistoryMessage::CountMonth(month)),
        }),
    });
}

/// What `message` leads to for the calendar; pages of the list are another
/// matter.
fn calendar_work(session: &mut Session, message: Message) -> Vec<(&'static str, Month)> {
    let sent = session.send(message).into_iter();
    sent.filter_map(|message| match message {
        Message::History(HistoryMessage::CountMonth(month)) => Some(("count", month)),
        Message::HistoryLoader(HistoryLoaderMessage::Rested(month)) => Some(("rested", month)),
        Message::HistoryLoader(HistoryLoaderMessage::Month { month, .. }) => {
            Some(("asked ListenBrainz", month))
        }
        _ => None,
    })
    .collect()
}

fn count(month: Month) -> Message {
    Message::History(HistoryMessage::CountMonth(month))
}

fn rested(month: Month) -> Message {
    Message::HistoryLoader(HistoryLoaderMessage::Rested(month))
}

/// Stepped through ten years, the calendar has ListenBrainz count the month it
/// ends on and none of those it passed.
#[test]
fn only_the_month_the_calendar_rests_on_is_counted() {
    let mut session = showing_with_a_backend();
    open_calendar(&mut session.app);
    let year = |back: i32| Month::new(history_day(28).year - back, history_day(28).month);
    let back = || {
        Message::History(HistoryMessage::DayPicker(DayPickerMessage::TurnYear {
            forward: false,
        }))
    };
    assert_eq!(calendar_work(&mut session, back()), [("count", year(1))]);
    let sent = calendar_work(&mut session, count(year(1)));
    assert_eq!(sent, [("rested", year(1))]);
    for _ in 0..9 {
        let sent = calendar_work(&mut session, back());
        assert_eq!(sent, [], "one is waited for");
    }
    let sent = calendar_work(&mut session, rested(year(1)));
    assert_eq!(sent, [("count", year(10))]);
    let sent = calendar_work(&mut session, count(year(10)));
    assert_eq!(sent, [("rested", year(10))]);

    // Closed while it waited, nothing is asked for.
    let open = session.app.open_menu.take();
    assert_eq!(calendar_work(&mut session, rested(year(10))), []);
    session.app.open_menu = open;
    let sent = calendar_work(&mut session, rested(year(10)));
    assert_eq!(sent, [("asked ListenBrainz", year(10))]);
}

/// A month that takes several requests gives way after each: the month the
/// calendar went on to is counted next, and coming back goes on from what there
/// was.
#[test]
fn a_month_left_half_counted_lets_the_next_one_go_first() {
    let mut session = showing_with_a_backend();
    let last = Month::of(history_day(28));
    let before = Month::new(last.year - 3, last.month);
    let part = |plays: u32, rest: Option<i64>| {
        let mut count = MonthCount {
            rest,
            ..MonthCount::default()
        };
        count.plays.add(2, plays);
        Message::HistoryLoader(HistoryLoaderMessage::Month {
            token: Some(1),
            month: last,
            result: Ok(count),
        })
    };
    let turn = |forward| {
        Message::History(HistoryMessage::DayPicker(DayPickerMessage::TurnYear {
            forward,
        }))
    };
    let on_the_2nd = |session: &Session| match &session.app.open_menu {
        Some(OpenMenu::Days { days, .. }) => days.picker.plays().on(2),
        other => panic!("no calendar: {other:?}"),
    };
    open_calendar(&mut session.app);
    if let Some(OpenMenu::Days { days, .. }) = &mut session.app.open_menu {
        let _ = days.picker.ask();
    }
    let asked = [("asked ListenBrainz", last)];
    assert_eq!(calendar_work(&mut session, rested(last)), asked);
    // On show, it goes on at once, and says nothing of a part.
    let rest = Some(history_time(20));
    assert_eq!(calendar_work(&mut session, part(5, rest)), asked);
    assert_eq!(on_the_2nd(&session), None);

    for _ in 0..3 {
        assert_eq!(calendar_work(&mut session, turn(false)), []);
    }
    let rest = Some(history_time(10));
    let sent = calendar_work(&mut session, part(6, rest));
    assert_eq!(sent, [("count", before)], "the month on show is next");
    let months = &session.app.history.listens.months;
    assert_eq!(months.get(last), None, "a part is no count");
    assert!(!months.is_on_its_way(last), "nothing more is asked of it");

    let kept = session.app.history.listens.months.ask(last);
    assert_eq!((kept.plays.on(2), kept.rest), (6, rest));
    for _ in 0..3 {
        let _ = calendar_work(&mut session, turn(true));
    }
    let _ = calendar_work(&mut session, part(7, None));
    assert_eq!(on_the_2nd(&session), Some(7));
}

/// A month counted once stays counted, and one being counted is not asked for a
/// second time, however often the calendar is opened.
#[test]
fn a_month_is_counted_once_for_every_calendar() {
    let mut session = showing_with_a_backend();
    let month = Month::of(history_day(28));
    // Opened, its first ask out.
    let open = |session: &mut Session| {
        open_calendar(&mut session.app);
        if let Some(OpenMenu::Days { days, .. }) = &mut session.app.open_menu {
            let _ = days.picker.ask();
        }
    };
    let on_the_2nd = |session: &Session| match &session.app.open_menu {
        Some(OpenMenu::Days { days, .. }) => days.picker.plays().on(2),
        other => panic!("no calendar: {other:?}"),
    };
    let answer = || {
        let mut plays = MonthPlays::default();
        plays.add(2, 7);
        month_answer(Some(1), month, Ok(plays))
    };
    open(&mut session);
    assert_eq!(
        calendar_work(&mut session, rested(month)),
        [("asked ListenBrainz", month)]
    );
    open(&mut session);
    assert_eq!(calendar_work(&mut session, count(month)), []);
    assert_eq!(calendar_work(&mut session, rested(month)), []);
    // Closed, the answer is kept all the same.
    session.app.open_menu = None;
    let _ = session.send(answer());
    open(&mut session);
    assert_eq!(on_the_2nd(&session), None);
    assert_eq!(calendar_work(&mut session, count(month)), []);
    assert_eq!(on_the_2nd(&session), Some(7));

    // A failed one is asked for again.
    let other = Month::new(month.year - 1, month.month);
    let failed = month_answer(Some(1), other, Err(ListensError::ServerDown(502)));
    let _ = session.send(failed);
    let sent = calendar_work(&mut session, count(other));
    assert_eq!(sent, [("rested", other)]);

    // Refresh has all of them counted anew.
    let mut app = showing();
    app.history.listens.months.ask(month);
    (app.history.listens.months).take(month, MonthCount::default());
    let _ = app.update(Message::LoadHistory);
    assert_eq!(app.history.listens.months.get(month), None);
}

/// A count that comes late is not shown for a search's days, nor for another
/// user's.
#[test]
fn a_late_count_stays_out_of_a_search_and_of_another_users_calendar() {
    let mut app = showing();
    let month = Month::of(history_day(28));
    let answer = |token| {
        let mut plays = MonthPlays::default();
        plays.add(2, 7);
        month_answer(token, month, Ok(plays))
    };
    let on_the_2nd = |app: &Nokkvi| match &app.open_menu {
        Some(OpenMenu::Days { days, .. }) => days.picker.plays().on(2),
        other => panic!("no calendar: {other:?}"),
    };
    open_calendar(&mut app);
    let _ = app.update(answer(Some(2)));
    assert_eq!(on_the_2nd(&app), None, "another token's");
    assert_eq!(app.history.listens.months.get(month), None);

    app.history.listens.months.ask(month);
    app.open_menu = None;
    let _ = app.update(slot(SlotListPageMessage::SearchQueryChanged("28.5".into())));
    open_calendar(&mut app);
    let _ = app.update(count(month));
    assert_eq!(on_the_2nd(&app), Some(0), "of the hits");
    let _ = app.update(answer(Some(1)));
    assert_eq!(on_the_2nd(&app), Some(0));
    assert!(app.history.listens.months.get(month).is_some(), "kept");

    // One for the log that went aside is kept there.
    app.open_menu = None;
    let _ = app.update(slot(SlotListPageMessage::SearchQueryChanged(String::new())));
    app.history.listens.months.forget(None);
    app.history.listens.months.ask(month);
    let _ = app.update(pick(HistorySource::Server));
    let _ = app.update(answer(Some(1)));
    let _ = app.update(pick(HistorySource::ListenBrainz));
    assert!(app.history.listens.months.get(month).is_some());
}

/// Failing with nothing to show, the view says why; with plays on show it keeps
/// them and says so once, however often it tries.
#[test]
fn a_failed_read_says_why_and_keeps_the_plays() {
    let offline = || Err(ListensError::Offline("no route".into()));
    let mut app = picked();
    let failed = answer(&app, ListensAim::Newest, offline());
    let _ = app.update(failed);
    assert_eq!(app.history.load, HistoryLoad::Failed);
    assert_eq!(
        empty_text(&app),
        "ListenBrainz can't be reached. Refresh to try again."
    );
    assert!(said(&app).is_empty());
    let _ = app.update(slot(SlotListPageMessage::RefreshViewData));
    let _ = ready(app.update(Message::LoadHistory));
    assert_eq!(app.history.listens.reading, Some(ListensAim::Newest));

    let mut app = showing();
    app.history.listens.reading = Some(ListensAim::Older);
    for _ in 0..2 {
        let failed = answer(&app, ListensAim::Older, offline());
        let _ = app.update(failed);
    }
    assert_eq!(app.history.plays.len(), 100);
    assert_eq!(app.history.load, HistoryLoad::Ready);
    assert_eq!(
        said(&app),
        ["ListenBrainz can't be reached. Refresh to try again."]
    );
}

/// Beside why the view is empty no toolbar says "0 plays", whichever log it is.
#[tokio::test]
async fn a_view_that_could_not_load_shows_no_count() {
    let renderer = crate::test_helpers::software_renderer().await;
    let counts = |app: &Nokkvi| -> Vec<String> {
        let rooms = [false, true].map(|compact| ToolbarRoom::header(1200.0, compact));
        let shown = rooms.map(|room| {
            let data = app.history_toolbar_data(room);
            let toolbar = app.history_page.toolbar(&data);
            let words = crate::views::header_row::shown::texts(toolbar, 1200.0, 60.0, &renderer);
            let words = words.into_iter().map(|(word, _)| word);
            words.filter(|word| word.contains("play") || word.contains("ListenBrainz"))
        });
        shown.into_iter().flatten().collect()
    };
    let mut app = picked();
    let first = page(&app, ListensAim::Newest, Vec::new(), true);
    let _ = app.update(first);
    let none = "0 plays • ListenBrainz";
    assert_eq!(counts(&app), [none, none], "read, and empty");
    let mut app = picked();
    let failed = answer(
        &app,
        ListensAim::Newest,
        Err(ListensError::Offline("no route".into())),
    );
    let _ = app.update(failed);
    assert!(counts(&app).is_empty(), "{:?}", counts(&app));

    let mut app = home_app();
    app.history.load = HistoryLoad::Ready;
    assert_eq!(counts(&app), ["0 plays", "0 plays"]);
    for load in [HistoryLoad::Failed, HistoryLoad::ServerTooOld] {
        app.history.load = load;
        assert!(counts(&app).is_empty(), "{load:?}: {:?}", counts(&app));
    }
    // With plays on show a failed Refresh keeps their count.
    app.history = history_of(&[("s0", 9)]);
    app.history.load = HistoryLoad::Failed;
    assert_eq!(counts(&app), ["1 play", "1 play"]);
}

fn jump(app: &mut Nokkvi, day: Day) {
    let _ = app.update(Message::History(HistoryMessage::JumpToDay(day)));
}

/// Far down the years a Refresh reads the day on show again: the view stays on
/// its rows and keeps all that was read, after a failed page too. The count says
/// that it loads.
#[test]
fn a_refresh_far_down_the_years_stays_there() {
    for (as_list, fails) in [(false, false), (true, false), (true, true)] {
        let mut app = showing();
        (app.settings.library_lists).set(LibraryList::History, as_list);
        app.resync_slot_counts();
        let day = history_day(10);
        jump(&mut app, day);
        let far = page(&app, ListensAim::Day(day), listens(10, 100), false);
        let _ = app.update(far);
        let newer = if fails {
            answer(&app, ListensAim::Newer, Err(ListensError::ServerDown(502)))
        } else {
            page(&app, ListensAim::Newer, listens(11, 100), false)
        };
        let _ = app.update(newer);
        let _ = app.update(Message::NoOp);
        assert_eq!(app.history.listens.reading, None, "precondition: at rest");
        let (held, top) = (app.history.plays.len(), first_row(&app));
        let on = top.and_then(|row| title(&app, row + 1));

        let _ = app.update(Message::LoadHistory);
        assert_eq!(app.history.listens.reading, Some(ListensAim::Again(day)));
        let counted = |app: &Nokkvi| {
            let data = app.history_toolbar_data(ToolbarRoom::line(1200.0, 38.0));
            data.base.counted
        };
        assert_eq!(counted(&app), Counted::Again("Loading... • ListenBrainz"));
        let again = page(&app, ListensAim::Again(day), listens(10, 60), false);
        let _ = app.update(again);
        assert_eq!(app.history.plays.len(), held, "fails: {fails}");
        assert_eq!(first_row(&app), top, "as a list: {as_list}");
        assert_eq!(top.and_then(|row| title(&app, row + 1)), on);
        assert_eq!(app.history.load, HistoryLoad::Ready);
        assert_eq!(counted(&app), Counted::Whole);
        assert_eq!(app.history.listens.trouble, None);
    }
}

/// "Refresh to try again" after a jump that failed is that jump.
#[test]
fn a_refresh_repeats_a_jump_that_failed() {
    let mut app = showing();
    let day = history_day(10);
    jump(&mut app, day);
    let failed = answer(
        &app,
        ListensAim::Day(day),
        Err(ListensError::ServerDown(502)),
    );
    let _ = app.update(failed);
    assert_eq!(app.history.plays.len(), 100, "the rows stay");
    let _ = app.update(Message::LoadHistory);
    assert_eq!(app.history.listens.reading, Some(ListensAim::Day(day)));
    let far = page(&app, ListensAim::Day(day), listens(10, 100), false);
    let _ = app.update(far);
    assert_eq!(title(&app, 1).as_deref(), Some("10.0"));
    // It came: the next Refresh is an ordinary one.
    let _ = app.update(Message::NoOp);
    let newer = page(&app, ListensAim::Newer, Vec::new(), true);
    let _ = app.update(newer);
    let _ = app.update(Message::LoadHistory);
    assert_eq!(app.history.listens.reading, Some(ListensAim::Newest));
}

/// More new listens than a page holds, to a reader further down: the rows are
/// others, and the view starts at their top.
#[test]
fn a_page_that_does_not_reach_the_others_starts_at_the_top() {
    for as_list in [false, true] {
        let mut app = picked();
        (app.settings.library_lists).set(LibraryList::History, as_list);
        app.resync_slot_counts();
        let first = page(&app, ListensAim::Newest, listens(20, 200), false);
        let _ = app.update(first);
        aim(&mut app, 90);
        app.history.news_due = true;
        let _ = app.update(Message::NoOp);
        assert_eq!(app.history.listens.reading, Some(ListensAim::Newest));
        let news = page(&app, ListensAim::Newest, listens(28, 100), false);
        let _ = app.update(news);
        assert_eq!(app.history.plays.len(), 100);
        let slots = &app.history_page.common.slot_list;
        assert_eq!(slots.cursor(), 0, "as a list: {as_list}");
        assert_eq!(app.history.listens.reading, None, "no walk down");
    }
}

/// A day picked while songs are checked drops that check's answer, not all
/// checks after it.
#[test]
fn a_jump_leaves_the_songs_to_be_checked() {
    let mut app = picked();
    let mut plays = listens(28, 100);
    plays[0].track = PlayTrack::Library("s0".to_owned());
    let first = page(&app, ListensAim::Newest, plays, false);
    let _ = app.update(first);
    let known = app.history.songs_to_check(0..5);
    assert!(known.is_some(), "precondition: s0 is checked");
    app.history.songs_due = false;
    jump(&mut app, history_day(10));
    assert!(!app.history.is_checking_songs());
    assert!(app.history.songs_due);
}

/// The page under the reader's eyes comes before a look at what is new, one
/// already on its way too; that look is taken after it.
#[test]
fn the_page_the_reader_waits_for_goes_first() {
    for look_first in [true, false] {
        let mut app = showing();
        app.history.news_due = true;
        if look_first {
            let _ = app.update(Message::NoOp);
            assert_eq!(app.history.listens.reading, Some(ListensAim::Newest));
        }
        let late = page(&app, ListensAim::Newest, listens(27, 3), false);
        aim(&mut app, 95);
        let _ = app.update(Message::NoOp);
        assert_eq!(app.history.listens.reading, Some(ListensAim::Older));
        assert!(app.history.news_due, "look first: {look_first}");
        if look_first {
            let _ = app.update(late);
            assert_eq!(app.history.plays.len(), 100, "nobody waits for it");
        }
        let older = page(&app, ListensAim::Older, listens(27, 200), false);
        let _ = app.update(older);
        assert_eq!(app.history.listens.reading, Some(ListensAim::Newest));
        assert_eq!(app.history.plays.len(), 300);
    }
}

/// A read that nobody waits for is given up, not left in the line for its turn:
/// after a switch to the server's log, and for a day that was picked.
#[test]
fn a_read_nobody_waits_for_is_given_up() {
    let mut session = showing_with_a_backend();
    let read = |sent: &[Message]| {
        let listens = sent.iter().filter(|message| {
            let aim = match message {
                Message::HistoryLoader(HistoryLoaderMessage::Listens { aim, .. }) => aim,
                _ => return false,
            };
            *aim == ListensAim::Newest
        });
        listens.count()
    };
    let sent = session.run(|app| app.load_listens());
    assert_eq!(read(&sent), 1, "precondition: it is read to its end");

    for leave in [
        pick(HistorySource::Server),
        Message::History(HistoryMessage::JumpToDay(history_day(10))),
    ] {
        let mut session = showing_with_a_backend();
        let what = format!("{leave:?}");
        let sent = session.run(|app| {
            let newest = app.load_listens();
            let _ = app.update(leave);
            newest
        });
        assert_eq!(read(&sent), 0, "{what}");
    }
}

/// While older plays are to come the last line says so, or that they didn't. A
/// cursor on it stays where it is as they come in, or the view would run on
/// down the years by itself.
#[tokio::test]
async fn the_last_line_says_that_there_is_more() {
    let renderer = crate::test_helpers::software_renderer().await;
    let is_more = |app: &Nokkvi, row: usize| app.history.rows.get(row) == Some(&HistoryRow::More);
    for as_list in [false, true] {
        let mut app = showing();
        (app.settings.library_lists).set(LibraryList::History, as_list);
        app.resync_slot_counts();
        let last = app.history.rows.len() - 1;
        assert!(is_more(&app, last), "a day, its 100 plays and the line");
        assert_eq!(last, 101);
        aim(&mut app, last);
        let _ = app.update(Message::NoOp);
        let says = |app: &Nokkvi| {
            let data = app.build_history_view_data(true, Default::default());
            let view = app.history_page.view(data, None);
            crate::views::header_row::shown::texts(view, 1000.0, 800.0, &renderer)
                .into_iter()
                .map(|(text, _)| text)
                .find(|text| text.starts_with("Loading") || text.starts_with("Couldn't"))
        };
        assert_eq!(app.history.listens.reading, Some(ListensAim::Older));
        assert_eq!(says(&app).as_deref(), Some("Loading..."), "{as_list}");
        let failed = answer(&app, ListensAim::Older, Err(ListensError::ServerDown(502)));
        let _ = app.update(failed);
        let couldnt = "Couldn't load more. Refresh to try again.";
        assert_eq!(says(&app).as_deref(), Some(couldnt), "{as_list}");

        // Enter and an add do nothing there.
        let toasts = said(&app).len();
        for message in [
            SlotListPageMessage::ActivateCenter(false),
            SlotListPageMessage::AddCenterToQueue,
        ] {
            let _ = app.update(slot(message));
        }
        assert_eq!(said(&app).len(), toasts);

        let older = page(&app, ListensAim::Older, listens(27, 200), false);
        let _ = app.update(older);
        assert_eq!(app.history_page.common.slot_list.cursor(), last);
        assert!(!is_more(&app, last) && is_more(&app, app.history.rows.len() - 1));
        assert_eq!(app.history.listens.reading, None, "no walk down");

        let _ = app.update(slot(SlotListPageMessage::SearchQueryChanged("28.9".into())));
        assert!(!app.history.rows.contains(&HistoryRow::More), "a search");
        let _ = app.update(slot(SlotListPageMessage::SearchQueryChanged(String::new())));
        let oldest = page(&app, ListensAim::Older, listens(26, 5), true);
        let _ = app.update(oldest);
        assert!(!app.history.rows.contains(&HistoryRow::More), "all is read");
    }
}

/// A month that failed once is asked for again by itself, while the calendar
/// goes on loading; the second failure is said. The next visit starts over.
#[test]
fn the_calendar_asks_twice_for_a_month() {
    let mut session = showing_with_a_backend();
    let month = Month::of(history_day(1));
    let failed = || month_answer(Some(1), month, Err(ListensError::ServerDown(502)));
    let state = |session: &Session| match &session.app.open_menu {
        Some(OpenMenu::Days { days, .. }) => days.picker.plays(),
        other => panic!("no calendar: {other:?}"),
    };
    open_calendar(&mut session.app);
    if let Some(OpenMenu::Days { days, .. }) = &mut session.app.open_menu {
        let _ = days.picker.ask();
    }
    session.app.history.listens.months.ask(month);
    assert_eq!(
        calendar_work(&mut session, failed()),
        [("rested", month)],
        "it waits"
    );
    assert_eq!(state(&session), MonthState::Loading);
    assert_eq!(
        calendar_work(&mut session, rested(month)),
        [("rested", month)],
        "not yet"
    );
    assert_eq!(calendar_work(&mut session, failed()), []);
    assert_eq!(state(&session), MonthState::Failed);
    session.app.history.listens.months.ask(month);
    assert_eq!(
        calendar_work(&mut session, failed()),
        [("rested", month)],
        "the next visit"
    );
}

/// Opened while the first page is on its way, the calendar then reaches over
/// all the listens there are.
#[test]
fn a_calendar_opened_during_the_first_page_gets_its_days() {
    let mut app = picked();
    let opened = {
        let toolbar = app.history_toolbar_data(ToolbarRoom::line(1200.0, 38.0));
        let menu = crate::views::history::calendar(&toolbar);
        (menu.on_open_change)(Some(iced::Rectangle::default()))
    };
    let run = |app: &mut Nokkvi, message: Message| {
        let mut next = vec![message];
        while let Some(message) = next.pop() {
            next.extend(ready(app.update(message)));
        }
    };
    run(&mut app, Message::History(opened));
    let first = page(&app, ListensAim::Newest, listens(28, 100), false);
    run(&mut app, first);
    match &app.open_menu {
        Some(OpenMenu::Days { days, .. }) => {
            assert_eq!(days.picker.cursor(), history_day(28), "the last day");
            let mut picker = days.picker.clone();
            let _ = picker.update(DayPickerMessage::Move(-60));
            assert_eq!(picker.cursor(), history_day(1), "the first one");
        }
        other => panic!("no calendar: {other:?}"),
    }
}

/// An add of songs and listens that the library lacks says how many stay out.
#[test]
fn a_mixed_add_says_what_the_library_lacks() {
    let ticked = || [1, 2, 3, 4].into();
    let mut session = showing_with_a_backend();
    let mut plays = listens(28, 100);
    plays[0].track = PlayTrack::Library("s0".to_owned());
    // The same one twice is one song.
    plays[3] = Play {
        track: plays[2].track.clone(),
        ..plays[3].clone()
    };
    let again = page(&session.app, ListensAim::Newest, plays, false);
    let _ = session.app.update(again);
    for add in [
        slot(SlotListPageMessage::AddCenterToQueue),
        Message::History(HistoryMessage::ContextMenuAction(
            1,
            LibraryContextEntry::AddToQueue,
        )),
    ] {
        session.app.toast.toasts.clear();
        session.app.history_page.common.slot_list.selected_indices = ticked();
        session.follow(add);
        let says = "Added 1 song to queue, 2 aren't in your library";
        assert!(
            said(&session.app).contains(&says),
            "{:?}",
            said(&session.app)
        );
    }
}

/// Each failure has words of its own, which name neither the user nor a song.
#[test]
fn every_failure_has_a_plain_message() {
    let secret = || "https://api/user/somebody".to_owned();
    let errors = [
        ListensError::Offline(secret()),
        ListensError::RateLimited {
            retry_in: Duration::from_secs(12),
        },
        ListensError::ServerDown(502),
        ListensError::TokenRefused,
        ListensError::UnknownUser,
        ListensError::Refused {
            status: 400,
            body: secret(),
        },
        ListensError::Unreadable(secret()),
    ];
    let mut texts: Vec<_> = errors.iter().map(listens_trouble).collect();
    assert!(texts[1].contains("12 seconds"), "{}", texts[1]);
    assert!(texts.iter().all(|text| !text.contains("somebody")));
    texts.sort_unstable();
    texts.dedup();
    assert_eq!(texts.len(), errors.len());
}

/// Every way to play or add a listen the library has no song for says so, and
/// its menu copies its words.
#[test]
fn a_listen_without_a_library_song_says_so() {
    let one = "\"28.0\" isn't in your library";
    let add = |entry| Message::History(HistoryMessage::ContextMenuAction(1, entry));
    for (message, says) in [
        (slot(SlotListPageMessage::ActivateCenter(false)), one),
        (slot(SlotListPageMessage::AddCenterToQueue), one),
        (add(LibraryContextEntry::AddToQueue), one),
        (
            Message::History(HistoryMessage::ContextMenuAction(
                0,
                LibraryContextEntry::Play,
            )),
            "None of these 100 songs is in your library",
        ),
    ] {
        let mut app = showing();
        aim(&mut app, 1);
        let what = format!("{message:?}");
        let sent = ready(app.update(message));
        assert_eq!(said(&app), [says], "{what}: {sent:?}");
    }

    let mut app = showing();
    let action = app.history_page.update(
        HistoryMessage::ContextMenuAction(1, LibraryContextEntry::CopyTrackInfo),
        &app.history,
    );
    assert!(
        matches!(&action, HistoryAction::CopyText(text) if text == "Singer — 28.0"),
        "{action:?}"
    );
}

/// A day with one song of the library plays that one and leaves the rest out.
#[test]
fn a_day_plays_what_the_library_has_of_it() {
    let mut app = picked();
    let mut plays = listens(28, 2);
    plays[1].track = PlayTrack::Library("s0".to_owned());
    let first = page(&app, ListensAim::Newest, plays, true);
    let _ = app.update(first);
    let action = app.history_page.update(
        HistoryMessage::ContextMenuAction(0, LibraryContextEntry::AddToQueue),
        &app.history,
    );
    let HistoryAction::AddWithout(payload, 1) = action else {
        panic!("{action:?}");
    };
    assert_eq!(payload.items.len(), 1, "{payload:?}");
}

/// Counts of a part are not shown for the whole: not a play's in the cover
/// pane, not a day's where a page ends in it.
#[test]
fn a_count_of_some_of_the_plays_is_not_shown() {
    let mut app = picked();
    let first = page(&app, ListensAim::Newest, listens(28, 3), false);
    let _ = app.update(first);
    assert!(!app.history.has_whole_day(history_day(28)));
    assert!(!toolbar(&app).1);
    let panel = |app: &Nokkvi| app.history.panel().expect("words").clone();
    aim(&mut app, 0);
    let _ = app.update(Message::NoOp);
    assert!(panel(&app).facts.is_empty(), "{:?}", panel(&app));
    aim(&mut app, 1);
    let _ = app.update(Message::NoOp);
    assert_eq!((panel(&app).facts.len(), panel(&app).before), (0, None));

    // The rest comes in, and the numbers are true.
    let rest = page(&app, ListensAim::Older, listens(27, 1), true);
    let _ = app.update(rest);
    let _ = app.update(Message::NoOp);
    assert!(panel(&app).facts.concat().starts_with("1 play"));
    aim(&mut app, 0);
    let _ = app.update(Message::NoOp);
    assert_eq!(panel(&app).facts, ["3 plays"]);
}

/// The Plays column would count the listens held alone.
#[test]
fn the_plays_column_is_the_servers_alone() {
    use crate::views::library_row::LibraryCell;
    let mut app = showing();
    (app.settings.library_lists).set(LibraryList::History, true);
    app.history_page.list_columns = nokkvi_data::types::name_set::NameSet::all::<
        nokkvi_data::types::list_columns::HistoryListColumn,
    >();
    let shows = |app: &Nokkvi| {
        app.list_ticks(LibraryList::History)
            .is_some_and(|ticks| ticks.shows(LibraryCell::Plays))
    };
    assert!(!shows(&app));
    let _ = app.update(pick(HistorySource::Server));
    assert!(shows(&app));
}

/// The count names the source, with thousands separators.
#[test]
fn the_count_says_whose_plays_they_are() {
    use crate::widgets::view_header::count_label;
    let loaded = Noun::LISTEN_LOADED;
    assert_eq!(
        count_label(3_000, 3_000, loaded, false),
        "3,000 loaded • ListenBrainz"
    );
    assert_eq!(
        count_label(12, 3_000, loaded, true),
        "12 of 3,000 loaded • ListenBrainz"
    );
    assert_eq!(
        count_label(1_234, 1_234, Noun::LISTEN, false),
        "1,234 plays • ListenBrainz"
    );
}

/// The search says what it went through.
#[test]
fn an_empty_search_says_what_it_searched() {
    let mut app = showing();
    let _ = app.update(slot(SlotListPageMessage::SearchQueryChanged("zz".into())));
    assert!(
        empty_text(&app).starts_with("No match in the 100 plays loaded so far."),
        "{}",
        empty_text(&app)
    );
}

/// While listens are read again or a day is jumped to, the toolbar says so in
/// the room its count has: a button that moved under a resting pointer took the
/// second click of a double one.
#[test]
fn a_refresh_leaves_the_counts_room_alone() {
    let mut app = showing();
    let count = |app: &Nokkvi| {
        let data = app.history_toolbar_data(ToolbarRoom::line(1200.0, 38.0));
        let config = app.history_page.toolbar_config(&data);
        let widths = crate::widgets::view_header::strip_widths(&config);
        (data.base.counted, widths.count)
    };
    let (counted, room) = count(&app);
    assert_eq!(counted, Counted::Whole);
    let loading = Counted::Again("Loading... • ListenBrainz");
    let _ = app.handle_load_history();
    app.history.load = HistoryLoad::Loading;
    assert_eq!(count(&app), (loading, room));
    app.history.load = HistoryLoad::Ready;
    app.history.filling = true;
    assert_eq!(count(&app), (loading, room), "a jump");
    // The first page has no count to keep the room of.
    assert_eq!(count(&picked()).0, Counted::StillFilling);
}

/// A star set while one log is on show is there in the other too, and a play
/// the server logs meanwhile is looked for on coming back to it.
#[test]
fn the_log_aside_hears_of_changes() {
    let mut app = showing();
    app.history.update_song("s0", |song| song.starred = true);
    app.history.server_may_have_news();
    assert!(
        !app.history.news_due,
        "ListenBrainz isn't asked for each play"
    );
    app.history.show_source(HistorySource::Server, 0);
    assert!(app.history.songs["s0"].song.starred);
    assert!(app.history.news_due);
}

/// Show Plays knows a song by the server's id: it shows the server's log, and
/// ends with ListenBrainz's plays back. The pick is not touched.
#[test]
fn show_plays_borrows_the_servers_log() {
    use crate::views::row_menu::PlaysOf;
    let of = || PlaysOf::song("s0".to_owned(), "Song s0".to_owned());
    let mut app = showing();
    let _ = app.show_plays_of(of());
    let _ = app.update(Message::NoOp);
    assert_eq!(app.history.source(), HistorySource::Server);
    assert_eq!(app.history.rows.len(), 2, "its day and its play");
    assert_eq!(app.settings.history_source, HistorySource::ListenBrainz);
    let _ = app.update(Message::History(HistoryMessage::ShowAllPlays));
    assert_eq!(app.history.source(), HistorySource::ListenBrainz);
    assert_eq!(app.history.plays.len(), 100);

    // A pick of ListenBrainz ends it too.
    let _ = app.show_plays_of(of());
    let _ = app.update(pick(HistorySource::ListenBrainz));
    assert_eq!(app.history.source(), HistorySource::ListenBrainz);
    assert!(app.history.one_song().is_none());
    // So does the other log lose the filter.
    let _ = app.update(pick(HistorySource::Server));
    assert!(app.history.one_song().is_none());
}

/// Each log comes back on the play the cursor left it on, also when a search
/// went meanwhile.
#[test]
fn a_log_comes_back_on_the_play_it_was_left_on() {
    let mut app = showing();
    let search = |text: &str| slot(SlotListPageMessage::SearchQueryChanged(text.to_owned()));
    let _ = app.update(search("28.5"));
    aim(&mut app, 3);
    let on = title(&app, 3);
    assert_eq!(on.as_deref(), Some("28.51"), "precondition");
    let _ = app.update(pick(HistorySource::Server));
    let _ = app.update(search(""));
    let _ = app.update(pick(HistorySource::ListenBrainz));
    let row = app.history_page.common.slot_list.cursor();
    assert_eq!((title(&app, row), row), (on, 52));
}

/// Plays that landed while the server's log lay aside come in above: it comes
/// back on the play it was left on, or on that play's run, and at the top where
/// it was left there.
#[test]
fn a_log_that_grew_aside_comes_back_on_its_play() {
    let plays: Vec<_> = (0..60).map(|n| ("s0", 28 - n / 6)).collect();
    for (row, runs) in [(30, false), (29, false), (0, false), (7, true)] {
        let mut app = picked();
        app.history = history_of(&plays);
        app.history.listens_token = Some(1);
        (app.history).update_song("s0", |song| song.album_id = Some("a1".to_owned()));
        let _ = app.update(pick(HistorySource::Server));
        let _ = app.update(Message::History(HistoryMessage::ShowRuns(runs)));
        aim(&mut app, row);
        let on = app.history.id_at(row);
        assert!(on.is_some(), "precondition");
        let _ = app.update(pick(HistorySource::ListenBrainz));
        assert!(app.history.is_listens());
        let server = app.history.server_aside().expect("aside");
        let mut log = (*server.plays).clone();
        for id in 100..103 {
            let mut news = log[0].clone();
            news.id = PlayId::Server(id);
            log.insert(0, news);
        }
        server.take_log(std::sync::Arc::new(log));
        let _ = app.update(pick(HistorySource::Server));
        let now = app.history_page.common.slot_list.cursor();
        if row == 0 {
            assert_eq!(now, 0, "the top");
        } else {
            assert_eq!(app.history.id_at(now), on, "row {row}, runs {runs}");
        }
    }
}

/// Of a page's songs, those the matcher knew and the view had not.
fn songs_answer(app: &Nokkvi, failed: bool) -> Message {
    let song = crate::test_helpers::make_song("s7", "Known", "Singer").into();
    let song = nokkvi_data::types::history::HistorySong::new(song, false, None);
    Message::HistoryLoader(HistoryLoaderMessage::Songs {
        generation: app.history.generation.current(),
        asked: vec!["s7".to_owned()],
        result: if failed {
            Err(crate::app_message::HistoryReadError::Other("502".into()))
        } else {
            Ok([("s7".to_owned(), std::sync::Arc::new(song))].into())
        },
    })
}

/// A page's library songs can't be read from Navidrome: the last line says that
/// it stopped and not "Loading..." for good, a Refresh goes on at once, and so
/// does the view by itself after a while. It doesn't walk down the years
/// meanwhile, past pages it can show nothing of, and says it once.
#[test]
fn reading_goes_on_after_a_pages_songs_could_not_be_read() {
    let known = |day, count| {
        let mut plays = listens(day, count);
        for play in &mut plays {
            play.track = PlayTrack::Library("s7".to_owned());
        }
        plays
    };
    let at_the_end = || {
        let mut app = showing();
        let last = app.history.rows.len() - 1;
        aim(&mut app, last);
        let _ = app.update(Message::NoOp);
        assert_eq!(app.history.listens.reading, Some(ListensAim::Older));
        let older = page(&app, ListensAim::Older, known(27, 100), false);
        let _ = app.update(older);
        let failed = songs_answer(&app, true);
        let _ = app.update(failed);
        app
    };
    let mut app = at_the_end();
    assert_eq!(app.history.load, HistoryLoad::Ready);
    let _ = app.update(Message::NoOp);
    // One that was asked for before its songs failed still lands.
    if app.history.listens.reading.is_some() {
        let older = page(&app, ListensAim::Older, known(26, 100), false);
        let _ = app.update(older);
        let failed = songs_answer(&app, true);
        let _ = app.update(failed);
        let _ = app.update(Message::NoOp);
    }
    assert_eq!(app.history.listens.reading, None, "no walk down the years");
    assert!(app.history.listens.has_stopped());
    assert_eq!(said(&app).len(), 1, "{:?}", said(&app));

    // By itself, after its rest.
    app.history
        .listens
        .songs_failed(std::time::Instant::now() - Duration::from_secs(20));
    let _ = app.update(Message::NoOp);
    assert_eq!(app.history.listens.reading, Some(ListensAim::Older));
    assert!(!app.history.listens.has_stopped(), "it is loading");
    let read = songs_answer(&app, false);
    let _ = app.update(read);
    let oldest = page(&app, ListensAim::Older, known(25, 5), true);
    let _ = app.update(oldest);
    assert!(!app.history.listens.has_stopped());

    let mut app = at_the_end();
    let _ = app.update(Message::LoadHistory);
    assert_eq!(app.history.listens.reading, Some(ListensAim::Newest));
    assert!(!app.history.listens.has_stopped());
}

/// With none of the page's songs read there is nothing to show, and the view
/// doesn't say that ListenBrainz has no plays.
#[test]
fn a_first_page_without_its_songs_says_that_it_could_not_load() {
    let mut app = picked();
    app.history.songs.clear();
    let mut plays = listens(28, 20);
    for play in &mut plays {
        play.track = PlayTrack::Library("s7".to_owned());
    }
    let first = page(&app, ListensAim::Newest, plays, false);
    let _ = app.update(first);
    let failed = songs_answer(&app, true);
    let _ = app.update(failed);
    assert_eq!(
        empty_text(&app),
        "Couldn't load the history. Refresh to try again."
    );
}

/// A listen held in words gets its song once the matcher has it, which other
/// listens' reads and a Refresh bring: no answer names it.
#[test]
fn a_held_listen_gets_its_song_with_a_later_page() {
    use nokkvi_data::types::history::HistorySong;
    let mut app = showing();
    let song = crate::test_helpers::make_song("s7", "28.0", "Singer").into();
    let song = HistorySong::new(song, false, None);
    app.history
        .listens
        .matcher
        .learn(&[std::sync::Arc::new(song)]);
    let _ = app.update(Message::LoadHistory);
    let fresh = page(&app, ListensAim::Newest, listens(28, 100), false);
    let _ = app.update(fresh);
    assert_eq!(app.history.plays.len(), 100);
    assert_eq!(app.history.plays[0].track.song_id(), Some("s7"));
}

/// A file that was replaced can come back under another id. What the log no
/// longer names is the old one, and a listen it was given to can't be played.
#[test]
fn listens_are_matched_with_songs_the_log_still_names() {
    use nokkvi_data::types::history::HistorySong;
    let mut app = home_app();
    app.history = history_of(&[("s0", 9), ("s1", 8)]);
    app.history.listens_token = Some(1);
    let gone = crate::test_helpers::make_song("gone", "Song s0", "Singer").into();
    let gone = HistorySong::new(gone, false, None);
    (app.history.songs).insert("gone".to_owned(), std::sync::Arc::new(gone));
    for source in [HistorySource::Server, HistorySource::ListenBrainz] {
        let _ = app.update(pick(source));
        let songs = app.history.songs_to_match();
        let mut ids: Vec<_> = songs.iter().map(|song| song.song.id.as_str()).collect();
        ids.sort_unstable();
        assert_eq!(ids, ["s0", "s1"], "{source:?}");
    }
}

/// A list of names is a crash in an older server's log.
#[test]
fn a_matcher_knows_what_the_server_takes() {
    for (version, one_by_one) in [
        (Some("0.65.0"), true),
        (Some("0.66.0"), false),
        (None, false),
    ] {
        for mut app in [home_app(), showing()] {
            app.server_version = version.map(str::to_owned);
            assert_eq!(app.listens_matcher().asks_one_by_one(), one_by_one);
        }
    }
}

/// A row's menu names a row of the log it was opened on.
#[test]
fn a_row_menu_closes_with_its_log() {
    use crate::app_message::ContextMenuId;
    let mut app = showing();
    app.open_menu = Some(OpenMenu::Context {
        id: ContextMenuId::LibraryRow {
            view: View::History,
            item_index: 0,
        },
        position: iced::Point::ORIGIN,
    });
    let _ = app.take_listens_token(None);
    assert!(app.open_menu.is_none());
}

/// A list scrolled away from its cursor comes back to what was on screen.
#[test]
fn a_scrolled_list_comes_back_to_what_was_in_sight() {
    let mut app = showing();
    (app.settings.library_lists).set(LibraryList::History, true);
    app.resync_slot_counts();
    let _ = app.update(slot(SlotListPageMessage::ScrollListTo(0.5)));
    let was = first_row(&app).expect("a row");
    assert!(was > 20, "precondition: scrolled, to {was}");
    let _ = app.update(pick(HistorySource::Server));
    let _ = app.update(pick(HistorySource::ListenBrainz));
    let now = first_row(&app).expect("a row");
    assert!(now.abs_diff(was) <= 1, "from {was} to {now}");
}

/// The other log's rows are never drawn in the heights of the ones before.
#[test]
fn another_source_brings_its_own_heights() {
    let mut app = showing();
    (app.settings.library_lists).set(LibraryList::History, true);
    let _ = app.update(Message::NoOp);
    for source in [HistorySource::Server, HistorySource::ListenBrainz] {
        // As the menu of Stats does it, or a token that goes: no message of
        // this view.
        app.settings.history_source = source;
        let _ = app.update(Message::NoOp);
        assert_eq!(app.history.source(), source);
        let list = app.history_page.common.slot_list.list().expect("a list");
        let laid_out = list.viewport().layout().item_count();
        assert_eq!(laid_out, app.history.rows.len(), "{source}");
    }
}
