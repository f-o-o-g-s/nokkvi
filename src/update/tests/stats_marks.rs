//! Loving and rating what the ring is on in Stats, by its keys.

use std::sync::Arc;

use nokkvi_data::{
    backend::{albums::AlbumUIViewData, artists::ArtistUIViewData},
    types::{ItemKind, history_rows::Whose, stats::sample},
};

use super::{
    recap::toasts,
    stats::{at_cursor, go_to, page, press},
};
use crate::{
    Nokkvi, View,
    app_message::{HotkeyMessage, Message, PlayRecordMessage},
    state::{StatsRow, TopTab},
    test_session::Session,
    views::{StatsMessage, top_entries},
    widgets::context_menu::{
        LibraryContextEntry, artist_entries, library_entries_with_folder, song_entries_with_folder,
    },
};

/// The made-up 2026 with a server behind it. Everything there is loved and has
/// two stars, unless the server is down.
fn session(is_up: bool) -> Session {
    let mut session = Session::serving(move |request| {
        let is_read = ["/api/artist/", "/api/album/"]
            .iter()
            .any(|path| request.path.starts_with(path));
        is_read.then(|| {
            let id = request.path.rsplit('/').next().unwrap_or_default();
            let row = serde_json::json!({"id": id, "name": id, "starred": true, "rating": 2});
            (if is_up { 200 } else { 500 }, row.to_string())
        })
    });
    let shell = session.app.app_service.take();
    session.app = page();
    session.app.app_service = shell;
    session
}

fn key(key: HotkeyMessage) -> Message {
    Message::Hotkey(key)
}

fn love() -> Message {
    key(HotkeyMessage::ToggleStar)
}

/// The ring on the first entry of `tab`, and its id.
fn on_first(app: &mut Nokkvi, tab: TopTab) -> String {
    let _ = press(app, StatsMessage::PickTab(tab));
    go_to(app, StatsRow::Top(0));
    app.stats.top()[0].id.clone().expect("an id")
}

/// `call` and what it carried in `param`, for each time it was asked.
fn asked(session: &Session, call: &str, param: &str) -> Vec<Option<String>> {
    let asked = session.asked(call);
    asked.iter().map(|request| request.param(param)).collect()
}

fn reads(session: &Session) -> usize {
    let requests = session.server.requests().into_iter();
    requests
        .filter(|it| it.path.starts_with("/api/artist/") || it.path.starts_with("/api/album/"))
        .count()
}

#[test]
fn the_keys_love_and_rate_the_song_at_the_ring() {
    let mut session = session(true);
    let id = on_first(&mut session.app, TopTab::Songs);
    session.follow(love());
    assert_eq!(asked(&session, "star", "id"), [Some(id.clone())]);
    // The next press goes by what the last one did.
    session.follow(love());
    assert_eq!(asked(&session, "unstar", "id"), [Some(id.clone())]);
    // A love gives five stars.
    session.follow(key(HotkeyMessage::DecreaseRating));
    let ratings = asked(&session, "setRating", "rating");
    assert_eq!(ratings.last(), Some(&Some("4".to_owned())), "{ratings:?}");
    assert!(
        asked(&session, "setRating", "id")
            .iter()
            .all(|it| *it == Some(id.clone()))
    );
    assert_eq!(reads(&session), 0, "the log's songs say it themselves");
    assert_eq!(at_cursor(&session.app), Some(StatsRow::Top(0)));
}

