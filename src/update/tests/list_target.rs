//! The shared list (`update/list_target.rs`) on every view that can show one,
//! the ones that ship as slots included (`SlotListView::list_for_test`): its
//! rows are the view's rows after any message, open parents and headings among
//! them.

use iced::keyboard::Modifiers;
use nokkvi_data::types::{discography::ReleaseType, player_settings::ListRowHeight};

use super::discography::typed;
use crate::{
    Nokkvi, View,
    app_message::{ArtistsLoaderMessage, EditorMessage, Message},
    state::{PlaylistEditorState, SimilarSongsState, SimilarSource},
    test_helpers::*,
    update::{
        AlbumsTarget, ArtistsTarget, GenresTarget, PlaylistsTarget, SongsTarget,
        editor::EditorTarget,
        list_target::{ListTarget, RowKeys},
        queue::QueueTarget,
        radios::RadiosTarget,
        similar::SimilarTarget,
    },
    views::{
        AlbumsMessage, ArtistsMessage, BrowsingPanel, BrowsingView, DiscographyRow, GenresMessage,
        PlaylistsMessage, QueueMessage, RadiosMessage, SimilarMessage, SongsMessage,
    },
    widgets::{
        SlotListPageMessage,
        list_layout::{ListLayout, ListShape, ListViewport},
        list_view::list_metrics,
    },
};

fn as_list(row_height: ListRowHeight) -> ListShape {
    ListShape {
        metrics: list_metrics(1.0, row_height, Default::default()),
        albums: false,
    }
}

fn viewport<T: ListTarget>(app: &Nokkvi) -> &ListViewport {
    let common = T::common(app).expect("a page");
    common.slot_list.list().expect("a list").viewport()
}

/// A window on `view`, with 200 rows in every view and all of them lists.
fn app_of_lists(view: View) -> Nokkvi {
    let mut app = home_app();
    app.current_view = view;
    app.window.width = 1000.0;
    app.window.height = 800.0;

    app.library.queue_songs = make_queue_songs_with_art(200).into();
    seed_songs(&mut app, songs_indexed(200));
    seed_albums(&mut app, albums_indexed(200));
    let artists = (0..200).map(|i| make_artist(&format!("r{i}"), &format!("Artist {i}")));
    seed_artists(&mut app, artists.collect());
    let genres = (0..200).map(|i| make_genre(&format!("g{i}"), &format!("Genre {i}")));
    seed_genres(&mut app, genres.collect());
    let playlists = (0..200).map(|i| make_playlist(&format!("p{i}"), &format!("List {i}")));
    app.library.playlists.set_from_vec(playlists.collect());
    app.library.radio_stations = (0..200)
        .map(|i| nokkvi_data::types::radio_station::RadioStation {
            id: format!("st{i}"),
            name: format!("Station {i}"),
            stream_url: "http://example.invalid/".into(),
            home_page_url: None,
            cover_art: None,
        })
        .collect();
    app.similar_songs = Some(SimilarSongsState {
        songs: songs_indexed(200).into_iter().map(Into::into).collect(),
        source: SimilarSource::SimilarTo("Seed".into()),
        loading: false,
    });
    if view == View::PlaylistEditor {
        let mut editor = PlaylistEditorState::new(edit_state());
        editor.songs = make_queue_songs_with_art(200).into();
        app.playlist_editor = Some(editor);
    }

    app.settings.queue_layout = nokkvi_data::types::player_settings::QueueLayout::List;
    let shape = Some(as_list(ListRowHeight::TwoLines));
    list::<AlbumsTarget>(&mut app, shape);
    list::<ArtistsTarget>(&mut app, shape);
    list::<SongsTarget>(&mut app, shape);
    list::<GenresTarget>(&mut app, shape);
    list::<PlaylistsTarget>(&mut app, shape);
    list::<RadiosTarget>(&mut app, shape);
    list::<SimilarTarget>(&mut app, shape);
    if view == View::PlaylistEditor {
        list::<EditorTarget>(&mut app, shape);
    }
    app.resync_slot_counts();
    app
}

fn edit_state() -> nokkvi_data::types::playlist_edit::PlaylistEditState {
    nokkvi_data::types::playlist_edit::PlaylistEditState::new(
        "p1".into(),
        "List".into(),
        String::new(),
        true,
        Vec::new(),
    )
}

