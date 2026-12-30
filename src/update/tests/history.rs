//! The History view: the load, the cursor over days and plays, what plays, and
//! what a session's end leaves on disk.

use std::sync::Arc;

use nokkvi_data::{
    services::api::test_server::Recorded,
    types::{
        day_picker::DayPickerMessage, history::Day, history_rows::HistoryRow,
        library_lists::LibraryList,
    },
};

use crate::{
    Nokkvi, View,
    app_message::{
        HistoryLoaderMessage, HistoryReadError, HotkeyMessage, Message, NavigationMessage, OpenMenu,
    },
    state::{HistoryLoad, HistoryState},
    test_helpers::{history_day, history_of, history_time, home_app},
    test_session::{Session, ready},
    update::{components::SessionEnd, history::HISTORY_PLAY_CAP},
    views::{HistoryAction, HistoryMessage, RowAction},
    widgets::{
        SlotListPageMessage, context_menu::LibraryContextEntry, list_layout::RowKind,
        view_header::ToolbarRoom,
    },
};

/// Two days, the newest first: s0 and s1 on the 9th, then s0 again and s2 on
/// the 8th. The rows: day, s0, s1, day, s0, s2.
const TWO_DAYS: [(&str, i64); 4] = [("s0", 9), ("s1", 9), ("s0", 8), ("s2", 8)];

fn app_with(plays: &[(&str, i64)]) -> Nokkvi {
    let mut app = home_app();
    app.current_view = View::History;
    app.window.width = 1000.0;
    app.window.height = 800.0;
    app.history = history_of(plays);
    app.resync_slot_counts();
    app
}

/// Put the cursor on `row`.
fn aim(app: &mut Nokkvi, row: usize) {
    let total = app.history.rows.len();
    app.history_page.common.handle_centre_offset(row, total);
}

/// The rows as text: `9` for a day (`9-` folded), `s0` for a play.
fn rows(history: &HistoryState) -> Vec<String> {
    history
        .rows
        .iter()
        .map(|row| match row {
            HistoryRow::Day { day, folded, .. } => {
                let day = (1..29).find(|d| history_day(*d) == *day).expect("a day");
                format!("{day}{}", if *folded { "-" } else { "" })
            }
            HistoryRow::Play(play) => (history.plays[*play].track.song_id())
                .expect("a song")
                .to_owned(),
        })
        .collect()
}

fn cursor(app: &Nokkvi) -> Option<String> {
    let total = app.history.rows.len();
    let row = app.history_page.common.get_center_item_index(total)?;
    rows(&app.history).get(row).cloned()
}

fn slot(message: SlotListPageMessage) -> Message {
    Message::History(HistoryMessage::SlotList(message))
}

/// A server that has logged [`TWO_DAYS`].
fn logged(request: &Recorded) -> Option<String> {
    match request.path.as_str() {
        "/api/scrobble" => {
            let rows: Vec<_> = TWO_DAYS
                .iter()
                .zip([4, 3, 2, 1])
                .map(|((song, day), id)| {
                    serde_json::json!({
                        "id": id,
                        "mediaFileId": song,
                        "submissionTime": history_time(*day) + id,
                    })
                })
                .collect();
            Some(serde_json::Value::from(rows).to_string())
        }
        "/api/song" => {
            let rows: Vec<_> = ["s0", "s1", "s2"]
                .iter()
                .filter(|id| request.query.contains(&format!("id={id}")))
                .map(|id| {
                    serde_json::json!({
                        "id": id, "title": format!("Song {id}"), "artist": "Band",
                        "album": "Record", "albumId": "a1", "duration": 100,
                        "missing": *id == "s2",
                    })
                })
                .collect();
            Some(serde_json::Value::from(rows).to_string())
        }
        _ => None,
    }
}

/// Send `message` and hand the app every answer of the load that follows.
fn load(session: &mut Session) {
    let mut next = session.send(Message::LoadHistory);
    while let Some(message) = next.pop() {
        if matches!(message, Message::HistoryLoader(_)) {
            next.extend(session.send(message));
        }
    }
}

