//! Loving and rating what the ring is on in Stats, by its keys.

use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::Duration,
};

use iced::Task;
use nokkvi_data::{
    backend::{albums::AlbumUIViewData, artists::ArtistUIViewData},
    services::api::test_server::{NO_ANSWER, Recorded},
    types::{ItemKind, history_rows::Whose, stats::sample},
};
use parking_lot::Mutex;

use super::{
    recap::toasts,
    stats::{at_cursor, go_to, page, press},
};
use crate::{
    Nokkvi, View,
    app_message::{HotkeyMessage, Message, PlayRecordMessage},
    state::{StatsRow, TopTab},
    test_helpers::history_of,
    test_session::Session,
    update::hotkeys::CenterItem,
    views::{StatsMessage, top_entries},
    widgets::context_menu::{
        LibraryContextEntry, artist_entries, library_entries_with_folder, song_entries_with_folder,
    },
};

/// What the server has of a love and a rating, whatever nokkvi holds: here
/// everything is loved and has two stars until it is told otherwise.
#[derive(Default)]
pub(super) struct OnServer {
    pub(super) marks: HashMap<String, (bool, u32)>,
    /// Reads fail.
    pub(super) is_down: bool,
    /// Reads get no answer at all.
    is_silent: bool,
    /// Loves and ratings are refused.
    refuses: bool,
    /// Loves and ratings are taken and never answered.
    holds_writes: bool,
    /// The session's token is no good any more.
    is_expired: bool,
    /// The read that names this song fails, or gets no answer (`true`).
    pub(super) lost: Option<(String, bool)>,
    /// How often it counts every song played.
    pub(super) plays: u32,
}

impl OnServer {
    fn of(&mut self, id: &str) -> &mut (bool, u32) {
        self.marks.entry(id.to_owned()).or_insert((true, 2))
    }

    /// The answer to `request`, where it is about a love or a rating.
    fn answer(&mut self, request: &Recorded) -> Option<(u16, String)> {
        let path = request.path.as_str();
        if let Some(call) = path.strip_prefix("/rest/") {
            if !["star", "unstar", "setRating"].contains(&call) {
                return None;
            }
            if self.refuses {
                return Some((500, String::new()));
            }
            let rating = request.param("rating").and_then(|it| it.parse().ok());
            let mark = self.of(&request.param("id")?);
            match rating {
                Some(rating) => mark.1 = rating,
                None => mark.0 = call == "star",
            }
            return self.holds_writes.then(|| (NO_ANSWER, String::new()));
        }
        let one = (path.strip_prefix("/api/artist/")).or_else(|| path.strip_prefix("/api/album/"));
        let songs = (path == "/api/song").then(|| {
            (request.query.split('&'))
                .filter_map(|pair| pair.strip_prefix("id="))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        });
        // The made-up ids have spaces.
        let ids = (one.map(|id| vec![id.replace("%20", " ")])).or(songs)?;
        if self.is_silent {
            return Some((NO_ANSWER, String::new()));
        }
        if self.is_expired {
            return Some((401, String::new()));
        }
        let lost = (self.lost.as_ref()).filter(|(lost, _)| ids.contains(lost));
        if let Some((_, is_silent)) = lost {
            return Some((if *is_silent { NO_ANSWER } else { 500 }, String::new()));
        }
        if self.is_down {
            return Some((500, String::new()));
        }
        let plays = self.plays;
        let mut rows: Vec<_> = (ids.iter())
            .map(|id| {
                let (starred, rating) = *self.of(id);
                let song = sample::input()
                    .songs
                    .get(id)
                    .map(|it| it.song.title.clone());
                let name = song.unwrap_or_else(|| id.clone());
                serde_json::json!({
                    "id": id, "name": name, "title": name, "starred": starred, "rating": rating,
                    "playCount": plays,
                })
            })
            .collect();
        let body = if one.is_some() {
            rows.remove(0)
        } else {
            rows.into()
        };
        Some((200, body.to_string()))
    }
}

pub(super) type Server = Arc<Mutex<OnServer>>;

