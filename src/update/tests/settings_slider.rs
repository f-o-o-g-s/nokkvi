//! Tests for the draggable settings slider: what a drag
//! (`SettingsMessage::SliderDrag`) does to its row.
//! - It auto-enters edit mode on the focused row (mirrors `EditLeft` / `EditRight`).
//! - The fraction is quantized to the row's `step` and clamped to `[min, max]` via
//!   [`SettingValue::set_fraction`].
//! - Most rows take the value live: the cached entry changes and a
//!   `WriteConfig` / `WriteGeneralSetting` action persists it, move by move.
//! - A row that moves its own slider (Interface Scale) shows the value and
//!   takes it once, when the button comes up.
//!
//! [`SettingValue::set_fraction`]: nokkvi_data::types::setting_value::SettingValue::set_fraction

use nokkvi_data::types::setting_value::SettingValue;

use crate::{
    test_helpers::*,
    views::settings::{
        SettingsAction, SettingsMessage, SettingsTab,
        items::{SettingItem, SettingsEntry},
    },
    widgets::settings_slider::SliderDrag,
};

fn pressed(fraction: f32) -> SettingsMessage {
    SettingsMessage::SliderDrag(SliderDrag::Pressed(fraction))
}

fn moved(fraction: f32) -> SettingsMessage {
    SettingsMessage::SliderDrag(SliderDrag::Moved(fraction))
}

const RELEASED: SettingsMessage = SettingsMessage::SliderDrag(SliderDrag::Released);

/// The sliders of a widget tree from the top down, by their size: nothing else
/// has it.
fn sliders(tree: &iced::advanced::widget::Tree) -> Vec<iced::Rectangle> {
    fn walk(
        tree: &iced::advanced::widget::Tree,
        origin: iced::Point,
        found: &mut Vec<iced::Rectangle>,
    ) {
        let here = origin + tree.translation;
        if tree.size == iced::Size::new(132.0, 22.0) && tree.children.is_empty() {
            found.push(iced::Rectangle::new(here, tree.size));
        }
        for child in &tree.children {
            walk(child, here, found);
        }
    }
    let mut found = Vec::new();
    walk(tree, iced::Point::ORIGIN, &mut found);
    found
}

/// Focus the first `Item` in the active category whose value matches
/// `predicate`. Returns the cached index, or panics if no such row exists.
fn focus_first_matching(
    page: &mut crate::views::SettingsPage,
    predicate: impl Fn(&SettingItem) -> bool,
) -> usize {
    let idx = page
        .cached_entries
        .iter()
        .position(|e| match e {
            SettingsEntry::Item(item) => predicate(item),
            SettingsEntry::Header { .. } => false,
        })
        .expect("expected at least one matching Item in cached_entries");
    let total = page.cached_entries.len();
    page.slot_list.set_offset(idx, total);
    idx
}

#[test]
fn a_press_at_midpoint_writes_quantized_int() {
    let mut page = crate::views::SettingsPage::new();
    let data = make_settings_view_data();

    // Visualizer tab has the well-known Int settings ("Lower Cutoff Freq",
    // 20–1000 step 10; "Max Bar Count", 16–2048 step 8). We target the
    // first Int row so the test stays stable if Float rows reorder.
    page.active_category = SettingsTab::Visualizer;
    page.refresh_entries(&data);
    let idx = focus_first_matching(&mut page, |item| {
        matches!(item.value, SettingValue::Int { .. })
    });

    let action = page.update(pressed(0.5), &data);

    // Cached entry now sits at min + 0.5*(max-min), snapped to step.
    let SettingsEntry::Item(item) = &page.cached_entries[idx] else {
        panic!("entry at focused index was not an Item");
    };
    let SettingValue::Int {
        val,
        min,
        max,
        step,
        ..
    } = item.value
    else {
        panic!("focused row is not Int");
    };
    let span = max - min;
    let expected_raw = min as f64 + 0.5 * span as f64;
    let expected = ((expected_raw - min as f64) / step as f64).round() as i64 * step + min;
    assert_eq!(val, expected, "midpoint should snap to nearest step");
    assert!((min..=max).contains(&val));

    // Drag should produce a write action (not None).
    assert!(
        !matches!(action, SettingsAction::None),
        "A press on a live row must produce a write action, got {action:?}"
    );

    // editing_index is set by auto_enter_edit_if_needed.
    assert_eq!(page.editing_index, Some(idx));
}

#[test]
fn a_press_clamps_below_min() {
    let mut page = crate::views::SettingsPage::new();
    let data = make_settings_view_data();
    page.active_category = SettingsTab::Visualizer;
    page.refresh_entries(&data);
    let idx = focus_first_matching(&mut page, |item| {
        matches!(item.value, SettingValue::Float { .. })
    });

    let _ = page.update(pressed(-2.0), &data);

    let SettingsEntry::Item(item) = &page.cached_entries[idx] else {
        panic!();
    };
    let SettingValue::Float { val, min, .. } = item.value else {
        panic!();
    };
    assert!(
        (val - min).abs() < 1e-9,
        "negative fraction should clamp to min"
    );
}

#[test]
fn a_press_clamps_above_max() {
    let mut page = crate::views::SettingsPage::new();
    let data = make_settings_view_data();
    page.active_category = SettingsTab::Visualizer;
    page.refresh_entries(&data);
    let idx = focus_first_matching(&mut page, |item| {
        matches!(item.value, SettingValue::Float { .. })
    });

    let _ = page.update(pressed(2.0), &data);

    let SettingsEntry::Item(item) = &page.cached_entries[idx] else {
        panic!();
    };
    let SettingValue::Float { val, max, .. } = item.value else {
        panic!();
    };
    assert!(
        (val - max).abs() < 1e-9,
        "out-of-range fraction should clamp to max"
    );
}

#[test]
fn a_press_auto_enters_edit_mode_like_edit_left() {
    // EditLeft / EditRight call auto_enter_edit_if_needed so the user can
    // drag without first pressing Enter. The slider must mirror that
    // contract.
    let mut page = crate::views::SettingsPage::new();
    let data = make_settings_view_data();
    page.active_category = SettingsTab::Visualizer;
    page.refresh_entries(&data);
    let idx = focus_first_matching(&mut page, |item| {
        matches!(item.value, SettingValue::Int { .. })
    });

    assert!(page.editing_index.is_none());
    let _ = page.update(pressed(0.25), &data);
    assert_eq!(page.editing_index, Some(idx));
}

