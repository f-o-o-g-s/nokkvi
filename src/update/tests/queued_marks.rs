//! Songs played or added from Stats and the History, whose copies can be old:
//! the queue's hearts and stars are the server's.

use nokkvi_data::types::player_settings::EnterBehavior;

use super::stats_marks::{Server, all, hand_on, history, session};
use crate::{
    View,
    app_message::{HotkeyMessage, InstantMixMessage, Message, MixOutcome, MixRequest},
    state::StatsRow,
    test_helpers::{history_of, make_song},
    test_session::Session,
    views::{HistoryMessage, StatsMessage},
    widgets::{SlotListPageMessage, context_menu::LibraryContextEntry},
};

/// Every row of the backend's queue: its song, its love and its stars.
fn held(session: &Session) -> Vec<(String, bool, u32)> {
    let rows = session.ask(async |shell| shell.queue().rows().await);
    (rows.into_iter())
        .map(|row| (row.id, row.starred, row.rating.unwrap_or(0)))
        .collect()
}

/// The same, once the Queue view shows it.
fn queue(session: &Session) -> Vec<(String, bool, u32)> {
    let shown: Vec<_> = (session.app.library.queue_songs.iter())
        .map(|row| (row.id.clone(), row.starred, row.rating.unwrap_or(0)))
        .collect();
    assert_eq!(shown, held(session), "the view and the queue");
    shown
}

/// How many songs each request about them named.
fn song_reads(session: &Session) -> Vec<usize> {
    (session.server.requests().iter())
        .filter(|request| request.path == "/api/song")
        .map(|request| request.query.matches("&id=").count())
        .collect()
}

/// The History with these songs, the ring on the first play.
fn played(songs: &[(&str, i64)]) -> (Session, Server) {
    let (mut session, server) = history(None);
    session.app.history = history_of(songs);
    let total = session.app.history.rows.len();
    let common = &mut session.app.history_page.common;
    common.handle_centre_offset(1, total);
    (session, server)
}

fn enter() -> Message {
    let enter = SlotListPageMessage::ActivateCenter(false);
    Message::History(HistoryMessage::SlotList(enter))
}

fn pick(entry: LibraryContextEntry) -> Message {
    Message::History(HistoryMessage::ContextMenuAction(1, entry))
}

fn is_read(message: &Message) -> bool {
    matches!(
        message,
        Message::Hotkey(HotkeyMessage::QueuedMarksRead(_, _))
    )
}

/// Press `play` and hand its answers on up to that about the marks, which is
/// left on its way.
fn up_to_the_answer(session: &mut Session, play: Message) -> Vec<Message> {
    let mut next = vec![play];
    for _ in 0..20 {
        if next.iter().any(is_read) {
            let (read, rest): (Vec<_>, Vec<_>) = next.into_iter().partition(is_read);
            hand_on(session, rest);
            return read;
        }
        next = next.into_iter().flat_map(|it| session.send(it)).collect();
    }
    panic!("the marks were never read");
}

#[test]
fn songs_queued_from_the_history_are_marked_as_on_the_server() {
    use LibraryContextEntry::{AddToQueue, Play, ShufflePlay};
    let songs = [("s1", 9), ("s0", 9), ("s1", 9), ("s2", 9)];
    for (enters, press, count) in [
        (EnterBehavior::PlayAll, enter(), 4),
        (EnterBehavior::PlaySingle, enter(), 1),
        (EnterBehavior::AppendAndPlay, enter(), 1),
        (EnterBehavior::PlayAll, pick(Play), 1),
        (EnterBehavior::PlayAll, pick(ShufflePlay), 1),
        (EnterBehavior::PlayAll, pick(AddToQueue), 1),
    ] {
        let case = format!("{enters:?}, {press:?}");
        let (mut session, server) = played(&songs);
        assert!(!session.app.history.songs["s1"].song.starred, "an old copy");
        session.app.settings.enter_behavior = enters;
        server.lock().marks.insert("s1".to_owned(), (true, 4));
        all(&mut session, press);
        let queue = queue(&session);
        assert_eq!(queue.len(), count, "{case}");
        for (id, starred, rating) in queue {
            let stars = if id == "s1" { 4 } else { 2 };
            assert_eq!((starred, rating), (true, stars), "{case}: {id}");
        }
        // Each song once, however often it was played.
        let read = if count == 4 { 3 } else { 1 };
        assert_eq!(song_reads(&session), [read], "{case}");
    }
}