/// The made-up 2026 with that server behind it.
pub(super) fn session() -> (Session, Server) {
    let (mut session, server) = marking();
    let shell = session.app.app_service.take();
    session.app = page();
    session.app.app_service = shell;
    (session, server)
}

pub(super) fn marking() -> (Session, Server) {
    let server = Server::default();
    let here = Arc::clone(&server);
    let session = Session::serving(move |request| here.lock().answer(request));
    (session, server)
}

/// Hand every answer on, and theirs, until nothing more comes.
pub(super) fn hand_on(session: &mut Session, first: impl IntoIterator<Item = Message>) {
    let mut next: VecDeque<Message> = first.into_iter().collect();
    for _ in 0..300 {
        let Some(message) = next.pop_front() else {
            return;
        };
        next.extend(session.send(message));
    }
    panic!("still at it: {next:?}");
}

/// What `message` leads to within `time`, as the root gets it; what is still on
/// its way then is given up.
fn send_for(session: &mut Session, message: Message, time: Duration) -> Vec<Message> {
    session.run_stamped(|app| {
        let (work, handle) = app.update(message).abortable();
        let end = Task::future(tokio::time::sleep(time)).then(move |()| {
            handle.abort();
            Task::none()
        });
        Task::batch([work, end])
    })
}

/// Press a key and see it through.
pub(super) fn all(session: &mut Session, message: Message) {
    hand_on(session, [message]);
}

fn key(key: HotkeyMessage) -> Message {
    Message::Hotkey(key)
}

pub(super) fn love() -> Message {
    key(HotkeyMessage::ToggleStar)
}

pub(super) fn up() -> Message {
    key(HotkeyMessage::IncreaseRating)
}

fn down() -> Message {
    key(HotkeyMessage::DecreaseRating)
}

/// The ring on the first entry of `tab`, and its id.
fn on_first(app: &mut Nokkvi, tab: TopTab) -> String {
    let _ = press(app, StatsMessage::PickTab(tab));
    go_to(app, StatsRow::Top(0));
    app.stats.top()[0].id.clone().expect("an id")
}

/// The loves and ratings the server was sent, in order: `star s1`, `s1 = 4`.
pub(super) fn writes(session: &Session) -> Vec<String> {
    let requests = session.server.requests().into_iter();
    requests
        .filter_map(|it| {
            let id = it.param("id").unwrap_or_default();
            match it.path.strip_prefix("/rest/")? {
                call @ ("star" | "unstar") => Some(format!("{call} {id}")),
                "setRating" => Some(format!("{id} = {}", it.param("rating")?)),
                _ => None,
            }
        })
        .collect()
}

/// How often the server was asked how a thing is marked.
pub(super) fn reads(session: &Session) -> usize {
    let requests = session.server.requests().into_iter();
    let read = ["/api/artist/", "/api/album/", "/api/song"];
    requests
        .filter(|it| read.iter().any(|path| it.path.starts_with(path)))
        .count()
}

/// Three entries with a love and a rating, of each kind.
const TABS: [TopTab; 3] = [TopTab::Songs, TopTab::Artists, TopTab::Albums];

/// The kept log knows nothing of a rating given since: one more star than the
/// server has, never one more than the kept copy.
#[test]
fn a_rating_goes_by_what_the_server_has() {
    for tab in TABS {
        let (mut session, server) = session();
        let id = on_first(&mut session.app, tab);
        server.lock().marks.insert(id.clone(), (false, 4));
        all(&mut session, up());
        assert_eq!(writes(&session), [format!("{id} = 5")], "{tab:?}");
        all(&mut session, down());
        assert_eq!(writes(&session)[1..], [format!("{id} = 4")], "{tab:?}");
    }
}

/// A song loved since the log was kept loses its love, and keeps its stars.
#[test]
fn a_loved_song_loses_its_love() {
    for tab in TABS {
        let (mut session, server) = session();
        let id = on_first(&mut session.app, tab);
        server.lock().marks.insert(id.clone(), (true, 4));
        all(&mut session, love());
        assert_eq!(writes(&session), [format!("unstar {id}")], "{tab:?}");
        assert_eq!(server.lock().marks[&id], (false, 4), "{tab:?}");
    }
}