/// A drag that jumps from the track onto the step button beside it ends at
/// the maximum: the button lies in a layer of its own, and iced takes the
/// pointer from what is under the layer it is over.
#[tokio::test]
async fn a_slider_dragged_onto_the_step_button_goes_to_its_end() {
    use iced::{
        Event, Point, Rectangle, Size,
        advanced::{Layout, Widget as _},
        mouse::{self, Button, Cursor},
    };

    use crate::views::settings::rendering::{DetailRowState, render_detail_row};

    let renderer = software_renderer().await;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = test_app();
    app.current_view = crate::View::Settings;
    app.settings_page.config_dirty = true;
    app.refresh_settings_entries_if_dirty();
    let item = app
        .settings_page
        .cached_entries
        .iter()
        .find_map(|entry| match entry {
            SettingsEntry::Item(item) if item.value.is_incrementable() => Some(item),
            _ => None,
        })
        .expect("a number row");
    let state = DetailRowState {
        is_focused: true,
        is_editing: false,
        is_capturing: false,
        hex_input: "",
        number_box: None,
        held_slider: None,
        toggle_cursor: None,
        conflict_text: None,
        match_spans: None,
    };
    let size = Size::new(1000.0, 90.0);
    let mut row = render_detail_row(item, 0, state);
    let mut tree = mount(&renderer, &mut row, size);
    let track = sliders(&tree)[0];
    let mut give = |event: mouse::Event, at: Point| {
        let laid_out = Layout::new(tree.size);
        answer(|shell| {
            row.update(
                &mut tree,
                &Event::Mouse(event),
                laid_out,
                Cursor::Available(at),
                &renderer,
                shell,
                &Rectangle::with_size(size),
            );
        })
        .sent
    };
    let _ = give(mouse::Event::ButtonPressed(Button::Left), track.center());
    let button = Point::new(track.x + track.width + 8.0 + 11.0, track.center_y());
    let sent = give(mouse::Event::CursorMoved { position: button }, button);
    assert!(
        matches!(
            sent[..],
            [SettingsMessage::SliderDrag(SliderDrag::Moved(1.0))]
        ),
        "{sent:?}"
    );
}

// ============================================================================
// Rows that apply on release
// ============================================================================

const SCALE: &str = "general.ui_scale";

/// Let a double click's time go by since the page applied a shown value.
fn a_double_clicks_time_goes_by(page: &mut crate::views::SettingsPage) {
    page.presses_held_until = page
        .presses_held_until
        .map(|_| std::time::Instant::now() - std::time::Duration::from_millis(1));
}

/// Make a double click's time last longer than the test takes.
fn a_double_clicks_time_lasts(page: &mut crate::views::SettingsPage) {
    page.presses_held_until = page
        .presses_held_until
        .map(|until| until + std::time::Duration::from_secs(60));
}

/// What the `SCALE` row stands at after each message of `gestures`, and what
/// they ask to be written. More than a double click's time lies between two
/// gestures, none within one.
fn scale_writes(gestures: &[&[SettingsMessage]]) -> (Vec<String>, Vec<f64>) {
    let mut page = crate::views::SettingsPage::new();
    let mut data = make_settings_view_data();
    data.interface.ui_scale = 1.0;
    page.active_category = SettingsTab::Interface;
    page.refresh_entries(&data);
    focus_first_matching(&mut page, |item| item.key == SCALE);
    let (mut shown, mut written) = (Vec::new(), Vec::new());
    for gesture in gestures {
        for message in *gesture {
            match page.update(message.clone(), &data) {
                SettingsAction::None => {}
                SettingsAction::WriteGeneralSetting {
                    key,
                    value: SettingValue::Float { val, .. },
                } => {
                    assert_eq!(key, SCALE);
                    written.push((val * 100.0).round() / 100.0);
                }
                other => panic!("{other:?}"),
            }
            shown.push(scale_shown(&page));
        }
        a_double_clicks_time_goes_by(&mut page);
    }
    (shown, written)
}

/// The percentage the `SCALE` row draws.
fn scale_shown(page: &crate::views::SettingsPage) -> String {
    let in_force = page
        .cached_entries
        .iter()
        .find_map(|entry| match entry {
            SettingsEntry::Item(item) if item.key == SCALE => Some(&item.value),
            _ => None,
        })
        .expect("the Interface Scale row");
    page.held_slider()
        .and_then(|held| held.shown())
        .unwrap_or(in_force)
        .display()
}

/// Every move applied rescaled the window under the pointer, and the next move
/// read as another value: a drag ran off to 50% or 200%.
#[test]
fn a_dragged_scale_is_shown_live_and_written_once() {
    let (shown, written) =
        scale_writes(&[&[pressed(0.34), moved(0.4), moved(0.47), moved(0.5), RELEASED]]);
    assert_eq!(shown, ["100%", "110%", "120%", "125%", "125%"]);
    assert_eq!(written, [1.25]);
}

#[test]
fn a_click_on_the_scales_track_is_a_drag_with_no_moves() {
    let (shown, written) = scale_writes(&[&[pressed(0.5), RELEASED]]);
    assert_eq!((shown[0].as_str(), written), ("125%", vec![1.25]));
}

#[test]
fn a_scale_let_go_where_it_was_writes_nothing() {
    let there = 1.0 / 3.0;
    let (shown, written) = scale_writes(&[&[pressed(there), moved(0.8), moved(there), RELEASED]]);
    assert_eq!(shown, ["100%", "170%", "100%", "100%"]);
    assert!(written.is_empty(), "{written:?}");
}

#[test]
fn both_ends_of_the_scale_are_in_reach() {
    let (shown, written) = scale_writes(&[
        &[pressed(0.4), moved(0.0), RELEASED],
        &[pressed(0.4), moved(1.0), RELEASED],
    ]);
    assert_eq!((shown[1].as_str(), shown[4].as_str()), ("50%", "200%"));
    assert_eq!(written, [0.5, 2.0]);
}

/// A second drag starts from nothing of the first.
#[test]
fn two_clicks_on_the_scale_are_two_writes() {
    let (_, written) = scale_writes(&[
        &[pressed(0.5), RELEASED],
        &[pressed(1.0), RELEASED],
        // A release or a move of no drag is nothing.
        &[RELEASED, moved(0.2), RELEASED],
    ]);
    assert_eq!(written, [1.25, 2.0]);
}

/// The first click of a double click rescales the window, so the second reads
/// a slider that has moved: 120% clicked twice was applied and then 150%.
#[test]
fn the_second_press_of_a_double_click_changes_nothing() {
    let (shown, written) = scale_writes(&[
        &[
            pressed(0.47),
            RELEASED,
            pressed(0.67),
            moved(0.9),
            RELEASED,
            // A third press as fast.
            pressed(0.8),
            RELEASED,
        ],
        // The time runs from what was applied: the clicks passed over do not
        // start it anew.
        &[pressed(0.5), RELEASED],
    ]);
    assert_eq!(shown[..7], ["120%"; 7]);
    assert_eq!(written, [1.2, 1.25]);
    // An arrow key is no click.
    let (_, written) = scale_writes(&[&[pressed(0.47), RELEASED, SettingsMessage::EditRight]]);
    assert_eq!(written, [1.2, 1.25]);
}

