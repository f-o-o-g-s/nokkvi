//! The Stats page's lower half: the hours, the new artists, nokkvi's own play
//! record, and the way into Your Year.

use std::sync::Arc;

use nokkvi_data::types::{
    day_picker::Month,
    history::Day,
    play_record::RecordStats,
    stats::{Period, PeriodKind, Ranked},
};

use super::{
    recap::toasts,
    stats::{TODAY, at_cursor, enter, go_to, page, page_of, press, sideways, with_log},
};
use crate::{
    Nokkvi, View,
    app_message::{Message, NavigationMessage, OpenMenu, PlayRecordMessage},
    state::{PendingExpand, PeriodPick, StatsRow, Step, Tile},
    test_helpers::Hand,
    test_session::Session,
    views::{RecapMessage, StatsMessage},
    widgets::{base_slot_list_layout::ArtworkBleed, context_menu::LibraryContextEntry},
};

pub(super) fn record() -> RecordStats {
    let song = |id: &str, plays| Ranked {
        mbid: None,
        id: Some(id.to_owned()),
        name: format!("Title {id}"),
        by: "Band".to_owned(),
        plays,
        seconds: 75,
        cover_song: Some(id.to_owned()),
        last: crate::test_helpers::history_time(8),
    };
    RecordStats {
        since: Some(Day::new(2026, 12, 29)),
        heard: 31 * 3600 + 12 * 60 + 5,
        plays: 480,
        finished: 412,
        skipped: 58,
        radio: 4 * 3600 + 5 * 60,
        most_skipped: vec![(song("s2", 7), 4), (song("s1", 3), 2)],
    }
}

pub(super) fn hear(app: &mut Nokkvi, record: RecordStats) {
    app.stats.record = Some((app.stats.period, Arc::new(record)));
    let _ = app.settle_stats(TODAY);
}

fn page_with(record: RecordStats) -> Nokkvi {
    let mut app = page();
    hear(&mut app, record);
    app
}

fn lower(app: &Nokkvi) -> Vec<StatsRow> {
    let rows = app.stats.rows.iter().copied();
    rows.skip_while(|row| *row != StatsRow::Record).collect()
}

#[test]
fn the_record_ends_the_page() {
    use StatsRow::{ClearRecord, MostSkipped, Record, Skipped};
    let app = page_with(record());
    let whole = [Record, MostSkipped, Skipped(0), Skipped(1), ClearRecord];
    assert_eq!(lower(&app), whole);
    // Before the first play there is nothing to clear.
    assert_eq!(lower(&page_with(RecordStats::default())), [Record]);
    let nothing_now = RecordStats {
        since: record().since,
        ..RecordStats::default()
    };
    assert_eq!(lower(&page_with(nothing_now)), [Record, ClearRecord]);
    // The log knows no play of the period, the record can: radio is in no log.
    let mut app = page_of(|stats| stats.totals.plays = 0);
    hear(&mut app, record());
    assert_eq!(lower(&app), whole);
    let mut many = record();
    many.most_skipped = (0..9).map(|_| record().most_skipped[0].clone()).collect();
    assert_eq!(lower(&page_with(many)).len(), 3 + 5);
}

#[test]
fn hours_and_new_artists_are_there_where_there_are_any() {
    let has = |app: &Nokkvi, row| app.stats.rows.contains(&row);
    let app = page_of(|stats| (stats.hours, stats.new_artists) = (None, Vec::new()));
    assert!(!has(&app, StatsRow::Hours) && !has(&app, StatsRow::NewArtists));
    let app = page_of(|stats| {
        let new = stats.new_artists[0].clone();
        stats.new_artists = vec![new; 9];
    });
    let shown = app.stats.rows.iter();
    let shown = shown.filter(|row| matches!(row, StatsRow::NewArtist(_)));
    assert_eq!(shown.count(), 5);
}

/// Three seconds of a song, then a pause, or the end of the session's plays.
fn hear_a_song(app: &mut Nokkvi, closes: bool) {
    let step = Step {
        seconds: 3.0,
        position: 3,
        length: 200,
    };
    app.record_song_step("s1", step);
    if closes {
        app.end_recorded_plays();
    } else {
        app.play_recorder.song_rests();
        app.write_play_record();
    }
}