/// Another client changes it while Stats is open, with or without the server
/// saying so.
#[test]
fn a_love_from_elsewhere_counts() {
    use crate::services::navidrome_sse::LibraryChange;
    for (tab, kind) in TABS
        .into_iter()
        .zip([ItemKind::Song, ItemKind::Artist, ItemKind::Album])
    {
        for is_told in [true, false] {
            let (mut session, server) = session();
            let id = on_first(&mut session.app, tab);
            all(&mut session, love());
            server.lock().marks.insert(id.clone(), (true, 3));
            if is_told {
                let news = LibraryChange::for_annotation(kind, id.clone());
                all(&mut session, Message::LibraryChanged(news));
            }
            all(&mut session, love());
            all(&mut session, up());
            let sent = [
                format!("unstar {id}"),
                format!("unstar {id}"),
                format!("{id} = 4"),
            ];
            assert_eq!(writes(&session), sent, "{tab:?}, told: {is_told}");
        }
    }
}

/// With ListenBrainz's counts on show too, whose lists hold older copies.
#[test]
fn listenbrainz_copies_of_a_song_have_no_say() {
    let (session, server) = marking();
    let mut session = super::stats_listened::whole_on(session);
    assert!(session.app.stats.is_listens(), "precondition");
    let id = on_first(&mut session.app, TopTab::Songs);
    server.lock().marks.insert(id.clone(), (true, 4));
    all(&mut session, love());
    assert_eq!(writes(&session), [format!("unstar {id}")]);
}

/// A refused change is one the next press knows nothing of: also not when a
/// phone changes the same thing right after.
#[test]
fn a_refused_write_is_not_counted_on() {
    for tab in TABS {
        let (mut session, server) = session();
        let id = on_first(&mut session.app, tab);
        server.lock().marks.insert(id.clone(), (false, 1));
        server.lock().refuses = true;
        all(&mut session, love());
        assert_eq!(writes(&session), [format!("star {id}")], "{tab:?}");
        assert_eq!(server.lock().marks[&id], (false, 1), "{tab:?}: no stars");
        server.lock().refuses = false;
        server.lock().marks.insert(id.clone(), (true, 3));
        all(&mut session, love());
        all(&mut session, up());
        assert_eq!(
            writes(&session)[1..],
            [format!("unstar {id}"), format!("{id} = 4")],
            "{tab:?}"
        );
    }
}

/// Presses before the answer add up to one change, asked about once.
#[test]
fn presses_before_the_answer_add_up() {
    for tab in TABS {
        for (keys, sent) in [
            ([up(), up()], Some("= 4")),
            ([down(), up()], None),
            ([love(), love()], None),
        ] {
            let (mut session, _) = session();
            let id = on_first(&mut session.app, tab);
            let answers: Vec<_> = keys.into_iter().flat_map(|key| session.send(key)).collect();
            assert_eq!(reads(&session), 1, "{tab:?}");
            assert!(writes(&session).is_empty(), "{tab:?}: too early");
            hand_on(&mut session, answers);
            let sent: Vec<_> = sent.into_iter().map(|it| format!("{id} {it}")).collect();
            assert_eq!(writes(&session), sent, "{tab:?}");
        }
    }
}

/// The Artists or Albums list lands between two presses: they still cancel out.
#[test]
fn a_list_that_lands_between_two_presses_has_no_say() {
    let (mut session, _) = session();
    let id = on_first(&mut session.app, TopTab::Artists);
    let mut answers = session.send(love());
    let row = ArtistUIViewData {
        id,
        ..ArtistUIViewData::default()
    };
    session.app.library.artists.set_first_page(vec![row], 1);
    answers.extend(session.send(love()));
    hand_on(&mut session, answers);
    assert_eq!(writes(&session), [""; 0]);
}