fn session() -> Session {
    let mut session = Session::answering(logged);
    session.app.current_view = View::History;
    session
}

fn scrobble_reads(session: &Session) -> usize {
    let requests = session.server.requests().into_iter();
    requests.filter(|r| r.path == "/api/scrobble").count()
}

#[test]
fn a_load_lays_the_servers_log_out_under_its_days() {
    let mut session = session();
    load(&mut session);
    let history = &session.app.history;
    assert_eq!(rows(history), ["9", "s0", "s1", "8", "s0", "s2"]);
    assert_eq!(history.load, HistoryLoad::Ready);
    // The kept copy is there for the next start, with its songs.
    let kept = session.ask(async |shell| shell.kept_history().await);
    let kept = kept.expect("a store").expect("a kept log");
    assert_eq!((kept.scrobbles.len(), kept.songs.len()), (4, 3));
}

/// The rows kept on disk are on screen while the server is still asked, and
/// their songs are not asked for again.
#[test]
fn a_later_start_shows_the_kept_log_first() {
    let mut session = session();
    load(&mut session);
    session.app.history = HistoryState::default();
    let songs_read = |session: &Session| {
        let requests = session.server.requests().into_iter();
        requests.filter(|r| r.path == "/api/song").count()
    };
    let read = songs_read(&session);

    let kept = session.send(Message::LoadHistory);
    let _ = session.send(kept.into_iter().next().expect("the kept log"));
    assert_eq!(rows(&session.app.history).len(), 6);
    assert_eq!(session.app.history.load, HistoryLoad::Loading);
    assert_eq!(songs_read(&session), read);
}

/// Entering the view reads the log once a session; Refresh reads it again.
#[test]
fn entering_the_view_reads_the_log_once() {
    let mut session = session();
    session.app.current_view = View::Albums;
    let open = Message::Navigation(NavigationMessage::SwitchView(View::History));
    let sent = session.send(open.clone());
    let mut next: Vec<_> = sent
        .into_iter()
        .filter(|m| matches!(m, Message::HistoryLoader(_)))
        .collect();
    assert_eq!(next.len(), 1, "it loads by itself");
    while let Some(message) = next.pop() {
        if matches!(message, Message::HistoryLoader(_)) {
            next.extend(session.send(message));
        }
    }
    assert_eq!(scrobble_reads(&session), 1);
    let _ = session.send(open);
    assert_eq!(scrobble_reads(&session), 1);
    let _ = session.follow(slot(SlotListPageMessage::RefreshViewData));
    assert_eq!(scrobble_reads(&session), 2);
}

/// Why the view is empty, in its own words.
#[test]
fn an_empty_view_says_why() {
    let text = |app: &Nokkvi| {
        let data = app.build_history_view_data(true, Default::default());
        app.history_page.empty_text(&data)
    };
    let fail = |app: &mut Nokkvi, error| {
        let _ = app.handle_load_history();
        let generation = app.history.generation.current();
        let result = Err(error);
        let _ = app.handle_history_loader(HistoryLoaderMessage::Log { generation, result });
    };
    let mut app = app_with(&[]);
    assert!(text(&app).contains("Radio isn't logged"), "{}", text(&app));
    app.history.load = HistoryLoad::Loading;
    assert_eq!(text(&app), "Loading...");
    app.history.load = HistoryLoad::Idle;
    fail(&mut app, HistoryReadError::ServerTooOld);
    assert!(text(&app).contains("Navidrome 0.64"), "{}", text(&app));
    fail(&mut app, HistoryReadError::Other("boom".into()));
    assert!(text(&app).contains("Refresh"), "{}", text(&app));
    assert!(app.toast.toasts.is_empty(), "the view says it already");

    // With rows on screen they stay, and a toast says it.
    let mut app = app_with(&TWO_DAYS);
    fail(&mut app, HistoryReadError::Other("boom".into()));
    assert_eq!(app.history.rows.len(), 6);
    assert_eq!(app.toast.toasts.len(), 1);
}

