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
        day_picker::{DayPicker, DayPickerMessage, Month, MonthState},
        history::{Day, HistorySource},
        stats::{BarSpan, Period, PeriodKind, Ranked, sample},
    },
};

use super::{
    recap::toasts,
    stats::{TODAY, at_cursor, go_to, page, press},
};
use crate::{
    Nokkvi, View,
    app_message::{ListenedAnswer, Message, OpenMenu},
    state::{HistoryLoad, PartState, PeriodPick, StatsRow, Tile, TopTab, counted_words},
    test_helpers::Hand,
    test_session::{Session, ready},
    views::{StatsMessage, history::listens_trouble},
    widgets::{
        SlotListPageMessage, base_slot_list_layout::ArtworkBleed,
        context_menu::LibraryContextEntry, month_menu::DayMenu, view_header::ToolbarRoom,
    },
};

type Answer = Result<Option<Counted<ListenedNumbers>>, ListensError>;

const SONGS: ListenedPart = ListenedPart::Top(TopKind::Songs);
const ARTISTS: ListenedPart = ListenedPart::Top(TopKind::Artists);
const ALBUMS: ListenedPart = ListenedPart::Top(TopKind::Albums);

/// When ListenBrainz counted: noon of that day on this clock, wherever it is.
fn noon_of(month: u32, day: u32) -> i64 {
    sample::at(Day::new(2026, month, day), 12, 0)
}

/// Stats with ListenBrainz picked and a token set, before any answer.
fn opened(kind: PeriodKind) -> Session {
    opened_on(Session::start(), kind)
}