/// A press while a change is on its way waits for it, and is asked about anew.
/// A love is through once its five stars are: one star less is four then.
#[test]
fn a_press_during_a_write_comes_after_it() {
    let (mut session, server) = session();
    let id = on_first(&mut session.app, TopTab::Songs);
    server.lock().marks.insert(id.clone(), (false, 1));
    let read = session.send(love());
    let loved: Vec<_> = read.into_iter().flat_map(|it| session.send(it)).collect();
    let mut late = session.send(down());
    for answer in loved {
        late.extend(session.send(answer));
    }
    assert_eq!(reads(&session), 1, "the stars are still on their way");
    hand_on(&mut session, late);
    let sent = [
        format!("star {id}"),
        format!("{id} = 5"),
        format!("{id} = 4"),
    ];
    assert_eq!(writes(&session), sent);
    assert_eq!(reads(&session), 2);
}

#[test]
fn the_keys_go_for_what_is_at_the_ring() {
    for tab in TABS {
        let (mut session, _) = session();
        let id = on_first(&mut session.app, tab);
        all(&mut session, love());
        all(&mut session, love());
        // A song's love gives it five stars.
        let mut sent = vec![format!("unstar {id}"), format!("star {id}")];
        if tab == TopTab::Songs {
            sent.push(format!("{id} = 5"));
        }
        assert_eq!(writes(&session), sent, "{tab:?}");
        assert_eq!(at_cursor(&session.app), Some(StatsRow::Top(0)));
    }
}

/// A list that has it loaded may be as old as the log: the server is asked.
#[test]
fn what_another_list_has_loaded_has_no_say() {
    let (mut session, _) = session();
    let id = on_first(&mut session.app, TopTab::Albums);
    let row = AlbumUIViewData {
        id: id.clone(),
        rating: Some(1),
        ..AlbumUIViewData::default()
    };
    session.app.library.albums.set_first_page(vec![row], 1);
    all(&mut session, up());
    assert_eq!(writes(&session), [format!("{id} = 3")]);
}

#[test]
fn a_server_that_can_not_say_changes_nothing() {
    for tab in TABS {
        let (mut session, server) = session();
        on_first(&mut session.app, tab);
        let name = session.app.stats.top()[0].name.clone();
        server.lock().is_down = true;
        for press in [love(), up()] {
            all(&mut session, press);
            let says = format!("Couldn't read \"{name}\" from the server");
            assert_eq!(toasts(&session.app).last(), Some(&says.as_str()));
        }
        assert_eq!(writes(&session), [""; 0], "{tab:?}");
        // The next press asks again.
        assert_eq!(reads(&session), 2, "{tab:?}");
    }
}

/// A server that never answers: words, no change, and the keys work again.
#[test]
fn an_answer_that_never_comes_changes_nothing() {
    for tab in TABS {
        let (mut session, server) = session();
        let id = on_first(&mut session.app, tab);
        let name = session.app.stats.top()[0].name.clone();
        session.app.marks.patience = Duration::from_millis(100);
        server.lock().is_silent = true;
        let mut answers = session.send(up());
        answers.extend(session.send(up()));
        hand_on(&mut session, answers);
        assert_eq!(writes(&session), [""; 0], "{tab:?}");
        let says = format!("Couldn't read \"{name}\" from the server");
        assert_eq!(toasts(&session.app), [says.as_str()], "{tab:?}");

        server.lock().is_silent = false;
        session.app.marks.patience = Duration::from_secs(10);
        all(&mut session, up());
        assert_eq!(writes(&session), [format!("{id} = 3")], "{tab:?}");
    }
}

/// A skipped song no log knows is loved once it was looked up, and the page
/// remembers that it is.
#[test]
fn a_skipped_song_is_loved() {
    let (mut session, server) = session();
    let mut heard = super::stats_lower::record();
    heard.most_skipped[0].0.id = Some("s9".to_owned());
    heard.most_skipped[0].0.name = "Never Logged".to_owned();
    super::stats_lower::hear(&mut session.app, heard);
    go_to(&mut session.app, StatsRow::Skipped(0));
    all(&mut session, love());
    assert_eq!(writes(&session), [""; 0]);
    let says = "Can't find \"Never Logged\" on the server";
    assert_eq!(toasts(&session.app).last(), Some(&says));

    let mut song = (*sample::input().songs["s1"]).clone();
    song.song.id = "s9".to_owned();
    song.song.starred = false;
    let found = PlayRecordMessage::SkippedSongs {
        asked: vec!["s9".to_owned()],
        songs: Ok([("s9".to_owned(), Arc::new(song))].into()),
    };
    session.send(Message::PlayRecord(found));
    server.lock().marks.insert("s9".to_owned(), (false, 0));
    all(&mut session, love());
    all(&mut session, love());
    assert_eq!(writes(&session), ["star s9", "s9 = 5", "unstar s9"]);
}