/// The record is read for the period on show once, and again whenever it was
/// written to: a pause, a stop, the end of a station.
#[test]
fn the_record_is_read_for_the_period_and_with_every_play() {
    let mut session = with_log();
    let asked = |session: &mut Session| -> Vec<Period> {
        let sent = session.run(|app| app.settle_stats(TODAY).unwrap_or_else(iced::Task::none));
        let mut periods = Vec::new();
        // Past the root, which would settle the page for the real today.
        for message in sent {
            let _ = match message {
                Message::PlayRecord(answer) => {
                    if let PlayRecordMessage::AddedUp { period, .. } = &answer {
                        periods.push(*period);
                    }
                    session.app.handle_play_record(answer)
                }
                Message::StatsWorkedOut(stamp, stats) => {
                    session.app.handle_stats_worked_out(stamp, stats)
                }
                _ => iced::Task::none(),
            };
        }
        periods
    };
    let mut first = asked(&mut session);
    first.extend(asked(&mut session));
    assert_eq!(first, [Period::Year(2025)]);
    assert!(asked(&mut session).is_empty());
    // Another play alone is no news, a row written or closed is.
    let _ = session.app.scrobble.play.bump();
    assert!(asked(&mut session).is_empty());
    for closes in [false, true] {
        session.run(|app| {
            hear_a_song(app, closes);
            iced::Task::none()
        });
        assert_eq!(
            asked(&mut session),
            [Period::Year(2025)],
            "closed: {closes}"
        );
        assert!(asked(&mut session).is_empty(), "once");
    }

    let november = Period::Month(Month::new(2025, 11));
    session.app.stats.show_period(november);
    assert!(session.app.stats.own_record().is_none(), "2025's");
    let mut next = asked(&mut session);
    next.extend(asked(&mut session));
    assert!(next.contains(&november) && !next.contains(&Period::Year(2025)));
}

#[test]
fn left_and_right_go_through_the_hours() {
    let mut hours = [[0; 24]; 7];
    (hours[2][9], hours[5][20], hours[6][23]) = (3, 8, 8);
    let mut app = page_of(|stats| stats.hours = Some(hours));
    go_to(&mut app, StatsRow::Hours);
    let words = |app: &Nokkvi| app.stats.panel().expect("words").words.clone();
    // The first of the two with the most.
    assert_eq!(words(&app).title, "Fridays from 20:00 to 21:00");
    assert_eq!(words(&app).subtitle, "8 plays");
    sideways(&mut app, true);
    let _ = app.update(Message::NoOp);
    assert_eq!(words(&app).title, "Fridays from 21:00 to 22:00");
    assert_eq!(words(&app).subtitle, "0 plays");
    assert_eq!(
        words(&app).facts,
        ["Most: Fridays from 20:00 to 21:00, 8 plays"]
    );
    let _ = press(&mut app, StatsMessage::PressHour(6 * 24 + 23));
    sideways(&mut app, true);
    assert_eq!(app.stats.hour_picked(), Some(167), "the end");
    // Another period, another most.
    app.stats.show_period(Period::Year(2025));
    assert_eq!(app.stats.hour_picked(), Some(5 * 24 + 20));
}

#[test]
fn a_new_artist_opens_in_artists_and_escape_comes_back() {
    let mut app = page();
    app.settings.show_album_artists_only = false;
    go_to(&mut app, StatsRow::NewArtist(0));
    let artist = app.stats.stats().unwrap().new_artists[0].clone();
    let words = app.stats.panel().expect("words").words.clone();
    assert_eq!(words.title, artist.artist.name);
    assert_eq!(words.subtitle, "New in 2026");
    assert!(words.facts[0].ends_with(&artist.first_song), "{words:?}");
    let go = crate::widgets::SlotListPageMessage::ActivateCenter(false);
    let mut sent = press(&mut app, StatsMessage::SlotList(go));
    let [Message::Navigation(NavigationMessage::Expand(PendingExpand::Artist { artist_id, .. }))] =
        &sent[..]
    else {
        panic!("{sent:?}");
    };
    assert_eq!(Some(artist_id), artist.artist.id.as_ref());
    let _ = app.update(sent.remove(0));
    assert_eq!(app.current_view, View::Artists);
    let _ = app.handle_back(false);
    assert_eq!(at_cursor(&app), Some(StatsRow::NewArtist(0)));

    let _ = press(&mut app, StatsMessage::PressTile(Tile::NewArtists));
    let _ = press(&mut app, StatsMessage::PressTile(Tile::NewArtists));
    assert_eq!(at_cursor(&app), Some(StatsRow::NewArtists));
}

