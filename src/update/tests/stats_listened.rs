//! ListenBrainz's own counts on the Stats page: the parts that come one after
//! another, and what the page is without those ListenBrainz lacks.

use std::{collections::HashMap, sync::Arc, time::Duration};

use nokkvi_data::{
    backend::listened_stats::{ListenedNumbers, ListenedPart, ListenedTop},
    services::{
        listenbrainz_history::ListensError,
        listenbrainz_stats::{Activity, ActivityBar, Counted, StatsRange, TopKind},
    },
    types::{
        day_picker::Month,
        history::{Day, HistorySource},
        stats::{Period, PeriodKind, Ranked, sample},
    },
};

use super::stats::{at_cursor, go_to, press};
use crate::{
    Nokkvi, View,
    app_message::{ListenedAnswer, Message},
    state::{HistoryLoad, PeriodPick, StatsRow, Tile, TopTab, counted_words},
    test_session::Session,
    views::{StatsMessage, history::listens_trouble},
    widgets::{SlotListPageMessage, view_header::ToolbarRoom},
};

type Answer = Result<Option<Counted<ListenedNumbers>>, ListensError>;

const SONGS: ListenedPart = ListenedPart::Top(TopKind::Songs);
const ARTISTS: ListenedPart = ListenedPart::Top(TopKind::Artists);
const ALBUMS: ListenedPart = ListenedPart::Top(TopKind::Albums);
/// 2026-12-27 12:00 UTC, and nine days before.
const COUNTED: i64 = 1_798_372_800;
const EARLIER: i64 = COUNTED - 9 * 86_400;

/// Stats with ListenBrainz picked and a token set, before any answer.
fn opened(kind: PeriodKind) -> Session {
    let mut session = Session::start();
    let app = &mut session.app;
    app.current_view = View::Stats;
    (app.window.width, app.window.height) = (1400.0, 1000.0);
    let log = sample::input();
    app.history.take_log(log.plays);
    app.history.take_songs(log.songs);
    app.history.load = HistoryLoad::Ready;
    app.history.listens_token = Some(1);
    app.settings.history_source = HistorySource::ListenBrainz;
    app.settings.stats_period = kind;
    let _ = app.update(Message::NoOp);
    session
}

fn asked(app: &Nokkvi) -> Option<ListenedPart> {
    app.stats.listened.asked().map(|(part, _)| part)
}

/// Answer the ask on its way.
fn answer(app: &mut Nokkvi, answer: Answer) {
    let (part, generation) = app.stats.listened.asked().expect("an ask");
    let _ = app.update(Message::StatsListened(ListenedAnswer {
        generation,
        part,
        answer,
    }));
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "an answer, as the client gives it"
)]
fn counted(from: Day, value: ListenedNumbers) -> Answer {
    Ok(Some(Counted {
        value,
        from,
        to: from,
        counted_at: COUNTED,
    }))
}

/// The bars of a year up to September, 10 listens in January, 20 in February..
fn months(year: i32, last: u32) -> Answer {
    let bars = (1..=last).map(|month| ActivityBar {
        from: Day::new(year, month, 1),
        to: Day::new(year, month, 28),
        plays: month * 10,
    });
    let activity = Activity {
        bars: bars.collect(),
        before: Some(77),
    };
    counted(Day::new(year, 1, 1), ListenedNumbers::Activity(activity))
}

fn empty(from: Day) -> Answer {
    counted(from, ListenedNumbers::Activity(Activity::default()))
}

