use super::{
    sample::{TODAY, at, log_of, song},
    *,
};
use crate::types::{
    day_picker::Month,
    history::{Credit, clock_text},
};

fn day(month: u32, day: u32) -> Day {
    Day::new(2026, month, day)
}

fn credit(name: &str) -> Credit {
    Credit {
        id: format!("artist {name}"),
        name: name.to_owned(),
    }
}

fn genre(name: &str) -> Credit {
    Credit {
        id: format!("genre {name}"),
        name: name.to_owned(),
    }
}

/// "tea" is by two artists and of two genres, "bus" by one of them.
fn songs() -> Vec<HistorySong> {
    let mut bus = song("bus", "Night Bus", "Examples", "Demo Tape", 100);
    bus.genres = vec![genre("Dub")];
    let mut tea = song("tea", "Green Tea", "Trio feat. Examples", "Kettle", 200);
    tea.artists = vec![credit("Trio"), credit("Examples")];
    tea.genres = vec![genre("Jazz"), genre("Dub")];
    let red = song("red", "Red", "Placeholder", "Colours", 30);
    let mut bare = song("bare", "track 1", "[Unknown Artist]", "[Unknown Album]", 7);
    bare.genres = Vec::new();
    vec![bus, tea, red, bare]
}

fn log(plays: &[(Day, u32, &str)]) -> PlaysInput {
    let plays = plays.iter();
    log_of(
        plays.map(|(day, hour, song)| (at(*day, *hour, 0), (*song).to_owned())),
        songs(),
    )
}

fn year(input: &PlaysInput) -> Stats {
    work_out(input, Period::Year(2026), TODAY)
}

/// Name, plays, seconds.
fn read(list: &[Ranked]) -> Vec<(&str, u32, u64)> {
    (list.iter())
        .map(|entry| (entry.name.as_str(), entry.plays, entry.seconds))
        .collect()
}

#[test]
fn a_play_counts_for_each_credited_artist_and_each_genre() {
    let stats = year(&log(&[
        (day(3, 1), 9, "tea"),
        (day(3, 1), 10, "tea"),
        (day(3, 2), 9, "bus"),
        (day(3, 2), 10, "red"),
    ]));
    assert_eq!(
        read(&stats.songs),
        [("Green Tea", 2, 400), ("Red", 1, 30), ("Night Bus", 1, 100)],
        "of two alike the one played last comes first"
    );
    assert_eq!(
        read(&stats.artists),
        [
            ("Examples", 3, 500),
            ("Trio", 2, 400),
            ("Placeholder", 1, 30)
        ]
    );
    assert_eq!(read(&stats.genres), [("Dub", 3, 500), ("Jazz", 2, 400)]);
    let album = &stats.albums[0];
    assert_eq!((album.name.as_str(), album.plays), ("Kettle", 2));
    assert_eq!(album.id.as_deref(), Some("album Kettle"));
    assert_eq!(album.by, "Trio feat. Examples");
    let totals = &stats.totals;
    assert_eq!((totals.plays, totals.seconds), (4, 530));
    assert_eq!((totals.songs, totals.artists, totals.albums), (3, 3, 3));

    // The cover of their most played song, and when they were last heard.
    let examples = &stats.artists[0];
    assert_eq!(examples.cover_song.as_deref(), Some("tea"));
    assert_eq!(examples.last, at(day(3, 2), 9, 0));
}

/// Two albums of one name are two; one named by its album artist.
#[test]
fn an_album_is_known_by_its_id() {
    let mut input = log(&[(day(3, 1), 9, "bus"), (day(3, 1), 10, "red")]);
    let red = input.songs.get_mut("red").map(Arc::make_mut).unwrap();
    red.song.album = "Demo Tape".to_owned();
    red.song.album_artist = Some("Various".to_owned());
    let stats = year(&input);
    let albums: Vec<_> = (stats.albums.iter())
        .map(|album| (album.name.as_str(), album.by.as_str()))
        .collect();
    assert_eq!(
        albums,
        [("Demo Tape", "Various"), ("Demo Tape", "Examples")]
    );
}

