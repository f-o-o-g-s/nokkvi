//! Your Year: when it opens, what its keys do, and saving its picture.

use std::sync::Arc;

use iced::keyboard::{Key, Modifiers, key::Named};
use nokkvi_data::types::{history::HistorySource, stats::sample};

use crate::{
    Nokkvi,
    app_message::Message,
    state::{OpenRecap, Plate, RecapData, RecapMade, RecapWork},
    test_helpers::history_of,
    test_session::{Session, ready},
    update::{components::SessionEnd, modals::ActiveModal},
    views::RecapMessage,
};

/// The sample's year, open on its first plate.
fn open(app: &mut Nokkvi) {
    app.screen = crate::Screen::Home;
    let data = RecapData::new(sample::recap(), sample::TODAY, |song| {
        Some(format!("cover {song}"))
    });
    app.recap.open = Some(OpenRecap::new(data));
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

fn toasts(app: &Nokkvi) -> Vec<&str> {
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
    assert!(!open.can_save());
    for cover in covers {
        session.send(cover);
    }
    let open = session.app.recap.open.as_ref().expect("a recap");
    assert!(open.can_save(), "{:?}", open.waits_for);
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

    // The load is over: that song stays unknown, and the year opens.
    session.app.history.load = crate::state::HistoryLoad::Ready;
    session.follow(Message::Recap(RecapMessage::Open(2025)));
    assert!(session.app.recap.open.is_some());
}

/// With ListenBrainz picked a finished year is ListenBrainz's, and one that
/// runs is the log's.
#[test]
fn a_finished_year_comes_from_the_source_on_the_page() {
    let mut session = session(40);
    session
        .app
        .history
        .show_source(HistorySource::ListenBrainz, 0);
    // No token is set, so it is asked nothing and says why.
    session.follow(Message::Recap(RecapMessage::Open(2025)));
    assert!(session.app.recap.open.is_none());
    assert_eq!(
        toasts(&session.app),
        [
            "Reading 2025 from ListenBrainz...",
            "ListenBrainz doesn't accept the token. Set it again in Settings, under Playback."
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
        cover: Some(iced::widget::image::Handle::from_bytes(vec![1])),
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
    let open = session.app.recap.open.as_ref().expect("a recap");
    assert!(open.saving, "Enter saves, on the picture");
    // A second Enter meanwhile opens no second dialog.
    assert!(session.run(|app| app.activate_recap_plate()).is_empty());

    let [answer] = &saved[..] else {
        panic!("one answer: {saved:?}");
    };
    assert!(matches!(
        answer,
        Message::Recap(RecapMessage::Saved(Ok(None)))
    ));
    session.send(answer.clone());
    let open = session.app.recap.open.as_ref().expect("a recap");
    assert!(open.can_save());
    assert!(toasts(&session.app).is_empty(), "nothing went wrong");
}

#[test]
fn a_picture_says_how_its_saving_went() {
    let mut app = crate::test_helpers::home_app();
    open(&mut app);
    for (answer, said) in [
        (Ok(Some("my year.png".to_owned())), "Saved my year.png"),
        (
            Err("Couldn't save a.png: no room".to_owned()),
            "Couldn't save a.png: no room",
        ),
    ] {
        app.toast.toasts.clear();
        app.recap.open.as_mut().expect("a recap").saving = true;
        let _ = app.update(Message::Recap(RecapMessage::Saved(answer)));
        assert_eq!(toasts(&app), [said]);
        assert!(app.recap.open.as_ref().expect("a recap").can_save());
    }
}