#[test]
fn a_refused_session_goes_to_the_login() {
    let mut app = app_with(&TWO_DAYS);
    let _ = app.handle_load_history();
    let _ = app.handle_history_loader(HistoryLoaderMessage::Log {
        generation: app.history.generation.current(),
        result: Err(HistoryReadError::SessionEnded),
    });
    assert_eq!(app.screen, crate::Screen::Login);
}

/// What the server's own refusals come to: a Navidrome without the play log
/// answers 404, one that ended the session 401.
#[test]
fn a_refused_read_is_told_apart_by_its_status() {
    let refused = |status| {
        let mut session = Session::serving(move |request| {
            (request.path == "/api/scrobble").then(|| (status, "{}".to_owned()))
        });
        session.app.current_view = View::History;
        load(&mut session);
        (session.app.history.load, session.app.screen)
    };
    assert_eq!(
        refused(404),
        (HistoryLoad::ServerTooOld, crate::Screen::Home)
    );
    assert_eq!(refused(500), (HistoryLoad::Failed, crate::Screen::Home));
    assert_eq!(refused(401).1, crate::Screen::Login);
}

/// An answer to a load that a newer one replaced changes nothing.
#[test]
fn a_replaced_loads_answer_is_dropped() {
    let mut app = app_with(&TWO_DAYS);
    let generation = app.history.generation.bump();
    app.history.generation.bump();
    let result = Ok(Arc::new(Vec::new()));
    let _ = app.handle_history_loader(HistoryLoaderMessage::Log { generation, result });
    assert_eq!(app.history.plays.len(), 4);
}

/// Enter on a day folds it, and the cursor stays on it; again unfolds it.
#[test]
fn enter_on_a_day_folds_it() {
    let mut app = app_with(&TWO_DAYS);
    aim(&mut app, 3);
    let enter = || slot(SlotListPageMessage::ActivateCenter(false));
    let _ = app.update(enter());
    assert_eq!(rows(&app.history), ["9", "s0", "s1", "8-"]);
    assert_eq!(cursor(&app).as_deref(), Some("8-"));
    let _ = app.update(enter());
    assert_eq!(rows(&app.history).len(), 6);
    assert_eq!(cursor(&app).as_deref(), Some("8"));
}

/// Shift+Enter on a play folds the day around it, whose line takes the cursor.
#[test]
fn shift_enter_on_a_play_folds_its_day() {
    let mut app = app_with(&TWO_DAYS);
    aim(&mut app, 2);
    let _ = app.update(Message::History(HistoryMessage::ExpandCenter));
    assert_eq!(rows(&app.history), ["9-", "8", "s0", "s2"]);
    assert_eq!(cursor(&app).as_deref(), Some("9-"));
}

/// The search leaves the days with a match, from the top, and folding still
/// works in it.
#[test]
fn a_search_keeps_the_days_of_its_matches() {
    let mut app = app_with(&TWO_DAYS);
    aim(&mut app, 4);
    let type_ = |text: &str| slot(SlotListPageMessage::SearchQueryChanged(text.to_owned()));
    let _ = app.update(type_("song s2"));
    assert_eq!(rows(&app.history), ["8", "s2"]);
    assert_eq!(app.history.shown.len(), 1);
    assert_eq!(app.history_page.common.slot_list.cursor(), 0);
    let _ = app.update(type_("nothing like it"));
    assert!(app.history.rows.is_empty());
    let _ = app.update(type_(""));
    assert_eq!(app.history.rows.len(), 6);
}

