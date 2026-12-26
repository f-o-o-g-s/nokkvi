//! A number's row in Settings takes the number typed into its box, and the
//! keys that type it are no hotkeys (`views::settings::number_box`).

use iced::{
    event::Status,
    keyboard::{Key, Modifiers, key::Named},
};

use crate::{
    Message, Nokkvi, View,
    app_message::{
        CrossPaneDragMessage, HotkeyMessage, NavigationMessage, OpenMenu, TheaterMessage,
    },
    test_helpers::*,
    views::settings::{SettingsMessage, items::SettingsEntry},
    widgets::settings_slider::SliderDrag,
};

const SCALE: &str = "general.ui_scale";

/// A press of `key` that types `typed`, as the keyboard subscription sends it.
fn press_typing(app: &mut Nokkvi, key: Key, typed: Option<char>) {
    let _ = app.update(Message::RawKeyEvent(
        key,
        None,
        Modifiers::default(),
        Status::Ignored,
        false,
        typed,
    ));
}

fn press(app: &mut Nokkvi, key: Key) {
    press_typing(app, key, None);
}

/// Each character as the key that types it.
fn type_in(app: &mut Nokkvi, text: &str) {
    for c in text.chars() {
        press_typing(app, Key::Character(c.to_string().into()), Some(c));
    }
}

/// A left click as the root hears it, on something that sends `hit` when the
/// button comes up (ahead of the root's own release).
fn click(app: &mut Nokkvi, hit: Option<Message>) {
    let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Pressed));
    if let Some(hit) = hit {
        let _ = app.update(hit);
    }
    release(app);
}

/// The button up, and the answer to what holds the keyboard since.
fn release(app: &mut Nokkvi) {
    let leaving = app.settings_page.number_box_leaving;
    let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Released));
    if leaving {
        let _ = app.update(Message::NumberBoxLeft(None));
    }
}

/// Settings open on a search that leaves the row `key`, by its place there.
fn on_a_search(query: &str, key: &str) -> (Nokkvi, usize) {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.current_view = View::Settings;
    let _ = app.handle_settings(SettingsMessage::SearchChanged(query.to_owned()));
    let row = row_of(&app, key);
    (app, row)
}

fn row_of(app: &Nokkvi, key: &str) -> usize {
    app.settings_page
        .cached_entries
        .iter()
        .position(|entry| matches!(entry, SettingsEntry::Item(item) if item.key == key))
        .unwrap_or_else(|| panic!("no row {key}"))
}

/// The bug a tester lost a queue to: 125 typed at Interface Scale opened the
/// Queue, then Genres, and Enter played the genre it stood on.
#[test]
fn a_number_typed_at_its_row_stays_in_settings() {
    let (mut app, row) = on_a_search("interface scale", SCALE);
    app.settings_page.slot_list.viewport_offset = row;
    let _ = app.handle_settings(SettingsMessage::EditActivate);
    type_in(&mut app, "125");
    assert_eq!(app.current_view, View::Settings);
    press(&mut app, Key::Named(Named::Enter));
    assert_eq!(app.current_view, View::Settings);
}

/// What the row `key` shows.
fn shown(app: &Nokkvi, key: &str) -> String {
    match &app.settings_page.cached_entries[row_of(app, key)] {
        SettingsEntry::Item(item) => item.value.display(),
        SettingsEntry::Header { .. } => unreachable!("row_of finds items"),
    }
}

/// What stands typed in the open box: `None` with it closed.
fn typed(app: &Nokkvi) -> Option<Option<&str>> {
    let open = app.settings_page.open_number_box()?;
    Some(open.typed.as_deref())
}

/// The box answers the press itself, ahead of the root's.
fn click_box(app: &mut Nokkvi, row: usize) {
    let _ = app.update(Message::Settings(SettingsMessage::NumberBoxClicked(row)));
    let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Pressed));
    release(app);
}

/// A search with two number rows and more, for what happens between rows.
const TWO: [&str; 2] = [
    "visualizer.lower_cutoff_freq",
    "visualizer.higher_cutoff_freq",
];

fn on_two_numbers() -> (Nokkvi, [usize; 2]) {
    let (app, first) = on_a_search("cutoff freq", TWO[0]);
    let second = row_of(&app, TWO[1]);
    (app, [first, second])
}