/// The ring is plainly somewhere: "No item selected" would be a lie.
#[test]
fn where_nothing_can_be_loved_the_words_say_why() {
    let (mut session, _) = session();
    let app = &mut session.app;
    let says = |app: &mut Nokkvi| {
        let _ = app.update(love());
        let loved = toasts(app).last().map(|it| (*it).to_owned());
        let _ = app.update(key(HotkeyMessage::IncreaseRating));
        assert_eq!(toasts(app).last().map(|it| (*it).to_owned()), loved);
        loved.unwrap_or_default()
    };
    go_to(app, StatsRow::Chart);
    assert_eq!(says(app), "Pick a song, an artist or an album first");
    on_first(app, TopTab::Genres);
    assert_eq!(says(app), "Genres can't be loved or rated");
    on_first(app, TopTab::Songs);
    let (_, stats) = app.stats.shown.as_mut().expect("numbers");
    let song = &mut Arc::make_mut(stats).songs[0];
    (song.id, song.name) = (None, "Unowned".to_owned());
    assert_eq!(says(app), "\"Unowned\" isn't in your library");
    assert_eq!(writes(&session), [""; 0]);
}

/// The rows' menus are those of the views of their kinds, but for Get Info,
/// which wants more than the log has; an artist has Show Plays in its place.
#[test]
fn the_menus_are_those_of_the_other_views() {
    use LibraryContextEntry::{GetInfo, ShowPlays};
    let without_info = |mut entries: Vec<LibraryContextEntry>| {
        entries.retain(|entry| *entry != GetInfo);
        entries
    };
    assert_eq!(top_entries(TopTab::Songs), song_entries_with_folder());
    assert_eq!(
        top_entries(TopTab::Albums),
        without_info(library_entries_with_folder())
    );
    let mut artists = without_info(artist_entries());
    artists.push(ShowPlays);
    assert_eq!(top_entries(TopTab::Artists), artists);
}

#[test]
fn an_artists_menu_shows_their_plays_and_escape_comes_back() {
    let (mut session, _) = session();
    let id = on_first(&mut session.app, TopTab::Artists);
    let name = session.app.stats.top()[0].name.clone();
    let row = (session.app.stats.rows.iter())
        .position(|row| *row == StatsRow::Top(0))
        .expect("an artist");
    let pick = StatsMessage::ContextMenuAction(row, LibraryContextEntry::ShowPlays);
    session.send(Message::Stats(pick));
    let app = &mut session.app;
    assert_eq!(app.current_view, View::History);
    let of = app.history.one_song().expect("theirs");
    assert_eq!((&of.whose, &of.title), (&Whose::Artist(id), &name));
    let _ = app.handle_back(false);
    assert_eq!(app.current_view, View::Stats);
    assert_eq!(at_cursor(app), Some(StatsRow::Top(0)));
}

// ── The History, whose songs come off the same disk ─────────────────────────

/// The History as it was kept, the cursor on its first play, before or after
/// its songs were read again; `false`: the read failed.
pub(super) fn history(is_checked: Option<bool>) -> (Session, Server) {
    let (mut session, server) = marking();
    session.app.current_view = View::History;
    session.app.window.width = 1000.0;
    session.app.window.height = 800.0;
    session.app.history = history_of(&[("s1", 9)]);
    session.app.history.songs_due = is_checked.is_some();
    let total = session.app.history.rows.len();
    let common = &mut session.app.history_page.common;
    common.handle_centre_offset(1, total);
    if let Some(comes) = is_checked {
        server.lock().is_down = !comes;
        all(&mut session, Message::NoOp);
        server.lock().is_down = false;
    }
    (session, server)
}