/// As long as iced itself takes two clicks for one double click.
#[test]
fn a_press_is_held_back_for_a_double_clicks_time() {
    const TIME: std::time::Duration = std::time::Duration::from_millis(300);
    let mut page = crate::views::SettingsPage::new();
    let data = make_settings_view_data();
    page.active_category = SettingsTab::Interface;
    page.refresh_entries(&data);
    focus_first_matching(&mut page, |item| item.key == SCALE);
    let _ = page.update(pressed(1.0), &data);
    assert_eq!(page.presses_held_until, None, "not while it is dragged");
    let before = std::time::Instant::now();
    let _ = page.update(RELEASED, &data);
    let after = std::time::Instant::now();
    let until = page.presses_held_until.expect("a value was applied");
    assert!(until >= before + TIME && until <= after + TIME);
}

/// Only a click that applied something can have moved the slider.
#[test]
fn a_release_that_applied_nothing_blocks_no_press() {
    let there = 1.0 / 3.0;
    let (_, written) = scale_writes(&[&[pressed(there), RELEASED, pressed(0.5), RELEASED]]);
    assert_eq!(written, [1.25]);
}

/// The rest keep following the pointer: only what moves its own slider waits.
#[test]
fn a_live_row_is_written_with_every_move() {
    let mut page = crate::views::SettingsPage::new();
    let data = make_settings_view_data();
    page.active_category = SettingsTab::Playback;
    page.refresh_entries(&data);
    focus_first_matching(&mut page, |item| item.key == "general.sfx_volume");
    for message in [pressed(0.2), moved(0.3), moved(0.4)] {
        let action = page.update(message, &data);
        assert!(
            matches!(action, SettingsAction::WriteGeneralSetting { .. }),
            "{action:?}"
        );
    }
    let action = page.update(RELEASED, &data);
    assert!(matches!(action, SettingsAction::None), "{action:?}");
    // Nothing moved, so the next press counts at once.
    assert_eq!(page.presses_held_until, None);
    let action = page.update(pressed(0.6), &data);
    assert!(
        matches!(action, SettingsAction::WriteGeneralSetting { .. }),
        "{action:?}"
    );
}

/// A Settings page open on the row `key` of `tab`, the keyboard on it.
fn open_on(app: &mut crate::Nokkvi, tab: SettingsTab, key: &str) {
    app.screen = crate::Screen::Home;
    app.current_view = crate::View::Settings;
    let data = app.build_settings_view_data();
    assert!(app.settings_page.show_row(tab, key, &data), "no row {key}");
}

/// The scale in force, in the window and in what is saved.
fn scale_in_force(app: &crate::Nokkvi) -> (u32, u32) {
    let shell = app.app_service.as_ref().expect("a backend");
    let saved = shell
        .settings()
        .settings_manager()
        .blocking_lock()
        .get_player_settings()
        .ui_scale;
    let percent = nokkvi_data::types::player_settings::ui_scale_percent;
    (percent(app.ui_scale()), percent(saved))
}

fn settings(message: SettingsMessage) -> crate::Message {
    crate::Message::Settings(message)
}

/// Through the app and its backend: the window keeps its size and nothing is
/// saved while the button is down.
#[test]
fn the_window_keeps_its_scale_until_the_slider_is_let_go() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let (mut app, runtime, path) = super::pane_settings::app_with_backend();
    let _entered = runtime.enter();
    let _ = app.zoom_to(1.0);
    app.window.width = 1000.0;
    app.window.height = 800.0;
    open_on(&mut app, SettingsTab::Interface, SCALE);

    for (message, percent) in [
        (pressed(0.4), "110%"),
        (moved(0.7), "155%"),
        (moved(0.5), "125%"),
    ] {
        let _ = app.update(settings(message));
        assert_eq!(scale_shown(&app.settings_page), percent);
        assert_eq!(scale_in_force(&app), (100, 100), "at {percent}");
        assert!((app.window.width - 1000.0).abs() < 1e-3, "at {percent}");
    }
    let _ = app.update(settings(RELEASED));
    assert_eq!(scale_in_force(&app), (125, 125));
    assert!((app.window.width - 800.0).abs() < 1e-3);
    assert_eq!(scale_shown(&app.settings_page), "125%");
    assert!(app.settings_page.held_slider().is_none());

    let _ = app.zoom_to(1.0);
    drop(app);
    let _ = std::fs::remove_file(path);
}