#[test]
fn a_skipped_song_opens_its_plays_and_escape_comes_back() {
    let mut app = page_with(record());
    go_to(&mut app, StatsRow::Skipped(1));
    let words = app.stats.panel().expect("words").words.clone();
    assert_eq!(words.facts, ["2 skips in 3 plays", "Heard for 1.2 min"]);
    enter(&mut app);
    assert_eq!(app.current_view, View::History);
    assert_eq!(
        app.history
            .one_song()
            .and_then(|of| of.whose.song().map(str::to_owned)),
        Some("s1".to_owned())
    );
    let _ = app.handle_back(false);
    assert_eq!(app.current_view, View::Stats);
    assert_eq!(at_cursor(&app), Some(StatsRow::Skipped(1)));
}

/// A heading's menu is of the rows under it, not of Most Played's.
#[test]
fn a_headings_menu_takes_the_rows_under_it() {
    let app = page_with(record());
    let under = |row| -> Vec<String> {
        let entries = app.stats.entries_under(row).into_iter();
        entries
            .filter_map(|entry| entry.ranked.id.clone())
            .collect()
    };
    assert_eq!(under(StatsRow::MostSkipped), ["s2", "s1"]);
    let new = &app.stats.stats().unwrap().new_artists;
    assert_eq!(under(StatsRow::NewArtists).len(), new.len());
    assert_eq!(under(StatsRow::MostPlayed).len(), app.stats.top().len());
    assert!(under(StatsRow::Hours).is_empty());
}

/// Nothing is deleted before the question, which names what goes and what
/// stays.
#[test]
fn clearing_the_record_asks_first() {
    let mut session = with_log();
    session.app.current_view = View::Stats;
    session.app.stats.shown = page().stats.shown.take();
    hear(&mut session.app, record());
    let row = session.app.stats.rows.iter();
    let row = row.clone().position(|row| *row == StatsRow::ClearRecord);
    let click = crate::widgets::SlotListPageMessage::ClickPlay(row.expect("a row"));
    let sent = session.send(Message::Stats(StatsMessage::SlotList(click)));
    let cleared = |sent: &[Message]| {
        sent.iter()
            .any(|it| matches!(it, Message::PlayRecord(PlayRecordMessage::Cleared(Ok(())))))
    };
    assert!(!cleared(&sent));
    let dialog = &session.app.text_input_dialog;
    assert!(dialog.visible);
    for named in ["on this PC", "log on the server", "ListenBrainz"] {
        assert!(dialog.confirmation_message.contains(named), "{named}");
    }
    let submit = crate::widgets::text_input_dialog::TextInputDialogMessage::Submit;
    let sent = session.send(Message::TextInputDialog(submit));
    assert!(cleared(&sent), "{sent:?}");
    assert!(!session.app.text_input_dialog.visible);
}

#[test]
fn the_year_on_offer_is_the_one_on_show_or_the_last_with_plays() {
    let newest = |period, today| {
        let mut app = page();
        app.stats.period = period;
        app.stats.newest_your_year(today)
    };
    let (december, january) = (Day::new(2026, 12, 1), Day::new(2027, 1, 1));
    let week = Period::holding(PeriodKind::Week, january);
    assert_eq!(newest(Period::Year(2025), january), 2025);
    assert_eq!(newest(Period::AllTime, december), 2026);
    assert_eq!(newest(Period::AllTime, Day::new(2026, 11, 30)), 2025);
    assert_eq!(newest(week, january), 2026);

    let mut app = page();
    let _ = app.update(Message::NoOp);
    assert_eq!(app.stats.your_year(), Some(2026));
    // An empty new year offers the one before.
    app.stats.show_period(Period::Year(2027));
    let _ = app.settle_stats(january);
    assert_eq!(app.stats.your_year(), Some(2026));
}

