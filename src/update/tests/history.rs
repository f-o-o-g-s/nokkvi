//! The History view: the load, the cursor over days and plays, what plays, and
//! what a session's end leaves on disk.

use std::sync::Arc;

use nokkvi_data::{
    services::api::test_server::Recorded,
    types::{
        day_picker::DayPickerMessage,
        history::{Day, Play},
        history_rows::HistoryRow,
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
            HistoryRow::Run { plays, open, .. } => {
                format!("{}{plays}", if *open { "open " } else { "run " })
            }
            HistoryRow::Play(play) | HistoryRow::InRun(play) => {
                (history.plays[*play].track.song_id())
                    .expect("a song")
                    .to_owned()
            }
            HistoryRow::More => "more".to_owned(),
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

fn song_reads(session: &Session) -> usize {
    let requests = session.server.requests().into_iter();
    requests.filter(|r| r.path == "/api/song").count()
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
    let read = song_reads(&session);

    let kept = session.send(Message::LoadHistory);
    let mut next = session.send(kept.into_iter().next().expect("the kept log"));
    assert_eq!(rows(&session.app.history).len(), 6);
    assert_eq!(session.app.history.load, HistoryLoad::Loading);
    // On to the end of the load, which is where songs are asked for. The ones
    // on show are read once more for what changed (`Checked`): answers left
    // unsent here, since they are not the load's.
    let asked_again = song_reads(&session) - read;
    while let Some(message) = next.pop() {
        if matches!(
            message,
            Message::HistoryLoader(HistoryLoaderMessage::Log { .. })
        ) {
            next.extend(session.send(message));
        }
    }
    assert_eq!(session.app.history.load, HistoryLoad::Ready);
    assert_eq!(song_reads(&session) - read, asked_again);
}

/// Entering the view reads the log whole once a session, and asks for the
/// newest rows after that; Refresh reads it all again.
#[test]
fn entering_the_view_reads_the_whole_log_once() {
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
    settle(&mut session, open);
    let _ = session.follow(slot(SlotListPageMessage::RefreshViewData));
    let requests = session.server.requests().into_iter();
    let ends: Vec<_> = requests
        .filter(|r| r.path == "/api/scrobble")
        .filter_map(|r| r.param("_end"))
        .collect();
    assert_eq!(ends, ["5000", "100", "5000"]);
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
    assert!(!text(&app).contains("ListenBrainz"), "nobody has a token");
    app.history.listens_token = Some(1);
    assert!(text(&app).contains("pick ListenBrainz"), "{}", text(&app));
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
    assert_eq!(app.history_page.common.slot_list.cursor(), 1);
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

/// The log is here before its songs are, and has no row until then: that is
/// still loading, never "No plays yet."
#[test]
fn a_log_without_its_songs_yet_is_loading() {
    let mut session = session();
    let mut next = session.send(Message::LoadHistory);
    let mut said = Vec::new();
    while let Some(message) = next.pop() {
        next.extend(session.send(message));
        let app = &session.app;
        if app.history.rows.is_empty() {
            let data = app.build_history_view_data(true, Default::default());
            said.push((app.history.plays.len(), app.history_page.empty_text(&data)));
        }
    }
    assert!(said.iter().any(|(plays, _)| *plays > 0), "{said:?}");
    let all_loading = said.iter().all(|(_, text)| text == "Loading...");
    assert!(all_loading, "{said:?}");
}

/// The same for Show Plays over the log kept on disk, which can lack the song
/// until the server's is read.
#[test]
fn show_plays_says_loading_until_the_log_is_read() {
    let mut app = app_with(&TWO_DAYS);
    let text = |app: &Nokkvi| {
        let data = app.build_history_view_data(true, Default::default());
        app.history_page.empty_text(&data)
    };
    let _ = app.show_plays_of(plays_of("s9"));
    for (load, says) in [
        (HistoryLoad::Idle, "Loading..."),
        (HistoryLoad::Loading, "Loading..."),
        (
            HistoryLoad::Ready,
            "No plays of \"Song s9\" in the server's log.",
        ),
    ] {
        app.history.load = load;
        assert_eq!(text(&app), says, "{load:?}");
    }
}

/// Show Plays of a song never played has the song's own cover and words beside
/// it: it is read for that, being in no log.
#[test]
fn show_plays_of_a_song_never_played_shows_the_song() {
    use crate::app_message::ArtworkMessage;
    for as_list in [true, false] {
        let mut session = Session::answering(|request| {
            if request.path == "/api/song" && request.query.contains("id=s9") {
                let song = serde_json::json!([{
                    "id": "s9", "title": "Song s9", "artist": "Band", "album": "Record",
                    "albumId": "of-s9", "year": 1998, "duration": 100,
                }]);
                return Some(song.to_string());
            }
            logged(request)
        });
        session.app.window.width = 1600.0;
        session.app.window.height = 900.0;
        (session.app.settings.library_lists).set(LibraryList::History, as_list);
        session.app.current_view = View::History;
        load(&mut session);
        let mut next = session.run(|app| app.show_plays_of(plays_of("s9")));
        next.extend(session.send(Message::NoOp));
        let mut asked = Vec::new();
        while let Some(message) = next.pop() {
            match message {
                Message::HistoryLoader(_) => next.extend(session.send(message)),
                Message::Artwork(ArtworkMessage::LoadLarge(key)) => asked.push(key),
                _ => {}
            }
        }
        let app = &session.app;
        assert!(app.history.rows.is_empty());
        let words = panel(app);
        assert_eq!((&*words.title, &*words.subtitle), ("Song s9", "Band"));
        assert_eq!(words.facts, ["Record • 1998 • 1:40"]);
        assert_eq!(asked, ["of-s9"], "as a list: {as_list}");
        let _ = session.run(|app| app.show_all_plays());
        let _ = session.send(Message::NoOp);
        assert_ne!(panel(&session.app).title, "Song s9");
    }
}

/// The log came and its songs could not be read: the view says that it couldn't
/// load, and no "0 plays" stands beside that.
#[test]
fn a_log_whose_songs_could_not_be_read_has_no_count() {
    use crate::widgets::view_header::Counted;
    let counted = |app: &Nokkvi| {
        let data = app.history_toolbar_data(ToolbarRoom::line(1200.0, 38.0));
        data.base.counted
    };
    let mut app = app_with(&[]);
    app.history.load = HistoryLoad::Idle;
    let _ = app.handle_load_history();
    let generation = app.history.generation.current();
    let result = Ok(history_of(&TWO_DAYS).plays);
    let _ = app.handle_history_loader(HistoryLoaderMessage::Log { generation, result });
    let _ = app.handle_history_loader(HistoryLoaderMessage::Songs {
        generation,
        asked: vec!["s0".into(), "s1".into(), "s2".into()],
        result: Err(HistoryReadError::Other("502".into())),
    });
    let data = app.build_history_view_data(true, Default::default());
    let says = app.history_page.empty_text(&data);
    assert_eq!(says, "Couldn't load the history. Refresh to try again.");
    assert_eq!(counted(&app), Counted::Failed);
    // With plays on show they are counted, whatever failed since.
    app.history = history_of(&TWO_DAYS);
    app.history.load = HistoryLoad::Failed;
    assert_eq!(counted(&app), Counted::Whole);
}

/// A play of a song the server doesn't know has no row, and the song is asked
/// for once, not at every look at the log; a scan that brings it is another
/// matter.
#[test]
fn a_song_the_server_does_not_know_is_asked_for_once() {
    use crate::services::navidrome_sse::LibraryChange;
    let asked = |session: &Session| {
        let requests = session.server.requests().into_iter();
        (requests.filter(|r| r.path == "/api/song" && r.query.contains("id=s2"))).count()
    };
    let mut session = Session::answering(|request| match request.path.as_str() {
        "/api/song" => {
            let known = r#"[{"id": "s0", "title": "Song s0"}, {"id": "s1", "title": "Song s1"}]"#;
            Some(known.to_owned())
        }
        _ => logged(request),
    });
    session.app.current_view = View::History;
    load(&mut session);
    assert_eq!(rows(&session.app.history), ["9", "s0", "s1", "8", "s0"]);
    assert_eq!(asked(&session), 1);
    for _ in 0..3 {
        settle(&mut session, scrobbled("s0"));
    }
    assert_eq!(asked(&session), 1);
    let scanned = LibraryChange {
        song_ids: vec!["s2".to_owned()],
        album_ids: vec!["a1".to_owned()],
        ..LibraryChange::default()
    };
    settle(&mut session, Message::LibraryChanged(scanned));
    assert_eq!(asked(&session), 2);
}

/// Opened while the first load fills the log, the calendar says so and gives no
/// day a number, and counts by itself once all is here.
#[test]
fn a_calendar_opened_during_the_first_load_waits_for_its_end() {
    let mut session = session();
    let kept = session.send(Message::LoadHistory);
    let log = session.send(kept.into_iter().next().expect("nothing kept"));
    let songs = session.send(log.into_iter().next().expect("the log"));
    assert!(session.app.history.filling);
    let shown = |app: &Nokkvi| match &app.open_menu {
        Some(OpenMenu::Days { days, .. }) => {
            let plays = days.picker.plays();
            [8, 9].map(|day| plays.on(history_day(day).day))
        }
        menu => panic!("no calendar: {menu:?}"),
    };
    let _ = open_calendar(&mut session.app);
    assert_eq!(shown(&session.app), [None, None], "loading");

    let mut next = songs;
    while let Some(message) = next.pop() {
        next.extend(session.send(message));
    }
    assert!(!session.app.history.filling);
    assert_eq!(shown(&session.app), [Some(2), Some(2)]);
    let Some(OpenMenu::Days { days, .. }) = &session.app.open_menu else {
        panic!("closed");
    };
    let mut picker = days.picker.clone();
    let _ = picker.update(DayPickerMessage::Move(-40));
    assert_eq!(picker.cursor(), history_day(8), "the first day");
}

/// A load that fails leaves the calendar with what the list has.
#[test]
fn a_failed_load_ends_the_calendars_wait() {
    let mut app = app_with(&TWO_DAYS);
    app.history.load = HistoryLoad::Loading;
    app.history.filling = true;
    assert_eq!(open_calendar(&mut app).1, [None, None]);
    let generation = app.history.generation.current();
    let result = Err(HistoryReadError::Other("gone".to_owned()));
    let failed = HistoryLoaderMessage::Songs {
        generation,
        asked: Vec::new(),
        result,
    };
    let mut next = ready(app.handle_history_loader(failed));
    while let Some(message) = next.pop() {
        next.extend(ready(app.update(message)));
    }
    let Some(OpenMenu::Days { days, .. }) = &app.open_menu else {
        panic!("closed");
    };
    assert_eq!(days.picker.plays().on(history_day(9).day), Some(2));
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

// --- Plays that come while the view is open ---------------------------------

/// A server that has logged the first `plays` of a list that goes on: rows
/// `n0`, `n1`.. on the 9th after [`TWO_DAYS`].
fn growing(plays: &Arc<std::sync::atomic::AtomicI64>) -> Session {
    let plays = Arc::clone(plays);
    let mut session = Session::answering(move |request| {
        if request.path != "/api/scrobble" {
            let ids = (request.query.split('&'))
                .filter_map(|pair| pair.strip_prefix("id="))
                .map(|id| serde_json::json!({"id": id, "title": format!("Song {id}")}))
                .collect::<Vec<_>>();
            return (request.path == "/api/song").then(|| serde_json::Value::from(ids).to_string());
        }
        let row = |id: i64, song: String, at: i64| serde_json::json!({"id": id, "mediaFileId": song, "submissionTime": at});
        let new = plays.load(std::sync::atomic::Ordering::SeqCst);
        let rows: Vec<_> = (0..new)
            .rev()
            .map(|n| row(5 + n, format!("n{n}"), history_time(9) + 60 * (n + 1)))
            .chain(
                (TWO_DAYS.iter().zip([4, 3, 2, 1]))
                    .map(|((song, day), id)| row(id, (*song).to_owned(), history_time(*day) + id)),
            )
            .collect();
        Some(serde_json::Value::from(rows).to_string())
    });
    session.app.current_view = View::History;
    load(&mut session);
    session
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

fn scrobbled(song: &str) -> Message {
    let scrobbled = crate::app_message::ScrobbledSong {
        song_id: song.to_owned(),
        album_id: None,
        artist_id: None,
    };
    Message::Scrobble(crate::app_message::ScrobbleMessage::SubmissionResult {
        play: 0,
        result: Ok(scrobbled),
    })
}

/// A play lands on top while the user is further down, by each way it is
/// heard of: the cursor and the ticks stay on their plays.
#[test]
fn a_new_play_shows_and_moves_nobody_elses_row() {
    use crate::services::navidrome_sse::LibraryChange;
    let elsewhere = LibraryChange {
        song_ids: vec!["n0".to_owned()],
        album_ids: vec!["a1".to_owned()],
        ..LibraryChange::default()
    };
    for heard in [
        scrobbled("n0"),
        Message::LibraryChanged(elsewhere),
        slot(SlotListPageMessage::RefreshViewData),
    ] {
        let plays = Arc::new(std::sync::atomic::AtomicI64::new(0));
        let mut session = growing(&plays);
        aim(&mut session.app, 4);
        let list = &mut session.app.history_page.common.slot_list;
        list.selected_indices = [2, 5].into();
        list.anchor_index = Some(5);
        plays.store(1, std::sync::atomic::Ordering::SeqCst);

        let how = format!("{heard:?}");
        settle(&mut session, heard);
        let app = &session.app;
        assert_eq!(
            rows(&app.history),
            ["9", "n0", "s0", "s1", "8", "s0", "s2"],
            "{how}"
        );
        assert_eq!(app.history_page.common.slot_list.cursor(), 5, "{how}");
        let list = &app.history_page.common.slot_list;
        assert_eq!(list.selected_indices, [3, 6].into(), "{how}");
        assert_eq!(list.anchor_index, Some(6), "{how}");
    }
}

/// A star elsewhere names the song and nothing more: no look at the log.
#[test]
fn a_star_elsewhere_is_no_new_play() {
    use crate::services::navidrome_sse::LibraryChange;
    let plays = Arc::new(std::sync::atomic::AtomicI64::new(0));
    let mut session = growing(&plays);
    let (logs, songs) = (scrobble_reads(&session), song_reads(&session));
    let change = LibraryChange {
        song_ids: vec!["s1".to_owned()],
        ..LibraryChange::default()
    };
    settle(&mut session, Message::LibraryChanged(change));
    assert_eq!(scrobble_reads(&session), logs);
    assert_eq!(song_reads(&session), songs + 1, "s1 is read again");
}

/// At the very top the view stays there: the new play shows.
#[test]
fn at_the_top_a_new_play_shows() {
    let plays = Arc::new(std::sync::atomic::AtomicI64::new(0));
    let mut session = growing(&plays);
    plays.store(1, std::sync::atomic::Ordering::SeqCst);
    settle(&mut session, scrobbled("n0"));
    assert_eq!(session.app.history_page.common.slot_list.cursor(), 0);
    assert_eq!(rows(&session.app.history)[1], "n0");

    // The first play of a new day brings its day's line, which is on top now.
    let mut app = app_with(&TWO_DAYS);
    let mut plays = (*history_of(&[("s1", 10)]).plays).clone();
    plays[0].id = nokkvi_data::types::history::PlayId::Server(500);
    plays.extend(app.history.plays.iter().cloned());
    let generation = app.history.generation.current();
    let result = Ok(Some(Arc::new(plays)));
    let _ = app.handle_history_loader(HistoryLoaderMessage::News { generation, result });
    assert_eq!(rows(&app.history)[..3], ["10", "s1", "9"]);
    assert_eq!(app.history_page.common.slot_list.cursor(), 0);
}

/// `app` in the list look or in slots.
fn look(app: &mut Nokkvi, as_list: bool) {
    let lists = &mut app.settings.library_lists;
    lists.set(LibraryList::History, as_list);
    app.resync_slot_counts();
}

fn first_row(app: &Nokkvi) -> Option<usize> {
    let slots = &app.history_page.common.slot_list;
    let total = app.history.rows.len();
    (slots.first_on_show()).or_else(|| slots.slot_to_item_index(0, total))
}

/// The play the cursor is on.
fn play_at_cursor(app: &Nokkvi) -> Option<nokkvi_data::types::history::PlayId> {
    let total = app.history.rows.len();
    let row = app.history_page.common.get_center_item_index(total)?;
    let play = app.history.rows.get(row)?.play()?;
    Some(app.history.plays[play].id.clone())
}

/// The server logs a play of s0 on the 28th, on top of the others.
fn land(app: &mut Nokkvi, id: i64) {
    let mut log = (*history_of(&[("s0", 28)]).plays).clone();
    log[0].id = nokkvi_data::types::history::PlayId::Server(id);
    log.extend(app.history.plays.iter().cloned());
    news(app, log);
    app.resync_slot_counts();
}

/// While the first row is in sight every new play shows, however the cursor got
/// where it is, and the cursor stays on its play. Scrolled out of sight, the
/// rows stand still.
#[test]
fn new_plays_show_while_the_first_row_is_in_sight() {
    let plays: Vec<_> = (0..120).map(|n| ("s0", 28 - n / 6)).collect();
    let picked = |app: &mut Nokkvi| drop(app.jump_to_history_day(history_day(28)));
    let stepped = |app: &mut Nokkvi| {
        let centre = app.history_page.common.slot_list.slot_count / 2;
        for _ in 0..centre {
            let _ = app.update(slot(SlotListPageMessage::NavigateDown));
        }
    };
    let clicked = |app: &mut Nokkvi| click(app, 3, iced::keyboard::Modifiers::default());
    type Way<'a> = (&'a str, &'a dyn Fn(&mut Nokkvi));
    let ways: [Way<'_>; 3] = [
        ("picked", &picked),
        ("stepped", &stepped),
        ("clicked", &clicked),
    ];
    for as_list in [false, true] {
        for (how, way) in ways {
            let mut app = app_with(&plays);
            look(&mut app, as_list);
            way(&mut app);
            app.resync_slot_counts();
            let on = play_at_cursor(&app);
            assert!(on.is_some(), "precondition");
            for n in 0..30 {
                land(&mut app, 500 + n);
                let said = format!("{how}, list {as_list}, play {n}");
                assert_eq!(first_row(&app), Some(0), "{said}");
                assert_eq!(play_at_cursor(&app), on, "{said}");
                assert_eq!(app.history_page.common.activation_batch(), None, "{said}");
            }
            // The next step goes on from the cursor, and shows it.
            let row = app.history_page.common.slot_list.cursor();
            let _ = app.update(slot(SlotListPageMessage::NavigateDown));
            app.resync_slot_counts();
            let slots = &app.history_page.common.slot_list;
            assert_eq!(slots.cursor(), row + 1, "{how}, list {as_list}");
            let total = app.history.rows.len();
            assert!(slots.shows_item(row + 1, total), "{how}, list {as_list}");
        }
        let mut app = app_with(&plays);
        look(&mut app, as_list);
        let _ = app.jump_to_history_day(history_day(20));
        app.resync_slot_counts();
        let first = first_row(&app).expect("a row");
        assert!(first > 0, "precondition");
        land(&mut app, 500);
        assert_eq!(first_row(&app), Some(first + 1), "list {as_list}");
    }
}

/// A tick is no cursor's marker, whatever row it is on.
#[test]
fn a_new_play_on_top_leaves_a_lone_tick() {
    let plays: Vec<_> = (0..120).map(|n| ("s0", 28 - n / 6)).collect();
    for ticked in [2, 0] {
        let mut app = app_with(&plays);
        let centre = app.history_page.common.slot_list.slot_count / 2;
        aim(&mut app, centre);
        let row = centre - ticked;
        let _ = app.update(slot(SlotListPageMessage::SelectionToggle(row)));
        for id in 500..530 {
            land(&mut app, id);
        }
        let _ = app.update(slot(SlotListPageMessage::NavigateDown));
        let batch = app.history_page.common.activation_batch();
        assert_eq!(batch, Some(vec![row + 30]), "{ticked}");
    }
}

fn search(app: &mut Nokkvi, query: &str) {
    let query = SlotListPageMessage::SearchQueryChanged(query.to_owned());
    let _ = app.update(slot(query));
    app.resync_slot_counts();
}

/// Enter after a search plays the first hit: on the heading of its day, where
/// the cursor was, it folded the day and hid what was found.
#[test]
fn a_search_starts_on_its_first_hit() {
    for as_list in [false, true] {
        let mut app = app_with(&TWO_DAYS);
        look(&mut app, as_list);
        search(&mut app, "song s2");
        assert_eq!(rows(&app.history), ["8", "s2"]);
        assert_eq!(cursor(&app).as_deref(), Some("s2"), "list {as_list}");
        assert_eq!(first_row(&app), Some(0), "its day shows");
        let enter = HistoryMessage::SlotList(SlotListPageMessage::ActivateCenter(false));
        let does = app.history_page.update(enter, &app.history);
        assert!(matches!(does, HistoryAction::PlayFrom(1, _)), "{does:?}");
        search(&mut app, "zz");
        assert!(app.history.rows.is_empty());
    }
}

/// A search that is cleared leads back: to the play the cursor was moved to
/// among the hits, else to where the view stood, also when the log grew
/// meanwhile.
#[test]
fn a_cleared_search_leads_back() {
    let names: Vec<String> = (0..120).map(|n| format!("s{n}")).collect();
    let plays: Vec<_> = (names.iter().enumerate())
        .map(|(n, name)| (name.as_str(), 28 - n as i64 / 6))
        .collect();
    for as_list in [false, true] {
        let start = || {
            let mut app = app_with(&plays);
            look(&mut app, as_list);
            let _ = app.jump_to_history_day(history_day(17));
            app.resync_slot_counts();
            let _ = app.update(slot(SlotListPageMessage::NavigateDown));
            app.resync_slot_counts();
            app
        };
        let stands = |app: &Nokkvi| {
            let first = first_row(app).expect("a row");
            (rows(&app.history)[first].clone(), cursor(app))
        };
        // Typed letter by letter, and cleared.
        let mut app = start();
        let stood = stands(&app);
        for query in ["s", "s1", "s11", ""] {
            search(&mut app, query);
        }
        assert_eq!(stands(&app), stood, "list {as_list}");

        // To the pixel, with the cursor at the bottom and the first row half
        // under its day.
        let mut app = start();
        for _ in 0..60 {
            let _ = app.update(slot(SlotListPageMessage::NavigateDown));
            app.resync_slot_counts();
        }
        let y = |app: &Nokkvi| {
            let slots = &app.history_page.common.slot_list;
            (slots.list()).map(|list| list.viewport().shown_at(slots.cursor()))
        };
        let stood = (stands(&app), y(&app));
        search(&mut app, "s11");
        search(&mut app, "");
        assert_eq!((stands(&app), y(&app)), stood, "list {as_list}");

        // A play that came in meanwhile moves nothing.
        let mut app = start();
        let stood = stands(&app);
        search(&mut app, "s11");
        land(&mut app, 500);
        search(&mut app, "");
        assert_eq!(stands(&app), stood, "list {as_list}");

        // Moved among the hits: s11, s110 to s119.
        search(&mut app, "s11");
        for _ in 0..3 {
            let _ = app.update(slot(SlotListPageMessage::NavigateDown));
        }
        let on = cursor(&app).expect("a hit");
        assert!(on.starts_with("s11"), "precondition: {on}");
        search(&mut app, "");
        assert_eq!(cursor(&app), Some(on));
        let slots = &app.history_page.common.slot_list;
        assert!(slots.shows_item(slots.cursor(), app.history.rows.len()));

        // A click chooses the first hit too.
        let mut app = start();
        search(&mut app, "s11");
        click(&mut app, 1, iced::keyboard::Modifiers::default());
        search(&mut app, "");
        assert_eq!(cursor(&app).as_deref(), Some("s11"));

        // From the top it leads to the top, where new plays show.
        let mut app = app_with(&plays);
        look(&mut app, as_list);
        search(&mut app, "s11");
        search(&mut app, "");
        assert_eq!((first_row(&app), stands(&app).0), (Some(0), "28".into()));
        assert_eq!(app.history_page.common.slot_list.cursor(), 0);
    }
}

/// Show Plays picked under a search gives the search back, on the same play;
/// cleared then, it leaves that play in sight.
#[test]
fn show_plays_gives_the_search_back() {
    let plays: Vec<_> = (0..120)
        .map(|n| (["s0", "s1", "s2"][n % 3], 28 - n as i64 / 6))
        .collect();
    let mut app = app_with(&plays);
    search(&mut app, "song s1");
    show_plays(&mut app, 4);
    assert_eq!(app.history_page.common.search_query, "");
    let on = play_at_cursor(&app);
    // A search in there is one of its own.
    search(&mut app, "zz");
    search(&mut app, "");
    assert_eq!(play_at_cursor(&app), on);
    let _ = app.update(slot(SlotListPageMessage::NavigateDown));
    let on = play_at_cursor(&app);
    let _ = app.update(Message::Hotkey(HotkeyMessage::ClearSearch));
    assert!(app.history.one_song().is_none());
    assert_eq!(app.history_page.common.search_query, "song s1");
    assert_eq!(app.history.shown.len(), 40);
    assert_eq!(play_at_cursor(&app), on);
    search(&mut app, "");
    assert_eq!(app.history.shown.len(), 120);
    assert_eq!(play_at_cursor(&app), on);

    // From another view there was no search to come back to.
    search(&mut app, "song s1");
    app.current_view = View::Songs;
    let _ = app.show_plays_of(plays_of("s2"));
    let _ = app.show_all_plays();
    assert_eq!(app.history_page.common.search_query, "");
}

/// Show Plays starts on the song's newest play. Left without a move there, it
/// leads back to where it was picked, a year further down, and not to that one;
/// after a move, to the play moved to.
#[test]
fn show_plays_of_an_old_play_leads_back_to_it() {
    let plays: Vec<_> = (0..120)
        .map(|n| (["s0", "s1", "s2"][n % 3], 28 - n as i64 / 6))
        .collect();
    for query in ["", "song s1"] {
        let mut app = app_with(&plays);
        search(&mut app, query);
        let row = app.history.rows.len() - 10;
        aim(&mut app, row);
        let was = (play_at_cursor(&app), first_row(&app));
        show_plays(&mut app, row);
        assert_ne!(play_at_cursor(&app), was.0, "the newest one");

        let _ = app.update(Message::Hotkey(HotkeyMessage::ClearSearch));
        assert_eq!(app.history_page.common.search_query, query);
        assert_eq!((play_at_cursor(&app), first_row(&app)), was, "{query:?}");

        // A search in there, cleared again, is no move.
        show_plays(&mut app, row);
        search(&mut app, "zz");
        search(&mut app, "");
        let _ = app.show_all_plays();
        assert_eq!((play_at_cursor(&app), first_row(&app)), was, "{query:?}");

        show_plays(&mut app, row);
        let _ = app.update(slot(SlotListPageMessage::NavigateDown));
        let on = play_at_cursor(&app);
        let _ = app.show_all_plays();
        assert_eq!(play_at_cursor(&app), on, "{query:?}");
    }
}

/// One Escape leaves Show Plays after a click too: the first one only took a
/// mark away that nobody sees. Ticks still go first.
#[test]
fn one_escape_leaves_show_plays_after_a_click() {
    let escape = || Message::Hotkey(HotkeyMessage::ClearSearch);
    let mut app = app_with(&TWO_DAYS);
    show_plays(&mut app, 1);
    click(&mut app, 3, iced::keyboard::Modifiers::default());
    let _ = app.update(escape());
    assert!(app.history.one_song().is_none());

    show_plays(&mut app, 1);
    let _ = app.update(slot(SlotListPageMessage::SelectionToggle(3)));
    let _ = app.update(escape());
    assert!(app.history.one_song().is_some(), "the tick went");
    let _ = app.update(escape());
    assert!(app.history.one_song().is_none());
}

/// Away from the view nothing is asked; coming back asks once, and what came
/// is written to disk when the view is left.
#[test]
fn plays_are_looked_for_on_coming_back() {
    let plays = Arc::new(std::sync::atomic::AtomicI64::new(0));
    let mut session = growing(&plays);
    let switch = |view| Message::Navigation(NavigationMessage::SwitchView(view));
    let _ = session.follow(switch(View::Albums));
    let read = scrobble_reads(&session);
    plays.store(1, std::sync::atomic::Ordering::SeqCst);
    settle(&mut session, scrobbled("n0"));
    assert_eq!(scrobble_reads(&session), read, "nobody is looking");

    settle(&mut session, switch(View::History));
    assert_eq!(scrobble_reads(&session), read + 1);
    assert_eq!(rows(&session.app.history)[1], "n0");
    let kept = |session: &Session| {
        let kept = session.ask(async |shell| shell.kept_history().await);
        kept.expect("a store").expect("a kept log").scrobbles.len()
    };
    assert_eq!(kept(&session), 4, "not written at every play");
    let _ = session.follow(switch(View::Albums));
    assert_eq!(kept(&session), 5);
}

/// In slots a click marks a row without scrolling, and rows that come in leave
/// both the slots and the marked row where they are.
#[test]
fn rows_that_come_in_leave_the_slots_and_the_marked_row() {
    let days: Vec<(String, i64)> = (0..60).map(|n| (format!("s{n}"), 9)).collect();
    let days: Vec<(&str, i64)> = days
        .iter()
        .map(|(song, day)| (song.as_str(), *day))
        .collect();
    let mut app = app_with(&days);
    aim(&mut app, 30);
    let click = SlotListPageMessage::SetOffset(33, iced::keyboard::Modifiers::default());
    let _ = app.update(slot(click));
    assert_eq!(cursor(&app).as_deref(), Some("s32"));
    let list = &app.history_page.common.slot_list;
    let centre = rows(&app.history)[list.viewport_offset].clone();
    assert_eq!(centre, "s29", "the click scrolled nothing");

    let mut log = history_of(&[("s99", 9)]);
    let mut plays = (*log.plays).clone();
    plays[0].id = nokkvi_data::types::history::PlayId::Server(500);
    plays.extend(app.history.plays.iter().cloned());
    app.history.songs.extend(log.songs.drain());
    let generation = app.history.generation.current();
    let result = Ok(Some(Arc::new(plays)));
    let _ = app.handle_history_loader(HistoryLoaderMessage::News { generation, result });
    let list = &app.history_page.common.slot_list;
    assert_eq!(rows(&app.history)[list.viewport_offset], centre);
    assert_eq!(cursor(&app).as_deref(), Some("s32"));
    assert!(app.history_page.common.activation_batch().is_none());
}

/// Right-click on `row`.
fn open_row_menu(app: &mut Nokkvi, row: usize) {
    let menu = OpenMenu::Context {
        id: crate::app_message::ContextMenuId::LibraryRow {
            view: View::History,
            item_index: row,
        },
        position: iced::Point::ORIGIN,
    };
    let _ = app.update(Message::History(HistoryMessage::SetOpenMenu(Some(menu))));
}

/// The row the open menu hangs from, by what it says.
fn menu_on(app: &Nokkvi) -> Option<String> {
    let row = app.history_menu_row()?;
    rows(&app.history).get(row).cloned()
}

/// The log becomes `plays`, as a look for news answers it.
fn news(app: &mut Nokkvi, plays: Vec<Play>) {
    let generation = app.history.generation.current();
    let result = Ok(Some(Arc::new(plays)));
    let _ = app.handle_history_loader(HistoryLoaderMessage::News { generation, result });
}

/// The log with a play of `song` on the 9th on top.
fn one_more(app: &mut Nokkvi, song: &str) -> Vec<Play> {
    let mut log = history_of(&[(song, 9)]);
    let mut plays = (*log.plays).clone();
    plays[0].id = nokkvi_data::types::history::PlayId::Server(500);
    plays.extend(app.history.plays.iter().cloned());
    app.history.songs.extend(log.songs.drain());
    plays
}

/// An open row menu stays on its play when rows come in or go, and closes only
/// with it: closed under the pointer, the click meant for it played a row.
#[test]
fn a_row_menu_follows_its_play() {
    let plays = [("s0", 9), ("s1", 9), ("s2", 9), ("s3", 8), ("s4", 8)];
    for (row, on) in [(1, "s0"), (2, "s1"), (4, "8"), (5, "s3")] {
        let mut app = app_with(&plays);
        open_row_menu(&mut app, row);
        assert_eq!(menu_on(&app).as_deref(), Some(on));
        let more = one_more(&mut app, "s9");
        news(&mut app, more);
        assert_eq!(rows(&app.history)[..3], ["9", "s9", "s0"]);
        assert_eq!(menu_on(&app).as_deref(), Some(on), "one came in");
        // Then the third play of the 9th goes: s2's place is another's.
        let mut fewer = (*app.history.plays).clone();
        fewer.remove(3);
        news(&mut app, fewer);
        assert_eq!(menu_on(&app).as_deref(), Some(on), "one went");
    }
    let mut app = app_with(&plays);
    open_row_menu(&mut app, 3);
    let mut fewer = (*app.history.plays).clone();
    fewer.remove(2);
    news(&mut app, fewer);
    assert!(app.open_menu.is_none(), "its own play is gone");
}

/// What is picked in the menu is for the play it was opened on, also when the
/// pick was made on rows drawn before others came in.
#[test]
fn a_picked_entry_is_for_the_play_the_menu_was_opened_on() {
    let mut app = app_with(&TWO_DAYS);
    open_row_menu(&mut app, 2);
    let more = one_more(&mut app, "s9");
    news(&mut app, more);
    let pick = Message::History(HistoryMessage::MenuPick(LibraryContextEntry::ShowPlays));
    let _ = app.update(pick);
    let of = app
        .history
        .one_song()
        .and_then(|of| of.whose.song().map(str::to_owned));
    assert_eq!(of.as_deref(), Some("s1"));

    // With its play gone there is nothing left to pick for.
    let mut app = app_with(&TWO_DAYS);
    open_row_menu(&mut app, 2);
    let mut fewer = (*app.history.plays).clone();
    fewer.remove(1);
    news(&mut app, fewer);
    let _ = app.update(Message::History(HistoryMessage::MenuPick(
        LibraryContextEntry::ShowPlays,
    )));
    assert!(app.history.one_song().is_none());
}

/// Under an open menu the rows on screen stand still at the very top too: a
/// row that slid out at the bottom took its menu with it.
#[test]
fn rows_stand_still_under_a_menu_on_the_last_row_in_sight() {
    let plays: Vec<(String, i64)> = (0..60).map(|n| (format!("s{n}"), 9)).collect();
    let plays: Vec<(&str, i64)> = (plays.iter()).map(|(s, day)| (s.as_str(), *day)).collect();
    for as_list in [false, true] {
        let mut app = app_with(&plays);
        app.settings
            .library_lists
            .set(LibraryList::History, as_list);
        app.resync_slot_counts();
        let total = app.history.rows.len();
        let slots = &app.history_page.common.slot_list;
        let last = match slots.list() {
            Some(list) => list.viewport().visible_items().end - 1,
            None => slots
                .slot_to_item_index(slots.slot_count - 1, total)
                .expect("a row"),
        };
        open_row_menu(&mut app, last);
        let on = menu_on(&app);
        let more = one_more(&mut app, "s99");
        news(&mut app, more);
        app.resync_slot_counts();
        assert_eq!(menu_on(&app), on);
        let row = app.history_menu_row().expect("open");
        let slots = &app.history_page.common.slot_list;
        assert_eq!(row, last + 1);
        assert!(slots.shows_item(row, total + 1), "list: {as_list}");
        assert_eq!(slots.cursor(), 0, "the cursor stays, list: {as_list}");
    }
}

/// A search or a fold is the user's own next step: the menu goes with the rows
/// it was opened over.
#[test]
fn a_row_menu_closes_when_the_user_changes_the_rows() {
    for step in [
        slot(SlotListPageMessage::SearchQueryChanged("s1".to_owned())),
        Message::History(HistoryMessage::ExpandCenter),
    ] {
        let mut app = app_with(&TWO_DAYS);
        open_row_menu(&mut app, 2);
        let how = format!("{step:?}");
        let _ = app.update(step);
        assert!(app.open_menu.is_none(), "{how}");
    }
}

/// A song kept from an earlier run is read again once, when it shows, and what
/// changed here meanwhile is not taken back.
#[test]
fn kept_songs_on_show_are_read_again_once() {
    let mut session = Session::answering(|request| {
        (request.path == "/api/song").then(|| {
            let rows: Vec<_> = ["s0", "s1", "s2"]
                .iter()
                .filter(|id| request.query.contains(&format!("id={id}")))
                .map(|id| serde_json::json!({"id": id, "title": "Renamed", "rating": 4}))
                .collect();
            serde_json::Value::from(rows).to_string()
        })
    });
    session.app.current_view = View::History;
    session.app.history = history_of(&TWO_DAYS);
    session.app.history.songs_due = true;
    let answer = session.send(Message::NoOp);
    assert_eq!(song_reads(&session), 1);
    let rate = HotkeyMessage::SongRatingUpdated("s1".into(), 2);
    let _ = session.send(Message::Hotkey(rate));
    for message in answer {
        let _ = session.send(message);
    }
    let song = |id: &str| {
        let song = &session.app.history.songs[id].song;
        (song.title.clone(), song.rating)
    };
    assert_eq!(song("s0"), ("Renamed".to_owned(), Some(4)));
    assert_eq!(song("s1"), ("Song s1".to_owned(), Some(2)));
    session.app.history.songs_due = true;
    let _ = session.send(Message::NoOp);
    assert_eq!(song_reads(&session), 1);
}

/// A song server whose answers name what `now` counts as title and rating.
fn counting(now: &Arc<std::sync::atomic::AtomicI64>) -> Session {
    let now = Arc::clone(now);
    let mut session = Session::answering(move |request| {
        let read = now.load(std::sync::atomic::Ordering::SeqCst);
        (request.path == "/api/song").then(|| {
            let rows: Vec<_> = (request.query.split('&'))
                .filter_map(|pair| pair.strip_prefix("id="))
                .map(|id| serde_json::json!({"id": id, "title": format!("Read {read}"), "rating": read}))
                .collect();
            serde_json::Value::from(rows).to_string()
        })
    });
    session.app.current_view = View::History;
    session
}

/// Two checks of one song on their way: the newer one's answer is taken, in
/// whichever order they come.
#[test]
fn the_older_of_two_checks_never_wins() {
    use crate::services::navidrome_sse::LibraryChange;
    let now = Arc::new(std::sync::atomic::AtomicI64::new(3));
    let mut session = counting(&now);
    session.app.history = history_of(&[("s1", 9)]);
    session.app.history.songs_due = true;
    let older = session.send(Message::NoOp);
    let rate = HotkeyMessage::SongRatingUpdated("s1".into(), 5);
    let _ = session.send(Message::Hotkey(rate));
    now.store(5, std::sync::atomic::Ordering::SeqCst);
    let change = LibraryChange {
        song_ids: vec!["s1".to_owned()],
        ..LibraryChange::default()
    };
    let newer = session.send(Message::LibraryChanged(change));
    assert_eq!(song_reads(&session), 2);
    let checked = |message: &Message| matches!(message, Message::HistoryLoader(_));
    for (answer, title) in [(older, "Song s1"), (newer, "Read 5")] {
        assert!(answer.iter().any(checked));
        for message in answer.into_iter().filter(checked) {
            let _ = session.send(message);
        }
        let song = &session.app.history.songs["s1"].song;
        assert_eq!((song.title.as_str(), song.rating), (title, Some(5)));
    }
}

/// A play counted here says nothing of the song's stars on the server: it is
/// still read again, and there is nothing to write to disk.
#[test]
fn a_counted_play_leaves_the_song_to_be_checked() {
    let now = Arc::new(std::sync::atomic::AtomicI64::new(4));
    let mut session = counting(&now);
    session.app.history = history_of(&[("s1", 9)]);
    let counted = HotkeyMessage::SongPlayCountIncremented("s1".into());
    let _ = session.send(Message::Hotkey(counted));
    assert!(!session.app.history.unsaved, "never per play");
    session.app.history.songs_due = true;
    for message in session.send(Message::NoOp) {
        let _ = session.send(message);
    }
    assert_eq!(session.app.history.songs["s1"].song.rating, Some(4));
}

/// The song of a new play could not be read: the next look for news asks for it
/// again, though the log has nothing new by then.
#[test]
fn a_new_plays_song_that_could_not_be_read_is_asked_for_again() {
    let away = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut session = {
        let away = Arc::clone(&away);
        Session::answering(move |request| match request.path.as_str() {
            "/api/scrobble" => {
                let row = serde_json::json!({"id": 9, "mediaFileId": "n0", "submissionTime": history_time(9) + 60});
                let mut rows = vec![row];
                let held = serde_json::from_str::<Vec<serde_json::Value>>(&logged(request)?);
                rows.extend(held.expect("rows"));
                Some(serde_json::Value::from(rows).to_string())
            }
            "/api/song" if away.load(std::sync::atomic::Ordering::SeqCst) => Some("no".to_owned()),
            "/api/song" => Some(r#"[{"id": "n0", "title": "Song n0"}]"#.to_owned()),
            _ => None,
        })
    };
    session.app.current_view = View::History;
    session.app.history = history_of(&TWO_DAYS);
    away.store(true, std::sync::atomic::Ordering::SeqCst);
    settle(&mut session, scrobbled("n0"));
    assert_eq!(session.app.history.plays.len(), 5);
    assert_eq!(rows(&session.app.history)[1], "s0", "not read");
    away.store(false, std::sync::atomic::Ordering::SeqCst);
    settle(&mut session, scrobbled("n0"));
    assert_eq!(rows(&session.app.history)[1], "n0");
}

/// Nor is it lost when the other log came on show while it was read, which
/// drops the answer.
#[test]
fn a_new_plays_song_is_asked_for_again_after_a_change_of_source() {
    use nokkvi_data::types::history::HistorySource;
    let plays = Arc::new(std::sync::atomic::AtomicI64::new(0));
    let mut session = growing(&plays);
    let history = &mut session.app.history;
    let mut log = history.plays.to_vec();
    log.insert(0, history_of(&[("n0", 9)]).plays[0].clone());
    history.take_log(Arc::new(log));
    history.news_running = true;
    assert_eq!(history.next_songs(), ["n0"], "on its way");
    history.show_source(HistorySource::ListenBrainz, 0);
    history.show_source(HistorySource::Server, 0);
    let generation = history.generation.current();
    let result = Ok(None);
    let news = HistoryLoaderMessage::News { generation, result };
    settle(&mut session, Message::HistoryLoader(news));
    assert!(session.app.history.songs.contains_key("n0"));
}

/// A Refresh that failed doesn't end the live view: the next play reads the
/// log again.
#[test]
fn a_play_after_a_failed_refresh_shows() {
    let plays = Arc::new(std::sync::atomic::AtomicI64::new(0));
    let mut session = growing(&plays);
    session.app.history.load = HistoryLoad::Failed;
    plays.store(1, std::sync::atomic::Ordering::SeqCst);
    settle(&mut session, scrobbled("n0"));
    assert_eq!(rows(&session.app.history)[1], "n0");
    assert_eq!(session.app.history.load, HistoryLoad::Ready);
}

// --- The cover pane ---------------------------------------------------------

fn panel(app: &Nokkvi) -> crate::state::PanelText {
    app.history.panel().expect("words").clone()
}

/// The pane says what the log knows of the play at the cursor, and follows it.
#[test]
fn the_cover_pane_tells_a_plays_story() {
    use nokkvi_data::types::history_facts::{date_text, moment_text};
    let mut app = app_with(&[("s0", 9), ("s1", 9), ("s0", 8), ("s0", 7)]);
    app.history.update_song("s0", |song| {
        song.album = "Record".into();
        song.year = Some(1999);
        song.duration = 230;
    });
    aim(&mut app, 1);
    let _ = app.update(Message::NoOp);
    let (old, first) = (app.history.plays[2].at, app.history.plays[3].at);
    let today = nokkvi_data::types::history::Day::today();
    let words = panel(&app);
    assert_eq!(
        (words.title.as_str(), words.subtitle.as_str()),
        ("Song s0", "Band")
    );
    assert_eq!(
        words.facts,
        [
            "Record • 1999 • 3:50".to_owned(),
            format!("3 plays • First: {}", date_text(first)),
        ]
    );
    let before = [old, first].map(|at| moment_text(at, today)).join(" • ");
    assert_eq!(words.before, Some(format!("Before this: {before}")));

    // An only play has no other to tell of.
    let _ = app.update(slot(SlotListPageMessage::NavigateDown));
    let words = panel(&app);
    assert_eq!(words.title, "Song s1");
    assert_eq!(words.facts.last().map(String::as_str), Some("1 play"));
    assert_eq!(words.before, None);
}

/// A day shows its newest play's cover, or the newest that has one, under its
/// own name.
#[test]
fn the_cover_pane_names_a_day() {
    let mut app = app_with(&TWO_DAYS);
    let cover = |app: &mut Nokkvi, id: &str| {
        app.history
            .update_song(id, |song| song.album_id = Some(format!("of-{id}")));
    };
    for id in ["s0", "s1", "s2"] {
        app.history.update_song(id, |song| song.album_id = None);
    }
    cover(&mut app, "s1");
    let _ = app.update(Message::NoOp);
    let words = panel(&app);
    assert_eq!(words.facts, ["2 plays"]);
    assert_eq!((words.subtitle.as_str(), words.before), ("", None));
    let shown = |app: &Nokkvi| app.history.cover_song_at(0).map(|song| song.id.clone());
    assert_eq!(shown(&app).as_deref(), Some("s1"));
    cover(&mut app, "s0");
    assert_eq!(shown(&app).as_deref(), Some("s0"));
}

/// Rows that change under the cursor bring the cover of the row it is on then,
/// in both looks: a fold, a day taken in the calendar, Show Plays and back.
#[test]
fn whatever_moves_the_cursor_asks_for_its_cover() {
    use crate::app_message::ArtworkMessage;
    for as_list in [true, false] {
        let mut session = Session::start();
        let app = &mut session.app;
        app.current_view = View::History;
        app.window.width = 1600.0;
        app.window.height = 900.0;
        app.history = history_of(&TWO_DAYS);
        for id in ["s0", "s1", "s2"] {
            (app.history).update_song(id, |song| song.album_id = Some(format!("of-{id}")));
        }
        app.settings
            .library_lists
            .set(LibraryList::History, as_list);
        app.resync_slot_counts();
        for (does, cover) in [
            (HistoryMessage::JumpToDay(history_day(8)), "of-s0"),
            (HistoryMessage::ToggleSection(0), "of-s0"),
            (HistoryMessage::ContextMenuAction(3, SHOW_PLAYS), "of-s2"),
            // Back where the cursor was as Show Plays was picked.
            (HistoryMessage::ShowAllPlays, "of-s0"),
        ] {
            let how = format!("{does:?}, as list {as_list}");
            let sent = session.send(Message::History(does));
            let asked = sent.iter().any(|message| {
                matches!(message, Message::Artwork(ArtworkMessage::LoadLarge(key)) if key == cover)
            });
            assert!(asked, "{how}: {sent:?}");
        }
    }
}

/// A run names its album, and says when it was played.
#[test]
fn the_cover_pane_names_a_run() {
    use nokkvi_data::types::history::{clock_text, day_label};
    let mut app = app_with_a_run();
    let _ = app.update(Message::History(HistoryMessage::ShowRuns(true)));
    aim(&mut app, 2);
    let _ = app.update(Message::NoOp);
    let words = panel(&app);
    let named = (words.title.as_str(), words.subtitle.as_str());
    assert_eq!(named, ("Album a1", "Band"));
    let day = day_label(app.history.day_at(2).expect("its day"), Day::today()).0;
    let (first, last) = (&app.history.plays[3], &app.history.plays[1]);
    let (from, until) = (clock_text(first.at), clock_text(last.at));
    let when = format!("{day}, {from} to {until}");
    assert_eq!(words.facts, ["3 plays in a row".to_owned(), when]);
}

/// Every move of the slots asks for the covers now on show, also where the
/// cursor rests on a row that has none of its own.
#[test]
fn a_move_onto_a_row_without_a_cover_still_asks_for_the_others() {
    let mut app = app_with(&TWO_DAYS);
    app.history.update_song("s0", |song| song.album_id = None);
    let down = HistoryMessage::SlotList(SlotListPageMessage::NavigateDown);
    let action = app.history_page.update(down, &app.history);
    assert!(
        matches!(action, HistoryAction::CursorMoved(None)),
        "{action:?}"
    );
}

/// The Plays column counts the log, like the pane beside it, not the server's
/// own count, which also has the plays from before there was a log.
#[tokio::test]
async fn the_plays_column_counts_the_log() {
    let mut app = app_with(&TWO_DAYS);
    app.history
        .update_song("s0", |song| song.play_count = Some(77));
    app.settings.library_lists.set(LibraryList::History, true);
    use crate::update::list_target::ListTarget as _;
    let items = crate::update::history::HistoryTarget::items(&app);
    assert_eq!(
        items.iter().map(|item| item.plays).collect::<Vec<_>>(),
        [0, 2, 1, 0, 2, 1]
    );
}

/// While the first load fills the log its count is not the whole.
#[test]
fn the_count_says_that_the_first_load_still_runs() {
    use crate::widgets::view_header::{Counted, ToolbarRoom};
    let says = |app: &Nokkvi| {
        let room = ToolbarRoom::header(400.0, false);
        app.history_toolbar_data(room).base.counted == Counted::StillFilling
    };
    let mut session = session();
    let kept = session.send(Message::LoadHistory);
    let log = session.send(kept.into_iter().next().expect("nothing kept"));
    assert!(says(&session.app));
    let mut next = log;
    while let Some(message) = next.pop() {
        if matches!(message, Message::HistoryLoader(_)) {
            next.extend(session.send(message));
        }
    }
    assert!(!says(&session.app));
    // A later one replaces rows that are all there.
    let _ = session.send(Message::LoadHistory);
    assert!(!says(&session.app));
}

// --- Dragging into the queue ------------------------------------------------

/// A play dragged from a History pane lands in the queue, a day's line brings
/// its plays, and rows that come in under the drag don't change what is held.
#[test]
fn a_play_and_a_day_drag_into_the_queue() {
    use crate::app_message::CrossPaneDragMessage as Drag;
    for (row, moves, lands) in [
        (2, false, &["s1"][..]),
        (3, false, &["s2", "s0"]),
        (2, true, &["s1"]),
    ] {
        let mut session = Session::start();
        session.queue(2, 0);
        let before = session.queued();
        let app = &mut session.app;
        app.window.width = 1600.0;
        app.window.height = 900.0;
        two_panes(app);
        app.history = history_of(&TWO_DAYS);
        app.resync_slot_counts();
        let over = |item_index, items_len| Some(over(item_index, items_len));
        app.history_page.common.slot_list.hovered_slot = over(row, 6);
        let drag = |message| Message::CrossPaneDrag(message);
        let _ = session.send(drag(Drag::Moved(iced::Point::new(10.0, 10.0))));
        let _ = session.send(drag(Drag::Pressed));
        let _ = session.send(drag(Drag::Moved(iced::Point::new(60.0, 10.0))));
        assert!(session.app.cross_pane_drag.active.is_some(), "row {row}");
        if moves {
            let mut log = history_of(&[("s9", 9)]);
            let mut plays = (*log.plays).clone();
            plays[0].id = nokkvi_data::types::history::PlayId::Server(500);
            plays.extend(session.app.history.plays.iter().cloned());
            session.app.history.songs.extend(log.songs.drain());
            let generation = session.app.history.generation.current();
            let result = Ok(Some(Arc::new(plays)));
            let _ = session.send(Message::HistoryLoader(HistoryLoaderMessage::News {
                generation,
                result,
            }));
            assert_eq!(session.app.history.rows.len(), 7);
        }
        let ghost = session.app.drag_preview_row().expect("a ghost").title;
        assert_eq!(ghost == "Song s1", row == 2, "{ghost}");
        session.app.history_page.common.slot_list.hovered_slot = None;
        session.app.queue_page.common.slot_list.hovered_slot = over(1, before.len());
        let _ = session.follow(drag(Drag::Released));
        let mut wanted = before;
        wanted.splice(1..1, lands.iter().map(|id| (*id).to_owned()));
        assert_eq!(session.queued(), wanted, "row {row}, moves {moves}");
    }
}

/// A History pane beside the queue of two, with `row` picked up.
fn dragging(plays: &[(&str, i64)], row: usize) -> Session {
    use crate::app_message::CrossPaneDragMessage as Drag;
    let mut session = Session::start();
    session.queue(2, 0);
    let app = &mut session.app;
    app.window.width = 1600.0;
    app.window.height = 900.0;
    two_panes(app);
    app.history = history_of(plays);
    app.resync_slot_counts();
    app.history_page.common.slot_list.hovered_slot = Some(over(row, app.history.rows.len()));
    let at = |x| iced::Point::new(x, 10.0);
    for step in [Drag::Moved(at(10.0)), Drag::Pressed, Drag::Moved(at(60.0))] {
        let _ = session.send(Message::CrossPaneDrag(step));
    }
    assert!(session.app.cross_pane_drag.active.is_some());
    session.app.history_page.common.slot_list.hovered_slot = None;
    session
}

/// The pointer on `item_index` of a few rows, which fill the slots from the top.
fn over(item_index: usize, items_len: usize) -> crate::widgets::HoveredSlot {
    crate::widgets::HoveredSlot::Item {
        slot_index: item_index,
        item_index,
        items_len,
    }
}

/// A drop that adds nothing leaves no place behind for the next add.
#[test]
fn a_dropped_play_without_its_file_leaves_no_place_behind() {
    use crate::app_message::CrossPaneDragMessage as Drag;
    let mut session = dragging(&TWO_DAYS, 2);
    let before = session.queued();
    let gone = session.app.history.songs.get_mut("s1").expect("held");
    Arc::make_mut(gone).file_missing = true;
    session.app.queue_page.common.slot_list.hovered_slot = Some(over(1, before.len()));
    let _ = session.follow(Message::CrossPaneDrag(Drag::Released));
    assert_eq!(session.queued(), before, "it has no file");
    let add = HistoryMessage::ContextMenuAction(1, LibraryContextEntry::AddToQueue);
    let _ = session.follow(Message::History(add));
    let mut wanted = before;
    wanted.push("s0".to_owned());
    assert_eq!(session.queued(), wanted, "at the end");
}

/// A heading dragged and let go beside the queue, or put back with Escape, is
/// not ticked: Enter on a play further down replaced the queue with its day.
#[test]
fn a_heading_dragged_nowhere_is_not_ticked() {
    use crate::app_message::CrossPaneDragMessage as Drag;
    for end in [Drag::Released, Drag::Cancel] {
        let how = format!("{end:?}");
        let mut session = dragging(&TWO_DAYS, 3);
        let _ = session.send(Message::CrossPaneDrag(end));
        let ticked = &session.app.history_page.common.slot_list.selected_indices;
        assert!(ticked.is_empty(), "{how}: {ticked:?}");
    }
    // Ticked plays stay ticked.
    let mut session = dragging(&TWO_DAYS, 2);
    let _ = session.send(Message::CrossPaneDrag(Drag::Released));
    let ticked = &session.app.history_page.common.slot_list.selected_indices;
    assert_eq!(*ticked, [2].into());
}

/// A fold, a search or a jump by key while a play is carried makes other rows:
/// the drag ends, and nothing else is dropped in its place.
#[test]
fn a_drag_ends_when_the_user_changes_the_rows() {
    use crate::app_message::CrossPaneDragMessage as Drag;
    let query = || SlotListPageMessage::SearchQueryChanged("s2".to_owned());
    let changes: [(&str, Message); 3] = [
        ("a fold", Message::History(HistoryMessage::ToggleSection(0))),
        ("a search", slot(query())),
        ("everything", Message::History(HistoryMessage::ShowAllPlays)),
    ];
    for (what, change) in changes {
        let mut session = dragging(&TWO_DAYS, 4);
        let before = session.queued();
        let _ = session.send(change);
        assert!(session.app.cross_pane_drag.active.is_none(), "{what}");
        assert_eq!(session.app.cross_pane_drag.pressed_item, None, "{what}");
        session.app.queue_page.common.slot_list.hovered_slot = Some(over(1, before.len()));
        let _ = session.follow(Message::CrossPaneDrag(Drag::Released));
        assert_eq!(session.queued(), before, "{what}");
    }
}

/// The History beside the queue.
fn two_panes(app: &mut Nokkvi) {
    let layout = nokkvi_data::types::pane_layout::PaneLayout::parse("row(50, history, queue)");
    app.layout.set_layout(&layout.expect("a layout"));
    app.current_view = View::History;
}

// --- Albums played in a row -------------------------------------------------

/// "red" (s4), three plays of the album `a1` with a song that came twice, and
/// two of it alone the day before. The rows with runs: 9, s4, the run, 8, s1,
/// s2.
fn app_with_a_run() -> Nokkvi {
    let mut app = app_with(&[
        ("s4", 9),
        ("s1", 9),
        ("s2", 9),
        ("s1", 9),
        ("s1", 8),
        ("s2", 8),
    ]);
    for (id, album) in [("s4", "a2"), ("s1", "a1"), ("s2", "a1")] {
        app.history.update_song(id, |song| {
            song.album_id = Some(album.to_owned());
            song.album = format!("Album {album}");
        });
    }
    app.history.rebuild("");
    app
}

/// The switch in the columns menu, for both looks: off until it is picked, and
/// a pick of what is picked changes nothing.
#[test]
fn album_runs_are_a_choice_in_the_menu() {
    let mut app = app_with_a_run();
    let as_plays = ["9", "s4", "s1", "s2", "s1", "8", "s1", "s2"];
    let as_runs = ["9", "s4", "run 3", "8", "s1", "s2"];
    assert_eq!(rows(&app.history), as_plays);
    let show = |runs| Message::History(HistoryMessage::ShowRuns(runs));
    let _ = app.update(show(false));
    assert_eq!(rows(&app.history), as_plays);
    // The cursor's play is in the run now, and is not lost in it.
    aim(&mut app, 3);
    let _ = app.update(show(true));
    assert_eq!(rows(&app.history), as_runs);
    assert_eq!(cursor(&app).as_deref(), Some("run 3"));
    let _ = app.update(show(true));
    assert_eq!(rows(&app.history), as_runs);
    let days: Vec<_> = app.history.days().map(|(_, plays)| plays).collect();
    assert_eq!(
        (app.history.shown.len(), days),
        (6, vec![4, 2]),
        "plays count"
    );
    let _ = app.update(show(false));
    assert_eq!(rows(&app.history), as_plays);
    // On its first play, the one the run was named by.
    assert_eq!(app.history_page.common.slot_list.cursor(), 4);
}

/// The switch deep in a list, both ways: what was in sight still is, with the
/// ring and without it. Runs of many lengths move the rows by as many amounts.
#[test]
fn the_runs_switch_keeps_what_is_in_sight() {
    // Runs of 3 to 12 plays, a lone one between them, eight days of 80.
    let mut plays = Vec::new();
    let mut length = 3;
    while plays.len() < 640 {
        let day = 28 - plays.len() as i64 / 80;
        plays.extend((0..length).map(|_| ("run", day)));
        plays.push(("lone", day));
        length = if length == 12 { 3 } else { length + 1 };
    }
    let show = |runs| Message::History(HistoryMessage::ShowRuns(runs));
    // The plays of the rows that show, in the order they stand.
    let in_sight = |app: &Nokkvi| -> Vec<usize> {
        let view = app.history_page.common.slot_list.list().expect("a list");
        let rows = view.viewport().visible_items();
        rows.flat_map(|row| {
            let ticked = app.history.plays_for([row]);
            ticked.collect::<Vec<_>>()
        })
        .collect()
    };
    let mut lost = Vec::new();
    for ring in [false, true] {
        for notches in [3, 9, 20, 31] {
            let mut app = app_with(&plays);
            for id in ["run", "lone"] {
                (app.history).update_song(id, |song| song.album_id = Some(id.to_owned()));
            }
            app.settings.library_lists.set(LibraryList::History, true);
            app.resync_slot_counts();
            let _ = app.update(show(true));
            let slots = &mut app.history_page.common.slot_list;
            slots.scroll_list_by(40.0 * notches as f32);
            if ring {
                let list = app.history_page.common.slot_list.list().expect("a list");
                let row = list.viewport().visible_items().start + 6;
                app.history_page.common.slot_list.renumber_cursor(row);
            }
            for runs in [false, true, false] {
                let before = in_sight(&app);
                let top = before.first().copied();
                let _ = app.update(show(runs));
                app.resync_slot_counts();
                let after = in_sight(&app);
                let slots = &app.history_page.common.slot_list;
                let kept = if ring {
                    slots.cursor_on_show().is_some()
                } else {
                    after.iter().any(|play| Some(*play) == top)
                };
                if !kept {
                    lost.push(format!("ring {ring}, {notches} notches, runs {runs}"));
                }
            }
        }
    }
    assert!(lost.is_empty(), "{lost:#?}");
}

/// Ticks mean the same plays after the switch: a ticked run's are ticked one by
/// one, a run with all of them ticked is ticked, and one with some stays open.
#[test]
fn ticks_stay_on_their_plays_through_the_runs_switch() {
    let show = |runs| Message::History(HistoryMessage::ShowRuns(runs));
    let ticks = |app: &Nokkvi| app.history_page.common.slot_list.selected_indices.clone();
    let mut app = app_with_a_run();
    let _ = app.update(show(true));
    // Rows: 9, s4, the run, 8, s1, s2.
    app.history_page.common.slot_list.selected_indices = [2, 5].into();
    let _ = app.update(show(false));
    assert_eq!(ticks(&app), [2, 3, 4, 7].into());
    let _ = app.update(show(true));
    assert_eq!(ticks(&app), [2, 5].into());

    let _ = app.update(show(false));
    app.history_page.common.slot_list.selected_indices = [3, 6].into();
    let _ = app.update(show(true));
    let open = ["9", "s4", "open 3", "s1", "s2", "s1", "8", "s1", "s2"];
    assert_eq!(rows(&app.history), open);
    assert_eq!(ticks(&app), [4, 7].into());
}

/// Shift+Enter and the arrow open a run in place and close it, from any of its
/// rows; a search has none.
#[test]
fn a_run_opens_and_closes_in_place() {
    let mut app = app_with_a_run();
    let _ = app.update(Message::History(HistoryMessage::ShowRuns(true)));
    let open = ["9", "s4", "open 3", "s1", "s2", "s1", "8", "s1", "s2"];
    let _ = app.update(Message::History(HistoryMessage::ToggleSection(2)));
    assert_eq!(rows(&app.history), open);
    assert_eq!(cursor(&app).as_deref(), Some("open 3"));
    aim(&mut app, 4);
    let _ = app.update(Message::History(HistoryMessage::ExpandCenter));
    assert_eq!(rows(&app.history)[2], "run 3");
    assert_eq!(cursor(&app).as_deref(), Some("run 3"));
    // Its day folds from its other rows.
    aim(&mut app, 1);
    let _ = app.update(Message::History(HistoryMessage::ExpandCenter));
    assert_eq!(rows(&app.history), ["9-", "8", "s1", "s2"]);
    let query = SlotListPageMessage::SearchQueryChanged("song".to_owned());
    let _ = app.update(slot(query));
    assert_eq!(rows(&app.history).len(), 8);
}

/// An open run goes on when another play of its album lands on top of it.
#[test]
fn an_open_run_that_grows_stays_open() {
    let mut app = app_with_a_run();
    app.history.shows_runs = true;
    app.history.rebuild("");
    app.history.toggle_run(2);
    let mut plays = (*app.history.plays).clone();
    let mut news = plays[1].clone();
    news.id = nokkvi_data::types::history::PlayId::Server(99);
    plays.insert(1, news);
    app.history.take_log(Arc::new(plays));
    app.history.rebuild("");
    assert_eq!(rows(&app.history)[2], "open 4");
    app.history.toggle_run(2);
    app.history.rebuild("");
    assert_eq!(rows(&app.history)[2], "run 4", "and closes whole");
}

/// Two plays of the album `a1` on the 9th and one of another the day before,
/// with runs on; `ticked` rows of 9, s1, s2, 8, s0.
fn app_before_a_run(ticked: &[usize]) -> Nokkvi {
    let mut app = app_with(&[("s1", 9), ("s2", 9), ("s0", 8)]);
    for id in ["s1", "s2"] {
        (app.history).update_song(id, |song| song.album_id = Some("a1".to_owned()));
    }
    let _ = app.update(Message::History(HistoryMessage::ShowRuns(true)));
    aim(&mut app, 2);
    for row in ticked {
        let _ = app.update(slot(SlotListPageMessage::SelectionToggle(*row)));
    }
    app
}

/// The log with a play of `song` on top, moments after the last.
fn with_another(app: &Nokkvi, song: &str) -> Vec<Play> {
    let mut plays = (*app.history.plays).clone();
    let mut news = plays[0].clone();
    news.id = nokkvi_data::types::history::PlayId::Server(99);
    news.track = nokkvi_data::types::history::PlayTrack::Library(song.to_owned());
    plays.insert(0, news);
    plays
}

/// The ticked plays, by their ids.
fn plays_ticked(app: &Nokkvi) -> std::collections::HashSet<nokkvi_data::types::history::PlayId> {
    let rows = app.history_page.common.activation_batch();
    let plays = app.history.plays_for(rows.unwrap_or_default());
    plays
        .map(|play| app.history.plays[play].id.clone())
        .collect()
}

/// A new play can make its neighbours a run: the cursor goes along into it.
#[test]
fn a_new_play_can_make_a_run_around_the_cursor() {
    let mut app = app_before_a_run(&[4]);
    let plays = with_another(&app, "s1");
    news(&mut app, plays);
    assert_eq!(rows(&app.history), ["9", "run 3", "8", "s0"]);
    let list = &app.history_page.common.slot_list;
    assert_eq!(list.cursor(), 1);
    assert_eq!(list.selected_indices, [3].into());
}

/// A run with ticked plays in it opens as it forms, so that none loses its tick:
/// Shift+A took fewer songs without a word. The new play has no tick.
#[test]
fn a_run_that_forms_around_ticked_plays_keeps_their_ticks() {
    for ticked in [&[1, 4][..], &[1, 2, 4]] {
        let mut app = app_before_a_run(ticked);
        let before = plays_ticked(&app);
        assert_eq!(before.len(), ticked.len(), "precondition");
        let on = play_at_cursor(&app);
        let plays = with_another(&app, "s1");
        news(&mut app, plays);
        let open = ["9", "open 3", "s1", "s1", "s2", "8", "s0"];
        assert_eq!(rows(&app.history), open);
        assert_eq!(plays_ticked(&app), before);
        assert_eq!(play_at_cursor(&app), on);
    }
}

/// The same where the play between two stretches of an album goes, where a
/// song's details come late, and where a ticked run grows: a selection is the
/// plays that were ticked. With every play of a run ticked it can stay closed.
#[test]
fn ticks_stay_on_their_plays_however_a_run_changes() {
    // s4 is of another album.
    let mut app = app_with_a_run();
    let _ = app.update(Message::History(HistoryMessage::ShowRuns(true)));
    let _ = app.update(slot(SlotListPageMessage::SelectionToggle(2)));
    let before = plays_ticked(&app);
    assert_eq!(before.len(), 3, "precondition: the whole run");
    let mut plays = (*app.history.plays).clone();
    plays.remove(0);
    news(&mut app, plays);
    assert_eq!(rows(&app.history), ["9", "run 3", "8", "s1", "s2"]);
    assert_eq!(plays_ticked(&app), before, "it only moved up");
    let plays = with_another(&app, "s2");
    news(&mut app, plays);
    assert_eq!(rows(&app.history)[1], "open 4");
    assert_eq!(plays_ticked(&app), before, "it grew");

    // With the cursor on that run: it goes on to a ticked play, as the line over
    // an open run has no tick to be drawn with.
    let mut app = app_with_a_run();
    let _ = app.update(Message::History(HistoryMessage::ShowRuns(true)));
    click(&mut app, 5, iced::keyboard::Modifiers::default());
    click(&mut app, 2, iced::keyboard::Modifiers::CTRL);
    let before = plays_ticked(&app);
    assert_eq!(before.len(), 4, "precondition: the run and a play");
    let mut plays = with_another(&app, "s2");
    plays.swap(0, 1);
    news(&mut app, plays);
    assert_eq!(rows(&app.history)[2], "open 4");
    assert_eq!(plays_ticked(&app), before);
    let list = &app.history_page.common.slot_list;
    assert_eq!(list.selected_offset, Some(4), "the newest ticked one");

    let mut app = app_with(&[("s1", 9), ("s4", 9), ("s1", 9), ("s1", 9)]);
    (app.history).update_song("s1", |song| song.album_id = Some("a1".to_owned()));
    let _ = app.update(Message::History(HistoryMessage::ShowRuns(true)));
    let _ = app.update(slot(SlotListPageMessage::SelectionToggle(3)));
    let before = plays_ticked(&app);
    let mut plays = (*app.history.plays).clone();
    plays.remove(1);
    news(&mut app, plays);
    assert_eq!(rows(&app.history), ["9", "open 3", "s1", "s1", "s1"]);
    assert_eq!(plays_ticked(&app), before, "the play between went");

    let mut app = app_before_a_run(&[1]);
    let before = plays_ticked(&app);
    let plays = with_another(&app, "new");
    news(&mut app, plays);
    assert_eq!(rows(&app.history)[1], "s1", "no row without its song");
    let mut song = (*app.history.songs["s1"]).clone();
    song.song.id = "new".to_owned();
    let songs = [("new".to_owned(), Arc::new(song))].into();
    let generation = app.history.generation.current();
    let asked = vec!["new".to_owned()];
    let _ = app.update(Message::HistoryLoader(HistoryLoaderMessage::Songs {
        generation,
        asked,
        result: Ok(songs),
    }));
    assert_eq!(rows(&app.history)[1], "open 3");
    assert_eq!(plays_ticked(&app), before, "its song came late");
}

/// A day's line carried to the queue is no tick, and stays in hand as a play
/// lands.
#[test]
fn a_carried_heading_stays_in_hand_as_a_play_lands() {
    let mut session = dragging(&TWO_DAYS, 3);
    let app = &mut session.app;
    assert_eq!(
        app.history_page.common.slot_list.selected_indices,
        [3].into()
    );
    land(app, 500);
    // A day of its own and a play came in above.
    assert_eq!(app.cross_pane_drag.pressed_item, Some(5));
    assert_eq!(
        app.history_page.common.slot_list.selected_indices,
        [5].into()
    );
}

/// Enter on a run plays it as it was heard, the repeat too; its menu is a
/// day's, each song once. A play above it takes its plays in on the way down.
#[test]
fn a_run_plays_from_its_first_play_on() {
    let mut session = Session::start();
    session.app = {
        let mut app = std::mem::take(&mut session.app);
        app.current_view = View::History;
        app.history = app_with_a_run().history;
        app.history_page.column_visibility.runs = true;
        let _ = app.sync_history_runs();
        app
    };
    session.app.resync_slot_counts();
    aim(&mut session.app, 2);
    let _ = session.send(slot(SlotListPageMessage::ActivateCenter(false)));
    assert_eq!(session.queued(), ["s1", "s2", "s1"]);
    assert_eq!(added(&mut session.app, 2), ["s1", "s2"]);
    aim(&mut session.app, 1);
    let _ = session.send(slot(SlotListPageMessage::ActivateCenter(false)));
    assert_eq!(session.queued(), ["s4", "s1", "s2", "s1", "s1", "s2"]);
    // Open, its plays count once.
    session.app.history.toggle_run(2);
    session.app.history.rebuild("");
    aim(&mut session.app, 1);
    let _ = session.send(slot(SlotListPageMessage::ActivateCenter(false)));
    assert_eq!(session.queued().len(), 6);
}

/// A closed run is ticked for its plays; an open one is not, so an unticked
/// play of it stays out.
#[test]
fn an_open_run_takes_no_tick() {
    use iced::keyboard::Modifiers;
    let mut app = app_with_a_run();
    let _ = app.update(Message::History(HistoryMessage::ShowRuns(true)));
    click(&mut app, 1, Modifiers::empty());
    click(&mut app, 2, Modifiers::SHIFT);
    assert_eq!(added(&mut app, 1), ["s4", "s1", "s2"]);
    let _ = app.update(Message::History(HistoryMessage::ToggleSection(2)));
    // Rows: 9, s4, the run, s1, s2, s1, 8, ...
    click(&mut app, 1, Modifiers::empty());
    click(&mut app, 4, Modifiers::SHIFT);
    click(&mut app, 4, Modifiers::CTRL);
    assert_eq!(added(&mut app, 1), ["s4", "s1"]);
}

/// Center on Playing goes to the song's newest play, into a closed run for it.
#[test]
fn center_on_playing_opens_the_run_with_the_song() {
    let mut app = app_with_a_run();
    let _ = app.update(Message::History(HistoryMessage::ShowRuns(true)));
    let _ = app.center_history_on("s2");
    assert_eq!(rows(&app.history)[2], "open 3");
    assert_eq!(app.history_page.common.slot_list.cursor(), 4);
    let _ = app.center_history_on("s4");
    assert_eq!(app.history_page.common.slot_list.cursor(), 1);
}

/// What the run's row says: when it began and when its last play did, and
/// plays rather than songs where one came twice.
#[test]
fn a_run_says_what_it_holds() {
    let mut app = app_with_a_run();
    app.history.shows_runs = true;
    app.history.rebuild("");
    let said = app.history.run_said(&app.history.rows[2]).expect("a run");
    assert_eq!(said.song.album, "Album a1");
    assert_eq!(said.count, "3 plays in a row");
    assert_eq!(said.until - said.from, 120);
    let mut app = app_with(&[("s0", 9), ("s1", 9), ("s2", 9)]);
    for id in ["s0", "s1", "s2"] {
        let album = |song: &mut nokkvi_data::types::song::Song| {
            song.album_id = Some("a1".to_owned());
        };
        app.history.update_song(id, album);
    }
    app.history.shows_runs = true;
    app.history.rebuild("");
    let said = app.history.run_said(&app.history.rows[1]).expect("a run");
    assert_eq!(said.count, "3 songs in a row");
}

/// Everything ticked, then a row for each run, which is ticked for its plays: a
/// look through all rows for each of them held the window for a third of a
/// second.
#[test]
fn ticks_that_lose_their_rows_are_not_searched_for() {
    let mut app = app_with_a_run();
    let _ = app.update(slot(SlotListPageMessage::SelectAllToggle));
    let _ = app.update(Message::History(HistoryMessage::ShowRuns(true)));
    let ticked = &app.history_page.common.slot_list.selected_indices;
    assert_eq!(*ticked, [1, 2, 4, 5].into(), "the run and the rest");
    let searches = app.history.searches.get();
    assert!(searches <= 1, "{searches} searches, for the cursor alone");
}

/// A run is an album's, so it names the album's artist, and links only one whose
/// id is known: the first song's, where they are the same.
#[test]
fn a_run_names_the_albums_artist() {
    let mut app = app_with(&[("s0", 9), ("s1", 9), ("s2", 9)]);
    app.history.shows_runs = true;
    for (album_artist, named, linked) in [
        (None, "Band", true),
        (Some(""), "Band", true),
        (Some("Band"), "Band", true),
        (Some("Various Artists"), "Various Artists", false),
    ] {
        for id in ["s0", "s1", "s2"] {
            app.history.update_song(id, |song| {
                song.album_id = Some("a1".to_owned());
                song.artist_id = Some("band".to_owned());
                song.album_artist = album_artist.map(str::to_owned);
            });
        }
        app.history.rebuild("");
        let said = app.history.run_said(&app.history.rows[1]).expect("a run");
        assert_eq!((said.artist, said.artist_id.is_some()), (named, linked));
        aim(&mut app, 1);
        app.history.settle_panel(Some(1), Day::today());
        assert_eq!(panel(&app).subtitle, named);
    }
}

/// Any order of moves, folds, runs, ticks and searches leaves headings that
/// stand for plays there are, a cursor on a row, and ticks on plays alone.
#[test]
fn random_moves_never_leave_the_history_broken() {
    use iced::keyboard::Modifiers;
    const KEYS: [Modifiers; 3] = [Modifiers::empty(), Modifiers::CTRL, Modifiers::SHIFT];
    let songs = ["s1", "s2", "s3", "s4"];
    for seed in 0..60 {
        let mut dice = crate::test_helpers::Dice(seed);
        let log: Vec<_> = (0..90)
            .map(|play| (songs[dice.below(4)], 28 - play / 11))
            .collect();
        let mut app = app_with(&log);
        for id in &songs[..3] {
            (app.history).update_song(id, |song| song.album_id = Some("a1".to_owned()));
        }
        app.settings
            .library_lists
            .set(LibraryList::History, seed % 2 == 0);
        app.history.rebuild("");
        app.resync_slot_counts();
        let mut trail = format!("seed {seed}");
        for _ in 0..120 {
            let row = dice.below(app.history.rows.len().max(1));
            let step = dice.below(16);
            trail.push_str(&format!(" | {step}:{row}"));
            let message = match step {
                0 => slot(SlotListPageMessage::NavigateUp),
                1 => slot(SlotListPageMessage::NavigateDown),
                2 => slot(SlotListPageMessage::ScrollListBy(row as f32 * 40.0 - 900.0)),
                3 | 4 => slot(SlotListPageMessage::SetOffset(row, KEYS[dice.below(3)])),
                5 => slot(SlotListPageMessage::SelectionToggle(row)),
                6 => slot(SlotListPageMessage::SelectAllToggle),
                7 | 8 => Message::History(HistoryMessage::ToggleSection(row)),
                9 => Message::History(HistoryMessage::ExpandCenter),
                10 => Message::History(HistoryMessage::ShowRuns(dice.below(3) > 0)),
                11 => {
                    let query = ["", "", "song s1", "song", "none"][dice.below(5)];
                    slot(SlotListPageMessage::SearchQueryChanged(query.to_owned()))
                }
                12 => Message::History(HistoryMessage::ShowAllPlays),
                13 => {
                    let menu = LibraryContextEntry::ShowPlays;
                    Message::History(HistoryMessage::ContextMenuAction(row, menu))
                }
                14 => Message::Hotkey(HotkeyMessage::ClearSearch),
                _ => Message::History(HistoryMessage::JumpToDay(history_day(
                    20 + dice.below(9) as i64,
                ))),
            };
            let _ = app.update(message);
            app.resync_slot_counts();
            let history = &app.history;
            let list = &app.history_page.common.slot_list;
            let held = history.rows.iter().filter_map(HistoryRow::holds);
            for plays in held {
                assert!(!plays.is_empty(), "{trail}");
                assert!(plays.end <= history.shown.len(), "{trail}");
            }
            let days: usize = history.days().map(|(_, plays)| plays).sum();
            assert_eq!(days, history.shown.len(), "{trail}");
            assert!(list.cursor() < history.rows.len().max(1), "{trail}");
            let ticked = &list.selected_indices;
            let marker = ticked.len() == 1 && ticked.first() == list.selected_offset.as_ref();
            let plays = ticked.iter().all(|row| history.takes_tick(*row));
            assert!(marker || plays, "{trail}");
        }
    }
}

// ============================================================================
// Show Plays
// ============================================================================

const SHOW_PLAYS: LibraryContextEntry = LibraryContextEntry::ShowPlays;

fn plays_of(song: &str) -> crate::views::row_menu::PlaysOf {
    crate::views::row_menu::PlaysOf::song(song.to_owned(), format!("Song {song}"))
}

/// Pick Show Plays on `row` of the History.
fn show_plays(app: &mut Nokkvi, row: usize) {
    let pick = HistoryMessage::ContextMenuAction(row, SHOW_PLAYS);
    let _ = app.update(Message::History(pick));
    app.resync_slot_counts();
}

/// Show Plays on a play leaves that song's, in the days they were on, whatever
/// was folded or searched before. The calendar counts them alone, and a search
/// looks among them.
#[test]
fn show_plays_leaves_one_songs_plays() {
    let mut app = app_with(&TWO_DAYS);
    app.history.toggle_day(history_day(8));
    let query = SlotListPageMessage::SearchQueryChanged("song".to_owned());
    let _ = app.update(slot(query));
    show_plays(&mut app, 1);
    assert_eq!(rows(&app.history), ["9", "s0", "8", "s0"]);
    assert_eq!((app.history.known, app.history.shown.len()), (2, 2));
    assert_eq!(app.history_page.common.search_query, "");
    assert_eq!(cursor(&app).as_deref(), Some("s0"), "Enter plays it");
    assert_eq!(open_calendar(&mut app).1, [Some(1), Some(1)]);
    let query = SlotListPageMessage::SearchQueryChanged("song s1".to_owned());
    let _ = app.update(slot(query));
    assert!(app.history.rows.is_empty(), "{:?}", rows(&app.history));
}

/// Escape and the bar bring everything back, with the cursor on the same play
/// and the folds of before. A search being typed goes first.
#[test]
fn escape_and_the_bar_show_all_plays_again() {
    let bar = || Message::History(HistoryMessage::ShowAllPlays);
    let escape = || Message::Hotkey(HotkeyMessage::ClearSearch);
    for clear in [bar, escape] {
        let mut app = app_with(&[("s0", 9), ("s1", 9), ("s1", 8), ("s0", 8), ("s2", 7)]);
        app.history.toggle_day(history_day(7));
        app.history.rebuild("");
        show_plays(&mut app, 1);
        aim(&mut app, 3);
        let _ = app.update(clear());
        assert!(app.history.one_song().is_none());
        let all = ["9", "s0", "s1", "8", "s1", "s0", "7-"];
        assert_eq!(rows(&app.history), all);
        let total = all.len();
        let on = app.history_page.common.get_center_item_index(total);
        assert_eq!(on, Some(5));
    }
    let mut app = app_with(&TWO_DAYS);
    show_plays(&mut app, 1);
    app.history_page.common.search_input_focused = true;
    let _ = app.update(escape());
    assert!(app.history.one_song().is_some(), "the field let go");
    let _ = app.update(escape());
    assert!(app.history.one_song().is_none());
}

/// Every row is the one song then: Enter plays it once, not once a play.
#[test]
fn a_play_under_show_plays_is_the_song_once() {
    let mut app = app_with(&TWO_DAYS);
    show_plays(&mut app, 1);
    assert_eq!(app.history.plays_from(1, HISTORY_PLAY_CAP).len(), 1);
}

/// From a song row anywhere it opens the History on that song.
#[test]
fn show_plays_opens_the_history_from_other_views() {
    use crate::{
        test_helpers::{make_queue_song, make_song, seed_songs},
        views::{QueueMessage, SongsMessage, queue::QueueContextEntry},
        widgets::context_menu::StripContextEntry,
    };
    let asks = [
        Message::Songs(SongsMessage::ContextMenuAction(0, SHOW_PLAYS)),
        Message::Queue(QueueMessage::ContextMenuAction(
            0,
            QueueContextEntry::Library(SHOW_PLAYS),
        )),
        Message::StripContextAction(StripContextEntry::ShowPlays),
    ];
    for ask in asks {
        let mut app = app_with(&TWO_DAYS);
        app.current_view = View::Songs;
        seed_songs(&mut app, vec![make_song("s2", "Song s2", "Band")]);
        app.library.queue_songs = vec![make_queue_song("s2", "Song s2", "Band", "Album")].into();
        app.scrobble.tracked_song_id = Some("s2".to_owned());
        app.playback.title = "Song s2".to_owned();
        let said = format!("{ask:?}");
        let mut next = vec![ask];
        while let Some(message) = next.pop() {
            next.extend(ready(app.update(message)));
        }
        assert_eq!(app.current_view, View::History, "{said}");
        assert_eq!(rows(&app.history), ["8", "s2"], "{said}");
        let title = app.history.one_song().map(|of| of.title.as_str());
        assert_eq!(title, Some("Song s2"), "{said}");
    }
}

/// Theater Mode over a History that stands over the panes: Show Plays leaves
/// theater and keeps it there, where a tab pressed again gives the panes back.
#[test]
fn show_plays_from_theater_keeps_the_history_over_the_panes() {
    let mut app = app_with(&TWO_DAYS);
    let layout = nokkvi_data::types::pane_layout::PaneLayout::parse("row(50, queue, albums)");
    app.layout.set_layout(&layout.expect("a layout"));
    app.layout.main_zoomed = true;
    assert!(app.main_view_zoomed());
    app.theater.active = true;
    let _ = app.show_plays_of(plays_of("s2"));
    assert!(!app.theater.active);
    assert!(app.view_on_screen(View::History));
    assert_eq!(rows(&app.history), ["8", "s2"]);
}

/// The slots of `app`, `width` px wide.
fn drawn(renderer: &mut iced::Renderer, app: &mut Nokkvi, width: u32) -> Vec<u8> {
    app.window.width = width as f32;
    app.resync_slot_counts();
    let data = app.build_history_view_data(true, Default::default());
    let view = app.history_page.view(data, None);
    crate::test_helpers::picture(renderer, view, iced::Size::new(width, 500))
}

/// In a narrow pane columns leave the slots, and those that stay show whole:
/// "5…" for a length, "10:…" for a time or a dot for a heart says nothing.
#[tokio::test]
async fn narrow_slots_cut_no_figures() {
    use nokkvi_data::types::{player_settings::SlotRowHeight, song::Song};
    let mut renderer = crate::test_helpers::software_renderer().await;
    let across = |width: u32, a: &[u8], b: &[u8]| {
        let changed: Vec<u32> = (0_u32..)
            .zip(a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0))
            .filter(|(_, (a, b))| a != b)
            .map(|(at, _)| at % width)
            .collect();
        let edges = changed.iter().min().zip(changed.iter().max());
        edges.map_or(0, |(left, right)| right - left + 1)
    };
    let mut cut = Vec::new();
    for (scale, height) in [(1, SlotRowHeight::Compact), (2, SlotRowHeight::Spacious)] {
        crate::theme::set_slot_row_height(height);
        let mut row = |width: u32, change: fn(&mut Song), later: i64| {
            let mut app = app_with(&[("s0", 9)]);
            app.history.update_song("s0", |song| {
                song.duration = 12 * 60 + 41;
                song.title = "Moon over water".to_owned();
                change(song);
            });
            let mut plays = app.history.plays.to_vec();
            plays[0].at += later;
            app.history.take_log(Arc::new(plays));
            app.history.rebuild("");
            drawn(&mut renderer, &mut app, width)
        };
        let whole = across(
            1000,
            &row(1000, |_| {}, 0),
            &row(1000, |s| s.starred = true, 0),
        );
        for width in [330, 420, 516, 564] {
            let first = row(width, |_| {}, 0);
            let heart = across(width, &first, &row(width, |s| s.starred = true, 0));
            for (what, is_cut) in [
                ("heart", heart + 1 < whole),
                ("length", first == row(width, |s| s.duration += 6, 0)),
                // In a sliver the time leaves too, for the title.
                ("time", width > 400 && first == row(width, |_| {}, 60)),
                (
                    "title",
                    first == row(width, |s| s.title = "Main over water".to_owned(), 0),
                ),
            ] {
                if is_cut {
                    cut.push(format!("{what}: x{scale} at {width}"));
                }
            }
        }
    }
    assert!(cut.is_empty(), "{cut:#?}");
}

/// In a narrow pane a run's "until" goes before its name is cut to a few
/// letters.
#[tokio::test]
async fn a_narrow_runs_name_keeps_its_room() {
    const ALBUM: &str = "The Longest Album Name There Is on This Server";
    let renderer = crate::test_helpers::software_renderer().await;
    let mut said = Vec::new();
    for width in [420, 564, 1000] {
        let mut app = app_with_a_run();
        (app.history).update_song("s1", |song| song.album = ALBUM.to_owned());
        let _ = app.update(Message::History(HistoryMessage::ShowRuns(true)));
        app.window.width = width as f32;
        app.resync_slot_counts();
        let data = app.build_history_view_data(true, Default::default());
        let view = app.history_page.view(data, None);
        let texts = crate::views::header_row::shown::texts(view, width as f32, 500.0, &renderer);
        let room = |what: &str| {
            let text = texts.iter().find(|(text, _)| text.contains(what));
            text.map(|(_, bounds)| bounds.width)
        };
        assert!(room("3 plays in a row").is_some(), "{texts:?}");
        said.push((width, room("until").is_some()));
        let name = room(ALBUM).expect("the run's name");
        assert!(name >= 100.0, "at {width}: {name}");
    }
    assert_eq!(said, [(420, false), (564, true), (1000, true)]);
}

/// A server without a play log has no Show Plays anywhere, and neither has a
/// station.
#[test]
fn show_plays_needs_a_play_log() {
    use nokkvi_data::types::smart_criteria::ServerCaps;

    use crate::{
        state::CapsState,
        widgets::context_menu::{StripContextEntry, StripMenuRow, offered, strip_menu_rows},
    };
    let mut app = app_with(&TWO_DAYS);
    for (version, there) in [
        (None, false),
        (Some("0.63.2"), false),
        (Some("0.64.0"), true),
    ] {
        app.rules_editor.caps_state = version.map_or(CapsState::Unfetched, |version| {
            CapsState::Fetched(ServerCaps::from_version_str(version))
        });
        let entries = vec![LibraryContextEntry::GetInfo, SHOW_PLAYS];
        let row = offered(entries, app.row_menus(), |entry| {
            matches!(entry, LibraryContextEntry::ShowPlays)
        });
        assert_eq!(row.len() == 2, there, "{version:?}");
        for radio in [false, true] {
            let strip = strip_menu_rows::<Message>(radio, app.strip_offers(), Vec::new());
            let has = strip
                .iter()
                .any(|row| matches!(row, StripMenuRow::Action(StripContextEntry::ShowPlays)));
            assert_eq!(has, there && !radio, "{version:?}, radio {radio}");
        }
    }
}

/// The bar over the rows names the song, is as high as the list's chrome says,
/// and a press on it takes the filter off.
#[tokio::test]
async fn the_bar_names_the_song_and_takes_the_filter_off() {
    let renderer = crate::test_helpers::software_renderer().await;
    let bar = crate::views::history::plays_of_bar("Abyss", false);
    let mut hand = crate::test_helpers::Hand::new(&renderer, bar, (600.0, 24.0));
    for says in ["Plays of", "Abyss"] {
        assert_eq!(format!("{:?}", hand.click_on(says)), "[ShowAllPlays]");
    }
    let mut app = app_with(&TWO_DAYS);
    let page = crate::app_view::LibraryPage::History;
    assert!(!app.library_page_chrome(page).filter_bar);
    show_plays(&mut app, 1);
    let mut chrome = app.library_page_chrome(page);
    assert!(chrome.filter_bar);
    let with = chrome.height();
    chrome.filter_bar = false;
    let bar = with - chrome.height();
    assert_eq!(bar, crate::widgets::slot_list::SELECT_HEADER_HEIGHT);
}

/// Show Plays is always about the server's log. Where the user picked
/// ListenBrainz's plays, whose counts are others, the bar says so.
#[tokio::test]
async fn the_bar_names_the_servers_log_beside_listenbrainzs_counts() {
    use nokkvi_data::types::history::HistorySource;

    use crate::widgets::base_slot_list_layout::ArtworkBleed;
    const LOG: &str = "from the server's log";
    let renderer = crate::test_helpers::software_renderer().await;
    for (token, source, says) in [
        (Some(1), HistorySource::ListenBrainz, true),
        (Some(1), HistorySource::Server, false),
        (None, HistorySource::ListenBrainz, false),
    ] {
        let mut app = app_with(&TWO_DAYS);
        app.history.listens_token = token;
        app.settings.history_source = source;
        show_plays(&mut app, 1);
        let data = app.build_history_view_data(false, ArtworkBleed::NONE);
        assert_eq!(data.listens_picked, says, "{token:?} {source}");
    }
    let long = "A title that is much longer than the bar has room for";
    for width in [320.0, 600.0] {
        let bar = crate::views::history::plays_of_bar(long, true);
        let mut hand = crate::test_helpers::Hand::new(&renderer, bar, (width, 24.0));
        assert_eq!(format!("{:?}", hand.click_on(LOG)), "[ShowAllPlays]");
    }
}