/// Whatever ends a drag but its release leaves the scale in force: the row
/// shows it again, and neither the pointer going on nor the button coming up
/// later applies the value the drag had.
#[test]
fn a_drag_ended_any_other_way_applies_nothing() {
    use crate::{
        Message, View,
        app_message::{
            HotkeyMessage, NavigationMessage, OpenMenu, PlaybackMessage, TheaterMessage,
        },
        services::tray::TrayEvent,
        views::settings::NumberKey,
        widgets::about_modal::AboutModalMessage,
    };

    type Way = (&'static str, u32, fn(&crate::Nokkvi) -> Vec<Message>);
    let ways: [Way; 22] = [
        ("Escape", 100, |_| vec![settings(SettingsMessage::Escape)]),
        ("another view", 100, |_| {
            vec![Message::Navigation(NavigationMessage::SwitchView(
                View::Queue,
            ))]
        }),
        ("the Esc pill", 100, |_| {
            vec![settings(SettingsMessage::Leave)]
        }),
        ("Settings toggled away", 100, |_| {
            vec![Message::ToggleSettings]
        }),
        ("the next row", 100, |_| {
            vec![settings(SettingsMessage::SlotListDown)]
        }),
        ("a row clicked", 100, |_| {
            vec![settings(SettingsMessage::SlotListClickItem(2))]
        }),
        ("a search", 100, |_| {
            vec![settings(SettingsMessage::SearchChanged("scale".into()))]
        }),
        ("another category", 100, |_| {
            vec![settings(SettingsMessage::SidebarDown)]
        }),
        ("there and back", 100, |_| {
            vec![
                settings(SettingsMessage::SlotListDown),
                settings(SettingsMessage::SlotListUp),
            ]
        }),
        ("a section's pill", 100, |_| {
            vec![settings(SettingsMessage::JumpToSection(0))]
        }),
        ("config.toml edited", 150, |app| {
            let mut edited = app.settings.clone();
            edited.ui_scale = 1.5;
            vec![Message::Playback(PlaybackMessage::PlayerSettingsLoaded(
                Box::new(edited),
            ))]
        }),
        ("the zoom keys", 110, |_| {
            vec![Message::Hotkey(HotkeyMessage::Zoom(
                nokkvi_data::types::player_settings::ZoomStep::In,
            ))]
        }),
        ("Reset Zoom at 100%", 100, |_| {
            vec![Message::Hotkey(HotkeyMessage::Zoom(
                nokkvi_data::types::player_settings::ZoomStep::Reset,
            ))]
        }),
        ("Delete", 100, |_| {
            vec![settings(SettingsMessage::ResetToDefault)]
        }),
        ("Delete with the number box open", 100, |_| {
            vec![
                settings(SettingsMessage::EditActivate),
                settings(SettingsMessage::ResetToDefault),
            ]
        }),
        ("an arrow key", 105, |_| {
            vec![settings(SettingsMessage::EditRight)]
        }),
        ("a number typed", 100, |_| {
            vec![
                settings(SettingsMessage::EditActivate),
                settings(SettingsMessage::NumberBoxKey(NumberKey::Char('9'))),
            ]
        }),
        ("the tray", 100, |_| {
            vec![Message::Tray(TrayEvent::Activate)]
        }),
        ("a menu", 100, |_| {
            vec![Message::SetOpenMenu(Some(OpenMenu::Hamburger))]
        }),
        ("a dialog", 100, |_| {
            vec![Message::AboutModal(AboutModalMessage::Open)]
        }),
        ("Theater Mode", 100, |_| {
            vec![Message::Theater(TheaterMessage::Toggle)]
        }),
        ("the finger or the window's focus lost", 100, |_| {
            vec![settings(SettingsMessage::SliderDrag(SliderDrag::Lost))]
        }),
    ];

    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for (way, after, messages) in ways {
        let (mut app, runtime, path) = super::pane_settings::app_with_backend();
        let _entered = runtime.enter();
        let _ = app.zoom_to(1.0);
        app.main_window_id = Some(iced::window::Id::unique());
        open_on(&mut app, SettingsTab::Interface, SCALE);
        let _ = app.update(settings(pressed(0.4)));
        let _ = app.update(settings(moved(0.8)));
        assert_eq!(scale_shown(&app.settings_page), "170%", "{way}");

        for message in messages(&app) {
            let _ = app.update(message);
        }
        assert!(app.settings_page.held_slider().is_none(), "{way}");
        assert_eq!(scale_in_force(&app).0, after, "{way}");
        for message in [moved(0.9), RELEASED] {
            let _ = app.update(settings(message));
        }
        assert_eq!(scale_in_force(&app).0, after, "{way}, then let go");

        let _ = app.zoom_to(1.0);
        drop(app);
        let _ = std::fs::remove_file(path);
    }
}

/// A reload that leaves the scale as it was is no reason to drop it: a song
/// change or an edit elsewhere in config.toml rebuilds the rows too.
#[test]
fn a_rebuild_of_the_rows_goes_on_with_the_drag() {
    let mut app = home_app();
    open_on(&mut app, SettingsTab::Interface, SCALE);
    let _ = app.update(settings(pressed(0.4)));
    app.settings_page.config_dirty = true;
    app.refresh_settings_entries_if_dirty();
    let _ = app.update(settings(moved(0.8)));
    assert_eq!(scale_shown(&app.settings_page), "170%");
}

/// The tab highlight and an open menu are over with the press on a slider, as
/// with one on a number's box: they go only one message later.
#[test]
fn a_press_on_a_slider_takes_the_keys_back_from_the_tabs() {
    use crate::app_message::HotkeyMessage;

    // Other tests take the navigation bar away for their time.
    let _bars = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = home_app();
    open_on(&mut app, SettingsTab::Interface, SCALE);
    let _ = app.update(crate::Message::Hotkey(HotkeyMessage::FocusNavigation));
    assert!(app.nav_focus.is_some());
    let _ = app.update(settings(pressed(0.4)));
    let _ = app.update(settings(moved(0.8)));
    assert_eq!(scale_shown(&app.settings_page), "170%");
}

/// The slider's value takes the place of a number typed and not saved: saved
/// first, a typed scale moved the slider away at the press.
#[test]
fn a_scale_typed_and_then_dragged_is_the_dragged_one() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let (mut app, runtime, path) = super::pane_settings::app_with_backend();
    let _entered = runtime.enter();
    let _ = app.zoom_to(1.0);
    open_on(&mut app, SettingsTab::Interface, SCALE);
    let _ = app.update(settings(SettingsMessage::EditActivate));
    for digit in "180".chars() {
        let key = crate::views::settings::NumberKey::Char(digit);
        let _ = app.update(settings(SettingsMessage::NumberBoxKey(key)));
    }
    let _ = app.update(settings(pressed(0.4)));
    assert_eq!(scale_in_force(&app), (100, 100), "not at the press");
    let open = app
        .settings_page
        .open_number_box()
        .expect("the box stays open");
    assert_eq!(open.typed, None, "on the slider's value");
    assert_eq!(scale_shown(&app.settings_page), "110%");
    let _ = app.update(settings(RELEASED));
    assert_eq!(scale_in_force(&app), (110, 110));
    assert!(app.settings_page.open_number_box().is_some());

    let _ = app.zoom_to(1.0);
    drop(app);
    let _ = std::fs::remove_file(path);
}

/// The whole window, a drag begun on the scale's track and let go anywhere:
/// beside the track, over either step button, over the bars, off the window.
#[test]
fn the_button_may_come_up_anywhere() {
    use iced::{Event, Point, mouse};

    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let (app, runtime, path) = super::pane_settings::app_with_backend();
    let renderer = runtime.block_on(software_renderer());
    let _entered = runtime.enter();
    let mut ui = scale_in_a_window(app, renderer, 712.0, 1.0);
    let track = sliders(ui.tree())[0];
    let (y, right) = (track.center_y(), track.x + track.width);
    let places = [
        ("on the track", Point::new(track.x + 100.0, y)),
        ("above the track", Point::new(track.x + 100.0, y - 60.0)),
        ("over the step up", Point::new(right + 19.0, y)),
        ("over the number", Point::new(track.x - 40.0, y)),
        ("over the step down", Point::new(track.x - 113.0, y)),
        ("over the sidebar", Point::new(60.0, 300.0)),
        ("over the top bar", Point::new(700.0, 12.0)),
        ("over the player", Point::new(800.0, 690.0)),
        ("off the window, left", Point::new(-90.0, y)),
        ("off the window, right and down", Point::new(1700.0, 900.0)),
    ];
    for (place, at) in places {
        let start = Point::new(track.x + 7.0 + 0.4 * 118.0, y);
        let _ = left_button(&mut ui, true, start);
        for position in [Point::new(start.x + 3.0, y), at] {
            ui.send(
                Event::Mouse(mouse::Event::CursorMoved { position }),
                position,
            );
        }
        let shown = scale_shown(&ui.app.settings_page);
        let across = ((at.x - track.x - 7.0) / 118.0).clamp(0.0, 1.0);
        let under = (50.0 + (across * 30.0).round() * 5.0) as u32;
        assert_eq!(shown, format!("{under}%"), "{place}");
        assert_eq!(scale_in_force(&ui.app), (100, 100), "{place}");

        let _ = left_button(&mut ui, false, at);
        assert_eq!(scale_in_force(&ui.app), (under, under), "{place}");
        assert!(ui.app.settings_page.held_slider().is_none(), "{place}");
        let _ = ui.app.zoom_to(1.0);
        a_double_clicks_time_goes_by(&mut ui.app.settings_page);
        ui.redraw(5.0);
    }
    drop(ui);
    let _ = std::fs::remove_file(path);
}

