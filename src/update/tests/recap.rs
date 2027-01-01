//! Your Year: when it opens, what its keys do, and saving its picture.

use std::sync::Arc;

use iced::keyboard::{Key, Modifiers, key::Named};
use nokkvi_data::types::{
    history::{Day, HistorySource},
    stats::sample,
};

use crate::{
    Nokkvi, View,
    app_message::Message,
    state::{OpenRecap, Plate, RecapCover, RecapData, RecapMade, RecapWork, Saving},
    test_helpers::history_of,
    test_session::{Session, ready},
    update::{components::SessionEnd, modals::ActiveModal},
    views::{PlateTurn, RecapMessage},
};

/// The sample's year, open on its first plate.
fn open(app: &mut Nokkvi) {
    app.screen = crate::Screen::Home;
    let data = RecapData::new(sample::recap(), sample::TODAY, |song| {
        Some(format!("cover {song}"))
    });
    app.recap.open = Some(OpenRecap::new(data));
    settled(app);
}

/// Let the half second go by in which a click turns nothing.
fn settled(app: &mut Nokkvi) {
    let open = app.recap.open.as_mut().expect("a recap");
    open.since -= OpenRecap::CLICKS_REST;
}

fn plate(app: &Nokkvi) -> Plate {
    app.recap.open.as_ref().expect("a recap").plate()
}

fn press(app: &mut Nokkvi, key: Named) -> Vec<Message> {
    press_key(app, Key::Named(key))
}

fn press_key(app: &mut Nokkvi, key: Key) -> Vec<Message> {
    ready(app.update(Message::RawKeyEvent(
        key,
        None,
        Modifiers::default(),
        iced::event::Status::Ignored,
        false,
        None,
    )))
}

pub(super) fn toasts(app: &Nokkvi) -> Vec<&str> {
    (app.toast.toasts.iter())
        .map(|toast| toast.message.as_str())
        .collect()
}

/// A session with `plays` in December 2025.
fn session(plays: usize) -> Session {
    let mut session = Session::start();
    let log: Vec<_> = (0..plays)
        .map(|n| (["s0", "s1", "s2"][n % 3], 28 - (n / 4) as i64))
        .collect();
    session.app.history = history_of(&log);
    session
}

#[test]
fn a_year_opens_worked_out_and_asks_for_its_covers() {
    let mut session = session(40);
    let worked = session.send(Message::Recap(RecapMessage::Open(2025)));
    assert!(session.app.recap.open.is_none(), "before its numbers");
    let [work] = &worked[..] else {
        panic!("one answer: {worked:?}");
    };

    let covers = session.send(work.clone());
    let open = session.app.recap.open.as_ref().expect("a recap");
    assert_eq!(open.data.recap.year, 2025);
    assert_eq!(open.data.recap.stats.totals.plays, 40);
    assert_eq!(open.plate(), Plate::Opening);
    let asked = session.asked("getCoverArt");
    assert!(asked.iter().any(|ask| ask.query.contains("size=1000")));
    assert!(asked.iter().any(|ask| ask.query.contains("size=300")));

    // The picture waits for the large ones, those that never come included.
    assert!(!session.app.recap.can_save());
    for cover in covers {
        session.send(cover);
    }
    assert!(session.app.recap.can_save());
}

#[test]
fn a_year_with_few_plays_says_so_and_stays_shut() {
    let mut session = session(29);
    session.follow(Message::Recap(RecapMessage::Open(2025)));
    assert!(session.app.recap.open.is_none());
    assert_eq!(
        toasts(&session.app),
        ["Your Year needs at least 30 plays, and 2025 has fewer"]
    );
}

