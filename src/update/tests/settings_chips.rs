//! The chips of a Settings row (On / Off, an enum's options, a set's badges)
//! take the first click, whichever row the focus is on.

use iced::{
    Event, Point, Rectangle, Size,
    advanced::{Layout, Widget as _},
    mouse::{self, Button, Cursor},
};

use crate::{
    Nokkvi, View,
    test_helpers::*,
    views::settings::{
        SettingsAction, SettingsMessage, SettingsTab,
        items::{SettingItem, SettingValue, SettingsEntry},
        rendering::{DetailRowState, render_detail_row},
    },
};

const FIRST: &str = "general.show_album_artists_only";
const SECOND: &str = "general.stable_viewport";

/// Settings open at `tab`.
fn on_tab(tab: SettingsTab) -> Nokkvi {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.current_view = View::Settings;
    app.settings_page.active_category = tab;
    app.settings_page.config_dirty = true;
    app.refresh_settings_entries_if_dirty();
    app
}

fn item(app: &Nokkvi, matches: impl Fn(&SettingItem) -> bool) -> (usize, SettingItem) {
    (app.settings_page.cached_entries.iter().enumerate())
        .find_map(|(row, entry)| match entry {
            SettingsEntry::Item(item) if matches(item) => Some((row, item.clone())),
            _ => None,
        })
        .expect("a row like that")
}

fn is_on(app: &Nokkvi, key: &str) -> bool {
    match item(app, |item| item.key == key).1.value {
        SettingValue::Bool(on) => on,
        other => panic!("{key} is a switch: {other:?}"),
    }
}

fn focused(app: &Nokkvi) -> Option<usize> {
    let page = &app.settings_page;
    (page.slot_list).get_effective_center_index(page.cached_entries.len())
}

/// A click on OFF used to select the row and leave the switch on. The row left
/// behind keeps its value, though its edit was still open.
#[test]
fn one_click_flips_a_switch_of_another_row() {
    let mut app = on_tab(SettingsTab::General);
    let data = make_settings_view_data();
    let (first, _) = item(&app, |item| item.key == FIRST);
    let (second, _) = item(&app, |item| item.key == SECOND);
    let before = (is_on(&app, FIRST), is_on(&app, SECOND));
    for editing in [Some(first), None] {
        let page = &mut app.settings_page;
        let _ = page.update(SettingsMessage::SlotListClickItem(first), &data);
        page.editing_index = editing;
        assert_eq!(focused(&app), Some(first));

        let flipped = !is_on(&app, SECOND);
        let chip = if flipped { "On" } else { "Off" };
        let click = SettingsMessage::EditSetValue(second, chip.to_owned());
        let action = app.settings_page.update(click, &data);
        assert!(
            matches!(
                &action,
                SettingsAction::WriteGeneralSetting { key, value: SettingValue::Bool(on) }
                    if key == SECOND && *on == flipped
            ),
            "saved in one click, editing {editing:?}: {action:?}"
        );
        assert_eq!(is_on(&app, SECOND), flipped);
        assert_eq!(is_on(&app, FIRST), before.0, "the row left behind");
        assert_eq!(focused(&app), Some(second));
    }
    assert_eq!(is_on(&app, SECOND), before.1, "there and back");
}

/// A badge of a set flips from another row too, and the badge the keyboard
/// stood on in the old row isn't carried into the new one.
#[test]
fn one_click_flips_a_badge_of_another_row() {
    let _rows = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = on_tab(SettingsTab::Interface);
    let set = |item: &SettingItem| item.key == "__toggle_library_lists";
    let (row, _) = item(&app, set);
    let (other, _) = item(&app, |item| {
        matches!(item.value, SettingValue::ToggleSet(_)) && !set(item)
    });
    let lit = |app: &Nokkvi| match item(app, set).1.value {
        SettingValue::ToggleSet(badges) => badges[0].clone(),
        other => panic!("a set: {other:?}"),
    };
    let (_, badge, was) = lit(&app);
    for now in [!was, was] {
        let _ = app.handle_settings(SettingsMessage::SlotListClickItem(other));
        let _ = app.handle_settings(SettingsMessage::EditRight);
        assert!(app.settings_page.toggle_cursor.is_some());
        let _ = app.handle_settings(SettingsMessage::ToggleSetToggle(row, badge.clone()));
        assert_eq!(lit(&app).2, now);
        assert_eq!(focused(&app), Some(row));
        assert_eq!(app.settings_page.toggle_cursor, None);
    }
}

/// Every chip drawn on a row says its own row and value on the first click, and
/// the rest of the row keeps its click.
#[tokio::test]
async fn every_drawn_chip_answers_the_first_click() {
    let renderer = software_renderer().await;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let app = on_tab(SettingsTab::Interface);
    let rows = [
        item(&app, |item| matches!(item.value, SettingValue::Bool(_))),
        item(&app, |item| matches!(item.value, SettingValue::Enum { .. })),
        item(&app, |item| {
            matches!(item.value, SettingValue::ToggleSet(_))
        }),
    ];
    let size = Size::new(1000.0, 160.0);
    for (index, item) in &rows {
        let mut wanted: Vec<String> = match &item.value {
            SettingValue::Bool(_) => vec!["Off".to_owned(), "On".to_owned()],
            SettingValue::Enum { options, .. } => {
                options.iter().map(|option| (*option).to_owned()).collect()
            }
            SettingValue::ToggleSet(badges) => {
                badges.iter().map(|(_, key, _)| key.clone()).collect()
            }
            other => panic!("no chips: {other:?}"),
        };
        wanted.sort();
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
            let mut row = render_detail_row(item, *index, state);
            let mut tree = mount(&renderer, &mut row, size);
            let (mut chips, mut on_row) = (std::collections::BTreeSet::new(), 0);
            for y in (6..tree.size.height as i32).step_by(8) {
                for x in (4..996).step_by(8) {
                    let at = Point::new(x as f32, y as f32);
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
                    match said.as_slice() {
                        [
                            SettingsMessage::EditSetValue(row, chip)
                            | SettingsMessage::ToggleSetToggle(row, chip),
                        ] => {
                            assert_eq!(row, index);
                            chips.insert(chip.clone());
                        }
                        [SettingsMessage::SlotListClickItem(row)] if !is_focused => {
                            assert_eq!(row, index);
                            on_row += 1;
                        }
                        [SettingsMessage::EditActivate] if is_focused => on_row += 1,
                        other => panic!("{} at {at}: {other:?}", item.key),
                    }
                }
            }
            let chips: Vec<_> = chips.into_iter().collect();
            assert_eq!(chips, wanted, "{}, focused {is_focused}", item.key);
            assert!(on_row > 50, "the rest is the row's: {on_row}");
        }
    }
}
