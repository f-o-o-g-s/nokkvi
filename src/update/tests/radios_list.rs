//! The Radios view shown as a list.

use nokkvi_data::types::{
    library_lists::LibraryList, player_settings::ListRowHeight, radio_station::RadioStation,
};

use super::list_texts::{Shown, at, texts_of};
use crate::{
    Nokkvi, View,
    app_message::{HotkeyMessage, Message},
    state::ActivePlayback,
    test_helpers::*,
    views::RadiosMessage,
    widgets::{SlotListPageMessage, base_slot_list_layout::ArtworkBleed},
};

/// Radios as a list of 40 stations.
fn app(row_height: ListRowHeight) -> Nokkvi {
    let mut app = home_app();
    app.current_view = View::Radios;
    app.window.width = 1000.0;
    app.window.height = 800.0;
    let stations: Vec<_> = (0..40)
        .map(|n| RadioStation {
            id: format!("r{n}"),
            name: format!("Station {n}"),
            stream_url: format!("http://example.invalid/{n}"),
            home_page_url: (n == 3).then(|| "https://home.invalid".to_string()),
            cover_art: None,
        })
        .collect();
    app.library.radio_stations = stations.into();
    app.settings.list_row_height = row_height;
    app.settings.library_lists.set(LibraryList::Radios, true);
    app.resync_slot_counts();
    app
}

fn radios(app: &mut Nokkvi, message: SlotListPageMessage) {
    let _ = app.update(Message::Radios(RadiosMessage::SlotList(message)));
}

fn shown(app: &Nokkvi, renderer: &iced::Renderer) -> Shown {
    let data = app.build_radios_view_data(ArtworkBleed::NONE);
    texts_of(app.radios_page.view(data, None), renderer)
}

/// The view is a list when Show as a List says so, and the cursor keeps its
/// row both ways.
#[test]
fn radios_are_a_list_when_the_setting_says_so() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::TwoLines);
    assert!(app.radios_page.common.slot_list.list().is_some());
    radios(
        &mut app,
        SlotListPageMessage::SetOffset(30, Default::default()),
    );
    for list in [false, true, false] {
        app.show_as_list(LibraryList::Radios, list);
        app.resync_slot_counts();
        let page = &app.radios_page.common;
        assert_eq!(page.slot_list.list().is_some(), list);
        assert_eq!(page.get_center_item_index(40), Some(30), "{list}");
    }
}

/// A station's address stands after its name on one line, under it on two, the
/// one that plays like the rest.
#[tokio::test]
async fn a_station_says_its_name_and_its_address() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for height in [ListRowHeight::OneLine, ListRowHeight::TwoLines] {
        let mut app = app(height);
        seed_radio_playback(&mut app);
        let shown = shown(&app, &renderer);
        for (name, address) in [
            ("Station 1", "http://example.invalid/1"),
            ("Station 3", "https://home.invalid"),
        ] {
            let name = at(&shown, name).expect("its name");
            let address = at(&shown, address).expect("its address");
            if height == ListRowHeight::OneLine {
                assert!(address.x > name.x + name.width);
                assert!((address.center_y() - name.center_y()).abs() < 4.0);
            } else {
                assert!(address.y > name.y && address.x == name.x);
            }
        }
    }
}

/// The search picks among the stations here, and the list is as long as what it
/// finds.
#[tokio::test]
async fn a_search_narrows_the_list() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::OneLine);
    radios(
        &mut app,
        SlotListPageMessage::SearchQueryChanged("Station 3".into()),
    );
    let list = app.radios_page.common.slot_list.list().expect("a list");
    // 3, and 30 to 39.
    assert_eq!(list.viewport().layout().item_count(), 11);
    let shown = shown(&app, &renderer);
    assert!(at(&shown, "Station 39").is_some() && at(&shown, "Station 1").is_none());
}

/// Stations named so that their order is their number's.
fn stations(rows: impl Iterator<Item = usize>) -> Vec<RadioStation> {
    rows.map(|n| RadioStation {
        id: format!("r{n}"),
        name: format!("Station {n:03}"),
        stream_url: format!("http://example.invalid/{n}"),
        home_page_url: None,
        cover_art: None,
    })
    .collect()
}

fn load(app: &mut Nokkvi, stations: Vec<RadioStation>) {
    let _ = app.update(Message::Radios(RadiosMessage::RadioStationsLoaded(Ok(
        stations,
    ))));
}