fn opens_2026(sent: &[Message]) -> bool {
    matches!(sent, [Message::Recap(RecapMessage::Open(2026))])
}

#[test]
fn the_button_is_a_stop_where_it_fits_and_the_menu_has_it_always() {
    let mut app = page();
    let _ = app.update(Message::NoOp);
    let picks = |app: &Nokkvi| app.stats.period_picks(app.history.log_reach(), TODAY);
    assert_eq!(picks(&app).last(), Some(&PeriodPick::YourYear));
    go_to(&mut app, StatsRow::Period);
    let pressed = press(&mut app, StatsMessage::PressPeriod(PeriodPick::YourYear));
    assert!(opens_2026(&pressed), "{pressed:?}");
    assert_eq!(app.stats.period, Period::Year(2026));

    app.window.width = 340.0;
    let _ = app.update(Message::NoOp);
    assert!(!picks(&app).contains(&PeriodPick::YourYear));
    app.open_menu = Some(OpenMenu::CheckboxDropdown {
        view: View::Stats,
        trigger_bounds: iced::Rectangle::default(),
    });
    assert!(opens_2026(&press(&mut app, StatsMessage::YourYear)));
    assert!(app.open_menu.is_none(), "over nothing");
}

/// What a click on the lower half sends.
#[tokio::test]
async fn the_lower_rows_send_what_they_say() {
    let renderer = crate::test_helpers::software_renderer().await;
    let mut app = page_with(record());
    // High enough for the whole page.
    app.window.height = 2600.0;
    let _ = app.update(Message::NoOp);
    for (row, says, sends) in [
        (StatsRow::Period, "Your 2026", "YourYear"),
        (StatsRow::Record, "Clear This Record...", "ClickPlay"),
        (StatsRow::Period, "31 h 12 min", "SetOffset"),
        (StatsRow::Period, "Title s2", "ClickPlay"),
        (StatsRow::Period, "4 skips", "ClickPlay"),
    ] {
        go_to(&mut app, row);
        let data = app.build_stats_view_data(false, ArtworkBleed::NONE);
        let view = app.stats_page.view(&data, None);
        let sent = Hand::new(&renderer, view, (1400.0, 2500.0)).click_on(says);
        assert!(format!("{sent:?}").contains(sends), "{says}: {sent:?}");
    }
}

/// The row of the button is gone for a moment then, and the part of the page it
/// is in must not go with it.
#[test]
fn clearing_the_record_leaves_the_ring_in_its_part_of_the_page() {
    let mut app = page_with(record());
    go_to(&mut app, StatsRow::ClearRecord);
    let done = Message::PlayRecord(PlayRecordMessage::Cleared(Ok(())));
    let _ = app.update(done);
    let _ = app.settle_stats(TODAY);
    assert_eq!(lower(&app), [StatsRow::Record]);
    assert_eq!(at_cursor(&app), Some(StatsRow::Record));
    hear(&mut app, RecordStats::default());
    assert_eq!(at_cursor(&app), Some(StatsRow::Record));
}

/// A song that was always skipped is in no log: its cover comes by its id.
#[test]
fn a_skipped_song_the_log_lacks_is_looked_up_once() {
    let mut session = with_log();
    session.app.current_view = View::Stats;
    session.app.stats.shown = page().stats.shown.take();
    let mut heard = record();
    heard.most_skipped[0].0.id = Some("s0".to_owned());
    heard.most_skipped[1].0.id = Some("never logged".to_owned());
    heard.most_skipped[1].0.cover_song = Some("never logged".to_owned());
    let period = session.app.stats.period;
    let landed = || {
        Message::PlayRecord(PlayRecordMessage::AddedUp {
            period,
            record: Ok(Arc::new(heard.clone())),
        })
    };
    let looked_up = |sent: &[Message]| -> Vec<Vec<String>> {
        let found = sent.iter().filter_map(|it| match it {
            Message::PlayRecord(PlayRecordMessage::SkippedSongs { asked, .. }) => {
                Some(asked.clone())
            }
            _ => None,
        });
        found.collect()
    };
    let sent = session.send(landed());
    assert_eq!(looked_up(&sent), [["never logged"]], "{sent:?}");
    assert!(looked_up(&session.send(landed())).is_empty(), "asked twice");

    let song = nokkvi_data::types::stats::sample::input().songs;
    let song = song.into_values().next().expect("a song");
    let found = PlayRecordMessage::SkippedSongs {
        asked: vec!["never logged".to_owned()],
        songs: Ok([("never logged".to_owned(), song)].into()),
    };
    let before = session.app.stats.rows.revision();
    session.send(Message::PlayRecord(found));
    let (stats, history) = (&session.app.stats, &session.app.history);
    assert!(stats.song(history, "never logged").is_some());
    assert_ne!(stats.rows.revision(), before, "the rows ask for its cover");
}