/// Its lists would leave out the songs still on their way, and a saved
/// picture keeps them so.
#[test]
fn a_log_whose_songs_are_still_read_opens_no_year() {
    let mut session = session(40);
    session.app.history.songs.remove("s1");
    session.app.history.load = crate::state::HistoryLoad::Loading;
    let worked = session.send(Message::Recap(RecapMessage::Open(2025)));
    assert!(worked.is_empty(), "{worked:?}");
    assert_eq!(
        toasts(&session.app),
        ["Still loading your plays. Try again in a moment."]
    );

    // It failed: the song stays missing until a Refresh.
    session.app.toast.toasts.clear();
    session.app.history.load = crate::state::HistoryLoad::Failed;
    let worked = session.send(Message::Recap(RecapMessage::Open(2025)));
    assert!(worked.is_empty(), "{worked:?}");
    assert_eq!(
        toasts(&session.app),
        ["Couldn't load all your plays. Refresh to try again."]
    );

    // A failed Refresh over a log that has all its songs is no reason.
    let whole = history_of(&[("s0", 28); 40]);
    let part = std::mem::replace(&mut session.app.history, whole);
    session.app.history.load = crate::state::HistoryLoad::Failed;
    session.follow(Message::Recap(RecapMessage::Open(2025)));
    assert!(session.app.recap.open.is_some());
    session.send(Message::Recap(RecapMessage::Close));

    // Read to its end, with the song of a play that just came in on its way.
    session.app.history = part;
    session.app.history.load = crate::state::HistoryLoad::Ready;
    session.follow(Message::Recap(RecapMessage::Open(2025)));
    assert!(session.app.recap.open.is_some());
}

/// With ListenBrainz picked and a token set a finished year is
/// ListenBrainz's, and one that runs is the log's. Stats has the server's log
/// on show meanwhile, whatever is picked.
#[test]
fn a_finished_year_comes_from_the_picked_source() {
    let mut session = session(40);
    session.app.current_view = View::Stats;
    session.app.settings.history_source = HistorySource::ListenBrainz;
    session.send(Message::NoOp);
    assert_eq!(
        session.app.history.source(),
        HistorySource::Server,
        "precondition"
    );

    // Without a token the pages show the server's log, and so does the recap.
    session.follow(Message::Recap(RecapMessage::Open(2025)));
    assert!(session.app.recap.open.is_some());
    assert!(toasts(&session.app).is_empty());
    session.send(Message::Recap(RecapMessage::Close));

    let token = "radio_listenbrainz_token";
    (session.shell.storage())
        .save(token, &"made up".to_owned())
        .expect("a token");
    // A test build reaches no other machine.
    session.follow(Message::Recap(RecapMessage::Open(2025)));
    assert!(session.app.recap.open.is_none());
    assert_eq!(
        toasts(&session.app),
        [
            "Reading 2025 from ListenBrainz...",
            "ListenBrainz can't be reached. Refresh to try again."
        ]
    );

    session.app.toast.toasts.clear();
    let running = nokkvi_data::types::history::Day::today().year;
    session.follow(Message::Recap(RecapMessage::Open(running)));
    assert_eq!(
        toasts(&session.app),
        [format!(
            "Your Year needs at least 30 plays, and {running} has fewer"
        )]
    );
}

/// Until ListenBrainz has made its summary, in January, the year that just
/// ended is the server's log's, as on its last day.
#[test]
fn a_year_without_a_summary_is_the_logs() {
    let mut session = session(40);
    let last = Day::today().year - 1;
    let without = |session: &mut Session, year| {
        session.app.toast.toasts.clear();
        let opened = session.app.recap.opened.bump();
        session.follow(Message::Recap(RecapMessage::Worked(RecapWork {
            opened,
            year,
            made: RecapMade::NoSummary,
        })));
        let open = session.app.recap.open.take();
        let said = toasts(&session.app).join(" | ");
        (open.map(|open| open.data.recap.stats.totals.plays), said)
    };
    let yet = |year| if year == last { " yet" } else { "" };
    let has_none = |year| format!("ListenBrainz has no summary of {year}{}", yet(year));

    let from_the_log = format!("{}. This is from the server's log.", has_none(2025));
    assert_eq!(without(&mut session, 2025), (Some(40), from_the_log));
    // The log lacks these.
    for year in [2019, last] {
        if year != 2025 {
            assert_eq!(without(&mut session, year), (None, has_none(year)));
        }
    }
    // Nor does one that isn't here: its year can come yet.
    let log = std::mem::take(&mut session.app.history);
    use crate::state::HistoryLoad::{Failed, Loading, ServerTooOld};
    for (load, why) in [
        (Loading, ". Your plays aren't loaded yet."),
        (Failed, ". Couldn't load your plays. Refresh to try again."),
        (ServerTooOld, ""),
    ] {
        session.app.history.load = load;
        let said = format!("{}{why}", has_none(2025));
        assert_eq!(without(&mut session, 2025), (None, said));
    }
    // What the disk had of it can lack the year, too.
    session.app.history = history_of(&[("s0", 9)]);
    session.app.history.load = Loading;
    let said = format!("{}. Your plays aren't loaded yet.", has_none(2025));
    assert_eq!(without(&mut session, 2025), (None, said));
    session.app.history = log;
    // A log that isn't whole yet says that alone.
    session.app.history.songs.remove("s1");
    session.app.history.load = crate::state::HistoryLoad::Loading;
    let still = "Still loading your plays. Try again in a moment.".to_owned();
    assert_eq!(without(&mut session, 2025), (None, still));
}