fn list<T: ListTarget>(app: &mut Nokkvi, shape: Option<ListShape>) {
    let common = T::common_mut(app).expect("a page");
    common.slot_list.list_for_test = shape;
}

/// The wheel and the scrollbar scroll `T`'s list through its own message and
/// leave the cursor alone, and the rows they brought on screen are asked for
/// in the same update, or once a drag has rested.
fn scrolls<T: ListTarget>(app: &mut Nokkvi, send: impl Fn(SlotListPageMessage) -> Message) {
    let cursor = |app: &Nokkvi| T::common(app).and_then(|c| c.get_center_item_index(200));
    let asked = |app: &mut Nokkvi| {
        let common = T::common_mut(app).expect("a page");
        !common.slot_list.list_rows_changed()
    };
    let view = T::VIEW;
    let _ = app.update(send(SlotListPageMessage::ScrollListBy(0.0)));
    let was = cursor(app);
    assert_eq!(viewport::<T>(app).layout().item_count(), 200, "{view:?}");

    let _ = app.update(send(SlotListPageMessage::ScrollListBy(1000.0)));
    assert!(
        (viewport::<T>(app).scroll() - 1000.0).abs() < 1.0,
        "{view:?}"
    );
    assert_eq!(cursor(app), was, "{view:?}");
    assert!(asked(app), "the wheel's rows: {view:?}");

    let _ = app.update(send(SlotListPageMessage::ScrollListTo(1.0)));
    let end = viewport::<T>(app);
    assert_eq!(end.visible_items().end, 200, "{view:?}");
    assert_eq!(cursor(app), was, "{view:?}");
    let common = T::common_mut(app).expect("a page");
    let drag = common.slot_list.scroll_generation_id;
    assert!(
        !common.slot_list.list_rows_changed(),
        "asked mid-drag: {view:?}"
    );
    let rests = crate::app_message::SlotListMessage::ListRests(view, drag);
    let _ = app.handle_slot_list_message(rests);
    let common = T::common_mut(app).expect("a page");
    assert!(
        common.slot_list.list_rows_changed(),
        "the drag's rows: {view:?}"
    );
}

#[test]
fn every_view_can_be_a_list() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    scrolls::<QueueTarget>(&mut app_of_lists(View::Queue), |m| {
        Message::Queue(QueueMessage::SlotList(m))
    });
    scrolls::<AlbumsTarget>(&mut app_of_lists(View::Albums), |m| {
        Message::Albums(AlbumsMessage::SlotList(m))
    });
    scrolls::<ArtistsTarget>(&mut app_of_lists(View::Artists), |m| {
        Message::Artists(ArtistsMessage::SlotList(m))
    });
    scrolls::<SongsTarget>(&mut app_of_lists(View::Songs), |m| {
        Message::Songs(SongsMessage::SlotList(m))
    });
    scrolls::<GenresTarget>(&mut app_of_lists(View::Genres), |m| {
        Message::Genres(GenresMessage::SlotList(m))
    });
    scrolls::<PlaylistsTarget>(&mut app_of_lists(View::Playlists), |m| {
        Message::Playlists(PlaylistsMessage::SlotList(m))
    });
    scrolls::<RadiosTarget>(&mut app_of_lists(View::Radios), |m| {
        Message::Radios(RadiosMessage::SlotList(m))
    });
    scrolls::<EditorTarget>(&mut app_of_lists(View::PlaylistEditor), |m| {
        Message::Editor(EditorMessage::SlotList(m))
    });
    let mut app = app_of_lists(View::Queue);
    let mut panel = BrowsingPanel::new();
    panel.active_view = BrowsingView::Similar;
    app.browsing_panel = Some(panel);
    app.resync_slot_counts();
    scrolls::<SimilarTarget>(&mut app, |m| Message::Similar(SimilarMessage::SlotList(m)));
}

/// A list in the browsing panel is as tall as the panel's tab leaves it, not
/// as the view is on its own.
#[test]
fn a_list_in_the_browsing_panel_is_as_tall_as_its_pane() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_of_lists(View::Queue);
    let mut panel = BrowsingPanel::new();
    panel.active_view = BrowsingView::Songs;
    app.browsing_panel = Some(panel);
    app.resync_slot_counts();

    let chrome = app.library_page_chrome(crate::app_view::LibraryPage::Songs);
    let room = chrome.pane_height - chrome.effective();
    assert!((viewport::<SongsTarget>(&app).height() - room).abs() < 0.5);
}

