//! The open calendar (`OpenMenu::Days`) at the root: what it asks of its view,
//! and which keys it takes ahead of the list under it.

use iced::{
    Rectangle, Size, Task,
    event::Status,
    keyboard::{Key, Modifiers, key::Named},
};
use nokkvi_data::types::{
    day_picker::{DayPicker, DayPickerMessage, Month, MonthPlays, MonthState},
    history::Day,
};

use crate::{
    Message, Nokkvi, View,
    app_message::OpenMenu,
    test_helpers::*,
    test_session::{keyboard_after, ready},
    widgets::month_menu::DayMenu,
};

const FIRST: Day = Day::new(2026, 10, 5);
const LAST: Day = Day::new(2026, 12, 30);
const DECEMBER: Month = Month::new(2026, 12);

/// A calendar over the Songs list, open on December 18. What its view would
/// hear comes out as two messages easy to tell apart: a day as a `Point`, a
/// month as an answer without plays.
fn calendar() -> OpenMenu {
    OpenMenu::Days {
        view: View::Songs,
        trigger_bounds: Rectangle::with_size(Size::new(24.0, 24.0)),
        days: Box::new(DayMenu {
            picker: DayPicker::new(FIRST, LAST, Some(DECEMBER.day(18))),
            on_pick: |day, _| Message::DayPicker(DayPickerMessage::Point(day)),
            on_ask: |month| Message::DayPicker(DayPickerMessage::Counted(month, None)),
        }),
    }
}

/// The days picked and the months asked for by `task`.
fn heard(task: Task<Message>) -> (Vec<Day>, Vec<Month>) {
    let (mut days, mut months) = (vec![], vec![]);
    for message in ready(task) {
        match message {
            Message::DayPicker(DayPickerMessage::Point(day)) => days.push(day),
            Message::DayPicker(DayPickerMessage::Counted(month, None)) => months.push(month),
            _ => {}
        }
    }
    (days, months)
}

/// Songs with the calendar open over them, and 5 plays on each of `days` of
/// December.
fn open_over_songs(days: &[u32]) -> Nokkvi {
    let mut app = home_app();
    app.current_view = View::Songs;
    seed_songs(&mut app, songs_indexed(40));
    let opened = heard(app.update(Message::SetOpenMenu(Some(calendar()))));
    assert_eq!(opened, (vec![], vec![DECEMBER]), "it asks for its month");
    let mut plays = MonthPlays::default();
    for day in days {
        plays.add(*day, 5);
    }
    let counted = DayPickerMessage::Counted(DECEMBER, Some(plays));
    let _ = app.update(Message::DayPicker(counted));
    app
}

fn raw(key: Named, modifiers: Modifiers) -> Message {
    let key = Key::Named(key);
    Message::RawKeyEvent(key, None, modifiers, Status::Ignored, false, None)
}

fn press_with(app: &mut Nokkvi, key: Named, modifiers: Modifiers) -> (Vec<Day>, Vec<Month>) {
    heard(app.update(raw(key, modifiers)))
}

fn press(app: &mut Nokkvi, key: Named) -> (Vec<Day>, Vec<Month>) {
    press_with(app, key, Modifiers::default())
}

fn cursor(app: &Nokkvi) -> Option<Day> {
    match &app.open_menu {
        Some(OpenMenu::Days { days, .. }) => Some(days.picker.cursor()),
        _ => None,
    }
}

#[test]
fn its_keys_go_ahead_of_the_list_under_it() {
    /// Whether the Songs list hears `key`.
    fn list_hears(app: &mut Nokkvi, key: Named) -> bool {
        let sent = ready(app.update(raw(key, Modifiers::default())));
        let steps = |message: &Message| format!("{message:?}").contains("NavigateDown");
        sent.iter().any(steps)
    }
    let mut app = open_over_songs(&[18]);
    for (key, lands) in [
        (Named::ArrowRight, DECEMBER.day(19)),
        (Named::ArrowDown, DECEMBER.day(26)),
        (Named::ArrowLeft, DECEMBER.day(25)),
        (Named::ArrowUp, DECEMBER.day(18)),
        (Named::PageUp, Day::new(2026, 11, 18)),
        (Named::PageDown, DECEMBER.day(18)),
    ] {
        let _ = press(&mut app, key);
        assert_eq!(cursor(&app), Some(lands), "{key:?}");
    }
    assert!(!list_hears(&mut app, Named::ArrowDown));
    // Closed, the same key is the list's again.
    let _ = app.update(Message::SetOpenMenu(None));
    assert!(list_hears(&mut app, Named::ArrowDown));
}