#[test]
fn an_answer_to_a_recap_that_was_left_changes_nothing() {
    let mut app = crate::test_helpers::home_app();
    let opened = app.recap.opened.bump();
    let worked = || {
        Message::Recap(RecapMessage::Worked(RecapWork {
            opened,
            year: 2026,
            made: RecapMade::Recap(Arc::new(sample::recap())),
        }))
    };
    let _ = app.update(worked());
    assert!(app.recap.open.is_some(), "the answer it waits for");

    let _ = app.update(Message::Recap(RecapMessage::Close));
    let _ = app.update(worked());
    assert!(app.recap.open.is_none(), "after it was closed");

    // Another session's counter goes on from this one's.
    let before = app.recap.opened.bump();
    let _ = app.reset_session_state(SessionEnd::Ended);
    assert!(!app.recap.opened.accepts(before), "after a logout");

    open(&mut app);
    let _ = app.update(Message::Recap(RecapMessage::Cover {
        opened,
        large: true,
        id: "late".to_owned(),
        cover: Some(RecapCover::new(vec![1])),
    }));
    let covers = &app.recap.open.as_ref().expect("a recap").covers;
    assert!(covers.large.is_empty(), "a cover of another opening");
}

#[test]
fn the_keys_turn_the_plates_and_stop_at_both_ends() {
    let mut app = crate::test_helpers::home_app();
    open(&mut app);
    let plates = [
        Plate::Opening,
        Plate::Months,
        Plate::Artists,
        Plate::Songs,
        Plate::When,
        Plate::Picture,
    ];
    assert_eq!(app.recap.open.as_ref().expect("a recap").plates, plates);
    for (key, to) in [
        (Named::ArrowLeft, Plate::Opening),
        (Named::ArrowRight, Plate::Months),
        (Named::ArrowDown, Plate::Artists),
        (Named::PageDown, Plate::Songs),
        (Named::ArrowUp, Plate::Artists),
        (Named::PageUp, Plate::Months),
        (Named::ArrowLeft, Plate::Opening),
        (Named::Enter, Plate::Months),
        (Named::End, Plate::Picture),
        (Named::ArrowRight, Plate::Picture),
        (Named::Home, Plate::Opening),
    ] {
        press(&mut app, key);
        assert_eq!(plate(&app), to, "after {key:?}");
    }
    press(&mut app, Named::Escape);
    assert!(app.recap.open.is_none(), "Escape closes it");
}

#[test]
fn space_plays_and_pauses_and_the_views_keys_rest() {
    let mut app = crate::test_helpers::home_app();
    open(&mut app);
    app.playback.playing = true;
    press(&mut app, Named::Space);
    assert!(app.playback.paused, "Space pauses");
    let view = app.current_view;
    press_key(&mut app, Key::Character("3".into()));
    assert_eq!(app.current_view, view);
    assert_eq!(plate(&app), Plate::Opening);
}

/// A dialog that lies over the recap has the keys.
#[test]
fn a_dialog_over_the_recap_keeps_the_arrows() {
    let mut app = crate::test_helpers::home_app();
    open(&mut app);
    super::modals::open_modal(&mut app, ActiveModal::About);
    press(&mut app, Named::ArrowRight);
    assert_eq!(plate(&app), Plate::Opening);
}

/// The dialog of a test build gives no file, as a dismissed one does.
#[test]
fn a_dismissed_save_dialog_leaves_the_button_ready() {
    let mut session = Session::start();
    open(&mut session.app);
    press(&mut session.app, Named::End);

    let saved = session.run(|app| app.activate_recap_plate());
    let is_choosing = matches!(session.app.recap.saving, Some(Saving::Choosing(..)));
    assert!(is_choosing, "Enter saves, on the picture");
    // A second Enter meanwhile opens no second dialog.
    assert!(session.run(|app| app.activate_recap_plate()).is_empty());

    let [answer] = &saved[..] else {
        panic!("one answer: {saved:?}");
    };
    assert!(matches!(answer, Message::Recap(RecapMessage::Chosen(None))));
    session.send(answer.clone());
    assert!(session.app.recap.can_save());
    assert!(toasts(&session.app).is_empty(), "nothing went wrong");
}