#[test]
fn the_historys_rating_keys_go_by_what_the_server_has() {
    for is_checked in [None, Some(false), Some(true)] {
        let (mut session, server) = history(is_checked);
        server.lock().marks.insert("s1".to_owned(), (true, 4));
        all(&mut session, up());
        assert_eq!(writes(&session), ["s1 = 5"], "checked: {is_checked:?}");
    }
}

/// Nothing to change, as the server has five stars already: the row that drew
/// fewer is put right.
#[test]
fn a_history_row_that_drew_an_old_copy_is_read_again() {
    let (mut session, server) = history(Some(false));
    server.lock().marks.insert("s1".to_owned(), (true, 5));
    all(&mut session, up());
    assert_eq!(writes(&session), [""; 0]);
    let song = &session.app.history.songs["s1"].song;
    assert_eq!((song.starred, song.rating), (true, Some(5)));
}

/// A script that asks for the row still gets what the row draws.
#[test]
fn a_history_row_still_says_what_it_draws() {
    let (session, _) = history(Some(true));
    let Some(CenterItem::Unread(item)) = session.app.center_item() else {
        panic!("a song");
    };
    let drawn = item.drawn.expect("hearts and stars");
    assert_eq!((drawn.starred, drawn.rating), (true, 2));
}

/// What the History's one song draws.
fn drawn(session: &Session) -> (bool, u32) {
    let song = &session.app.history.songs["s1"].song;
    (song.starred, song.rating.unwrap_or(0))
}

/// Shift+L is pressed for the heart its row draws: what the server has already
/// is not turned around, and a rating given on a phone stays.
#[test]
fn a_love_in_the_history_is_the_opposite_of_its_heart() {
    const NONE: [&str; 0] = [];
    for (is_loved, on_server, sent, says) in [
        (true, (false, 3), &NONE[..], "☆ Already unstarred"),
        (false, (true, 3), &NONE[..], "★ Already starred"),
        (true, (true, 3), &["unstar s1"][..], "☆ Unstarred"),
        (false, (false, 3), &["star s1", "s1 = 5"][..], "★ Starred"),
    ] {
        let case = format!("draws {is_loved}, server {on_server:?}");
        let (mut session, server) = history(Some(is_loved));
        assert_eq!(drawn(&session).0, is_loved, "{case}: precondition");
        let name = session.app.history.songs["s1"].song.title.clone();
        server.lock().marks.insert("s1".to_owned(), on_server);
        all(&mut session, love());
        assert_eq!(writes(&session), sent, "{case}");
        let says = format!("{says}: {name}");
        assert_eq!(toasts(&session.app).last(), Some(&says.as_str()), "{case}");
        // The row is put right.
        assert_eq!(drawn(&session), server.lock().marks["s1"], "{case}");
    }
}

/// Pressed twice it is taken back, whatever the server has.
#[test]
fn two_loves_in_the_history_change_nothing() {
    for (is_loved, on_server) in [(true, false), (false, true), (true, true), (false, false)] {
        let (mut session, server) = history(Some(is_loved));
        server.lock().marks.insert("s1".to_owned(), (on_server, 3));
        let mut answers = session.send(love());
        answers.extend(session.send(love()));
        hand_on(&mut session, answers);
        assert_eq!(writes(&session), [""; 0], "{is_loved}, {on_server}");
    }
}

/// With its column hidden no heart says what the key is for: it goes by the
/// server, as in Stats.
#[test]
fn without_a_heart_to_see_a_love_goes_by_the_server() {
    let (mut session, server) = history(Some(false));
    session.app.history_page.column_visibility.love = false;
    server.lock().marks.insert("s1".to_owned(), (true, 3));
    all(&mut session, love());
    assert_eq!(writes(&session), ["unstar s1"]);
}