/// Two entries, the second of which the library lacks.
fn top(kind: TopKind, from: Day) -> Answer {
    let song = Arc::clone(&sample::input().songs["s1"]);
    let top = ListenedTop {
        kind,
        entries: vec![
            Ranked {
                id: Some("s1".to_owned()),
                name: "Night Bus".to_owned(),
                plays: 40,
                cover_song: Some("s1".to_owned()),
                ..Ranked::default()
            },
            Ranked {
                name: "Unowned".to_owned(),
                by: "Somebody".to_owned(),
                plays: 30,
                ..Ranked::default()
            },
        ],
        total: match kind {
            TopKind::Songs => 812,
            TopKind::Artists => 95,
            TopKind::Albums => 140,
        },
        songs: HashMap::from([("s1".to_owned(), song)]),
        session_ended: false,
    };
    counted(from, ListenedNumbers::Top(top))
}

fn hours(from: Day) -> Answer {
    let mut hours = [[0; 24]; 7];
    hours[3][20] = 9;
    counted(from, ListenedNumbers::Hours(Box::new(hours)))
}

/// This year with everything ListenBrainz has.
fn whole() -> Session {
    let mut session = opened(PeriodKind::Year);
    let app = &mut session.app;
    let first = Day::new(2026, 1, 1);
    answer(app, months(2026, 9));
    for kind in [TopKind::Songs, TopKind::Artists, TopKind::Albums] {
        answer(app, top(kind, first));
    }
    answer(app, hours(first));
    session
}

/// A press that saves a setting. What it asks for is left unanswered.
fn pick(session: &mut Session, message: StatsMessage) {
    let _ = session.run(|app| app.update(Message::Stats(message)));
}

fn note(app: &Nokkvi, row: StatsRow) -> Option<String> {
    app.stats.note_under(row).map(String::from)
}

fn figure(app: &Nokkvi, tile: Tile) -> String {
    tile.figure(&app.stats.stats().expect("numbers").totals)
}

/// One request is out at a time, and what it brings is on the page at once.
#[test]
fn the_parts_land_one_by_one_in_the_pages_order() {
    use StatsRow::{Chart, Hours, MostPlayed, Period as Bar, Tiles, Top};
    let mut session = opened(PeriodKind::Year);
    let app = &mut session.app;
    let first = Day::new(2026, 1, 1);
    assert_eq!(app.stats.rows[..], [Bar]);
    assert_eq!(note(app, Bar).as_deref(), Some("Loading..."));
    assert_eq!(asked(app), Some(ListenedPart::Activity));
    let pane = |app: &Nokkvi| app.stats.panel().map(|it| it.words.subtitle.clone());
    assert_eq!(pane(app).as_deref(), Some("Loading..."), "not 0 plays");

    answer(app, months(2026, 9));
    assert_eq!(pane(app).as_deref(), Some("450 plays"));
    assert_eq!(app.stats.period, Period::Year(2026));
    assert_eq!(app.stats.rows[..], [Bar, Tiles, Chart, MostPlayed]);
    assert_eq!(note(app, Bar), None);
    assert_eq!(note(app, MostPlayed).as_deref(), Some("Loading..."));
    assert_eq!(figure(app, Tile::Plays), "450");
    let four = [Tile::Plays, Tile::Songs, Tile::Artists, Tile::Albums];
    assert_eq!(app.stats.tiles(), four);

    assert_eq!(asked(app), Some(SONGS));
    answer(app, top(TopKind::Songs, first));
    let rows = [Bar, Tiles, Chart, MostPlayed, Top(0), Top(1)];
    assert_eq!(app.stats.rows[..], rows);
    assert_eq!(figure(app, Tile::Songs), "812");
    assert_eq!(asked(app), Some(ARTISTS));
    answer(app, top(TopKind::Artists, first));
    assert_eq!(asked(app), Some(ALBUMS));
    answer(app, top(TopKind::Albums, first));
    assert_eq!(asked(app), Some(ListenedPart::Hours));
    answer(app, hours(first));
    assert_eq!(app.stats.rows.last(), Some(&Hours));
    assert_eq!(asked(app), None, "and that was all");
    assert_eq!(figure(app, Tile::Artists), "95");
    assert_eq!(figure(app, Tile::Albums), "140");
}