/// A dialog stays up when the recap closes under it. A recap opened meanwhile
/// opens no second one, a logout doesn't lose its answer, and that answer
/// gives the button back.
#[test]
fn one_save_at_a_time_however_often_the_recap_is_opened() {
    let mut session = Session::start();
    open(&mut session.app);
    let first = session.run_stamped(|app| app.handle_recap(RecapMessage::SaveImage));
    assert_eq!(first.len(), 1, "precondition: {first:?}");

    session.send(Message::Recap(RecapMessage::Close));
    open(&mut session.app);
    assert!(!session.app.recap.can_save(), "the first dialog is up");
    let second = session.run(|app| app.handle_recap(RecapMessage::SaveImage));
    assert!(second.is_empty(), "{second:?}");

    let _ = session.app.reset_session_state(SessionEnd::Ended);
    open(&mut session.app);
    assert!(!session.app.recap.can_save(), "it is up still");
    for answer in first {
        session.send(answer);
    }
    assert!(session.app.recap.can_save());
}

#[test]
fn a_picture_says_how_its_saving_went() {
    let mut app = crate::test_helpers::home_app();
    open(&mut app);
    for (answer, said) in [
        (Ok("my year.png".to_owned()), "Saved my year.png"),
        (
            Err("Couldn't save a.png: no room".to_owned()),
            "Couldn't save a.png: no room",
        ),
    ] {
        app.toast.toasts.clear();
        app.recap.saving = Some(Saving::Writing);
        let _ = app.update(Message::Recap(RecapMessage::Saved(answer)));
        assert_eq!(toasts(&app), [said]);
        assert!(app.recap.can_save());
    }
}

/// The second click of a double click on "Your 2026" lands on the recap. A key
/// means what it says from the first moment on.
#[test]
fn the_click_that_opened_the_year_turns_no_plate() {
    let mut app = crate::test_helpers::home_app();
    open(&mut app);
    let click = |app: &mut Nokkvi, turn| {
        let _ = app.update(Message::Recap(RecapMessage::Click(turn)));
        plate(app)
    };
    app.recap.open.as_mut().expect("a recap").since = std::time::Instant::now();
    for turn in [PlateTurn::On, PlateTurn::To(3)] {
        assert_eq!(click(&mut app, turn), Plate::Opening);
    }
    press(&mut app, Named::ArrowRight);
    assert_eq!(plate(&app), Plate::Months);
    settled(&mut app);
    assert_eq!(click(&mut app, PlateTurn::On), Plate::Artists);
    assert_eq!(click(&mut app, PlateTurn::To(4)), Plate::When);
    assert_eq!(click(&mut app, PlateTurn::Back), Plate::Songs);
}

/// A click beside the file dialog lands on the recap: the plate with the button
/// that says what is going on stays. The picture is drawn once a place is
/// chosen, and of the year the button was pressed on.
#[test]
fn beside_an_open_file_dialog_clicks_turn_nothing() {
    let mut session = Session::start();
    open(&mut session.app);
    press(&mut session.app, Named::End);
    session.run(|app| app.activate_recap_plate());
    let click = |app: &mut Nokkvi, turn| {
        let _ = app.update(Message::Recap(RecapMessage::Click(turn)));
        plate(app)
    };
    assert_eq!(click(&mut session.app, PlateTurn::Back), Plate::Picture);

    let folder = crate::test_helpers::test_db_path("chosen").with_extension("");
    std::fs::create_dir_all(&folder).expect("a folder");
    let path = folder.join("year.png");
    let written = session.run(|app| app.handle_recap(RecapMessage::Chosen(Some(path.clone()))));
    let is_writing = matches!(session.app.recap.saving, Some(Saving::Writing));
    assert!(is_writing, "until it is on the disk");
    assert!(path.exists());
    assert_eq!(click(&mut session.app, PlateTurn::Back), Plate::When);
    for answer in written {
        session.send(answer);
    }
    assert!(session.app.recap.can_save());
    assert_eq!(toasts(&session.app), ["Saved year.png"]);
    std::fs::remove_dir_all(&folder).expect("the folder");
}