/// A left press or release at `at`, through the window's widgets and then
/// through the app, as the runtime brings both. What the widgets said.
fn left_button(ui: &mut Ui, down: bool, at: iced::Point) -> Vec<String> {
    use iced::mouse::{Button, Event};

    use crate::app_message::CrossPaneDragMessage;

    let (event, message) = if down {
        (
            Event::ButtonPressed(Button::Left),
            CrossPaneDragMessage::Pressed,
        )
    } else {
        (
            Event::ButtonReleased(Button::Left),
            CrossPaneDragMessage::Released,
        )
    };
    let said = ui.send(iced::Event::Mouse(event), at);
    let _ = ui.app.update(crate::Message::CrossPaneDrag(message));
    said
}

/// The Interface Scale found by search at `factor`, in a window 1588 px wide
/// and `height` px high on the screen. In the look nokkvi starts with, whatever
/// an earlier test of this process left: the tests count on which row is where.
fn scale_in_a_window(
    mut app: crate::Nokkvi,
    renderer: iced::Renderer,
    height: f32,
    factor: f32,
) -> Ui {
    crate::theme::apply_settings_look(&nokkvi_data::services::settings::startup_live_settings(
        None,
    ));
    let _ = app.zoom_to(factor);
    (app.window.width, app.window.height) = (1588.0 / factor, height / factor);
    open_on(&mut app, SettingsTab::Interface, SCALE);
    let _ = app.update(settings(SettingsMessage::SearchChanged(
        "interface scale".into(),
    )));
    focus_first_matching(&mut app.settings_page, |item| item.key == SCALE);
    let mut ui = Ui::under_held_lock(app, renderer);
    ui.redraw(5.0);
    ui
}

/// The second click of a double click comes down where the first one was on the
/// screen, and the rescale has put another spot of the row there: the slider's
/// 150%, or a step button.
#[test]
fn a_double_click_in_the_window_is_one_value() {
    use iced::Point;

    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for (start, clicked, second_on) in [
        (1.0_f32, 1.2_f32, "the slider"),
        (0.5, 1.3, "the step up"),
        (2.0, 1.0, "the step down"),
    ] {
        let (app, runtime, path) = super::pane_settings::app_with_backend();
        let renderer = runtime.block_on(software_renderer());
        let _entered = runtime.enter();
        // High enough to have the row in the list at 200%.
        let mut ui = scale_in_a_window(app, renderer, 1424.0, start);
        let percent = (clicked * 100.0).round() as u32;
        let case = format!("{start} to {clicked}");

        let track = sliders(ui.tree())[0];
        let across = track.x + 7.0 + (clicked - 0.5) / 1.5 * 118.0;
        let at = Point::new(across, track.center_y());
        let _ = left_button(&mut ui, true, at);
        let _ = left_button(&mut ui, false, at);
        assert_eq!(scale_in_force(&ui.app), (percent, percent), "{case}");
        a_double_clicks_time_lasts(&mut ui.app.settings_page);
        ui.redraw(5.0);

        let track = sliders(ui.tree())[0];
        let at = Point::new(across * start / clicked, track.center_y());
        let lands_on = match at.x - track.x {
            -124.0..=-102.0 => "the step down",
            0.0..=132.0 => "the slider",
            140.0..=162.0 => "the step up",
            _ => "nothing",
        };
        assert_eq!(lands_on, second_on, "{case}: {at:?} on {track:?}");
        let mut said = left_button(&mut ui, true, at);
        for _ in 0..3 {
            ui.redraw(5.0);
        }
        // Held past a double click's time: the press was the second one.
        a_double_clicks_time_goes_by(&mut ui.app.settings_page);
        let on = iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: at });
        said.extend(ui.send(on, at));
        assert!(ui.app.settings_page.held_slider().is_none(), "{case}");
        said.extend(left_button(&mut ui, false, at));
        assert_eq!(scale_in_force(&ui.app), (percent, percent), "{case}");
        assert!(!said.iter().any(|m| m.contains("Lost")), "{case}: {said:?}");

        // The next click is one of its own.
        ui.redraw(5.0);
        let up = Point::new(track.x + track.width + 19.0, track.center_y());
        let _ = left_button(&mut ui, true, up);
        let _ = left_button(&mut ui, false, up);
        assert_eq!(scale_in_force(&ui.app).0, percent + 5, "{case}");

        let _ = ui.app.zoom_to(1.0);
        drop(ui);
        let _ = std::fs::remove_file(path);
    }
}

/// The pointer comes to rest at `at`: what the widgets there say of a hover is
/// out of the way of what a click says.
fn rest_at(ui: &mut Ui, at: iced::Point) {
    let frame = iced::window::Event::RedrawRequested(std::time::Instant::now());
    for _ in 0..3 {
        ui.send(iced::Event::Window(frame.clone()), at);
    }
}

/// A click on the scale's slider at `clicked`, in a window that stands at
/// `start`, let go at `let_go` or where it went down. Where the pointer is
/// then: the same spot of the screen, in the rescaled window.
fn rescale_by_click(
    ui: &mut Ui,
    start: f32,
    clicked: f32,
    let_go: Option<iced::Point>,
) -> iced::Point {
    use iced::Point;

    let track = sliders(ui.tree())[0];
    let across = track.x + 7.0 + (clicked - 0.5) / 1.5 * 118.0;
    let mut at = Point::new(across, track.center_y());
    let _ = left_button(ui, true, at);
    if let Some(position) = let_go {
        let on = iced::mouse::Event::CursorMoved { position };
        ui.send(iced::Event::Mouse(on), position);
        at = position;
    }
    let _ = left_button(ui, false, at);
    let percent = (clicked * 100.0).round() as u32;
    assert_eq!(scale_in_force(&ui.app), (percent, percent));
    let at = Point::new(at.x * start / clicked, at.y * start / clicked);
    rest_at(ui, at);
    at
}

