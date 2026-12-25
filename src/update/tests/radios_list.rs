//! The Radios view shown as a list.

use nokkvi_data::types::{
    library_lists::LibraryList, player_settings::ListRowHeight, radio_station::RadioStation,
};

use super::list_texts::{Shown, at, texts_of};
use crate::{
    Nokkvi, View,
    app_message::Message,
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