fn many(list: bool) -> Nokkvi {
    let mut app = app(ListRowHeight::OneLine);
    app.show_as_list(LibraryList::Radios, list);
    load(&mut app, stations(0..200));
    app
}

/// The station under the cursor, among those a search leaves.
fn under_cursor(app: &Nokkvi) -> Option<String> {
    let shown = app.filter_radio_stations();
    let row = app.radios_page.common.get_center_item_index(shown.len())?;
    shown.get(row).map(|station| station.id.clone())
}

fn on_show(app: &Nokkvi) -> std::ops::Range<usize> {
    let list = app.radios_page.common.slot_list.list().expect("a list");
    list.viewport().visible_items()
}

/// An edit loads the stations again. The list keeps its picture, and its cursor
/// the station it was on, or the row where that one is gone. The slots start
/// at the top, as they always did.
#[test]
fn an_edit_of_a_station_keeps_the_place_in_the_list() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for (gone, cursor) in [(10, "r120"), (120, "r121")] {
        let mut app = many(true);
        radios(
            &mut app,
            SlotListPageMessage::SetOffset(120, Default::default()),
        );
        radios(&mut app, SlotListPageMessage::ScrollListTo(0.5));
        let first = |app: &Nokkvi| app.library.radio_stations[on_show(app).start].id.clone();
        let before = first(&app);
        assert!(on_show(&app).start > 60);
        load(&mut app, stations((0..200).filter(|n| *n != gone)));
        assert_eq!(first(&app), before, "{gone} is gone");
        assert_eq!(under_cursor(&app).as_deref(), Some(cursor));
    }
    // The last one goes with the cursor on it, under a search.
    let mut app = many(true);
    let search = SlotListPageMessage::SearchQueryChanged("Station 19".into());
    radios(&mut app, search);
    radios(
        &mut app,
        SlotListPageMessage::SetOffset(9, Default::default()),
    );
    assert_eq!(under_cursor(&app).as_deref(), Some("r199"));
    load(&mut app, stations(0..199));
    assert_eq!(under_cursor(&app).as_deref(), Some("r198"));

    let mut slots = many(false);
    radios(&mut slots, SlotListPageMessage::ScrollSeek(120));
    load(&mut slots, stations(1..200));
    assert_eq!(slots.radios_page.common.slot_list.viewport_offset, 0);
}

/// Another order is another list: it starts at the top.
#[test]
fn a_sort_starts_the_list_at_the_top() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = many(true);
    radios(
        &mut app,
        SlotListPageMessage::SetOffset(120, Default::default()),
    );
    radios(&mut app, SlotListPageMessage::ScrollListTo(0.5));
    radios(&mut app, SlotListPageMessage::ToggleSortOrder);
    assert_eq!(on_show(&app).start, 0);
    assert_eq!(under_cursor(&app).as_deref(), Some("r199"));
}

fn center_on(app: &mut Nokkvi, station: &str) {
    seed_radio_playback(app);
    if let ActivePlayback::Radio(radio) = &mut app.active_playback {
        radio.station.id = station.into();
    }
    let _ = app.update(Message::Hotkey(HotkeyMessage::CenterOnPlaying));
}

/// Shift+C brings the station that plays to the middle, on show already or not.
#[test]
fn center_on_playing_centres_a_station_on_show() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for on_show_already in [true, false] {
        let mut app = many(true);
        // One of the last rows on show, however many the look leaves room for.
        let row = if on_show_already {
            on_show(&app).end - 2
        } else {
            100
        };
        assert_eq!(on_show(&app).contains(&row), on_show_already);
        center_on(&mut app, &format!("r{row}"));
        let shown = on_show(&app);
        let (above, below) = (row - shown.start, shown.end - 1 - row);
        assert!(above.abs_diff(below) <= 2, "{row} in {shown:?}");
    }
}

/// Under a search Shift+C looks among the stations it leaves, as in the Queue:
/// the row is the one they show, and a station that is not there moves nothing.
#[test]
fn center_on_playing_counts_the_rows_of_a_search() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for list in [true, false] {
        let mut app = many(list);
        let search = SlotListPageMessage::SearchQueryChanged("Station 10".into());
        radios(&mut app, search);
        assert_eq!(app.filter_radio_stations().len(), 10);
        center_on(&mut app, "r104");
        assert_eq!(under_cursor(&app).as_deref(), Some("r104"), "list: {list}");
        center_on(&mut app, "r50");
        assert_eq!(under_cursor(&app).as_deref(), Some("r104"), "list: {list}");
    }
}