/// With the caret left in the search field its arrows moved that, and Enter
/// went to it.
#[tokio::test]
async fn opening_it_takes_the_keyboard_off_the_search() {
    let mut app = home_app();
    app.current_view = View::Songs;
    app.songs_page.common.search_input_focused = true;
    let _ = app.update(Message::SetOpenMenu(Some(OpenMenu::Hamburger)));
    assert!(app.songs_page.common.search_input_focused);
    let opened = app.update(Message::SetOpenMenu(Some(calendar())));
    assert!(!app.songs_page.common.search_input_focused);
    let search = Some(crate::views::SONGS_SEARCH_ID);
    let (held, _) = keyboard_after(&app, search, Task::none()).await;
    assert_eq!(held, search.map(Into::into), "it had it");
    let (holds, _) = keyboard_after(&app, search, opened).await;
    assert_eq!(holds, None);
}

#[test]
fn a_chord_stays_the_apps() {
    let mut app = open_over_songs(&[18]);
    let chords = [
        (Named::ArrowRight, Modifiers::SHIFT),
        (Named::PageUp, Modifiers::CTRL),
        (Named::PageUp, Modifiers::SHIFT | Modifiers::CTRL),
    ];
    for (key, modifiers) in chords {
        let _ = press_with(&mut app, key, modifiers);
        assert_eq!(
            cursor(&app),
            Some(DECEMBER.day(18)),
            "{key:?} {modifiers:?}"
        );
    }
}

#[test]
fn shift_and_page_up_step_a_year() {
    let mut app = open_over_songs(&[18]);
    if let Some(OpenMenu::Days { days, .. }) = &mut app.open_menu {
        days.picker = DayPicker::new(Day::new(2023, 3, 9), LAST, Some(DECEMBER.day(18)));
    }
    for (key, lands) in [
        (Named::PageUp, Day::new(2025, 12, 18)),
        (Named::PageUp, Day::new(2024, 12, 18)),
        (Named::PageDown, Day::new(2025, 12, 18)),
    ] {
        let _ = press_with(&mut app, key, Modifiers::SHIFT);
        assert_eq!(cursor(&app), Some(lands), "{key:?}");
    }
}

#[test]
fn enter_takes_the_day_and_closes_the_calendar() {
    let mut app = open_over_songs(&[18]);
    let _ = press(&mut app, Named::ArrowRight);
    let nothing = (vec![], vec![]);
    assert_eq!(
        press(&mut app, Named::Enter),
        nothing,
        "a day without plays"
    );
    assert!(app.open_menu.is_some());
    let _ = press(&mut app, Named::ArrowLeft);
    let taken = press(&mut app, Named::Enter);
    assert_eq!(taken, (vec![DECEMBER.day(18)], vec![]));
    assert_eq!(app.open_menu, None);
}

#[test]
fn another_month_is_asked_for_and_a_late_answer_changes_nothing() {
    let mut app = open_over_songs(&[18]);
    let november = Month::new(2026, 11);
    let turned = press(&mut app, Named::PageUp);
    assert_eq!(turned, (vec![], vec![november]));
    let Some(OpenMenu::Days { days, .. }) = &app.open_menu else {
        panic!("the calendar closed");
    };
    assert_eq!(days.picker.plays(), MonthState::Loading);

    let _ = app.handle_switch_view(View::Albums);
    assert_eq!(app.open_menu, None, "a view switch closes it");
    let late = DayPickerMessage::Counted(november, Some(MonthPlays::default()));
    let _ = app.update(Message::DayPicker(late));
    assert_eq!(app.open_menu, None);
}

#[test]
fn a_dialog_over_it_keeps_its_keys() {
    let mut app = open_over_songs(&[18]);
    app.about_modal.open();
    let _ = press(&mut app, Named::ArrowRight);
    assert_eq!(cursor(&app), Some(DECEMBER.day(18)));
}