/// It has no genres, streaks, lengths or new artists: they are not there as 0.
#[test]
fn what_listenbrainz_lacks_is_left_out() {
    let mut session = whole();
    let app = &mut session.app;
    assert_eq!(
        app.stats.tabs(),
        [TopTab::Songs, TopTab::Artists, TopTab::Albums]
    );
    assert!(!app.stats.rows.contains(&StatsRow::NewArtists));
    // An empty answer for the hours, and one for a list.
    let mut session = opened(PeriodKind::Year);
    let app = &mut session.app;
    answer(app, months(2026, 9));
    answer(app, Ok(None));
    assert!(!app.stats.tiles().contains(&Tile::Songs));
    assert_eq!(
        note(app, StatsRow::MostPlayed).as_deref(),
        Some("ListenBrainz has no such list here.")
    );
    answer(app, top(TopKind::Artists, Day::new(2026, 1, 1)));
    answer(app, Ok(None));
    answer(app, Ok(None));
    assert_eq!(asked(app), None);
    assert!(!app.stats.rows.contains(&StatsRow::Hours));
    assert_eq!(app.stats.tiles(), [Tile::Plays, Tile::Artists]);
}

/// The rest of a period that was left is not asked for, and its late answer
/// is nobody's. What did land is there on the way back.
#[test]
fn another_period_drops_what_the_one_before_waits_for() {
    let mut session = opened(PeriodKind::Year);
    let app = &mut session.app;
    answer(app, months(2026, 9));
    let (part, generation) = app.stats.listened.asked().expect("an ask");
    press(app, StatsMessage::PressPeriod(PeriodPick::Earlier));
    assert_eq!(app.stats.listened.range, StatsRange::LastYear);
    assert_eq!(asked(app), Some(ListenedPart::Activity));
    let _ = app.update(Message::StatsListened(ListenedAnswer {
        generation,
        part,
        answer: top(TopKind::Songs, Day::new(2026, 1, 1)),
    }));
    assert_eq!(asked(app), Some(ListenedPart::Activity), "still this one");
    assert!(app.stats.top().is_empty());
    answer(app, months(2025, 12));
    assert_eq!(app.stats.period, Period::Year(2025));
    assert_eq!(app.stats.period_picked(), Some(PeriodPick::Later));

    press(app, StatsMessage::PressPeriod(PeriodPick::Later));
    assert_eq!(app.stats.period, Period::Year(2026));
    assert_eq!(figure(app, Tile::Plays), "450");
    assert_eq!(asked(app), Some(SONGS), "it goes on where it was");
}

/// ListenBrainz goes back one period of a kind, and all of time has none.
#[test]
fn the_arrows_go_as_far_as_listenbrainz_does() {
    let mut session = whole();
    let app = &mut session.app;
    let today = Day::today();
    let arrows = |app: &Nokkvi| {
        let picks = app.stats.period_picks(app.history.log_reach(), today);
        [PeriodPick::Earlier, PeriodPick::Later].map(|arrow| picks.contains(&arrow))
    };
    assert_eq!(arrows(app), [true, false]);
    press(app, StatsMessage::PressPeriod(PeriodPick::Earlier));
    assert_eq!(arrows(app), [false, true]);
    let all = PeriodPick::Kind(PeriodKind::AllTime);
    pick(&mut session, StatsMessage::PressPeriod(all));
    let app = &mut session.app;
    assert_eq!(arrows(app), [false, false]);
    assert_eq!(app.settings.stats_period, PeriodKind::AllTime);
    // Its first year with a listen, not the first day of the server's log.
    answer(app, months(2019, 3));
    let since = app.stats.since(app.history.log_reach());
    assert_eq!(since, Some(Day::new(2019, 1, 1)));
}