#[test]
fn one_click_on_the_box_takes_the_number_and_enter_saves_it() {
    let (mut app, [first, _]) = on_two_numbers();
    click_box(&mut app, first);
    assert_eq!(typed(&app), Some(None), "open, its value selected");
    type_in(&mut app, "125");
    assert_eq!(typed(&app), Some(Some("125")));
    assert_ne!(shown(&app, TWO[0]), "125 Hz", "not before Enter");
    press(&mut app, Key::Named(Named::Enter));
    assert_eq!(shown(&app, TWO[0]), "125 Hz");

    // Still open, so a second try is no hotkey either; Enter on nothing new
    // closes it, and the digits open views again.
    assert_eq!(typed(&app), Some(None));
    type_in(&mut app, "130");
    press(&mut app, Key::Named(Named::Enter));
    press(&mut app, Key::Named(Named::Enter));
    assert_eq!(shown(&app, TWO[0]), "130 Hz");
    assert_eq!((typed(&app), app.current_view), (None, View::Settings));
    type_in(&mut app, "1");
    assert_eq!(app.current_view, View::Queue);
}

#[test]
fn escape_and_an_empty_box_give_the_old_number_back() {
    let (mut app, [first, _]) = on_two_numbers();
    let before = shown(&app, TWO[0]);
    click_box(&mut app, first);
    type_in(&mut app, "777");
    let _ = app.handle_settings(SettingsMessage::Escape);
    assert_eq!((typed(&app), shown(&app, TWO[0])), (None, before.clone()));
    assert!(!app.settings_page.search_query.is_empty(), "one step back");

    click_box(&mut app, first);
    press(&mut app, Key::Named(Named::Backspace));
    assert_eq!(typed(&app), Some(Some("")), "the selected value goes whole");
    press(&mut app, Key::Named(Named::Enter));
    assert_eq!((typed(&app), shown(&app, TWO[0])), (Some(None), before));
}

#[test]
fn a_number_typed_is_saved_by_going_elsewhere() {
    let (_, [_, second]) = on_two_numbers();
    let leave = [
        ("another box", SettingsMessage::NumberBoxClicked(second)),
        ("another row", SettingsMessage::SlotListClickItem(second)),
        ("the list", SettingsMessage::SlotListDown),
    ];
    for (to, message) in leave {
        let (mut app, [first, _]) = on_two_numbers();
        click_box(&mut app, first);
        type_in(&mut app, "125");
        let _ = app.handle_settings(message);
        assert_eq!(shown(&app, TWO[0]), "125 Hz", "{to}");
        assert_ne!(app.settings_page.slot_list.viewport_offset, first, "{to}");
        assert_eq!(typed(&app).is_some(), to == "another box", "{to}");
    }
}

#[test]
fn a_step_goes_on_from_the_number_typed() {
    let (mut app, [first, _]) = on_two_numbers();
    click_box(&mut app, first);
    type_in(&mut app, "125");
    let _ = app.handle_settings(SettingsMessage::EditRight);
    assert_eq!(shown(&app, TWO[0]), "135 Hz");
    assert_eq!(typed(&app), Some(None), "the box stays open on it");
}

/// Letters and Space are hotkeys too, and Clear Queue is one of them.
#[test]
fn no_other_character_is_a_hotkey_while_the_box_is_open() {
    let (mut app, [first, _]) = on_two_numbers();
    click_box(&mut app, first);
    type_in(&mut app, "1x.c-/");
    press_typing(&mut app, Key::Named(Named::Space), Some(' '));
    let _ = app.update(Message::RawKeyEvent(
        Key::Character("d".into()),
        None,
        Modifiers::SHIFT,
        Status::Ignored,
        false,
        Some('D'),
    ));
    assert!(!app.modes.random && !app.modes.consume);
    assert!(!app.text_input_dialog.visible, "nothing asked");
    assert_eq!(typed(&app), Some(Some("1")));
    assert_eq!(app.current_view, View::Settings);
}

/// The key alone calls the keypad's 1 End and its point Delete, and `%` a 5.
#[test]
fn the_box_reads_what_a_press_types_not_its_key() {
    let (mut app, [first, _]) = on_two_numbers();
    click_box(&mut app, first);
    for (key, typed) in [
        (Named::End, '1'),
        (Named::ArrowDown, '2'),
        (Named::Clear, '5'),
    ] {
        press_typing(&mut app, Key::Named(key), Some(typed));
    }
    let _ = app.update(Message::RawKeyEvent(
        Key::Character("5".into()),
        None,
        Modifiers::SHIFT,
        Status::Ignored,
        false,
        Some('%'),
    ));
    assert_eq!(typed(&app), Some(Some("125")));
    press_typing(&mut app, Key::Named(Named::Delete), Some('.'));
    assert_eq!(typed(&app), Some(Some("125")), "no reset to the default");
}