/// What Navidrome files untagged songs under is no artist and no album, and a
/// song that is gone is in no list; their plays are plays all the same.
#[test]
fn untagged_and_lost_songs_count_as_plays() {
    let stats = year(&log(&[
        (day(3, 1), 9, "bare"),
        (day(3, 2), 9, "gone"),
        (day(3, 2), 10, "gone"),
        (day(3, 3), 9, "bus"),
    ]));
    let totals = &stats.totals;
    assert_eq!((totals.plays, totals.seconds), (4, 107));
    assert_eq!((totals.songs, totals.artists, totals.albums), (2, 1, 1));
    assert_eq!(totals.new_artists, 1);
    assert_eq!(read(&stats.genres), [("Dub", 1, 100)]);
    assert_eq!(stats.days, [(day(3, 1), 1), (day(3, 2), 2), (day(3, 3), 1)]);
    assert_eq!(stats.bars[2].plays, 4);
}

/// The History leaves these out, so nothing is counted of them.
#[test]
fn plays_from_before_2000_are_in_no_number() {
    let input = log_of(
        [
            (0, "red".to_owned()),
            (86_400, "tea".to_owned()),
            (at(day(5, 1), 9, 0), "bus".to_owned()),
        ],
        songs(),
    );
    assert_eq!(log_reach(&input.plays), Some((day(5, 1), day(5, 1))));
    let stats = work_out(&input, Period::AllTime, TODAY);
    assert_eq!(read(&stats.songs), [("Night Bus", 1, 100)]);
    assert_eq!(stats.bars.len(), 8, "from May on");
    let empty = log_of([(0, "red".to_owned())], songs());
    assert_eq!(work_out(&empty, Period::AllTime, TODAY), Stats::default());
}

fn new_ones(stats: &Stats) -> Vec<(&str, u32)> {
    (stats.new_artists.iter())
        .map(|new| (new.artist.name.as_str(), new.artist.plays))
        .collect()
}

#[test]
fn an_artist_is_new_in_the_period_of_their_first_play() {
    let input = log(&[
        (day(3, 1), 9, "bus"),
        (day(3, 2), 9, "tea"),
        (day(4, 2), 9, "tea"),
        (day(4, 3), 9, "tea"),
    ]);
    let month = |month| work_out(&input, Period::Month(Month::new(2026, month)), TODAY);
    assert_eq!(new_ones(&month(3)), [("Examples", 2), ("Trio", 1)]);
    assert_eq!(new_ones(&month(4)), []);
    let march = month(3);
    let examples = &march.new_artists[0];
    assert_eq!(examples.first, at(day(3, 1), 9, 0));
    assert_eq!(examples.first_song, "Night Bus");
    assert_eq!(year(&input).totals.new_artists, 2);
}

/// Any song of theirs from before the log tells, played in the period or not,
/// and one that nobody knows it of yet.
#[test]
fn an_artist_heard_before_the_log_began_is_not_new() {
    for before in [Some(4), None] {
        let mut input = log(&[(day(3, 1), 9, "bus"), (day(4, 2), 9, "tea")]);
        let tea = input.songs.get_mut("tea").map(Arc::make_mut).unwrap();
        tea.before_log = before;
        let march = Period::Month(Month::new(2026, 3));
        assert_eq!(new_ones(&work_out(&input, march, TODAY)), [], "{before:?}");
        assert_eq!(year(&input).totals.new_artists, 0, "{before:?}");
    }
}

#[test]
fn days_in_a_row_go_over_a_month_and_end_with_a_day_off() {
    let mut plays = vec![(day(2, 25), 9, "bus"), (day(2, 25), 22, "bus")];
    plays.extend((27..=28).map(|d| (day(2, d), 9, "bus")));
    plays.extend((1..=2).map(|d| (day(3, d), 0, "bus")));
    let input = log(&plays);
    let stats = year(&input);
    assert_eq!(stats.totals.longest_run, 4);
    assert_eq!(stats.totals.busiest, Some((day(2, 25), 2)));
    // A month knows its own days alone.
    let march = work_out(&input, Period::Month(Month::new(2026, 3)), TODAY);
    assert_eq!(march.totals.longest_run, 2);
    assert_eq!(march.totals.busiest, Some((day(3, 2), 1)), "the later one");
    // Today without a play yet breaks nothing.
    let stats = work_out(&input, Period::Year(2026), day(3, 3));
    assert_eq!(stats.totals.longest_run, 4);
}