/// The log has nothing but the id of an artist and an album. The server is asked
/// once, and what was pressed until it answers counts too.
#[test]
fn an_artist_and_an_album_are_asked_about_first() {
    for tab in [TopTab::Artists, TopTab::Albums] {
        let mut session = session(true);
        let id = on_first(&mut session.app, tab);
        let mut answers = session.send(love());
        for _ in 0..2 {
            answers.extend(session.send(key(HotkeyMessage::IncreaseRating)));
        }
        assert_eq!(reads(&session), 1, "{tab:?}");
        assert!(session.asked("unstar").is_empty(), "{tab:?}: too early");
        for answer in answers {
            session.follow(answer);
        }
        // It was loved, with two stars.
        assert_eq!(asked(&session, "unstar", "id"), [Some(id.clone())]);
        assert_eq!(asked(&session, "setRating", "id"), [Some(id.clone())]);
        let rating = asked(&session, "setRating", "rating");
        assert_eq!(rating, [Some("4".to_owned())], "one change of both presses");

        // From then on it is known.
        session.follow(love());
        assert_eq!(asked(&session, "star", "id"), [Some(id)]);
        assert_eq!(reads(&session), 1, "{tab:?}");
        assert!(session.asked("unstar").len() == 1);
    }
}

/// A list that has it loaded knows, and nobody is asked.
#[test]
fn what_another_list_has_loaded_is_known() {
    let mut session = session(true);
    let artist = on_first(&mut session.app, TopTab::Artists);
    session.app.library.artists.set_first_page(
        vec![ArtistUIViewData {
            id: artist.clone(),
            rating: Some(5),
            ..ArtistUIViewData::default()
        }],
        1,
    );
    session.follow(love());
    assert_eq!(asked(&session, "star", "id"), [Some(artist)]);
    let album = on_first(&mut session.app, TopTab::Albums);
    session.app.library.albums.set_first_page(
        vec![AlbumUIViewData {
            id: album.clone(),
            rating: Some(1),
            ..AlbumUIViewData::default()
        }],
        1,
    );
    session.follow(key(HotkeyMessage::IncreaseRating));
    assert_eq!(asked(&session, "setRating", "id"), [Some(album)]);
    assert_eq!(asked(&session, "setRating", "rating"), [Some("2".into())]);
    assert_eq!(reads(&session), 0);
}

#[test]
fn a_server_that_does_not_answer_changes_nothing() {
    let mut session = session(false);
    on_first(&mut session.app, TopTab::Artists);
    let name = session.app.stats.top()[0].name.clone();
    session.follow(love());
    assert!(session.asked("star").is_empty() && session.asked("unstar").is_empty());
    let said = toasts(&session.app);
    let says = format!("Couldn't read \"{name}\" from the server");
    assert_eq!(said.last(), Some(&says.as_str()));
    // The next press asks again.
    session.follow(love());
    assert_eq!(reads(&session), 2);
}

/// A skipped song no log knows is loved once it was looked up, and the page
/// remembers that it is.
#[test]
fn a_skipped_song_is_loved() {
    let mut session = session(true);
    let mut heard = super::stats_lower::record();
    heard.most_skipped[0].0.id = Some("s9".to_owned());
    heard.most_skipped[0].0.name = "Never Logged".to_owned();
    super::stats_lower::hear(&mut session.app, heard);
    go_to(&mut session.app, StatsRow::Skipped(0));
    session.follow(love());
    assert!(session.asked("star").is_empty());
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
    session.follow(love());
    session.follow(love());
    assert_eq!(asked(&session, "star", "id"), [Some("s9".to_owned())]);
    assert_eq!(asked(&session, "unstar", "id"), [Some("s9".to_owned())]);
}

/// The ring is plainly somewhere: "No item selected" would be a lie.
#[test]
fn where_nothing_can_be_loved_the_words_say_why() {
    let mut session = session(true);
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
    assert!(session.asked("star").is_empty());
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
    let mut session = session(true);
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

/// Another client's love is heard of: the next press asks again.
#[test]
fn a_love_from_elsewhere_is_asked_for_again() {
    use crate::services::navidrome_sse::LibraryChange;
    let mut session = session(true);
    let id = on_first(&mut session.app, TopTab::Artists);
    session.follow(love());
    assert_eq!((reads(&session), session.asked("unstar").len()), (1, 1));
    let news = LibraryChange::for_annotation(ItemKind::Artist, id);
    session.send(Message::LibraryChanged(news));
    session.follow(love());
    assert_eq!((reads(&session), session.asked("unstar").len()), (2, 2));
}