/// A rescale moves the whole window under the still pointer, and the second
/// click of a double click went to whatever came to lie there: it opened the
/// next row's dialog, changed another setting, left for another section.
#[test]
fn a_double_clicks_second_click_does_nothing_anywhere_in_the_window() {
    use iced::{
        Point,
        mouse::{Button, Event},
    };

    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let at = |x, y| Some(Point::new(x, y));
    let mut wrong = Vec::new();
    for (start, clicked, let_go, on, says) in [
        (1.0, 0.5, None, "another row", "SlotListClickItem(3)"),
        (1.0, 1.7, None, "the sidebar", "SidebarClickItem"),
        (0.5, 1.6, None, "the search's x", "SearchChanged(\"\")"),
        (1.0, 0.5, at(40.0, 8.0), "a tab", "SwitchView"),
        (1.0, 0.5, at(8.0, 8.0), "a menu", "Hamburger"),
        (1.0, 0.5, at(800.0, 1403.0), "the seek bar", "Seek("),
    ] {
        let (app, runtime, path) = super::pane_settings::app_with_backend();
        let renderer = runtime.block_on(software_renderer());
        let _entered = runtime.enter();
        let mut ui = scale_in_a_window(app, renderer, 1424.0, start);
        let at = rescale_by_click(&mut ui, start, clicked, let_go);
        ui.app.settings.nav_view_button = false;
        rest_at(&mut ui, at);
        let stands = |app: &crate::Nokkvi| {
            let page = &app.settings_page;
            let rows = (&page.search_query, page.active_category, page.editing_index);
            let list = (page.slot_list.viewport_offset, page.focus);
            let window = (app.current_view, &app.open_menu);
            format!("{rows:?} {list:?} {window:?} {:?}", scale_in_force(app))
        };
        let before = stands(&ui.app);

        a_double_clicks_time_lasts(&mut ui.app.settings_page);
        let mut said = left_button(&mut ui, true, at);
        // Held longer than a double click takes: the press was its second one.
        a_double_clicks_time_goes_by(&mut ui.app.settings_page);
        rest_at(&mut ui, at);
        said.extend(left_button(&mut ui, false, at));
        if !said.is_empty() || stands(&ui.app) != before {
            wrong.push(format!("{on} took the second click: {said:?}"));
        }

        // The next click is one of its own.
        let mut said = left_button(&mut ui, true, at);
        said.extend(left_button(&mut ui, false, at));
        if !said.iter().any(|m| m.contains(says)) {
            wrong.push(format!("{on} took no click after it: {said:?}"));
        }

        if on == "a menu" {
            // Never a right click, however soon it comes.
            let _ = ui.app.update(crate::Message::SetOpenMenu(None));
            a_double_clicks_time_lasts(&mut ui.app.settings_page);
            rest_at(&mut ui, at);
            let right = iced::Event::Mouse(Event::ButtonPressed(Button::Right));
            let said = format!("{:?}", ui.sent_by(&right, at));
            if !said.contains("NavMenuButton") {
                wrong.push(format!("{on} took no right click: {said}"));
            }
        }

        let _ = ui.app.zoom_to(1.0);
        drop(ui);
        let _ = std::fs::remove_file(path);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// An app that is behind gets the second press in one go with the release. The
/// window is not drawn at its new scale yet, so that press is on the slider as
/// the first one was, and the hand moving on read another value.
#[test]
fn a_second_press_that_comes_with_the_release_changes_nothing() {
    use iced::{Event, Point, mouse};

    use crate::app_message::CrossPaneDragMessage;

    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let (app, runtime, path) = super::pane_settings::app_with_backend();
    let renderer = runtime.block_on(software_renderer());
    let _entered = runtime.enter();
    let mut ui = scale_in_a_window(app, renderer, 1424.0, 1.0);
    let track = sliders(ui.tree())[0];
    let at = Point::new(track.x + 7.0 + 0.7 / 1.5 * 118.0, track.center_y());
    let _ = left_button(&mut ui, true, at);

    let button = mouse::Button::Left;
    let mut said = ui.sent_by(&Event::Mouse(mouse::Event::ButtonReleased(button)), at);
    said.extend(ui.sent_by(&Event::Mouse(mouse::Event::ButtonPressed(button)), at));
    let both = format!("{said:?}");
    assert!(
        both.contains("SliderDrag(Released") && both.contains("SliderDrag(Pressed"),
        "{both}"
    );
    for heard in [
        CrossPaneDragMessage::Released,
        CrossPaneDragMessage::Pressed,
    ] {
        said.push(crate::Message::CrossPaneDrag(heard));
    }
    for message in said {
        let _ = ui.app.update(message);
        a_double_clicks_time_lasts(&mut ui.app.settings_page);
    }
    assert_eq!(scale_in_force(&ui.app), (120, 120));

    let position = Point::new(at.x / 1.2, at.y / 1.2);
    ui.send(
        Event::Mouse(mouse::Event::CursorMoved { position }),
        position,
    );
    assert!(ui.app.settings_page.held_slider().is_none());
    let _ = left_button(&mut ui, false, position);
    assert_eq!(scale_in_force(&ui.app), (120, 120));

    let _ = ui.app.zoom_to(1.0);
    drop(ui);
    let _ = std::fs::remove_file(path);
}

/// The value is saved to disk before the next press has its turn. A save that
/// takes longer than a double click's time used all of it up, and the second
/// click set another value.
#[test]
fn a_slow_save_leaves_the_double_click_its_time() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let (mut app, runtime, path) = super::pane_settings::app_with_backend();
    let _entered = runtime.enter();
    app.current_view = crate::View::Settings;
    let data = app.build_settings_view_data();
    app.settings_page.active_category = SettingsTab::Interface;
    app.settings_page.refresh_entries(&data);
    focus_first_matching(&mut app.settings_page, |item| item.key == SCALE);
    let _ = app.handle_settings(pressed(0.5));
    assert!(app.settings_page.held_slider().is_some());

    let shell = app.app_service.as_ref().expect("a backend");
    let manager = shell.settings().settings_manager();
    let (locked, is_locked) = std::sync::mpsc::channel();
    let slow_disk = std::thread::spawn(move || {
        let _saving = manager.blocking_lock();
        locked.send(()).expect("the test waits for it");
        std::thread::sleep(std::time::Duration::from_millis(400));
    });
    is_locked.recv().expect("the save has to wait");
    let _ = app.handle_settings(RELEASED);
    let applied = scale_in_force(&app);
    let _ = app.handle_settings(pressed(0.9));
    assert!(app.settings_page.held_slider().is_none());
    let _ = app.handle_settings(RELEASED);
    assert_eq!(scale_in_force(&app), applied);
    assert_ne!(applied, (100, 100), "the first click set a value");

    slow_disk.join().expect("the save went through");
    let _ = app.zoom_to(1.0);
    let _ = std::fs::remove_file(path);
}

/// Only a value applied as the button came up has moved the window: a slider
/// that follows the pointer live has not, nor a scale let go where it was.
#[test]
fn nothing_is_held_back_without_a_value_applied() {
    use iced::Point;

    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for (search, key, fraction) in [
        ("ui sounds volume", "general.sfx_volume", 0.2),
        ("interface scale", SCALE, 1.0 / 3.0),
    ] {
        let (app, runtime, path) = super::pane_settings::app_with_backend();
        let renderer = runtime.block_on(software_renderer());
        let _entered = runtime.enter();
        let mut ui = scale_in_a_window(app, renderer, 1424.0, 1.0);
        let _ = ui
            .app
            .update(settings(SettingsMessage::SearchChanged(search.into())));
        focus_first_matching(&mut ui.app.settings_page, |item| item.key == key);
        ui.redraw(5.0);
        let track = sliders(ui.tree())[0];
        let at = Point::new(track.x + 7.0 + fraction * 118.0, track.center_y());
        for _ in 0..2 {
            let mut said = left_button(&mut ui, true, at);
            said.extend(left_button(&mut ui, false, at));
            assert!(
                said[0].contains("SliderDrag(Pressed") && said[1].contains("SliderDrag(Released"),
                "{key}: {said:?}"
            );
        }
        let section = Point::new(60.0, 118.0);
        rest_at(&mut ui, section);
        let mut said = left_button(&mut ui, true, section);
        said.extend(left_button(&mut ui, false, section));
        assert!(
            said.iter().any(|m| m.contains("SidebarClickItem")),
            "{key}: {said:?}"
        );
        let _ = ui.app.zoom_to(1.0);
        drop(ui);
        let _ = std::fs::remove_file(path);
    }
}

/// A text field in the page or in a dialog over it goes on taking what is typed
/// as the time begins and ends: the layer that holds the press back is always
/// there, so no other changes its place.
#[test]
fn a_text_field_keeps_the_keyboard_as_the_time_begins_and_ends() {
    use iced::{Event, Point, keyboard, mouse};

    use crate::widgets::text_input_dialog::TextInputDialogAction;

    fn type_x(ui: &mut Ui, at: Point) -> String {
        let x = keyboard::Key::Character("x".into());
        let event = Event::Keyboard(keyboard::Event::KeyPressed {
            key: x.clone(),
            modified_key: x,
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::KeyX),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::default(),
            text: Some("x".into()),
            repeat: false,
        });
        ui.send(event, at).join(" ")
    }

    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for (dialog, x, says) in [
        (false, 150.0, "SearchChanged"),
        (true, 794.0, "TextInputDialog"),
    ] {
        let (app, runtime, path) = super::pane_settings::app_with_backend();
        let renderer = runtime.block_on(software_renderer());
        let _entered = runtime.enter();
        let mut ui = scale_in_a_window(app, renderer, 1424.0, 1.0);
        if dialog {
            ui.app.text_input_dialog.open(
                "New Playlist",
                "",
                "Playlist name...",
                TextInputDialogAction::CreatePlaylistFromTrawl(Vec::new()),
            );
        }
        // Down the window until a press puts the keyboard in the field.
        let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let at = (0..1424)
            .step_by(8)
            .map(|y| Point::new(x, y as f32))
            .find(|&at| {
                let _ = ui.sent_by(&press, at);
                type_x(&mut ui, at).contains(says)
            })
            .unwrap_or_else(|| panic!("no text field that says {says}"));
        for (holds, typed) in [(true, "xx"), (false, "xxx"), (true, "xxxx")] {
            ui.app.settings_page.presses_held_until = holds.then(std::time::Instant::now);
            a_double_clicks_time_lasts(&mut ui.app.settings_page);
            rest_at(&mut ui, at);
            let said = type_x(&mut ui, at);
            assert!(said.contains(says) && said.contains(typed), "{said}");
        }
        let _ = ui.app.zoom_to(1.0);
        drop(ui);
        let _ = std::fs::remove_file(path);
    }
}