/// The plays by period, on the days given of a log with one play a day from
/// January 1 2024 on.
#[test]
fn a_running_period_is_compared_up_to_the_same_day() {
    let start = Day::new(2024, 1, 1);
    let every_day = (0..1100).map(|n| (period::plus(start, n), 12, "bus"));
    let input = log(&every_day.collect::<Vec<_>>());
    let before = |period, today| work_out(&input, period, today).totals.before;
    let of = |kind, today| before(Period::holding(kind, today), today);
    let (week, month, year) = (PeriodKind::Week, PeriodKind::Month, PeriodKind::Year);

    assert_eq!(before(Period::Year(2025), TODAY), Some(366), "all of 2024");
    // February 28 2025 against the one of 2024; the leap day is after it.
    assert_eq!(of(year, Day::new(2025, 2, 28)), Some(31 + 28));
    assert_eq!(of(year, Day::new(2025, 3, 1)), Some(31 + 29 + 1));
    assert_eq!(of(month, day(3, 10)), Some(10));
    assert_eq!(of(month, day(3, 30)), Some(28), "February has no more");
    assert_eq!(before(Period::Month(Month::new(2026, 4)), TODAY), Some(31));
    assert_eq!(of(week, day(7, 5)), Some(1), "a Sunday");
    assert_eq!(of(week, day(7, 8)), Some(4));
    let days = |from, to| before(Period::Days { from, to }, TODAY);
    assert_eq!(days(day(5, 1), day(5, 10)), Some(10));
    assert_eq!(
        days(day(12, 28), day(12, 31)),
        Some(3),
        "today is the third"
    );

    // Nothing to compare with where the log doesn't reach over all of it.
    assert_eq!(before(Period::Year(2024), TODAY), None);
    assert_eq!(days(Day::new(2024, 1, 5), Day::new(2024, 1, 9)), None);
    assert_eq!(before(Period::AllTime, TODAY), None);
}

#[test]
fn a_bar_is_a_day_a_month_or_a_year() {
    let since = |from: Day| log(&[(from, 9, "bus"), (day(12, 29), 9, "tea")]);
    let spans = |input: &PlaysInput, period| -> Vec<(Day, Day)> {
        let stats = work_out(input, period, TODAY);
        stats.bars.iter().map(|bar| (bar.from, bar.to)).collect()
    };
    let input = since(day(1, 20));

    let week = spans(&input, Period::Week(day(12, 27)));
    assert_eq!(week.len(), 7, "the days to come too");
    assert_eq!(week[6], (Day::new(2027, 1, 2), Day::new(2027, 1, 2)));
    assert_eq!(spans(&input, Period::Month(Month::new(2026, 2))).len(), 28);
    let months = spans(&input, Period::Year(2026));
    assert_eq!(months.len(), 12);
    assert_eq!(months[1], (day(2, 1), day(2, 28)));

    // All of the log: from its first day to today, by month for two years.
    let all = spans(&input, Period::AllTime);
    assert_eq!((all.len(), all[0]), (12, (day(1, 20), day(1, 31))));
    assert_eq!(all[11], (day(12, 1), TODAY));
    let two_years = since(Day::new(2025, 1, 1));
    assert_eq!(spans(&two_years, Period::AllTime).len(), 24);
    let longer = spans(&since(Day::new(2024, 12, 31)), Period::AllTime);
    let whole = (Day::new(2025, 1, 1), Day::new(2025, 12, 31));
    assert_eq!((longer.len(), longer[1]), (3, whole));

    let days = |from, to| spans(&input, Period::Days { from, to });
    assert_eq!(days(day(3, 1), day(5, 1)).len(), 62);
    let by_month = days(day(3, 1), day(5, 2));
    assert_eq!(by_month.len(), 3);
    assert_eq!(by_month[2], (day(5, 1), day(5, 2)));
}

#[test]
fn a_bar_names_its_own_most_played_album() {
    let stats = year(&log(&[
        (day(1, 1), 9, "bus"),
        (day(2, 1), 9, "bus"),
        (day(2, 2), 9, "tea"),
        (day(2, 3), 9, "tea"),
        (day(3, 31), 23, "red"),
    ]));
    let top = |bar: usize| {
        let album = stats.bars[bar].top_album.as_ref()?;
        Some((album.name.as_str(), album.plays))
    };
    assert_eq!(top(0), Some(("Demo Tape", 1)));
    assert_eq!(top(1), Some(("Kettle", 2)));
    assert_eq!((stats.bars[1].plays, stats.bars[1].seconds), (3, 500));
    assert_eq!(top(2), Some(("Colours", 1)));
    assert_eq!((top(3), stats.bars[3].plays), (None, 0));
}

