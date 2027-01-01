//! Songs played or added from Stats and the History, whose copies can be old:
//! the queue's hearts and stars are the server's.

use nokkvi_data::types::player_settings::EnterBehavior;

use super::stats_marks::{Server, all, hand_on, history, love, session, up, writes};
use crate::{
    View,
    app_message::{HotkeyMessage, InstantMixMessage, Message, MixOutcome, MixRequest},
    state::StatsRow,
    test_helpers::{history_of, make_song},
    test_session::Session,
    views::{HistoryMessage, StatsMessage},
    widgets::{
        SlotListPageMessage, context_menu::LibraryContextEntry, trawl_modal::TrawlModalMessage,
    },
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
    let is_shown =
        |it: &Message| matches!(it, Message::Hotkey(HotkeyMessage::QueuedMarksShown(_, _)));
    let [rows, shown] = &next[..] else {
        panic!("{next:?}");
    };
    assert!(
        matches!(rows, Message::QueueLoader(_)) && is_shown(shown),
        "{next:?}"
    );
    hand_on(&mut session, next);
    assert!(queue(&session).iter().all(|row| row.1 && row.2 == 2));

    // The server has it as the old copy does: nothing is loaded again.
    server.lock().marks.insert("s0".to_owned(), (false, 0));
    let answer = up_to_the_answer(&mut session, pick(LibraryContextEntry::AddToQueue));
    let next: Vec<_> = answer.into_iter().flat_map(|it| session.send(it)).collect();
    let [Message::NoOp, shown] = &next[..] else {
        panic!("{next:?}");
    };
    assert!(is_shown(shown), "{next:?}");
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

// ── The keys in the Queue, until such a song's marks are in ─────────────────

/// The ring on row `row` of the Queue.
fn in_the_queue(session: &mut Session, row: usize) {
    let app = &mut session.app;
    app.current_view = View::Queue;
    let rows = app.library.queue_songs.len();
    app.queue_page.common.handle_centre_offset(row, rows);
}

/// `s0` to `s2` in the Queue, all of them with a heart and four stars there and
/// on the server; the History's copy of `s1` has neither.
fn queued_right() -> (Session, Server) {
    let (mut session, server) = played(&[("s1", 9)]);
    session.queue(3, 0);
    let ids = ["s0", "s1", "s2"];
    for id in ids {
        server.lock().marks.insert(id.to_owned(), (true, 4));
    }
    session.ask(async |shell| {
        let queue = shell.queue().queue_manager();
        let marks = ids.map(|id| (id, true, Some(4), None));
        queue.lock().await.update_song_marks(marks);
    });
    all(&mut session, Message::LoadQueue);
    (session, server)
}

/// A row the queue had right gets the kept copy's marks with an add. Until the
/// server's are in, or where they never come, its keys ask first.
#[test]
fn a_queue_row_with_old_marks_is_asked_about_first() {
    for fails in [true, false] {
        let (mut session, server) = queued_right();
        server.lock().is_down = fails;
        let add = pick(LibraryContextEntry::AddToQueue);
        let late = if fails {
            all(&mut session, add);
            Vec::new()
        } else {
            up_to_the_answer(&mut session, add)
        };
        server.lock().is_down = false;
        in_the_queue(&mut session, 1);
        let drawn = &session.app.library.queue_songs[1];
        assert_eq!((drawn.starred, drawn.rating), (false, None), "precondition");
        all(&mut session, up());
        assert_eq!(writes(&session), ["s1 = 5"], "failed: {fails}");
        hand_on(&mut session, late);
        // Both rows of it, with the heart no key was pressed for.
        let marks = ["s0 4", "s1 5", "s2 4", "s1 5"];
        let is: Vec<_> = (queue(&session).into_iter())
            .map(|(id, starred, rating)| {
                assert!(starred, "{id}, failed: {fails}");
                format!("{id} {rating}")
            })
            .collect();
        assert_eq!(is, marks, "failed: {fails}");
    }
}

/// The heart the old copy draws is what Shift+L is pressed for there too.
#[test]
fn a_love_on_a_queue_row_with_old_marks_keeps_the_servers_rating() {
    let (mut session, server) = queued_right();
    server.lock().is_down = true;
    all(&mut session, pick(LibraryContextEntry::AddToQueue));
    server.lock().is_down = false;
    in_the_queue(&mut session, 1);
    all(&mut session, love());
    assert_eq!(writes(&session), [""; 0], "it is loved already");
    assert_eq!(
        queue(&session)[1],
        ("s1".to_owned(), true, 4),
        "and drawn so"
    );
}

/// Known marks are gone by at once, without a word to the server first: in rows
/// never queued from an old copy, and in the others once they are read.
#[test]
fn a_queue_row_with_known_marks_acts_at_once() {
    let (mut session, server) = queued_right();
    all(&mut session, pick(LibraryContextEntry::AddToQueue));
    let before = song_reads(&session).len();
    // No answer would come.
    server.lock().is_down = true;
    for (row, id) in [(0, "s0"), (1, "s1")] {
        in_the_queue(&mut session, row);
        session.send(up());
        assert_eq!(writes(&session).last(), Some(&format!("{id} = 5")));
        session.send(love());
        assert_eq!(writes(&session).last(), Some(&format!("unstar {id}")));
    }
    assert_eq!(song_reads(&session).len(), before);
}

/// The answer is in the queue before the rows are: a key pressed between the two
/// doesn't go by what they still draw.
#[test]
fn a_row_is_known_once_it_draws_the_answer() {
    let (mut session, _) = queued_right();
    let answer = up_to_the_answer(&mut session, pick(LibraryContextEntry::AddToQueue));
    let next: Vec<_> = answer.into_iter().flat_map(|it| session.send(it)).collect();
    in_the_queue(&mut session, 1);
    assert!(!session.app.library.queue_songs[1].starred, "precondition");
    // Whichever of the two words comes first.
    let mut next = next.into_iter();
    let more = session.send(next.next().expect("two words"));
    all(&mut session, up());
    hand_on(&mut session, more.into_iter().chain(next));
    assert_eq!(writes(&session), ["s1 = 5"]);
}

/// The answer to one add says nothing of the copy a second one puts in after it.
#[test]
fn a_second_add_is_read_for_itself() {
    let (mut session, _) = queued_right();
    let add = || pick(LibraryContextEntry::AddToQueue);
    let first = up_to_the_answer(&mut session, add());
    session.app.current_view = View::History;
    let second = up_to_the_answer(&mut session, add());
    // The first answer's rows come with the second copy in them.
    hand_on(&mut session, first);
    session.ask(async |shell| {
        let queue = shell.queue().queue_manager();
        queue
            .lock()
            .await
            .update_song_marks([("s1", false, None, None)]);
    });
    all(&mut session, Message::LoadQueue);
    in_the_queue(&mut session, 1);
    all(&mut session, up());
    assert_eq!(writes(&session), ["s1 = 5"]);
    hand_on(&mut session, second);
    assert_eq!(queue(&session)[1], ("s1".to_owned(), true, 5));
}

/// The songs are read a hundred at a time: one request that fails, or never
/// comes back, leaves the others' answers standing.
#[test]
fn one_failed_request_leaves_the_other_answers() {
    for is_silent in [false, true] {
        let songs: Vec<_> = (0..230).map(|i| format!("s{i}")).collect();
        let songs: Vec<_> = songs.iter().map(|id| (id.as_str(), 9)).collect();
        let (mut session, server) = played(&songs);
        server.lock().lost = Some(("s150".to_owned(), is_silent));
        session.app.marks.patience = std::time::Duration::from_millis(300);
        all(&mut session, enter());
        session.app.marks.patience = std::time::Duration::from_secs(10);
        server.lock().lost = None;
        all(&mut session, Message::LoadQueue);
        let right = queue(&session).iter().filter(|row| row.1).count();
        assert_eq!(right, 130, "silent: {is_silent}");
        for (row, asks) in [(0, 0), (150, 1)] {
            let before = song_reads(&session).len();
            in_the_queue(&mut session, row);
            all(&mut session, up());
            assert_eq!(writes(&session).last(), Some(&format!("s{row} = 3")));
            assert_eq!(song_reads(&session).len() - before, asks, "s{row}");
        }
    }
}

/// A song goes into the mix as the row's copy, and lies there until it is
/// played.
#[test]
fn songs_queued_by_a_mix_are_marked_as_on_the_server() {
    for go in [TrawlModalMessage::PlayMix, TrawlModalMessage::AddMixToQueue] {
        let case = format!("{go:?}");
        let (mut session, server) = played(&[("s1", 9)]);
        server.lock().marks.insert("s1".to_owned(), (true, 4));
        all(&mut session, pick(LibraryContextEntry::AddToMix));
        all(&mut session, Message::TrawlModal(go));
        all(&mut session, Message::LoadQueue);
        assert_eq!(queue(&session), [("s1".to_owned(), true, 4)], "{case}");
        in_the_queue(&mut session, 0);
        all(&mut session, up());
        assert_eq!(writes(&session), ["s1 = 5"], "{case}");
    }
}

/// The kept copy's play count is as old as its heart. A play counted here while
/// the server was asked can be missing in the answer.
#[test]
fn a_play_count_is_not_set_back() {
    for (counted, is) in [(0, 9), (11, 11)] {
        let (mut session, server) = queued_right();
        server.lock().plays = 9;
        let answer = up_to_the_answer(&mut session, pick(LibraryContextEntry::AddToQueue));
        session.ask(async |shell| {
            let queue = shell.queue().queue_manager();
            let mut queue = queue.lock().await;
            (0..counted).for_each(|_| queue.increment_song_play_count("s1"));
        });
        hand_on(&mut session, answer);
        let rows = &session.app.library.queue_songs;
        let counts: Vec<_> = rows.iter().map(|row| row.play_count).collect();
        assert_eq!((counts[1], counts[3]), (Some(is), Some(is)));
    }
}

/// `nokkvi love` and a step of `nokkvi rate` count on from the playing song's
/// row too, and can't say yet where they end.
#[test]
fn the_cli_asks_about_a_playing_song_with_old_marks() {
    use serde_json::json;
    for (verb, args, sent, says) in [
        (
            "rate",
            json!({ "delta": "-2" }),
            "s1 = 2",
            json!({ "rating": null }),
        ),
        (
            "rate",
            json!({ "delta": "3" }),
            "s1 = 3",
            json!({ "rating": 3 }),
        ),
        ("love", json!({}), "unstar s1", json!({ "loved": null })),
    ] {
        let (mut session, server) = queued_right();
        server.lock().is_down = true;
        all(&mut session, pick(LibraryContextEntry::AddToQueue));
        server.lock().is_down = false;
        session.app.scrobble.tracked_song_id = Some("s1".to_owned());
        let (incoming, reply) = super::ipc::make_incoming_with_args(verb, args);
        all(&mut session, Message::Ipc(Box::new(incoming)));
        assert_eq!(writes(&session), [sent], "{verb}");
        let reply = reply.blocking_recv().expect("a reply");
        assert_eq!(reply.data, Some(says), "{verb}");
    }
}

/// The heart comes with the play's own answer while the first press still waits
/// for the server. The second is for the heart drawn by then, and comes after
/// the first: sent at once it would be overtaken, and the first love it again.
#[test]
fn a_press_on_a_row_known_by_now_comes_after_the_one_that_waits() {
    let (mut session, server) = queued_right();
    let late = up_to_the_answer(&mut session, pick(LibraryContextEntry::AddToQueue));
    in_the_queue(&mut session, 1);
    assert!(!session.app.library.queue_songs[1].starred, "the old copy");
    let first = session.send(love());
    hand_on(&mut session, late);
    assert!(session.app.library.queue_songs[1].starred, "the heart came");

    let second = session.send(love());
    hand_on(&mut session, second.into_iter().chain(first));
    assert_eq!(writes(&session), ["unstar s1"]);
    assert_eq!(server.lock().marks["s1"], (false, 4), "the stars stay");
}

/// The read after the play failed, and a key has put the row right since: the
/// next one goes by it, whether the server answers or not.
#[test]
fn a_row_a_key_has_put_right_is_known() {
    let (mut session, server) = queued_right();
    server.lock().is_down = true;
    all(&mut session, pick(LibraryContextEntry::AddToQueue));
    server.lock().is_down = false;
    in_the_queue(&mut session, 1);
    all(&mut session, up());
    assert_eq!(writes(&session), ["s1 = 5"]);

    server.lock().is_down = true;
    all(&mut session, love());
    assert_eq!(writes(&session), ["s1 = 5", "unstar s1"], "sent at once");
}

/// A rating the server has confirmed is older than all it says from then on:
/// another app's change a moment later isn't overwritten by it.
#[test]
fn a_change_from_elsewhere_right_after_ones_own_counts() {
    let (mut session, server) = played(&[("s1", 9)]);
    all(&mut session, up());
    all(&mut session, love());
    assert_eq!(server.lock().marks["s1"], (false, 3), "nokkvi's own");
    server.lock().marks.insert("s1".to_owned(), (true, 5));

    all(&mut session, pick(LibraryContextEntry::AddToQueue));
    assert_eq!(queue(&session), [("s1".to_owned(), true, 5)]);
}