/// Enter on a play queues the plays on show from it down, a song as often as it
/// was played, and starts with the pressed one.
#[test]
fn enter_on_a_play_plays_from_it_down() {
    let mut session = Session::start();
    session.app.current_view = View::History;
    session.app.history = history_of(&[("s1", 9), ("s0", 9), ("s0", 8), ("s2", 8), ("s0", 7)]);
    session.app.resync_slot_counts();
    aim(&mut session.app, 2);
    let _ = session.send(slot(SlotListPageMessage::ActivateCenter(false)));
    assert_eq!(session.queued(), ["s0", "s0", "s2", "s0"]);

    // A folded day is not on show.
    session.app.history.toggle_day(history_day(8));
    session.app.history.rebuild("");
    let _ = session.send(slot(SlotListPageMessage::ActivateCenter(false)));
    assert_eq!(session.queued(), ["s0", "s0"]);
}

#[test]
fn a_play_from_the_history_stops_at_its_cap() {
    let plays: Vec<_> = (0..HISTORY_PLAY_CAP + 40).map(|_| ("s0", 9)).collect();
    let history = history_of(&plays);
    assert_eq!(history.plays_from(1, HISTORY_PLAY_CAP).len(), 500);
}

/// A song whose file is gone is said to be, and is left out of what plays.
#[test]
fn a_song_without_its_file_is_not_played() {
    let mut app = app_with(&TWO_DAYS);
    Arc::make_mut(app.history.songs.get_mut("s1").expect("s1")).file_missing = true;
    let ids: Vec<_> = (app.history.plays_from(0, 9).into_iter())
        .map(|song| song.id)
        .collect();
    assert_eq!(ids, ["s0", "s0", "s2"]);
    let day: Vec<_> = app
        .history
        .songs_for([0])
        .into_iter()
        .map(|s| &s.id)
        .collect();
    assert_eq!(day, ["s0"]);
    aim(&mut app, 2);
    let _ = app.update(slot(SlotListPageMessage::ActivateCenter(false)));
    assert_eq!(app.toast.toasts.len(), 1);
    assert!(app.toast.toasts[0].message.contains("Song s1"));
}

/// A day stands for its plays, folded or not: in the order they were played,
/// each song once.
#[test]
fn a_days_menu_plays_the_day_in_its_order() {
    for folded in [false, true] {
        let mut app = app_with(&[("s0", 9), ("s1", 9), ("s2", 9), ("s1", 9), ("s3", 8)]);
        if folded {
            app.history.toggle_day(history_day(9));
            app.history.rebuild("");
        }
        let play = HistoryMessage::ContextMenuAction(0, LibraryContextEntry::Play);
        let action = app.history_page.update(play, &app.history);
        let HistoryAction::Row(RowAction::Play(payload)) = action else {
            panic!("{action:?}");
        };
        let ids: Vec<_> = payload
            .items
            .iter()
            .map(|item| format!("{item:?}"))
            .collect();
        let place = |id: &str| {
            ids.iter()
                .position(|i| i.contains(&format!("\"Song {id}\"")))
        };
        assert_eq!(ids.len(), 3, "folded: {folded}");
        assert_eq!(
            [place("s1"), place("s2"), place("s0")],
            [Some(0), Some(1), Some(2)]
        );
    }
}

/// The menu's Play keeps the order whatever Enter's shuffle setting says.
#[test]
fn a_days_play_is_never_shuffled() {
    let mut session = Session::start();
    session.app.current_view = View::History;
    let plays: Vec<(String, i64)> = (0..30).map(|n| (format!("s{n}"), 9)).collect();
    let plays: Vec<(&str, i64)> = plays.iter().map(|(s, d)| (s.as_str(), *d)).collect();
    session.app.history = history_of(&plays);
    session.app.settings.enter_shuffle = true;
    let play = HistoryMessage::ContextMenuAction(0, LibraryContextEntry::Play);
    let _ = session.send(Message::History(play));
    let wanted: Vec<_> = (0..30).rev().map(|n| format!("s{n}")).collect();
    assert_eq!(session.queued(), wanted);
}