/// Ticked plays, and the entries of Stats: one song, and all under a heading.
#[test]
fn songs_queued_from_a_selection_or_stats_are_too() {
    let (mut played, _) = played(&[("s1", 9), ("s0", 9), ("s2", 9)]);
    for row in [1, 3] {
        let tick = SlotListPageMessage::SelectionToggle(row);
        all(
            &mut played,
            Message::History(HistoryMessage::SlotList(tick)),
        );
    }
    all(&mut played, enter());
    let marked = |id: &str| (id.to_owned(), true, 2);
    assert_eq!(queue(&played), [marked("s1"), marked("s2")]);

    use LibraryContextEntry::{AddToQueue, Play, ShufflePlay};
    for of in [StatsRow::Top(0), StatsRow::MostPlayed] {
        for entry in [Play, ShufflePlay, AddToQueue] {
            let (mut session, _) = session();
            let row = (session.app.stats.rows.iter())
                .position(|row| *row == of)
                .expect("a row");
            let pick = StatsMessage::ContextMenuAction(row, entry);
            all(&mut session, Message::Stats(pick));
            let queue = queue(&session);
            assert!(!queue.is_empty(), "{of:?}, {entry:?}");
            let is_right = |(_, starred, rating): &(String, bool, u32)| *starred && *rating == 2;
            assert!(queue.iter().all(is_right), "{of:?}, {entry:?}: {queue:?}");
        }
    }
}

/// The song an Instant Mix starts with is the row's copy.
#[test]
fn an_instant_mix_from_the_history_starts_with_a_marked_song() {
    for (view, marked) in [(View::History, true), (View::Songs, false)] {
        let (mut session, _) = played(&[("s1", 9)]);
        session.app.current_view = view;
        let ticket = (session.app).mix_ticket(&MixRequest::for_queue_song("s1".to_owned(), "One"));
        let song = |id: &str| make_song(id, id, "Band").into();
        let outcome = MixOutcome::Songs {
            lead: Some(Box::new(song("s1"))),
            songs: vec![song("m1")],
        };
        let landed = InstantMixMessage::Resolved { ticket, outcome };
        all(&mut session, Message::InstantMix(landed));
        let queue = held(&session);
        let lead = queue.iter().find(|row| row.0 == "s1").expect("the lead");
        assert_eq!(lead.1, marked, "{view:?}");
        // What came from the server just now isn't read again.
        assert_eq!(song_reads(&session).len(), usize::from(marked), "{view:?}");
    }
}

/// The song plays before the server says how it is marked, and one change
/// brings all the rows.
#[test]
fn the_marks_come_after_the_play_as_one_change() {
    let songs: Vec<_> = (0..230).map(|i| format!("s{i}")).collect();
    let songs: Vec<_> = songs.iter().map(|id| (id.as_str(), 9)).collect();
    let (mut session, server) = played(&songs);
    let answer = up_to_the_answer(&mut session, enter());
    assert_eq!(session.streamed(), ["s0"], "it plays");
    let as_kept = held(&session);
    assert_eq!(as_kept.len(), 230);
    assert!(as_kept.iter().all(|row| !row.1), "the old copies play");
    let mut reads = song_reads(&session);
    reads.sort_unstable();
    assert_eq!(reads, [30, 100, 100]);

    let next: Vec<_> = answer.into_iter().flat_map(|it| session.send(it)).collect();
    assert!(matches!(&next[..], [Message::LoadQueue]), "{next:?}");
    hand_on(&mut session, next);
    assert!(queue(&session).iter().all(|row| row.1 && row.2 == 2));

    // The server has it as the old copy does: nothing is loaded again.
    server.lock().marks.insert("s0".to_owned(), (false, 0));
    let answer = up_to_the_answer(&mut session, pick(LibraryContextEntry::AddToQueue));
    let next: Vec<_> = answer.into_iter().flat_map(|it| session.send(it)).collect();
    assert!(matches!(&next[..], [Message::NoOp]), "{next:?}");
    assert_eq!(held(&session).len(), 231);
}

/// A love or a rating given in nokkvi while the server is asked stays, and the
/// other one of the two is the server's.
#[test]
fn a_change_made_meanwhile_stays() {
    let rated = || Message::Hotkey(HotkeyMessage::SongRatingUpdated("s1".to_owned(), 5));
    let unloved = || {
        Message::Hotkey(HotkeyMessage::SongStarredStatusUpdated(
            "s1".to_owned(),
            false,
        ))
    };
    for (change, is) in [(rated(), (true, 5)), (unloved(), (false, 2))] {
        let (mut session, _) = played(&[("s1", 9)]);
        let answer = up_to_the_answer(&mut session, enter());
        all(&mut session, change);
        hand_on(&mut session, answer);
        assert_eq!(queue(&session), [("s1".to_owned(), is.0, is.1)]);
    }
    // Given right before the play, and not yet with the server when it answers.
    let (mut session, _) = played(&[("s1", 9)]);
    all(&mut session, rated());
    all(&mut session, enter());
    assert_eq!(queue(&session), [("s1".to_owned(), true, 5)]);
}

#[test]
fn a_failed_read_leaves_the_queue_as_it_is() {
    let (mut session, server) = played(&[("s1", 9)]);
    server.lock().is_down = true;
    all(&mut session, enter());
    assert_eq!(song_reads(&session), [1]);
    assert_eq!(held(&session), [("s1".to_owned(), false, 0)]);
}

/// The queue of the next session is another one.
#[test]
fn the_answer_to_an_ended_session_does_nothing() {
    let (mut session, _) = played(&[("s1", 9)]);
    let stamped = session.run_stamped(|app| app.update(enter()));
    session.app.session_generation.bump();
    for message in stamped {
        session.send(message);
    }
    assert_eq!(song_reads(&session), [0; 0]);
}