/// A second press that waits for the first one's change goes by the heart that
/// change drew.
#[test]
fn a_love_that_waits_goes_by_the_heart_of_its_own_press() {
    let (mut session, server) = history(Some(false));
    server.lock().marks.insert("s1".to_owned(), (false, 1));
    let read = session.send(love());
    let loved: Vec<_> = read.into_iter().flat_map(|it| session.send(it)).collect();
    // The heart is drawn before the server has taken it.
    let (shown, loved): (Vec<_>, Vec<_>) = loved.into_iter().partition(|message| {
        let of = HotkeyMessage::SongStarredStatusUpdated("s1".to_owned(), true);
        format!("{message:?}") == format!("{:?}", key(of))
    });
    hand_on(&mut session, shown);
    assert!(drawn(&session).0, "precondition");
    let mut late = session.send(love());
    late.extend(loved);
    hand_on(&mut session, late);
    assert_eq!(writes(&session), ["star s1", "s1 = 5", "unstar s1"]);
}

/// Two presses of a slow server's love cancel out, and say so.
#[test]
fn loves_that_cancel_out_say_how_it_is() {
    for (is_loved, says) in [(true, "★ Already starred"), (false, "☆ Already unstarred")] {
        let (mut session, server) = session();
        let id = on_first(&mut session.app, TopTab::Songs);
        let name = session.app.stats.top()[0].name.clone();
        server.lock().marks.insert(id, (is_loved, 3));
        let mut answers = session.send(love());
        answers.extend(session.send(love()));
        hand_on(&mut session, answers);
        assert_eq!(writes(&session), [""; 0]);
        assert_eq!(toasts(&session.app), [format!("{says}: {name}")]);
    }
}

/// Nothing shows of a press while the server takes its time, so the words do,
/// and for the next press at once.
#[test]
fn a_press_on_a_slow_server_says_that_it_waits() {
    let (mut session, server) = session();
    on_first(&mut session.app, TopTab::Songs);
    let name = session.app.stats.top()[0].name.clone();
    session.app.marks.patience = Duration::from_millis(700);
    server.lock().is_silent = true;
    let mut answers = session.send(up()).into_iter();
    let says = format!("Waiting for the server: {name}");
    session.send(answers.next().expect("a word"));
    assert_eq!(toasts(&session.app), [says.as_str()]);
    assert!(session.send(up()).is_empty(), "one ask");
    assert_eq!(toasts(&session.app), [says.as_str(); 2]);
    hand_on(&mut session, answers);
    let gives_up = format!("Couldn't read \"{name}\" from the server");
    assert_eq!(toasts(&session.app).last(), Some(&gives_up.as_str()));
    assert_eq!(toasts(&session.app).len(), 3);
}

/// A change without an answer: what waits behind it is dropped, with words, and
/// the keys work again.
#[test]
fn what_waits_for_a_change_without_an_answer_is_dropped() {
    let (mut session, server) = session();
    let id = on_first(&mut session.app, TopTab::Songs);
    let name = session.app.stats.top()[0].name.clone();
    server.lock().marks.insert(id.clone(), (false, 5));
    let read = session.send(down());
    server.lock().holds_writes = true;
    session.app.marks.patience = Duration::from_millis(100);
    let mut late = Vec::new();
    for answer in read {
        late.extend(send_for(&mut session, answer, Duration::from_millis(400)));
    }
    session.app.marks.patience = Duration::from_secs(10);
    assert_eq!(writes(&session), [format!("{id} = 4")], "precondition");
    session.app.toast.toasts.clear();
    assert!(session.send(down()).is_empty(), "it waits");
    hand_on(&mut session, late);
    let says = format!("No answer from the server yet: \"{name}\" wasn't changed again");
    assert_eq!(toasts(&session.app), [says]);
    assert_eq!(writes(&session).len(), 1, "not done later on either");

    server.lock().holds_writes = false;
    all(&mut session, down());
    assert_eq!(writes(&session)[1..], [format!("{id} = 3")]);
}

/// A click whose change is slow, then the key: it counts on from the click.
#[test]
fn a_key_after_a_click_comes_after_its_change() {
    use crate::views::HistoryMessage;
    let (mut session, server) = history(Some(true));
    server.lock().marks.insert("s1".to_owned(), (true, 2));
    let first = session.run(|app| {
        let click = app.update(Message::History(HistoryMessage::ClickSetRating(1, 4)));
        // The server hears of the click last.
        app.update(up()).chain(click)
    });
    hand_on(&mut session, first);
    assert_eq!(writes(&session), ["s1 = 4", "s1 = 5"]);
}