/// The menu of a song that no log names works once the song is there, and until
/// then it says what is wrong.
#[test]
fn a_skipped_songs_menu_plays_it_or_says_why_not() {
    let mut session = Session::start();
    session.app.history = page().history;
    session.app.stats = page().stats;
    session.app.current_view = View::Stats;
    let mut heard = record();
    heard.most_skipped[0].0.id = Some("s9".to_owned());
    heard.most_skipped[0].0.name = "Never Logged".to_owned();
    hear(&mut session.app, heard);
    let row = (session.app.stats.rows.iter())
        .position(|row| *row == StatsRow::Skipped(0))
        .expect("a skipped song");
    let add = || StatsMessage::ContextMenuAction(row, LibraryContextEntry::AddToQueue);
    session.send(Message::Stats(add()));
    assert_eq!(
        toasts(&session.app),
        ["Can't find \"Never Logged\" on the server"]
    );

    let mut song = nokkvi_data::types::stats::sample::input().songs;
    let song = song.drain().next().expect("a song").1;
    let found = PlayRecordMessage::SkippedSongs {
        asked: vec!["s9".to_owned()],
        songs: Ok([("s9".to_owned(), song)].into()),
    };
    session.send(Message::PlayRecord(found));
    session.follow(Message::Stats(add()));
    let said = toasts(&session.app);
    assert!(said.iter().any(|it| it.contains("queue")), "{said:?}");
}

/// They are buttons: the first click acts, wherever the ring is and whatever
/// Stable Viewport says of rows.
#[tokio::test]
async fn show_all_and_clear_act_on_the_first_click() {
    let renderer = crate::test_helpers::software_renderer().await;
    let mut app = page_of(super::stats::many_songs);
    hear(&mut app, record());
    app.window.height = 3000.0;
    let _ = app.update(Message::NoOp);
    for (says, sends) in [
        ("Show 25", "ClickPlay"),
        ("Clear This Record...", "ClickPlay"),
        ("Title s2", "SetOffset"),
    ] {
        let data = app.build_stats_view_data(true, ArtworkBleed::NONE);
        let view = app.stats_page.view(&data, None);
        let sent = Hand::new(&renderer, view, (1400.0, 2900.0)).click_on(says);
        assert!(format!("{sent:?}").contains(sends), "{says}: {sent:?}");
    }
}

#[test]
fn a_time_heard_grows_from_the_first_seconds_on() {
    use crate::state::time_heard;
    for (seconds, says) in [
        (0, "0 s"),
        (59, "59 s"),
        (60, "1 min"),
        (100, "1.6 min"),
        (599, "9.9 min"),
        (605, "10 min"),
        (3 * 3600 + 65, "3 h 01 min"),
    ] {
        assert_eq!(time_heard(seconds), says);
    }
}