/// Wherever the click lands, once what it hit has had its message: a saved
/// Interface Scale moved the button from under the pointer, and the click was
/// lost.
#[test]
fn a_click_outside_the_box_saves_and_closes_it() {
    let (mut app, [first, second]) = on_two_numbers();
    click_box(&mut app, first);
    assert_eq!(typed(&app), Some(None), "the click that opened it");
    type_in(&mut app, "125");
    click_box(&mut app, second);
    assert_eq!(shown(&app, TWO[0]), "125 Hz");
    assert_eq!(typed(&app), Some(None), "one box to the next");

    type_in(&mut app, "9000");
    let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Pressed));
    assert_eq!(typed(&app), Some(Some("9000")), "the button still down");
    release(&mut app);
    assert_eq!(
        (shown(&app, TWO[1]).as_str(), typed(&app)),
        ("9000 Hz", None)
    );
}

/// The row's own arrows and slider are part of the box: a step and then a
/// number typed opened Albums.
#[test]
fn the_rows_own_step_and_slider_leave_the_box_open() {
    let (mut app, [first, _]) = on_two_numbers();
    click_box(&mut app, first);
    type_in(&mut app, "125");
    click(
        &mut app,
        Some(Message::Settings(SettingsMessage::EditRight)),
    );
    assert_eq!(typed(&app), Some(None));
    let stepped = shown(&app, TWO[0]);
    assert!(stepped != "125 Hz" && stepped.starts_with('1'), "{stepped}");

    // The slider answers the press, and every move after it.
    let _ = app.update(Message::Settings(SettingsMessage::SliderDrag(
        SliderDrag::Pressed(0.4),
    )));
    let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Pressed));
    let _ = app.update(Message::Settings(SettingsMessage::SliderDrag(
        SliderDrag::Moved(0.5),
    )));
    let _ = app.update(Message::Settings(SettingsMessage::SliderDrag(
        SliderDrag::Released,
    )));
    release(&mut app);
    type_in(&mut app, "60");
    assert_eq!(typed(&app), Some(Some("60")));

    // The next click elsewhere still leaves it.
    click(&mut app, None);
    assert_eq!((shown(&app, TWO[0]).as_str(), typed(&app)), ("60 Hz", None));
}

/// The second click of a double click that rescaled the window is held back
/// wherever it lands, so it leaves no box: the digits typed next ran as
/// hotkeys.
#[tokio::test]
async fn a_click_held_back_leaves_the_box_open() {
    let (mut app, [first, _]) = on_two_numbers();
    click_box(&mut app, first);
    press_held_back().await;
    click(&mut app, None);
    type_in(&mut app, "125");
    assert_eq!(typed(&app), Some(Some("125")));
    // The next click is one of its own.
    click(&mut app, None);
    assert_eq!(
        (shown(&app, TWO[0]).as_str(), typed(&app)),
        ("125 Hz", None)
    );
}

/// The one click that drops the number, as Escape does.
#[test]
fn the_esc_pill_drops_the_number() {
    let (mut app, [first, _]) = on_two_numbers();
    let before = shown(&app, TWO[0]);
    click_box(&mut app, first);
    type_in(&mut app, "125");
    click(&mut app, Some(Message::Settings(SettingsMessage::Leave)));
    assert_ne!(app.current_view, View::Settings);
    let _ = app.update(Message::Navigation(NavigationMessage::SwitchView(
        View::Settings,
    )));
    let _ = app.handle_settings(SettingsMessage::SearchChanged("cutoff freq".into()));
    assert_eq!((shown(&app, TWO[0]), typed(&app)), (before, None));
}

/// With a menu open over a box still drawn open, 6 opened Genres and Enter
/// played one over the queue.
#[test]
fn whatever_takes_the_keys_closes_the_box() {
    let takers = [
        Message::SetOpenMenu(Some(OpenMenu::Hamburger)),
        Message::Navigation(NavigationMessage::SwitchView(View::Queue)),
        Message::Hotkey(HotkeyMessage::FocusNavigation),
        Message::Theater(TheaterMessage::Toggle),
    ];
    for taker in takers {
        let (mut app, [first, _]) = on_two_numbers();
        click_box(&mut app, first);
        type_in(&mut app, "125");
        let what = format!("{taker:?}");
        let _ = app.update(taker);
        assert_eq!(typed(&app), None, "{what}");
        assert_eq!(shown(&app, TWO[0]), "125 Hz", "{what}");
    }
}

/// The highlight goes only with the press, one message after the box's own.
#[test]
fn a_click_on_a_box_takes_the_keys_back_from_the_tabs() {
    let (mut app, [first, _]) = on_two_numbers();
    let _ = app.update(Message::Hotkey(HotkeyMessage::FocusNavigation));
    assert!(app.nav_focus.is_some());
    click_box(&mut app, first);
    assert_eq!((typed(&app), app.nav_focus.is_none()), (Some(None), true));
}