/// The same song loved or rated in another view, its change still on its way
/// or begun while the key's own question is out.
#[test]
fn a_key_comes_after_a_change_from_another_view() {
    use crate::views::QueueMessage;
    for is_first in [true, false] {
        let (mut session, server) = session();
        session.queue(3, 0);
        let id = on_first(&mut session.app, TopTab::Songs);
        let row = (session.app.library.queue_songs.iter())
            .position(|song| song.id == id)
            .expect("queued too");
        server.lock().marks.insert(id.clone(), (false, 1));
        let click = Message::Queue(QueueMessage::ClickSetRating(row, 3));
        let first = session.run(|app| {
            if is_first {
                let click = app.update(click);
                app.update(up()).chain(click)
            } else {
                // Its answer is from before the click.
                let asked = app.update(up());
                asked.chain(app.update(click))
            }
        });
        hand_on(&mut session, first);
        let sent = [format!("{id} = 3"), format!("{id} = 4")];
        assert_eq!(writes(&session), sent, "click first: {is_first}");
    }
}

/// The row is plainly selected, so the words say what is wrong with it.
#[test]
fn a_history_row_that_can_not_be_loved_says_why() {
    let (mut session, _) = history(None);
    let total = session.app.history.rows.len();
    let common = &mut session.app.history_page.common;
    common.handle_centre_offset(0, total);
    for press in [love(), up()] {
        session.send(press);
        assert_eq!(toasts(&session.app).last(), Some(&"Pick a song first"));
    }
}

/// The session ends between a press and its answer: nothing is written, and the
/// same key works in the next one.
#[test]
fn a_session_that_ends_under_a_press_leaves_nothing_behind() {
    use crate::update::components::SessionEnd;
    for end in [SessionEnd::Ended, SessionEnd::Parked] {
        // Between the press and the answer, and between the change and its word.
        for answers in 0..2 {
            let (mut session, server) = session();
            let id = on_first(&mut session.app, TopTab::Songs);
            let mut late = session.run_stamped(|app| app.update(up()));
            for _ in 0..answers {
                let next = std::mem::take(&mut late).into_iter();
                late = next
                    .flat_map(|it| session.run_stamped(|app| app.update(it)))
                    .collect();
            }
            let before = writes(&session).len();
            assert_eq!(before, answers, "precondition");
            // The changes are numbered anew in the next session.
            let is_word = |it: &Message| format!("{it:?}").contains("Mark");
            let is_stamped = |it: &Message| matches!(it, Message::SessionScoped { .. });
            let mut words = late.iter().filter(|it| is_word(it)).peekable();
            assert!(words.peek().is_some(), "precondition: {late:?}");
            assert!(words.all(is_stamped), "{late:?}");
            let shell = session.app.app_service.clone();
            let stats = std::mem::take(&mut session.app.stats);
            let history = std::mem::take(&mut session.app.history);
            session.run(|app| {
                let _teardown = app.reset_session_state(end);
                Task::none()
            });
            let app = &mut session.app;
            (app.app_service, app.stats, app.history) = (shell, stats, history);
            app.current_view = View::Stats;
            server.lock().marks.insert(id.clone(), (false, 1));
            // Pressed again before the old answers are in.
            let next = session.run_stamped(|app| app.update(up()));
            hand_on(&mut session, late);
            assert_eq!(writes(&session).len(), before, "{end:?}: an old answer");
            hand_on(&mut session, next);
            assert_eq!(writes(&session)[before..], [format!("{id} = 2")], "{end:?}");
        }
    }
}

#[test]
fn a_token_that_is_no_good_ends_the_session() {
    let (mut session, server) = session();
    on_first(&mut session.app, TopTab::Songs);
    server.lock().is_expired = true;
    let sent = session.send(up());
    assert!(matches!(&sent[..], [Message::SessionExpired]), "{sent:?}");
}