/// Nothing shows as a list until its own setting says so: only the Queue has
/// one.
#[test]
fn every_library_view_ships_as_slots() {
    let mut app = app_of_lists(View::Songs);
    list::<AlbumsTarget>(&mut app, None);
    list::<ArtistsTarget>(&mut app, None);
    list::<SongsTarget>(&mut app, None);
    list::<GenresTarget>(&mut app, None);
    list::<PlaylistsTarget>(&mut app, None);
    list::<RadiosTarget>(&mut app, None);
    list::<SimilarTarget>(&mut app, None);
    app.settings.queue_layout = nokkvi_data::types::player_settings::QueueLayout::Slots;
    app.resync_slot_counts();
    for common in app.all_slot_list_commons_mut() {
        assert!(common.slot_list.list().is_none());
    }
}

/// The same song twice in a playlist, and an album both under its artist and
/// on its own, are rows of their own.
#[test]
fn a_row_there_twice_has_two_keys() {
    let mut keys = RowKeys::default();
    let first = keys.of("p1", "s1");
    let again = keys.of("p1", "s1");
    let elsewhere = keys.of("", "s1");
    assert!(first != again && first != elsewhere && again != elsewhere);

    let mut reload = RowKeys::default();
    assert_eq!(reload.of("p1", "s1"), first);
    assert_eq!(reload.of("p1", "s1"), again);
}

/// splitmix64: random enough, and the same on every run.
struct Dice(u64);

impl Dice {
    /// A number below `n` (0 for an empty range).
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % n.max(1) as u64) as usize
    }
}

const ARTISTS_PAGE: usize = 60;

fn artists(range: std::ops::Range<usize>) -> Vec<nokkvi_data::backend::artists::ArtistUIViewData> {
    range
        .map(|i| make_artist(&format!("r{i}"), &format!("Artist {i}")))
        .collect()
}

/// `count` releases of every kind by `artist`.
fn releases(artist: &str, count: usize) -> Vec<nokkvi_data::backend::albums::AlbumUIViewData> {
    let kinds = [ReleaseType::Album, ReleaseType::Ep, ReleaseType::Single];
    (0..count)
        .map(|i| {
            let mut album = typed(&format!("al{i}"), &[kinds[i % 3]], 2000 + i as u32);
            album.album_artist_ids = vec![artist.to_string()];
            album
        })
        .collect()
}

/// What must hold after any message, whatever came before it.
fn check(app: &Nokkvi, trail: &str) {
    let page = &app.artists_page;
    let shown = page.expansion.flattened_len(&app.library.artists);
    let slots = &page.common.slot_list;
    let cursor = slots.viewport_offset;
    assert!(cursor < shown.max(1), "cursor {cursor} of {shown}: {trail}");
    let marked = slots.selected_offset.iter().chain(&slots.anchor_index);
    for row in marked.chain(&slots.selected_indices) {
        assert!(*row < shown, "row {row} marked of {shown}: {trail}");
    }
    let Some(list) = slots.list() else {
        assert!(slots.list_for_test.is_none(), "{trail}");
        return;
    };
    let view = list.viewport();
    let layout = view.layout();

    // The rows on record are the ones there are.
    let fresh = ListLayout::new(&ArtistsTarget::items(app), layout.metrics(), false);
    assert_eq!(layout.rows(), fresh.rows(), "stale rows: {trail}");
    assert_eq!(layout.groups(), fresh.groups(), "stale parent: {trail}");
    assert_eq!(layout.item_count(), shown, "{trail}");

    let pixel = f64::from(layout.metrics().pixel);
    assert!(
        view.scroll() >= 0.0 && view.scroll() < view.max_scroll() + pixel,
        "scrolled to {} of {}: {trail}",
        view.scroll(),
        view.max_scroll()
    );
    assert!(view.visible_items().end <= shown, "{trail}");
    if shown > 0 && view.height() > 0.0 {
        assert!(!view.visible_rows().is_empty(), "a blank list: {trail}");
    }

    // The open parent is the one held over its rows, and a drag there takes
    // it alone.
    if let Some(held) = view.sticky_header() {
        let group = &layout.groups()[held.group];
        let lead = group.lead.expect("only an open parent leads");
        let artist = &app.library.artists[layout.own_row(lead)];
        assert!(page.expansion.is_expanded_parent(&artist.id), "{trail}");
        assert_eq!(group.picked(), lead..lead + 1, "{trail}");
    }
}

