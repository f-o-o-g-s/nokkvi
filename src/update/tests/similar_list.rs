//! The Similar tab shown as a list.

use iced::keyboard::Modifiers;
use nokkvi_data::types::{
    library_lists::LibraryList, list_columns::SimilarListColumn, player_settings::ListRowHeight,
};

use super::list_texts::{Shown, at, texts_of};
use crate::{
    Nokkvi, View,
    app_message::Message,
    state::{SimilarSongsState, SimilarSource},
    test_helpers::*,
    update::{list_target::ListTarget, similar::SimilarTarget},
    views::{BrowsingPanel, BrowsingView, SimilarMessage},
    widgets::SlotListPageMessage,
};

/// The Similar tab beside the queue, with 40 songs found. The second and the
/// third are from one album.
fn app(row_height: ListRowHeight) -> Nokkvi {
    let mut app = home_app();
    app.current_view = View::Queue;
    app.window.width = 1600.0;
    app.window.height = 800.0;
    let mut panel = BrowsingPanel::new();
    panel.active_view = BrowsingView::Similar;
    app.browsing_panel = Some(panel);
    let mut songs = songs_indexed(40);
    for (at, song) in songs.iter_mut().enumerate() {
        let album = if at == 2 { 1 } else { at };
        song.album = format!("Album {album}");
        song.album_id = Some(format!("a{album}"));
        song.duration = 100 + at as u32;
        song.rating = Some(5);
    }
    app.similar_songs = Some(SimilarSongsState {
        songs: songs.into_iter().map(Into::into).collect(),
        source: SimilarSource::SimilarTo("Seed".into()),
        loading: false,
    });
    app.settings.list_row_height = row_height;
    app.settings.library_lists.set(LibraryList::Similar, true);
    app.resync_slot_counts();
    app
}

fn shown(app: &Nokkvi, renderer: &iced::Renderer) -> Shown {
    texts_of(
        app.similar_page.view(app.build_similar_view_data()),
        renderer,
    )
}

/// The tab is a list when Show as a List says so, in the order the server
/// found the songs: two of one album get no header.
#[test]
fn similar_is_a_plain_list_when_the_setting_says_so() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(ListRowHeight::TwoLines);
    let shape = SimilarTarget::shape(&app).expect("a list");
    assert!(!shape.albums);
    let mark = SlotListPageMessage::SetOffset(30, Modifiers::default());
    let _ = app.update(Message::Similar(SimilarMessage::SlotList(mark)));
    for list in [false, true, false] {
        app.show_as_list(LibraryList::Similar, list);
        app.resync_slot_counts();
        assert_eq!(app.similar_page.common.slot_list.list().is_some(), list);
        let cursor = app.similar_page.common.get_center_item_index(40);
        assert_eq!(cursor, Some(30), "{list}");
    }
}

/// A row says its name, artist, time and, once ticked, its album. The rating
/// stays out: this tab has no stars, as in the slots.
#[tokio::test]
async fn a_found_song_says_what_is_ticked() {
    let renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for height in [ListRowHeight::OneLine, ListRowHeight::TwoLines] {
        let mut app = app(height);
        let before = shown(&app, &renderer);
        for text in ["Song 0", "Artist", "1:40"] {
            assert!(at(&before, text).is_some(), "{text} {height:?}");
        }
        assert!(at(&before, "Album 0").is_none(), "{height:?}");
        let columns = &mut app.similar_page.list_columns;
        columns.set(SimilarListColumn::Album, true);
        columns.set(SimilarListColumn::Artist, false);
        columns.set(SimilarListColumn::Index, true);
        app.resync_slot_counts();
        let after = shown(&app, &renderer);
        assert!(at(&after, "Album 0").is_some(), "{height:?}");
        assert!(at(&after, "Artist").is_none(), "{height:?}");
        assert!(at(&after, "1").is_some(), "{height:?}");
    }
}