/// A play on every quarter of an hour of a year is counted under the hour its
/// clock time says, clock changes included wherever this runs.
#[test]
fn an_hour_is_what_the_clock_said() {
    let (from, to) = (at(day(1, 1), 0, 0), at(Day::new(2027, 1, 1), 0, 0));
    let quarters: Vec<i64> = (from..to).step_by(900).collect();
    let input = log_of(quarters.iter().map(|at| (*at, "bus".to_owned())), songs());
    let hours = year(&input).hours.unwrap();
    let mut wanted = [0_u32; 24];
    for at in &quarters {
        wanted[clock_text(*at)[..2].parse::<usize>().unwrap()] += 1;
    }
    let by_hour: Vec<u32> = (0..24)
        .map(|h| hours.iter().map(|day| day[h]).sum())
        .collect();
    assert_eq!(by_hour, wanted);

    // July 5 2026 was a Sunday.
    let stats = year(&log(&[(day(7, 5), 0, "bus"), (day(7, 11), 23, "bus")]));
    let hours = stats.hours.unwrap();
    assert_eq!((hours[0][0], hours[6][23]), (1, 1));
    assert_eq!(hours.as_flattened().iter().sum::<u32>(), 2);
}

#[test]
fn a_list_ends_at_a_hundred_and_its_count_does_not() {
    let many: Vec<_> = (0..130)
        .map(|n| {
            song(
                &format!("s{n}"),
                &format!("Song {n}"),
                &format!("Artist {n}"),
                "One",
                60,
            )
        })
        .collect();
    let plays = (0..130).map(|n| (at(day(6, 1), 0, 0) + n, format!("s{n}")));
    let stats = year(&log_of(plays, many));
    assert_eq!((stats.songs.len(), stats.totals.songs), (100, 130));
    assert_eq!(
        (stats.new_artists.len(), stats.totals.new_artists),
        (100, 130)
    );
    assert_eq!(stats.songs[0].name, "Song 129");
}

/// A client whose clock is ahead: the History shows the play at its top.
#[test]
fn a_play_of_tomorrow_is_part_of_all_time() {
    let input = log(&[(day(12, 1), 9, "bus"), (day(12, 31), 9, "tea")]);
    let stats = work_out(&input, Period::AllTime, TODAY);
    assert_eq!(stats.totals.plays, 2);
}

#[test]
fn a_recap_wants_thirty_plays_and_says_since_when() {
    let plays = |from: Day, count: i64| {
        let days = (0..count).map(|n| (period::plus(from, n), 9, "bus"));
        log(&days.collect::<Vec<_>>())
    };
    let input = plays(Day::new(2025, 12, 3), 59);
    assert_eq!(recap(&input, 2025, TODAY), None, "29 of them");
    let of_2026 = recap(&input, 2026, TODAY).expect("thirty more");
    assert_eq!((of_2026.since, of_2026.so_far), (None, true));
    assert_eq!(recap_year(&input.plays, 2027), Some(2026));
    assert_eq!(recap_year(&input.plays, 2025), None);

    let input = plays(Day::new(2025, 12, 2), 30);
    let of_2025 = recap(&input, 2025, TODAY).expect("thirty");
    assert_eq!(of_2025.since, Some(Day::new(2025, 12, 2)));
    assert!(!of_2025.so_far);
    assert_eq!(of_2025.stats, work_out(&input, Period::Year(2025), TODAY));
    assert_eq!(of_2025.months.len(), 12);
    let december = of_2025.months[11].as_ref().map(|album| album.plays);
    assert_eq!((of_2025.months[10].is_some(), december), (false, Some(30)));
    assert_eq!(recap_year(&input.plays, 2026), Some(2025));

    let whole = recap(&plays(Day::new(2025, 1, 1), 40), 2025, TODAY).expect("forty");
    assert_eq!(whole.since, None, "the whole year is in the log");
}

/// The views' tests draw it: every part has something in it.
#[test]
fn the_sample_fills_every_part() {
    let recap = sample::recap();
    let stats = &recap.stats;
    assert_eq!(stats, &sample::stats());
    assert!(stats.bars.iter().all(|bar| bar.plays > 0));
    assert!(recap.months.iter().all(Option::is_some));
    assert_eq!(new_ones(stats).len(), 1, "{:?}", new_ones(stats));
    assert!(stats.totals.before.is_none() && stats.totals.longest_run > 9);
    let lists = [&stats.songs, &stats.artists, &stats.albums, &stats.genres];
    assert!(lists.iter().all(|list| list.len() >= 5));
}