/// "This week" is empty on a Monday. Opened there the page goes on to the week
/// before; stepped there it says so.
#[test]
fn a_page_that_opens_on_nothing_goes_to_the_period_before() {
    let mut session = opened(PeriodKind::Week);
    let app = &mut session.app;
    answer(app, empty(Day::new(2026, 12, 28)));
    assert_eq!(app.stats.listened.range, StatsRange::LastWeek);
    assert_eq!(asked(app), Some(ListenedPart::Activity));

    press(app, StatsMessage::PressPeriod(PeriodPick::Later));
    assert_eq!(app.stats.listened.range, StatsRange::ThisWeek);
    assert_eq!(asked(app), None, "nothing more to ask of an empty week");
    let says = "ListenBrainz has counted no listens in this period yet.";
    assert_eq!(note(app, StatsRow::Period).as_deref(), Some(says));
    assert_eq!(app.stats.period, Period::Week(Day::new(2026, 12, 28)));
}

/// Each part is counted by itself: last week's artists are not this week's.
#[test]
fn a_part_about_another_period_is_left_out() {
    let mut session = opened(PeriodKind::Month);
    let app = &mut session.app;
    let day = |day| ActivityBar {
        from: Day::new(2026, 12, day),
        to: Day::new(2026, 12, day),
        plays: day,
    };
    let activity = Activity {
        bars: vec![day(1), day(2)],
        before: None,
    };
    let first = Day::new(2026, 12, 1);
    answer(app, counted(first, ListenedNumbers::Activity(activity)));
    answer(app, top(TopKind::Songs, Day::new(2026, 11, 1)));
    assert_eq!(app.stats.period, Period::Month(Month::new(2026, 12)));
    assert!(app.stats.top().is_empty());
    assert!(!app.stats.tiles().contains(&Tile::Songs));
    answer(app, top(TopKind::Artists, first));
    assert!(app.stats.tiles().contains(&Tile::Artists));
}

#[test]
fn trouble_says_so_and_a_refresh_tries_again() {
    let mut session = opened(PeriodKind::Year);
    let app = &mut session.app;
    let busy = || ListensError::RateLimited {
        retry_in: Duration::from_secs(40),
    };
    answer(app, Err(busy()));
    assert_eq!(asked(app), None, "the next one would fail alike");
    assert_eq!(
        note(app, StatsRow::Period),
        Some(listens_trouble(&busy())),
        "in the words of the History"
    );

    // Not through the button, which looks for the token this session lacks.
    app.refresh_listened(Day::today());
    let _ = app.update(Message::NoOp);
    assert_eq!(asked(app), Some(ListenedPart::Activity));
    answer(app, months(2026, 9));
    // An answer that can't be read is about its own part.
    answer(app, Err(ListensError::Unreadable("line 1".to_owned())));
    assert_eq!(asked(app), Some(ARTISTS));
    let unread = listens_trouble(&ListensError::Unreadable(String::new()));
    assert_eq!(note(app, StatsRow::MostPlayed), Some(unread));
    assert!(!app.stats.tiles().contains(&Tile::Songs));

    // Numbers that are here stay through a Refresh that comes to nothing.
    app.refresh_listened(Day::today());
    let _ = app.update(Message::NoOp);
    assert_eq!(figure(app, Tile::Plays), "450");
    let toasts = app.toast.toasts.len();
    answer(app, Err(ListensError::Offline("a name in it".to_owned())));
    assert_eq!(figure(app, Tile::Plays), "450");
    assert_eq!(app.toast.toasts.len(), toasts + 1);
}