fn opened_on(mut session: Session, kind: PeriodKind) -> Session {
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

/// The next frame draws the rows with these heights: they are the rows' own.
fn assert_laid_out(app: &mut Nokkvi) {
    let layout = |app: &Nokkvi| {
        let list = app.stats_page.common.slot_list.list().expect("a list");
        Arc::as_ptr(list.viewport().layout())
    };
    let drawn = layout(app);
    app.resync_slot_counts();
    assert_eq!(layout(app), drawn, "the rows changed under their heights");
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
        counted_at: noon_of(12, 27),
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
    whole_on(Session::start())
}

pub(super) fn whole_on(session: Session) -> Session {
    let mut session = opened_on(session, PeriodKind::Year);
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

/// A part that lands, another period and the server's log again: each changes the
/// rows while the page settles, and no frame may draw them in the old heights.
#[test]
fn rows_and_their_heights_change_together() {
    let mut session = opened(PeriodKind::Year);
    assert_laid_out(&mut session.app);
    let first = Day::new(2026, 1, 1);
    let parts = [
        months(2026, 9),
        top(TopKind::Songs, first),
        top(TopKind::Artists, first),
        Err(ListensError::Unreadable(String::new())),
        hours(first),
    ];
    for part in parts {
        answer(&mut session.app, part);
        assert_laid_out(&mut session.app);
    }
    for kind in [PeriodKind::Month, PeriodKind::AllTime, PeriodKind::Year] {
        pick(
            &mut session,
            StatsMessage::PressPeriod(PeriodPick::Kind(kind)),
        );
        assert_laid_out(&mut session.app);
    }
    pick(
        &mut session,
        StatsMessage::PickSource(HistorySource::Server),
    );
    assert_laid_out(&mut session.app);
}

/// After no answer at all every part is asked for again, and none has "nothing".
#[test]
fn a_refresh_after_trouble_says_that_the_lists_are_on_their_way() {
    let mut session = opened(PeriodKind::Year);
    let app = &mut session.app;
    answer(app, months(2026, 9));
    answer(app, Err(ListensError::Offline(String::new())));
    let offline = listens_trouble(&ListensError::Offline(String::new()));
    for tab in [TopTab::Songs, TopTab::Artists, TopTab::Albums] {
        app.stats.tab = tab;
        assert_eq!(note(app, StatsRow::MostPlayed).as_ref(), Some(&offline));
    }
    app.refresh_listened(Day::today());
    let _ = app.update(Message::NoOp);
    for tab in [TopTab::Songs, TopTab::Artists, TopTab::Albums] {
        app.stats.tab = tab;
        let says = note(app, StatsRow::MostPlayed);
        assert_eq!(says.as_deref(), Some("Loading..."), "{tab:?}");
    }
    assert_eq!(app.stats.tile_state(Tile::Artists), PartState::Waiting);
    // Each is asked for once.
    let first = Day::new(2026, 1, 1);
    answer(app, months(2026, 9));
    for kind in [TopKind::Songs, TopKind::Artists, TopKind::Albums] {
        answer(app, top(kind, first));
    }
    answer(app, hours(first));
    assert_eq!(asked(app), None);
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

/// ListenBrainz counts its own periods alone.
#[test]
fn days_of_ones_own_are_the_servers() {
    let mut session = whole();
    let app = &mut session.app;
    let days = |app: &Nokkvi| app.stats_toolbar_data(ToolbarRoom::line(1200.0, 38.0)).days;
    assert_eq!(days(app), None);
    let chosen = StatsMessage::PickSource(HistorySource::Server);
    pick(&mut session, chosen);
    let app = &mut session.app;
    assert!(days(app).is_some());
    press(
        app,
        StatsMessage::ShowDays(Day::new(2026, 12, 3), Day::new(2026, 12, 9)),
    );
    let chosen = StatsMessage::PickSource(HistorySource::ListenBrainz);
    pick(&mut session, chosen);
    assert_eq!(session.app.stats.period, Period::Year(2026));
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

/// The ring stays on the second of two artists that share a name.
#[test]
fn two_of_one_name_are_two_stops() {
    let mut session = whole();
    let app = &mut session.app;
    let echo = |mbid: &str, plays| Ranked {
        name: "Echo".to_owned(),
        mbid: Some(mbid.to_owned()),
        plays,
        ..Ranked::default()
    };
    let mut answered = top(TopKind::Songs, Day::new(2026, 1, 1));
    if let Ok(Some(counted)) = &mut answered
        && let ListenedNumbers::Top(top) = &mut counted.value
    {
        top.entries = vec![echo("e-1", 40), echo("e-2", 30)];
    }
    app.refresh_listened(Day::today());
    let _ = app.update(Message::NoOp);
    answer(app, months(2026, 9));
    answer(app, answered);
    let stop = |app: &Nokkvi, place| {
        let row = (app.stats.rows.iter()).position(|row| *row == StatsRow::Top(place));
        app.stats.stop_at(row.expect("a row")).expect("a stop")
    };
    assert_ne!(stop(app, 0), stop(app, 1));
}

/// Once the History has read ListenBrainz's plays its matcher finds the songs
/// for the page too. A Refresh asks that one again for what the library lacked.
#[test]
fn a_refresh_looks_again_for_what_the_library_lacked() {
    use nokkvi_data::types::history::{ListenText, Play, PlayId, PlayTrack};
    let lacked = || Play {
        id: PlayId::Listen {
            at: 1,
            msid: String::new(),
        },
        at: 1,
        track: PlayTrack::Unmatched(ListenText {
            title: "Unowned".to_owned(),
            artist: "Somebody".to_owned(),
            ..ListenText::default()
        }),
    };
    for has_listens in [false, true] {
        let mut session = opened(PeriodKind::Year);
        if has_listens {
            session
                .app
                .history
                .show_source(HistorySource::ListenBrainz, 0);
        }
        assert_eq!(session.app.history.listens_held().is_some(), has_listens);
        let looked_up = |session: &mut Session| {
            let matcher = session.app.listens_matcher();
            session.ask(async move |shell| {
                let api = shell.songs_api().await.expect("a session");
                matcher.resolve(&api, vec![lacked()]).await;
            });
            let requests = session.server.requests().into_iter();
            requests.filter(|it| it.path == "/api/song").count()
        };
        let first = looked_up(&mut session);
        assert_eq!(looked_up(&mut session), first, "asked for once");
        session.app.refresh_listened(Day::today());
        assert_eq!(looked_up(&mut session), first + 1, "{has_listens}");
    }
}

/// "This year" can be months old, so the page says how old.
#[test]
fn the_page_says_when_it_was_counted() {
    let mut session = opened(PeriodKind::Year);
    let app = &mut session.app;
    answer(app, months(2026, 9));
    let mut older = top(TopKind::Songs, Day::new(2026, 1, 1));
    if let Ok(Some(counted)) = &mut older {
        counted.counted_at = noon_of(12, 18);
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

/// Its running bar can have a single day too: in January's first days this year
/// is that, and so is all time for who began then.
#[test]
fn a_bar_of_a_day_stands_for_what_the_period_is_drawn_by() {
    let first = Day::new(2027, 1, 1);
    for (kind, span) in [
        (PeriodKind::Month, BarSpan::Day),
        (PeriodKind::Year, BarSpan::Month),
        (PeriodKind::AllTime, BarSpan::Year),
    ] {
        let mut session = opened(kind);
        let app = &mut session.app;
        let bars = vec![ActivityBar {
            from: first,
            to: first,
            plays: 3,
        }];
        let activity = Activity { bars, before: None };
        answer(app, counted(first, ListenedNumbers::Activity(activity)));
        assert_eq!(app.stats.stats().map(|it| it.span), Some(span), "{kind:?}");
        let words = app.stats.chart_words(first).unwrap_or_default();
        assert_eq!(words.contains("days in UTC"), span == BarSpan::Day);
    }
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

/// Two days picked in the calendar are the period, whichever came first, and
/// the arrows go on by as many days.
#[test]
fn two_days_of_the_calendar_are_the_period() {
    let mut app = page();
    app.current_view = View::Stats;
    let data = app.stats_toolbar_data(ToolbarRoom::line(1200.0, 38.0));
    let (first, last) = data.days.expect("days to pick from");
    assert_eq!(last, Day::today());
    let menu = OpenMenu::Days {
        view: View::Stats,
        trigger_bounds: iced::Rectangle::with_size(iced::Size::new(24.0, 24.0)),
        days: Box::new(DayMenu {
            picker: DayPicker::for_span(first, last, data.span),
            on_pick: |from, to| Message::Stats(StatsMessage::ShowDays(from, to)),
            on_ask: |month| Message::Stats(StatsMessage::CountMonth(month)),
        }),
    };
    let run = |app: &mut Nokkvi, message| {
        let mut due = vec![message];
        while let Some(message) = due.pop() {
            due.extend(ready(app.update(message)));
        }
    };
    run(&mut app, Message::SetOpenMenu(Some(menu)));
    let Some(OpenMenu::Days { days, .. }) = &app.open_menu else {
        panic!("no calendar");
    };
    let known = days.picker.plays();
    assert!(matches!(known, MonthState::Loaded(_)), "{known:?}");
    let day = |day| Day::new(2026, 12, day);
    let take = |day| Message::Stats(StatsMessage::DayPicker(DayPickerMessage::Pick(day)));
    run(&mut app, take(day(9)));
    assert!(app.open_menu.is_some(), "one end is no span");
    run(&mut app, take(day(3)));
    assert!(app.open_menu.is_none());
    let span = |from, to| Period::Days {
        from: day(from),
        to: day(to),
    };
    assert_eq!(app.stats.period, span(3, 9));
    // Enter goes on with the arrow the ring is on.
    assert_eq!(app.stats.period_picked(), Some(PeriodPick::Earlier));
    press(&mut app, StatsMessage::PressPeriod(PeriodPick::Later));
    assert_eq!(app.stats.period, span(10, 16));
    let data = app.stats_toolbar_data(ToolbarRoom::line(1200.0, 38.0));
    assert_eq!(data.span, Some((day(10), day(16))));
}

/// Back from the day a bar opened, the chart is on that bar.
#[test]
fn the_picked_bar_outlives_a_look_at_another_view() {
    let mut session = whole();
    let app = &mut session.app;
    press(app, StatsMessage::PressBar(3));
    assert_eq!(app.stats.bar_picked(), Some(3));
    // As after every message under another view. Going there would read the
    // token this session has none of.
    app.stats_off_screen();
    let _ = app.update(Message::NoOp);
    assert!(app.stats.opened, "opened once more");
    assert_eq!(app.stats.bar_picked(), Some(3));
    assert_eq!(asked(app), None, "and nothing is asked for twice");
}

/// A pick made in the calendar is one of the server's log. The source can change
/// under it by an edit of config.toml.
#[test]
fn another_source_closes_the_calendar() {
    let mut session = whole();
    pick(
        &mut session,
        StatsMessage::PickSource(HistorySource::Server),
    );
    let app = &mut session.app;
    press(app, StatsMessage::PressPeriod(PeriodPick::Days));
    assert!(matches!(app.open_menu, Some(OpenMenu::Days { .. })));
    app.settings.history_source = HistorySource::ListenBrainz;
    app.settle_stats_source(TODAY);
    assert!(app.stats.is_listens());
    assert!(app.open_menu.is_none());

    // One that was on its way finds nothing to pick.
    let period = app.stats.period;
    press(
        app,
        StatsMessage::ShowDays(Day::new(2026, 12, 3), Day::new(2026, 12, 9)),
    );
    assert_eq!(app.stats.period, period);
}

/// What a heading's menu leaves out, it says.
#[test]
fn a_headings_menu_says_what_the_library_lacks() {
    use LibraryContextEntry::{AddToPlaylist, AddToQueue};
    let mut session = whole();
    let heading = (session.app.stats.rows.iter())
        .position(|row| *row == StatsRow::MostPlayed)
        .expect("the lists");
    for (entry, says) in [
        (AddToPlaylist, "1 of these isn't in your library"),
        (AddToQueue, "Added 1 song to queue, 1 isn't in your library"),
    ] {
        session.app.toast.toasts.clear();
        let chosen = StatsMessage::ContextMenuAction(heading, entry);
        session.follow(Message::Stats(chosen));
        let said = toasts(&session.app);
        assert!(said.contains(&says), "{said:?}");
    }
}

/// With nothing under it in the library a heading has no menu.
#[tokio::test]
async fn a_heading_over_nothing_to_play_has_no_menu() {
    let renderer = crate::test_helpers::software_renderer().await;
    let mut app = page();
    let menu = |app: &Nokkvi| {
        let data = app.build_stats_view_data(false, ArtworkBleed::NONE);
        let view = app.stats_page.view(&data, None);
        let mut hand = Hand::new(&renderer, view, (1400.0, 2000.0));
        let right = iced::mouse::Event::ButtonPressed(iced::mouse::Button::Right);
        let at = hand.middle(Some("Most Played"));
        let sent = hand.gesture(&[(right, at)]);
        format!("{sent:?}").contains("SetOpenMenu(Some")
    };
    let _ = app.update(Message::NoOp);
    assert!(menu(&app));
    app.change_stats(|stats| {
        let shown = Arc::make_mut(&mut stats.shown.as_mut().expect("numbers").1);
        for song in &mut shown.songs {
            song.id = None;
        }
    });
    assert!(!menu(&app), "a menu that can do nothing");
}