/// Thousands of random moves over parents that open in place: opened, closed,
/// another one opened, a section folded, pages and reloads landing, scrolled,
/// clicked, resized, turned into slots and back. A failure prints its seed and
/// the moves that led there.
#[test]
fn random_moves_never_leave_an_open_parent_broken() {
    const KEYS: [Modifiers; 3] = [Modifiers::empty(), Modifiers::CTRL, Modifiers::SHIFT];

    // Row heights and bars are process-wide, and other tests change them.
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let slot = |message| Message::Artists(ArtistsMessage::SlotList(message));
    let heights = [ListRowHeight::OneLine, ListRowHeight::TwoLines];

    for seed in 0..60 {
        let mut dice = Dice(seed);
        let mut app = app_of_lists(View::Artists);
        let total = ARTISTS_PAGE * 4;
        app.library
            .artists
            .set_first_page(artists(0..ARTISTS_PAGE), total);
        list::<ArtistsTarget>(&mut app, Some(as_list(heights[dice.below(2)])));
        app.resync_slot_counts();
        let mut trail = format!("seed {seed}");
        for _ in 0..150 {
            let loaded = app.library.artists.len();
            let shown = app
                .artists_page
                .expansion
                .flattened_len(&app.library.artists);
            let row = dice.below(shown);
            let step = dice.below(20);
            trail.push_str(&format!(" | {step}:{row}"));
            let message = match step {
                0 => slot(SlotListPageMessage::NavigateUp),
                1 => slot(SlotListPageMessage::NavigateDown),
                2 | 3 => {
                    let pixels = dice.below(3000) as f32 - 1500.0;
                    slot(SlotListPageMessage::ScrollListBy(pixels))
                }
                4 => {
                    let share = dice.below(101) as f32 / 100.0;
                    slot(SlotListPageMessage::ScrollListTo(share))
                }
                5 => slot(SlotListPageMessage::SetOffset(row, KEYS[dice.below(3)])),
                6 => slot(SlotListPageMessage::SelectionToggle(row)),
                7 | 8 => Message::Artists(ArtistsMessage::ExpandCenter),
                9 => Message::Artists(ArtistsMessage::FocusAndExpand(row)),
                10 => Message::Artists(ArtistsMessage::CollapseExpansion),
                11 => Message::Artists(ArtistsMessage::ToggleSection(row)),
                // What an expand asked for, or a late answer for a row closed
                // since.
                12 | 13 => {
                    for artist in 0..loaded {
                        let id = format!("r{artist}");
                        if app.artists_page.expansion.takes_children(&id) {
                            let count = [0, 1, 4, 40][dice.below(4)];
                            let albums =
                                ArtistsMessage::AlbumsLoaded(id.clone(), releases(&id, count));
                            let _ = app.update(Message::Artists(albums));
                            break;
                        }
                    }
                    let late = ArtistsMessage::AlbumsLoaded("r59999".into(), releases("r59999", 3));
                    Message::Artists(late)
                }
                14 => {
                    let end = (loaded + ARTISTS_PAGE).min(total);
                    Message::ArtistsLoader(ArtistsLoaderMessage::PageLoaded {
                        slot: app.library.artists.page_slot(loaded),
                        result: Ok(artists(loaded..end)),
                        total_count: total,
                    })
                }
                // A reload in the background, with rows gone from the top half
                // the time.
                15 => {
                    let gone = dice.below(2) * dice.below(4);
                    let rows = artists(gone..loaded.max(ARTISTS_PAGE));
                    Message::ArtistsLoader(ArtistsLoaderMessage::Loaded {
                        total_count: rows.len().max(total),
                        result: Ok(rows),
                        background: true,
                        anchor_id: Some(format!("r{}", dice.below(loaded))),
                        replace: None,
                    })
                }
                // Another sort or search: other rows, sometimes few or none.
                16 => {
                    let count = [0, 1, 7, ARTISTS_PAGE][dice.below(4)];
                    app.artists_page.expansion.clear();
                    Message::ArtistsLoader(ArtistsLoaderMessage::Loaded {
                        result: Ok(artists(0..count)),
                        total_count: if count == ARTISTS_PAGE { total } else { count },
                        background: false,
                        anchor_id: None,
                        replace: None,
                    })
                }
                17 => {
                    let width = 700.0 + dice.below(1500) as f32;
                    let height = 120.0 + dice.below(1400) as f32;
                    let _ = app.handle_window_resized(width, height);
                    continue;
                }
                18 => {
                    let shape = match dice.below(3) {
                        0 => None,
                        n => Some(as_list(heights[n - 1])),
                    };
                    list::<ArtistsTarget>(&mut app, shape);
                    app.resync_slot_counts();
                    continue;
                }
                _ => {
                    let grouped = dice.below(2) == 0;
                    app.artists_page.set_grouping(grouped, &app.library.artists);
                    app.resync_slot_counts();
                    continue;
                }
            };
            let _ = app.update(message);
            check(&app, &trail);
        }
    }
}