/// A window shrunk mid-drag until the row has no room for its slider: the
/// pointer is over no value there, and letting go applies the last one shown.
/// It applied 50%, which nobody had seen.
#[test]
fn a_slider_with_no_room_keeps_the_last_value() {
    use iced::{Event, Point, mouse};

    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let (app, runtime, path) = super::pane_settings::app_with_backend();
    let renderer = runtime.block_on(software_renderer());
    let _entered = runtime.enter();
    let mut ui = scale_in_a_window(app, renderer, 712.0, 1.5);
    let track = sliders(ui.tree())[0];
    let at = |fraction: f32| Point::new(track.x + 7.0 + fraction * 118.0, track.center_y());
    let move_to = |ui: &mut Ui, position: Point| {
        ui.send(
            Event::Mouse(mouse::Event::CursorMoved { position }),
            position,
        )
    };
    let _ = left_button(&mut ui, true, at(2.0 / 3.0));
    let _ = move_to(&mut ui, at(0.767));
    assert_eq!(scale_shown(&ui.app.settings_page), "165%");

    let _ = ui.app.handle_window_resized(564.0 / 1.5, 1406.0 / 1.5);
    ui.redraw(5.0);
    assert!(sliders(ui.tree()).is_empty(), "no room for the track");
    for x in [40.0, 200.0, 360.0] {
        let said = move_to(&mut ui, Point::new(x, 300.0));
        assert!(!said.iter().any(|m| m.contains("SliderDrag")), "{said:?}");
        assert_eq!(scale_shown(&ui.app.settings_page), "165%");
    }
    let _ = left_button(&mut ui, false, Point::new(40.0, 300.0));
    assert_eq!(scale_in_force(&ui.app), (165, 165));

    let _ = ui.app.zoom_to(1.0);
    drop(ui);
    let _ = std::fs::remove_file(path);
}

/// A page at 100% with the pointer holding the slider at 110%, and the row's
/// index.
fn page_with_the_scale_held() -> (crate::views::SettingsPage, usize) {
    let mut page = crate::views::SettingsPage::new();
    let mut data = make_settings_view_data();
    data.interface.ui_scale = 1.0;
    page.active_category = SettingsTab::Interface;
    page.refresh_entries(&data);
    let idx = focus_first_matching(&mut page, |item| item.key == SCALE);
    let _ = page.update(pressed(0.4), &data);
    (page, idx)
}

fn scale_row<'a>(
    item: &SettingItem,
    held: Option<&crate::views::settings::HeldSlider>,
) -> iced::Element<'a, SettingsMessage> {
    use crate::views::settings::rendering::{DetailRowState, render_detail_row};

    let state = DetailRowState {
        is_focused: true,
        is_editing: true,
        is_capturing: false,
        hex_input: "",
        number_box: None,
        held_slider: held,
        toggle_cursor: None,
        conflict_text: None,
        match_spans: None,
    };
    render_detail_row(item, 0, state)
}

/// The number beside the track is the one letting go would apply.
#[tokio::test]
async fn the_row_draws_the_value_under_the_pointer() {
    let renderer = software_renderer().await;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let (page, idx) = page_with_the_scale_held();
    let SettingsEntry::Item(item) = &page.cached_entries[idx] else {
        unreachable!("the focused row is an item");
    };
    let percents = |held| -> Vec<String> {
        crate::views::header_row::shown::texts(scale_row(item, held), 1000.0, 90.0, &renderer)
            .into_iter()
            .map(|(text, _)| text)
            .filter(|text| text.ends_with('%') && text.len() <= 4)
            .collect()
    };
    assert_eq!(percents(None), ["100%"]);
    assert_eq!(percents(page.held_slider()), ["110%"]);
}