/// The pointer stays where it clicked. Going on by keys, the heading is about
/// the ring, until the pointer moves to another mark.
#[test]
fn the_headings_follow_whichever_moved_last() {
    let mut app = page_of(|stats| stats.hours = Some([[1; 24]; 7]));
    go_to(&mut app, StatsRow::Chart);
    let _ = press(&mut app, StatsMessage::PointBar(Some(6)));
    let _ = press(&mut app, StatsMessage::PressBar(6));
    assert_eq!(app.stats.bar_named(true), Some(6));
    sideways(&mut app, true);
    assert_eq!(app.stats.bar_named(true), Some(7));
    assert_eq!(
        app.stats.pointed,
        Some(6),
        "or it would be told every frame"
    );
    let _ = press(&mut app, StatsMessage::PointBar(Some(5)));
    assert_eq!(app.stats.bar_named(true), Some(5));
    assert_eq!(app.stats.bar_named(false), Some(5));

    go_to(&mut app, StatsRow::Hours);
    let _ = press(&mut app, StatsMessage::PointHour(Some(166)));
    let _ = press(&mut app, StatsMessage::PressHour(166));
    sideways(&mut app, true);
    assert_eq!(app.stats.hour_named(true), Some(167));
    // The bars' pointer has its own say.
    assert_eq!(app.stats.bar_named(false), Some(5));
    let _ = press(&mut app, StatsMessage::PointHour(None));
    assert_eq!(app.stats.hour_named(true), Some(167));
    assert_eq!(app.stats.hour_named(false), None);
}

/// Another width stacks the tiles two by two: every row under them moves.
#[test]
fn the_ring_stays_in_sight_when_the_page_gets_narrow() {
    let mut app = page_of(super::stats::many_songs);
    app.window.width = 1588.0;
    let _ = app.update(Message::NoOp);
    let last_in_sight = |app: &Nokkvi| {
        let list = app.stats_page.common.slot_list.list().expect("a list");
        (0..app.stats.rows.len())
            .rfind(|row| list.viewport().shown_at(*row).is_some())
            .expect("a row")
    };
    let row = last_in_sight(&app);
    let there = crate::widgets::SlotListPageMessage::SetOffset(row, Default::default());
    let _ = press(&mut app, StatsMessage::SlotList(there));
    let on_show = |app: &Nokkvi| app.stats_page.common.slot_list.cursor_on_show();
    assert_eq!(on_show(&app), Some(row));
    app.window.width = 500.0;
    let _ = app.update(Message::NoOp);
    assert_eq!(on_show(&app), Some(row));
}

/// The calendar by keys: the period's name is a stop between the arrows.
#[test]
fn enter_on_the_periods_name_opens_the_calendar() {
    let mut app = page();
    app.current_view = View::Stats;
    app.stats.period_pick = Some(PeriodPick::Earlier);
    go_to(&mut app, StatsRow::Period);
    sideways(&mut app, true);
    assert_eq!(app.stats.period_picked(), Some(PeriodPick::Days));
    enter(&mut app);
    let Some(menu @ OpenMenu::Days { view, days, .. }) = &app.open_menu else {
        panic!("no calendar");
    };
    assert_eq!(*view, View::Stats);
    assert!(menu.hangs_from(iced::Rectangle::default()));
    assert!(days.picker.takes_span());

    let _ = press(
        &mut app,
        StatsMessage::ShowDays(Day::new(2026, 12, 3), Day::new(2026, 12, 9)),
    );
    assert_eq!(app.stats.period_picked(), Some(PeriodPick::Days));
}

/// One calendar shows, under the button that opened it.
#[tokio::test]
async fn a_click_on_the_periods_name_opens_the_calendar_there() {
    let renderer = crate::test_helpers::software_renderer().await;
    let mut app = page();
    app.current_view = View::Stats;
    let _ = app.update(Message::NoOp);
    let sent = {
        let data = app.build_stats_view_data(false, ArtworkBleed::NONE);
        let view = app.stats_page.view(&data, None);
        Hand::new(&renderer, view, (1400.0, 900.0)).click_on("2026")
    };
    assert!(
        format!("{sent:?}").contains("PressPeriod(Days)"),
        "{sent:?}"
    );
    for message in sent {
        let _ = press(&mut app, message);
    }
    assert!(app.open_menu.is_some());
    // The open one takes the press: "First or last day" is its foot line.
    let data = app.build_stats_view_data(false, ArtworkBleed::NONE);
    let view = app.stats_page.view(&data, None);
    let sent = Hand::new(&renderer, view, (1400.0, 900.0)).down(Some("2026"));
    assert!(format!("{sent:?}").contains("DayPicker"), "{sent:?}");
}