/// Center on Playing takes the newest play of the song and unfolds its day.
#[test]
fn center_on_playing_unfolds_the_newest_plays_day() {
    let mut app = app_with(&TWO_DAYS);
    app.history.toggle_day(history_day(9));
    app.history.rebuild("");
    aim(&mut app, 3);
    let _ = app.center_history_on("s0");
    assert_eq!(rows(&app.history), ["9", "s0", "s1", "8", "s0", "s2"]);
    assert_eq!(app.history_page.common.slot_list.cursor(), 1);
    let _ = app.center_history_on("elsewhere");
    assert_eq!(app.toast.toasts.len(), 1);
}

/// A star or a rating given anywhere shows here at once, on every play of it.
#[test]
fn a_star_and_a_rating_show_here_at_once() {
    let mut app = app_with(&TWO_DAYS);
    let star = HotkeyMessage::SongStarredStatusUpdated("s0".into(), true);
    let _ = app.update(Message::Hotkey(star));
    let rate = HotkeyMessage::SongRatingUpdated("s0".into(), 4);
    let _ = app.update(Message::Hotkey(rate));
    for row in [1, 4] {
        let song = &app.history.song_at(row).expect("a play").song;
        assert_eq!((song.starred, song.rating), (true, Some(4)));
    }
}

/// The rows' own hearts and stars reach the server.
#[test]
fn a_click_on_a_heart_reaches_the_server() {
    let mut session = Session::start();
    session.app.history = history_of(&TWO_DAYS);
    let _ = session.send(Message::History(HistoryMessage::ClickToggleStar(2)));
    let _ = session.send(Message::History(HistoryMessage::ClickSetRating(5, 3)));
    assert_eq!(session.asked("star")[0].param("id").as_deref(), Some("s1"));
    let rated = &session.asked("setRating")[0];
    assert_eq!(rated.param("id").as_deref(), Some("s2"));
    assert_eq!(rated.param("rating").as_deref(), Some("3"));
}

/// Shift+A on a day adds its plays.
#[test]
fn the_add_key_on_a_day_adds_its_plays() {
    let mut session = Session::start();
    session.app.current_view = View::History;
    session.app.history = history_of(&TWO_DAYS);
    session.app.resync_slot_counts();
    aim(&mut session.app, 0);
    let _ = session.follow(slot(SlotListPageMessage::AddCenterToQueue));
    assert_eq!(session.queued(), ["s1", "s0"]);
}

/// The list lays a day's line out as a row of its own kind, and every row has
/// a key no other has.
#[test]
fn the_list_has_a_row_for_every_day_and_play() {
    use crate::update::list_target::ListTarget as _;
    let mut app = app_with(&TWO_DAYS);
    app.settings.library_lists.set(LibraryList::History, true);
    let items = crate::update::history::HistoryTarget::items(&app);
    let days: Vec<_> = items.iter().map(|item| item.kind == RowKind::Day).collect();
    assert_eq!(days, [true, false, false, true, false, false]);
    let keys: std::collections::HashSet<_> = items.iter().map(|item| item.key).collect();
    assert_eq!(keys.len(), items.len());
}

/// Logging out deletes the kept log; a switch to another account keeps it for
/// the way back.
#[test]
fn only_a_logout_deletes_the_kept_log() {
    for (logout, stays) in [(true, false), (false, true)] {
        let _guard = crate::update::tests::sse_slot_guard();
        let mut session = session();
        load(&mut session);
        let kept = |session: &Session| {
            let kept = session.ask(async |shell| shell.kept_history().await);
            kept.expect("a store").is_some()
        };
        assert!(kept(&session), "precondition");
        let _ = session.run(|app| {
            if logout {
                app.handle_settings_logout()
            } else {
                app.reset_session_state(SessionEnd::Parked)
            }
        });
        assert_eq!(kept(&session), stays, "logout: {logout}");
        assert!(session.app.history.plays.is_empty());
        assert_eq!(session.app.history.load, HistoryLoad::Idle);
    }
}

/// A Refresh while a load runs starts no other.
#[test]
fn a_second_load_waits_for_the_first() {
    let mut app = app_with(&TWO_DAYS);
    app.history.load = HistoryLoad::Loading;
    let generation = app.history.generation.current();
    assert!(ready(app.handle_load_history()).is_empty());
    assert_eq!(app.history.generation.current(), generation);
}