/// "This year" can be months old, so the page says how old.
#[test]
fn the_page_says_when_it_was_counted() {
    let mut session = opened(PeriodKind::Year);
    let app = &mut session.app;
    answer(app, months(2026, 9));
    let mut older = top(TopKind::Songs, Day::new(2026, 1, 1));
    if let Ok(Some(counted)) = &mut older {
        counted.counted_at = EARLIER;
    }
    answer(app, older);
    let on = app.stats.listened.counted_on();
    assert_eq!(on, Some(Day::new(2026, 12, 18)), "of the oldest part");
    let data = app.stats_toolbar_data(ToolbarRoom::line(1200.0, 38.0));
    assert_eq!(
        data.base.counted,
        crate::widgets::view_header::Counted::ByListenBrainz(on)
    );
    let words = |year| counted_words(on, Day::new(year, 12, 30));
    assert_eq!(words(2026), "ListenBrainz, counted Dec 18");
    assert_eq!(words(2027), "ListenBrainz, counted Dec 18, 2026");
    let on_chart = |app: &Nokkvi| app.stats.chart_words(Day::new(2026, 12, 30));
    assert_eq!(
        on_chart(app).as_deref(),
        Some("ListenBrainz, counted Dec 18")
    );
    // Its days are not the hours chart's.
    let mut session = opened(PeriodKind::Month);
    let app = &mut session.app;
    let first = Day::new(2026, 12, 1);
    let bars = vec![ActivityBar {
        from: first,
        to: first,
        plays: 3,
    }];
    let activity = Activity { bars, before: None };
    answer(app, counted(first, ListenedNumbers::Activity(activity)));
    let says = "ListenBrainz, counted Dec 27, days in UTC";
    assert_eq!(on_chart(app).as_deref(), Some(says));
}

/// The server log's last play of a song is not ListenBrainz's.
#[test]
fn the_cover_pane_says_nothing_listenbrainz_does_not() {
    let mut session = whole();
    let app = &mut session.app;
    for row in [StatsRow::Top(0), StatsRow::Top(1), StatsRow::Chart] {
        go_to(app, row);
        assert_eq!(at_cursor(app), Some(row));
        let panel = app.stats.panel().expect("a panel");
        let words = format!("{:?}", panel.words);
        for wrong in ["First:", "Last:", "estimated", "1970", "Most in"] {
            assert!(!words.contains(wrong), "{row:?}: {words}");
        }
    }
    go_to(app, StatsRow::Top(1));
    assert_eq!(app.stats.panel().and_then(|it| it.cover_song.clone()), None);
}

#[test]
fn an_entry_the_library_lacks_opens_nothing_and_says_so() {
    let mut session = whole();
    let app = &mut session.app;
    go_to(app, StatsRow::Top(1));
    let row = app.stats_page.common.slot_list.cursor();
    let enter = SlotListPageMessage::ActivateCenter(false);
    let toasts = app.toast.toasts.len();
    press(app, StatsMessage::SlotList(enter));
    assert_eq!(app.current_view, View::Stats);
    assert_eq!(app.toast.toasts.len(), toasts + 1);
    let entry = app.stats.entry_at(row).expect("an entry");
    assert_eq!(
        (entry.ranked.id.as_deref(), entry.kind),
        (None, TopTab::Songs)
    );
}

/// The other source is a click away, and nothing of one shows under the other.
#[test]
fn the_page_goes_back_to_the_servers_log() {
    let mut session = whole();
    let app = &mut session.app;
    app.stats.tab = TopTab::Artists;
    pick(
        &mut session,
        StatsMessage::PickSource(HistorySource::Server),
    );
    let app = &mut session.app;
    assert!(!app.stats.is_listens());
    assert!(app.stats.shown.is_none(), "until they are worked out");
    assert!(app.stats.run.is_some());
    assert_eq!(app.stats.tiles().len(), 8);

    pick(
        &mut session,
        StatsMessage::PickSource(HistorySource::ListenBrainz),
    );
    let app = &mut session.app;
    assert!(app.stats.is_listens());
    assert_eq!(figure(app, Tile::Plays), "450", "held for the session");
    assert_eq!(asked(app), None);

    // Another token can be another user's.
    app.history.listens_token = Some(2);
    let _ = app.update(Message::NoOp);
    assert_eq!(asked(app), Some(ListenedPart::Activity));
    app.history.listens_token = None;
    let _ = app.update(Message::NoOp);
    assert!(!app.stats.is_listens());
}