/// Delete gives the default, and the next number is typed over it.
#[test]
fn delete_leaves_the_box_open_on_the_default() {
    let (mut app, [first, _]) = on_two_numbers();
    let default = shown(&app, TWO[0]);
    click_box(&mut app, first);
    type_in(&mut app, "125");
    press(&mut app, Key::Named(Named::Enter));
    type_in(&mut app, "9");
    for _ in 0..2 {
        let _ = app.handle_settings(SettingsMessage::ResetToDefault);
        assert_eq!(shown(&app, TWO[0]), default);
        assert_eq!(typed(&app), Some(None), "open, the default selected");
    }
    type_in(&mut app, "60");
    press(&mut app, Key::Named(Named::Enter));
    assert_eq!(shown(&app, TWO[0]), "60 Hz");
    assert_eq!(app.current_view, View::Settings);
}

/// Digits open views from a row the arrows step, as they always have: only a
/// box drawn as open takes them.
#[test]
fn a_row_without_its_box_open_leaves_the_digits_alone() {
    let ways: [fn(usize) -> SettingsMessage; 2] = [SettingsMessage::SlotListClickItem, |_| {
        SettingsMessage::EditRight
    }];
    for way in ways {
        let (mut app, [first, _]) = on_two_numbers();
        app.settings_page.slot_list.viewport_offset = first;
        let _ = app.handle_settings(way(first));
        assert_eq!(typed(&app), None);
        type_in(&mut app, "1");
        assert_eq!(app.current_view, View::Queue);
    }
}

/// A box left by its row being edited again without it, by a picker or by a
/// dialog over Settings is not typed into behind the user's back.
#[test]
fn a_box_out_of_sight_takes_no_keys() {
    let (mut app, [first, _]) = on_two_numbers();
    click_box(&mut app, first);
    let _ = app.handle_settings(SettingsMessage::SlotListDown);
    let _ = app.handle_settings(SettingsMessage::SlotListUp);
    let _ = app.handle_settings(SettingsMessage::EditRight);
    assert_eq!(typed(&app), None, "a new edit, without the box");

    click_box(&mut app, first);
    app.eq_modal.open = true;
    type_in(&mut app, "5");
    assert_eq!(typed(&app), Some(None), "the dialog's key");
    assert_eq!(app.current_view, View::Settings);
}

/// The box answers the first click, on a row the focus is not on too, and the
/// row under it stays out of it.
#[tokio::test]
async fn the_drawn_box_opens_on_the_first_click() {
    use iced::{
        Event, Point, Rectangle, Size,
        advanced::{Layout, Widget as _},
        mouse::{self, Button, Cursor},
    };

    use crate::views::settings::rendering::{DetailRowState, render_detail_row};

    let renderer = software_renderer().await;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let (app, [first, _]) = on_two_numbers();
    let SettingsEntry::Item(item) = &app.settings_page.cached_entries[first] else {
        unreachable!("row_of finds items");
    };
    let size = Size::new(1000.0, 90.0);
    for is_focused in [false, true] {
        let state = DetailRowState {
            is_focused,
            is_editing: false,
            is_capturing: false,
            hex_input: "",
            number_box: None,
            held_slider: None,
            toggle_cursor: None,
            conflict_text: None,
            match_spans: None,
        };
        let mut row = render_detail_row(item, first, state);
        let mut tree = mount(&renderer, &mut row, size);
        let mut click = |x: f32| {
            let at = Point::new(x, tree.size.height / 2.0);
            let mut said = Vec::new();
            for event in [
                mouse::Event::CursorMoved { position: at },
                mouse::Event::ButtonPressed(Button::Left),
                mouse::Event::ButtonReleased(Button::Left),
            ] {
                let laid_out = Layout::new(tree.size);
                let answered = answer(|shell| {
                    row.update(
                        &mut tree,
                        &Event::Mouse(event),
                        laid_out,
                        Cursor::Available(at),
                        &renderer,
                        shell,
                        &Rectangle::with_size(size),
                    );
                });
                said.extend(answered.sent);
            }
            said
        };
        // Every spot along the row: the box is one stretch of them, and its
        // click is the only thing said there.
        let (mut in_box, mut on_row) = (0, 0);
        for x in (4..996).step_by(6) {
            match click(x as f32).as_slice() {
                [SettingsMessage::NumberBoxClicked(row)] if *row == first => in_box += 1,
                [SettingsMessage::SlotListClickItem(row)] if *row == first => on_row += 1,
                [SettingsMessage::EditLeft | SettingsMessage::EditRight] if is_focused => {}
                said if is_focused
                    && said
                        .iter()
                        .all(|m| matches!(m, SettingsMessage::SliderDrag(_))) => {}
                other => panic!("at {x}, focused {is_focused}: {other:?}"),
            }
        }
        assert!((12..=15).contains(&in_box), "84 px of box: {in_box}");
        assert!(on_row > 80, "the rest focuses the row: {on_row}");
    }
}