// ============================================================================
// The calendar
// ============================================================================

/// Open the toolbar's calendar the way its button does, and hand the app what
/// it asks for. The plays on the 8th and the 9th it then shows.
fn open_calendar(app: &mut Nokkvi) -> (Option<Day>, [Option<u32>; 2]) {
    let opened = {
        let toolbar = app.history_toolbar_data(ToolbarRoom::line(1200.0, 38.0));
        let menu = crate::views::history::calendar(&toolbar);
        (menu.on_open_change)(Some(iced::Rectangle::default()))
    };
    let mut next = vec![Message::History(opened)];
    while let Some(message) = next.pop() {
        next.extend(ready(app.update(message)));
    }
    let Some(OpenMenu::Days { days, .. }) = &app.open_menu else {
        panic!("no calendar: {:?}", app.open_menu);
    };
    let plays = days.picker.plays();
    let on = |day| plays.on(history_day(day).day);
    (days.picker.picked(), [on(8), on(9)])
}

/// The calendar opens on the cursor's day and counts what the list shows: a
/// folded day whole, and under a search its matches alone.
#[test]
fn the_calendar_counts_the_plays_on_show() {
    let mut app = app_with(&[("s0", 9), ("s1", 9), ("s0", 8), ("s2", 8), ("s2", 8)]);
    // A fold takes the cursor to its heading.
    let _ = app.update(Message::History(HistoryMessage::ToggleSection(0)));
    aim(&mut app, 2);
    assert_eq!(
        open_calendar(&mut app),
        (Some(history_day(8)), [Some(3), Some(2)])
    );
    let query = SlotListPageMessage::SearchQueryChanged("song s1".to_owned());
    let _ = app.update(slot(query));
    assert_eq!(
        open_calendar(&mut app),
        (Some(history_day(9)), [Some(0), Some(1)])
    );
}

/// A day taken in the calendar unfolds, with its heading in the first slot (or
/// at the list's top) and the cursor on its newest play.
#[test]
fn a_day_taken_in_the_calendar_leads_the_view() {
    let plays: Vec<_> = (0..120).map(|n| ("s0", 28 - n / 6)).collect();
    for as_list in [false, true] {
        let mut app = app_with(&plays);
        app.settings
            .library_lists
            .set(LibraryList::History, as_list);
        app.resync_slot_counts();
        let day = history_day(20);
        app.history.toggle_day(day);
        app.history.rebuild("");
        app.resync_slot_counts();
        let _ = open_calendar(&mut app);
        let pick = Message::DayPicker(DayPickerMessage::Pick(day));
        let mut next = vec![pick];
        while let Some(message) = next.pop() {
            next.extend(ready(app.update(message)));
        }
        assert!(app.open_menu.is_none(), "it closes");
        assert!(!app.history.unfold(day), "it is unfolded");
        let heading = app.history.row_of_day(day).expect("its heading");
        let total = app.history.rows.len();
        let slots = &app.history_page.common.slot_list;
        assert_eq!(slots.get_effective_center_index(total), Some(heading + 1));
        let first = match slots.list() {
            Some(list) => Some(list.viewport().visible_items().start),
            None => slots.slot_to_item_index(0, total),
        };
        assert_eq!((slots.list().is_some(), first), (as_list, Some(heading)));
    }
}

/// What a plain click, then a click with `modifiers`, ticks.
fn click(app: &mut Nokkvi, row: usize, modifiers: iced::keyboard::Modifiers) {
    let _ = app.update(slot(SlotListPageMessage::SetOffset(row, modifiers)));
}

/// The songs the row menu's Add to Queue on `row` would add.
fn added(app: &mut Nokkvi, row: usize) -> Vec<String> {
    let add = HistoryMessage::ContextMenuAction(row, LibraryContextEntry::AddToQueue);
    match app.history_page.update(add, &app.history) {
        HistoryAction::Row(RowAction::AddToQueue(payload)) => batch_ids(&payload),
        other => panic!("{other:?}"),
    }
}