/// What the slider says of a drag that comes to no release: the finger or the
/// window's focus lost, and a slider built anew under the pointer, which never
/// had the press (iced tells the rows apart by their place, and an edit of
/// config.toml put one more above it, or one less).
#[tokio::test]
async fn a_drag_with_no_release_to_come_is_lost() {
    use iced::{
        Element, Event, Point, Rectangle, Size,
        advanced::{Layout, Widget as _, widget::Tree},
        mouse::{self, Button, Cursor},
        touch, window,
    };

    const SIZE: Size = Size::new(1000.0, 90.0);
    let renderer = software_renderer().await;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let (page, idx) = page_with_the_scale_held();
    let SettingsEntry::Item(item) = &page.cached_entries[idx] else {
        unreachable!("the focused row is an item");
    };
    let held = page.held_slider();
    assert!(held.is_some());
    let row = scale_row;

    let say = |row: &mut Element<'_, SettingsMessage>, tree: &mut Tree, event: Event, at: Point| {
        let laid_out = Layout::new(tree.size);
        answer(|shell| {
            row.update(
                tree,
                &event,
                laid_out,
                Cursor::Available(at),
                &renderer,
                shell,
                &Rectangle::with_size(SIZE),
            );
        })
        .sent
    };
    let press = Event::Mouse(mouse::Event::ButtonPressed(Button::Left));
    let lost =
        |said: &[SettingsMessage]| matches!(said, [SettingsMessage::SliderDrag(SliderDrag::Lost)]);
    for end in [
        Event::Window(window::Event::Unfocused),
        finger(
            |id, position| touch::Event::FingerLost { id, position },
            (0.0, 0.0),
        ),
    ] {
        let mut at_rest = row(item, None);
        let mut tree = mount(&renderer, &mut at_rest, SIZE);
        let center = sliders(&tree)[0].center();
        let said = say(&mut at_rest, &mut tree, press.clone(), center);
        assert!(
            matches!(
                said[..],
                [SettingsMessage::SliderDrag(SliderDrag::Pressed(_))]
            ),
            "{said:?}"
        );
        let mut while_held = row(item, held);
        tree.diff(&mut while_held);
        let said = say(&mut while_held, &mut tree, end.clone(), center);
        assert!(lost(&said), "{end:?}: {said:?}");
        // The button still down moves nothing any more.
        let position = Point::new(center.x + 30.0, center.y);
        let on = Event::Mouse(mouse::Event::CursorMoved { position });
        let said = say(&mut row(item, None), &mut tree, on, position);
        assert!(said.is_empty(), "{end:?}: {said:?}");
    }

    let mut anew = row(item, held);
    let mut tree = mount(&renderer, &mut anew, SIZE);
    let frame = Event::Window(window::Event::RedrawRequested(std::time::Instant::now()));
    let said = say(&mut anew, &mut tree, frame, Point::ORIGIN);
    assert!(lost(&said), "{said:?}");
}

/// A slider applied live has to stay where it is, or its drag runs away: every
/// number in Settings at both its ends, on the page as the window draws it. A
/// new row that moves the sliders is named here until it has
/// `with_apply_on_release`.
#[test]
fn only_the_rows_that_move_the_sliders_wait_for_the_release() {
    use std::collections::BTreeSet;

    use crate::views::settings::search_coverage_tests::all_rows;

    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let (mut app, runtime, path) = super::pane_settings::app_with_backend();
    let renderer = runtime.block_on(software_renderer());
    let _entered = runtime.enter();
    let _ = app.zoom_to(1.0);
    (app.window.width, app.window.height) = (1588.0, 712.0);
    app.screen = crate::Screen::Home;
    app.current_view = crate::View::Settings;
    // The numbers that show only beside another setting.
    let chosen = |val: &str| SettingValue::Enum {
        val: val.into(),
        options: Vec::new(),
    };
    let on = SettingValue::Bool(true);
    let shown_by = [
        ("general.toolbar_style", chosen("Full")),
        ("general.autohide_toolbar", on.clone()),
        ("general.autohide_collapsed_appearance", chosen("Hairline")),
        ("general.fade_on_pause", on.clone()),
        ("general.fade_on_stop", on.clone()),
        ("general.fade_on_skip", chosen("Boundary Fade")),
        ("general.volume_normalization", chosen("ReplayGain (Track)")),
        ("general.rating_reminder_enabled", on),
        (
            "general.rating_reminder_trigger",
            chosen("Percentage Played"),
        ),
    ];
    for (key, value) in shown_by.clone() {
        let _ = app.handle_settings_general(key.into(), value);
    }
    // Back on the default, for the tests after this one: they share a config.
    let reset = |app: &mut crate::Nokkvi, tab: SettingsTab, key: &str| {
        open_on(app, tab, key);
        for message in [
            SettingsMessage::EditActivate,
            SettingsMessage::ResetToDefault,
            SettingsMessage::Escape,
        ] {
            let _ = app.update(settings(message));
        }
    };

    let mut ui = Ui::under_held_lock(app, renderer);
    let (mut checked, mut wrong) = (BTreeSet::new(), Vec::new());
    for tab in SettingsTab::ALL {
        ui.app.settings_page.active_category = *tab;
        ui.app.settings_page.config_dirty = true;
        ui.app.refresh_settings_entries_if_dirty();
        let numbers: Vec<(String, bool)> = ui
            .app
            .settings_page
            .cached_entries
            .iter()
            .filter_map(|entry| match entry {
                SettingsEntry::Item(item) if item.value.is_incrementable() => {
                    Some((item.key.to_string(), item.applies_on_release))
                }
                _ => None,
            })
            .collect();
        for (key, waits) in numbers {
            open_on(&mut ui.app, *tab, &key);
            // Where the sliders are at each end, in the window's own pixels.
            let mut at_end = |fraction: f32| {
                for message in [pressed(fraction), RELEASED] {
                    let _ = ui.app.update(settings(message));
                }
                a_double_clicks_time_goes_by(&mut ui.app.settings_page);
                ui.redraw(5.0);
                let scale = ui.app.ui_scale();
                let places: Vec<iced::Rectangle> = sliders(ui.tree())
                    .into_iter()
                    .map(|slider| slider * scale)
                    .collect();
                places
            };
            let (least, most) = (at_end(0.0), at_end(1.0));
            assert!(!least.is_empty(), "{key} is on a page of sliders");
            let stays = least.len() == most.len()
                && least.iter().zip(&most).all(|(a, b)| {
                    (a.x - b.x).abs() < 0.01
                        && (a.y - b.y).abs() < 0.01
                        && (a.width - b.width).abs() < 0.01
                });
            if stays == waits {
                wrong.push(format!("{key}: stays {stays}, waits {waits}"));
            }
            reset(&mut ui.app, *tab, &key);
            checked.insert(key);
        }
    }
    for (key, _) in shown_by.iter().rev() {
        let interface = key.contains("toolbar") || key.contains("collapsed");
        let tab = if interface {
            SettingsTab::Interface
        } else {
            SettingsTab::Playback
        };
        reset(&mut ui.app, tab, key);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    let all: BTreeSet<String> = all_rows()
        .into_iter()
        .filter(|item| item.value.is_incrementable())
        .map(|item| item.key.to_string())
        .collect();
    assert_eq!(all, checked, "every number there is");
    drop(ui);
    let _ = std::fs::remove_file(path);
}