/// Folding a section keeps its heading where it was: the rows under it go.
#[test]
fn a_folded_section_leaves_its_heading_in_place() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_of_lists(View::Artists);
    let _ = app.update(Message::Artists(ArtistsMessage::FocusAndExpand(3)));
    let albums = ArtistsMessage::AlbumsLoaded("r3".into(), releases("r3", 12));
    let _ = app.update(Message::Artists(albums));
    let heading = 3 + 1 + 4 + 1;
    let row = &app.artists_page.expansion.children[heading - 4];
    assert!(matches!(row, DiscographyRow::Section(_)));
    let y = |app: &Nokkvi| viewport::<ArtistsTarget>(app).row_y(heading);
    let before = y(&app);
    let rows = viewport::<ArtistsTarget>(&app).layout().item_count();

    let _ = app.update(Message::Artists(ArtistsMessage::ToggleSection(heading)));

    let after = viewport::<ArtistsTarget>(&app).layout().item_count();
    assert_eq!(after, rows - 4);
    assert!((y(&app) - before).abs() < 0.5);
}

/// The open artist is gone from the server: its albums go with its row, in the
/// slots too. They used to count as rows still, so the arrow keys walked on
/// past the last artist.
#[test]
fn a_reload_without_the_open_parent_closes_it() {
    let mut app = app_of_lists(View::Artists);
    list::<ArtistsTarget>(&mut app, None);
    app.resync_slot_counts();
    let _ = app.update(Message::Artists(ArtistsMessage::FocusAndExpand(3)));
    let albums = ArtistsMessage::AlbumsLoaded("r3".into(), releases("r3", 12));
    let _ = app.update(Message::Artists(albums));
    assert!(app.artists_page.expansion.is_expanded());

    let left: Vec<_> = artists(0..20)
        .into_iter()
        .filter(|a| a.id != "r3")
        .collect();
    let _ = app.update(Message::ArtistsLoader(ArtistsLoaderMessage::Loaded {
        total_count: left.len(),
        result: Ok(left),
        background: true,
        anchor_id: None,
        replace: None,
    }));

    let page = &app.artists_page;
    assert!(!page.expansion.is_expanded());
    assert_eq!(page.expansion.flattened_len(&app.library.artists), 19);
    assert!(page.common.slot_list.viewport_offset < 19);
}

/// Ticks are positions. Closing a parent moves the rows under it up, so a tick
/// on one of its albums used to end up on an artist nobody ticked.
#[test]
fn closing_a_parent_drops_the_ticks() {
    let mut app = app_of_lists(View::Artists);
    list::<ArtistsTarget>(&mut app, None);
    app.resync_slot_counts();
    let _ = app.update(Message::Artists(ArtistsMessage::FocusAndExpand(3)));
    let albums = ArtistsMessage::AlbumsLoaded("r3".into(), releases("r3", 12));
    let _ = app.update(Message::Artists(albums));
    let tick = SlotListPageMessage::SelectionToggle(6);
    let _ = app.update(Message::Artists(ArtistsMessage::SlotList(tick)));
    let ticks = |app: &Nokkvi| app.artists_page.common.slot_list.selected_indices.len();
    assert_eq!(ticks(&app), 1);

    let _ = app.update(Message::Artists(ArtistsMessage::CollapseExpansion));

    assert!(!app.artists_page.expansion.is_expanded());
    assert_eq!(ticks(&app), 0);
}