fn batch_ids(payload: &nokkvi_data::types::batch::BatchPayload) -> Vec<String> {
    use nokkvi_data::types::batch::BatchItem;
    let ids = payload.items.iter().map(|item| match item {
        BatchItem::Song(song) => song.id.clone(),
        other => panic!("{other:?}"),
    });
    ids.collect()
}

/// A day's heading between two ticked plays once brought its whole day along,
/// and an unticked play came back in with it.
#[test]
fn a_selection_over_a_heading_is_the_ticked_plays_alone() {
    use iced::keyboard::Modifiers;
    let log = [
        ("s0", 9),
        ("s1", 9),
        ("s2", 8),
        ("s3", 8),
        ("s4", 7),
        ("s5", 7),
    ];
    let ticked = |app: &Nokkvi| {
        let set = &app.history_page.common.slot_list.selected_indices;
        set.iter().copied().collect::<Vec<_>>()
    };
    for list in [false, true] {
        let mut app = app_with(&log);
        if list {
            app.settings.library_lists.set(LibraryList::History, true);
            app.resync_slot_counts();
        }
        // Rows: 9, s0, s1, 8, s2, s3, 7, s4, s5.
        click(&mut app, 2, Modifiers::empty());
        click(&mut app, 4, Modifiers::SHIFT);
        assert_eq!(ticked(&app), [2, 4]);
        assert_eq!(added(&mut app, 4), ["s1", "s2"]);

        // A folded day in the range gives nothing.
        let mut app = app_with(&log);
        app.history.toggle_day(history_day(8));
        app.history.rebuild("");
        click(&mut app, 2, Modifiers::empty());
        click(&mut app, 5, Modifiers::SHIFT);
        assert_eq!(added(&mut app, 2), ["s1", "s4"]);

        // Ctrl+click ticks no heading, and an unticked play stays out.
        let mut app = app_with(&log);
        click(&mut app, 1, Modifiers::empty());
        click(&mut app, 5, Modifiers::SHIFT);
        click(&mut app, 4, Modifiers::CTRL);
        click(&mut app, 3, Modifiers::CTRL);
        assert_eq!(ticked(&app), [1, 2, 5]);
        assert_eq!(added(&mut app, 1), ["s0", "s1", "s3"]);

        // A heading under the cursor joins no selection made after it, and is
        // its day while it stands alone.
        let mut app = app_with(&log);
        click(&mut app, 3, Modifiers::empty());
        assert_eq!(app.history_page.common.get_queue_target_indices(9), [3]);
        click(&mut app, 7, Modifiers::CTRL);
        assert_eq!(added(&mut app, 7), ["s4"]);
        click(&mut app, 0, Modifiers::empty());
        assert_eq!(added(&mut app, 0), ["s1", "s0"]);
    }
}

/// A range that ends on a heading leaves the cursor on a ticked play, and the
/// box over the rows ticks and unticks the plays.
#[test]
fn the_box_over_the_rows_ticks_every_play_and_no_heading() {
    use iced::keyboard::Modifiers;

    use crate::widgets::slot_list_page::SelectAllState;
    let mut app = app_with(&TWO_DAYS);
    click(&mut app, 1, Modifiers::empty());
    click(&mut app, 3, Modifiers::SHIFT);
    assert_eq!(app.history_page.common.slot_list.cursor(), 2);

    let state = |app: &Nokkvi| app.history_page.select_all_state(&app.history);
    assert_eq!(state(&app), SelectAllState::Some);
    let all = || slot(SlotListPageMessage::SelectAllToggle);
    let _ = app.update(all());
    let ticked = &app.history_page.common.slot_list.selected_indices;
    assert_eq!(ticked.iter().copied().collect::<Vec<_>>(), [1, 2, 4, 5]);
    assert_eq!(state(&app), SelectAllState::All);
    let _ = app.update(all());
    assert_eq!(state(&app), SelectAllState::None);
}

/// Folding the day a list is scrolled into, by its chevron or by the key, puts
/// its heading where the held one stood, with the cursor on it.
#[test]
fn folding_a_day_from_inside_keeps_its_heading_in_place() {
    let log: Vec<_> = (0..120).map(|n| ("s0", 9 - n / 40)).collect();
    for by_key in [false, true] {
        let mut app = app_with(&log);
        app.settings.library_lists.set(LibraryList::History, true);
        app.resync_slot_counts();
        // The 8th's heading is row 41; deep into its 40 plays.
        aim(&mut app, 70);
        app.resync_slot_counts();
        if !by_key {
            // The cursor may be elsewhere.
            app.history_page.common.slot_list.renumber_cursor(3);
        }
        let _ = app.update(Message::History(if by_key {
            HistoryMessage::ExpandCenter
        } else {
            HistoryMessage::ToggleSection(41)
        }));
        let list = &app.history_page.common.slot_list;
        assert_eq!(cursor(&app).as_deref(), Some("8-"), "by key: {by_key}");
        assert_eq!(list.cursor_on_show(), Some(41), "by key: {by_key}");
        let viewport = list.list().expect("a list").viewport();
        assert_eq!(viewport.shown_at(41), Some(0.0), "by key: {by_key}");
        // The same spot unfolds it again.
        let _ = app.update(Message::History(HistoryMessage::ToggleSection(41)));
        assert_eq!(cursor(&app).as_deref(), Some("8"));
        assert_eq!(app.history.rows.len(), 123);
    }
}

/// A search shows all it found, whatever was folded; what is folded in it
/// holds for that search, and the folds of before come back after it.
#[test]
fn a_search_unfolds_its_days_and_folds_for_itself() {
    let mut app = app_with(&TWO_DAYS);
    let type_ = |text: &str| slot(SlotListPageMessage::SearchQueryChanged(text.to_owned()));
    let fold = |row| Message::History(HistoryMessage::ToggleSection(row));
    let _ = app.update(fold(3));
    assert_eq!(rows(&app.history), ["9", "s0", "s1", "8-"]);
    let _ = app.update(type_("song s0"));
    assert_eq!(rows(&app.history), ["9", "s0", "8", "s0"]);
    let _ = app.update(fold(0));
    assert_eq!(rows(&app.history), ["9-", "8", "s0"]);
    let _ = app.update(type_("song s"));
    assert_eq!(
        rows(&app.history).len(),
        6,
        "another search starts unfolded"
    );
    let _ = app.update(fold(0));
    let _ = app.update(type_(""));
    assert_eq!(rows(&app.history), ["9", "s0", "s1", "8-"]);
}

/// Add to Queue, Shift+A and Enter on songs whose files are gone say so, as
/// Enter on one play does.
#[test]
fn an_action_on_songs_without_their_files_says_so() {
    for by_key in [false, true] {
        let mut app = app_with(&[("s0", 9), ("s1", 9), ("s2", 8)]);
        for id in ["s0", "s1"] {
            let song = app.history.songs.get_mut(id).expect("held");
            Arc::make_mut(song).file_missing = true;
        }
        // The first play, then its whole day.
        for (row, says) in [
            (1, "The file of \"Song s0\" is gone from the server"),
            (0, "The files of these 2 songs are gone from the server"),
        ] {
            aim(&mut app, row);
            app.toast.toasts.clear();
            let _ = app.update(if by_key {
                slot(SlotListPageMessage::AddCenterToQueue)
            } else {
                let entry = LibraryContextEntry::AddToQueue;
                Message::History(HistoryMessage::ContextMenuAction(row, entry))
            });
            let said: Vec<_> = app
                .toast
                .toasts
                .iter()
                .map(|t| t.message.as_str())
                .collect();
            assert_eq!(said, [says], "by key: {by_key}");
        }
    }
}
