//! "Instant Mix" row-menu drift guards: one test per view lane, driven
//! through the FULL dispatcher (`app.update`) so each covers the whole
//! chain: the view's ContextMenuAction arm, its Action variant, the root
//! routing, `start_instant_mix`. The build's sticky toast names what the
//! lane asked for, so a lane that resolved the wrong row (or none) is red.
//!
//! The menus themselves are pinned here too: where the entry sits, and that
//! every menu's dividers separate groups and nothing else.

use crate::{
    Message, Nokkvi,
    test_helpers::{make_album, make_artist, make_genre, make_queue_song, make_song, test_app},
    update::instant_mix::BUILDING_TOAST_KEY,
    views::{playlists::PlaylistContextEntry, queue::QueueContextEntry},
    widgets::context_menu::{LibraryContextEntry, RadioContextEntry, StripContextEntry},
};

/// What the running build was asked for: the sticky toast's text after
/// "like", or `None` when no build started.
fn building(app: &Nokkvi) -> Option<String> {
    let toast = app
        .toast
        .toasts
        .iter()
        .find(|t| t.key.as_deref() == Some(BUILDING_TOAST_KEY))?;
    assert!(
        app.harbour.instant_mix_building,
        "the flag follows the toast"
    );
    Some(
        toast
            .message
            .trim_start_matches("Building an Instant Mix like ")
            .trim_end_matches('…')
            .to_string(),
    )
}

fn playlist(id: &str, name: &str) -> nokkvi_data::backend::playlists::PlaylistUIViewData {
    super::playlists::playlist_row(id, name, false)
}

// ---- One lane per view -------------------------------------------------------

#[test]
fn albums_menu_instant_mix_asks_for_the_album() {
    let mut app = test_app();
    crate::test_helpers::seed_albums(&mut app, vec![make_album("al1", "Loveless", "MBV")]);

    let _ = app.update(Message::Albums(
        crate::views::AlbumsMessage::ContextMenuAction(0, LibraryContextEntry::InstantMix),
    ));

    assert_eq!(building(&app).as_deref(), Some("'Loveless'"));
}

#[test]
fn artists_menu_instant_mix_asks_for_the_artist() {
    let mut app = test_app();
    crate::test_helpers::seed_artists(&mut app, vec![make_artist("ar1", "Burial")]);

    let _ = app.update(Message::Artists(
        crate::views::ArtistsMessage::ContextMenuAction(0, LibraryContextEntry::InstantMix),
    ));

    assert_eq!(building(&app).as_deref(), Some("'Burial'"));
}

#[test]
fn genres_menu_instant_mix_asks_for_the_genre() {
    let mut app = test_app();
    crate::test_helpers::seed_genres(&mut app, vec![make_genre("g1", "Phonk")]);

    let _ = app.update(Message::Genres(
        crate::views::GenresMessage::ContextMenuAction(0, LibraryContextEntry::InstantMix),
    ));

    assert_eq!(building(&app).as_deref(), Some("'Phonk'"));
}

#[test]
fn playlists_menu_instant_mix_asks_for_the_playlist() {
    let mut app = test_app();
    app.library
        .playlists
        .append_page(vec![playlist("p1", "Night Drive")], 1);

    let _ = app.update(Message::Playlists(
        crate::views::PlaylistsMessage::PlaylistContextAction(
            0,
            PlaylistContextEntry::Library(LibraryContextEntry::InstantMix),
        ),
    ));

    assert_eq!(building(&app).as_deref(), Some("'Night Drive'"));
}

#[test]
fn songs_menu_instant_mix_asks_for_the_song() {
    let mut app = test_app();
    crate::test_helpers::seed_songs(&mut app, vec![make_song("s1", "Archangel", "Burial")]);

    let _ = app.update(Message::Songs(
        crate::views::SongsMessage::ContextMenuAction(0, LibraryContextEntry::InstantMix),
    ));

    assert_eq!(building(&app).as_deref(), Some("'Archangel'"));
}

#[test]
fn similar_menu_instant_mix_asks_for_the_song() {
    let mut app = test_app();
    app.similar_songs = Some(crate::state::SimilarSongsState {
        songs: vec![make_song("s1", "Archangel", "Burial").into()].into(),
        source: crate::state::SimilarSource::SimilarTo("Seed".into()),
        loading: false,
    });

    let _ = app.update(Message::Similar(
        crate::views::SimilarMessage::ContextMenuAction(0, LibraryContextEntry::InstantMix),
    ));

    assert_eq!(building(&app).as_deref(), Some("'Archangel'"));
}

#[test]
fn queue_menu_instant_mix_asks_for_the_row() {
    let mut app = test_app();
    app.library.queue_songs =
        vec![make_queue_song("q1", "Nightcrawler", "Soudiere", "Trilogy")].into();

    let _ = app.handle_queue(crate::views::QueueMessage::ContextMenuAction(
        0,
        QueueContextEntry::Library(LibraryContextEntry::InstantMix),
    ));

    assert_eq!(building(&app).as_deref(), Some("'Nightcrawler'"));
}

#[test]
fn strip_menu_instant_mix_asks_for_the_playing_song() {
    let mut app = test_app();
    app.scrobble.tracked_song_id = Some("q1".into());
    app.playback.title = "Nightcrawler".into();

    let _ = app.update(Message::StripContextAction(StripContextEntry::InstantMix));

    assert_eq!(building(&app).as_deref(), Some("'Nightcrawler'"));
}

// ---- A selection is one mix --------------------------------------------------

#[test]
fn a_multi_selection_is_one_mix() {
    let mut app = test_app();
    crate::test_helpers::seed_songs(
        &mut app,
        vec![
            make_song("s1", "One", "A"),
            make_song("s2", "Two", "B"),
            make_song("s3", "Three", "C"),
        ],
    );
    let page = &mut app.songs_page.common;
    page.handle_selection_toggle(0, 3);
    page.handle_selection_toggle(2, 3);

    // Right-click a selected row: the selection is the mix.
    let _ = app.update(Message::Songs(
        crate::views::SongsMessage::ContextMenuAction(2, LibraryContextEntry::InstantMix),
    ));

    assert_eq!(building(&app).as_deref(), Some("2 songs"));
}

#[test]
fn a_row_outside_the_selection_is_mixed_alone() {
    let mut app = test_app();
    crate::test_helpers::seed_songs(
        &mut app,
        vec![
            make_song("s1", "One", "A"),
            make_song("s2", "Two", "B"),
            make_song("s3", "Three", "C"),
        ],
    );
    let page = &mut app.songs_page.common;
    page.handle_selection_toggle(0, 3);
    page.handle_selection_toggle(2, 3);

    let _ = app.update(Message::Songs(
        crate::views::SongsMessage::ContextMenuAction(1, LibraryContextEntry::InstantMix),
    ));

    assert_eq!(building(&app).as_deref(), Some("'Two'"));
}

#[test]
fn a_queue_selection_is_one_mix() {
    let mut app = test_app();
    app.library.queue_songs = vec![
        make_queue_song("q1", "One", "A", "X"),
        make_queue_song("q2", "Two", "B", "Y"),
    ]
    .into();
    let page = &mut app.queue_page.common;
    page.handle_selection_toggle(0, 2);
    page.handle_selection_toggle(1, 2);

    let _ = app.handle_queue(crate::views::QueueMessage::ContextMenuAction(
        1,
        QueueContextEntry::Library(LibraryContextEntry::InstantMix),
    ));

    assert_eq!(building(&app).as_deref(), Some("2 songs"));
}

// ---- The menus ---------------------------------------------------------------

/// Whether `entries` separates groups and nothing else: no divider first,
/// last, or next to another.
fn dividers_are_clean<T>(entries: &[T], is_divider: impl Fn(&T) -> bool) -> bool {
    let first_or_last =
        entries.first().is_some_and(&is_divider) || entries.last().is_some_and(&is_divider);
    let doubled = entries
        .windows(2)
        .any(|pair| is_divider(&pair[0]) && is_divider(&pair[1]));
    !first_or_last && !doubled
}

fn library_menus() -> Vec<(&'static str, Vec<LibraryContextEntry>)> {
    use crate::{
        views::{AlbumsPage, ArtistsPage, GenresPage},
        widgets::context_menu::{
            playlist_child_entries, similar_entries, song_entries_with_folder,
        },
    };
    vec![
        ("album", AlbumsPage::parent_menu()),
        ("album track", AlbumsPage::child_menu()),
        ("artist", ArtistsPage::parent_menu()),
        ("artist section", ArtistsPage::section_menu()),
        ("artist album", ArtistsPage::child_menu()),
        ("genre", GenresPage::parent_menu()),
        ("genre album", GenresPage::child_menu()),
        ("song", song_entries_with_folder()),
        ("playlist track", playlist_child_entries(false)),
        ("smart playlist track", playlist_child_entries(true)),
        ("similar", similar_entries()),
    ]
}

#[test]
fn every_menu_divider_separates_two_groups() {
    for (name, entries) in library_menus() {
        assert!(
            dividers_are_clean(&entries, |e| matches!(e, LibraryContextEntry::Separator)),
            "{name}: {entries:?}"
        );
        assert!(
            entries
                .iter()
                .any(|e| matches!(e, LibraryContextEntry::Separator)),
            "{name} reads as groups"
        );
    }
    for bits in 0..8u8 {
        let flags = crate::views::playlists::view::PlaylistRowFlags {
            has_custom_art: bits & 1 != 0,
            is_smart: bits & 2 != 0,
            is_owned: bits & 4 != 0,
            ..Default::default()
        };
        let entries = crate::views::playlists::view::playlist_context_entries(flags);
        assert!(
            dividers_are_clean(&entries, |e| matches!(e, PlaylistContextEntry::Separator)),
            "playlist {flags:?}: {entries:?}"
        );
    }
    let queue = crate::views::queue::queue_row_entries();
    assert!(
        dividers_are_clean(&queue, |e| matches!(e, QueueContextEntry::Separator)),
        "queue: {queue:?}"
    );
    for flag in [false, true] {
        let strip = crate::widgets::context_menu::strip_entries(
            crate::widgets::context_menu::StripOffers {
                folder: flag,
                plays: flag,
            },
        );
        assert!(
            dividers_are_clean(&strip, |e| matches!(e, StripContextEntry::Separator)),
            "strip ({flag}): {strip:?}"
        );
        let radio = crate::widgets::context_menu::radio_entries(flag);
        assert!(
            dividers_are_clean(&radio, |e| matches!(e, RadioContextEntry::Separator)),
            "radio ({flag}): {radio:?}"
        );
    }

    // The panel menus draw a divider as the lead of a group's first row: a
    // row is `[divider] row` here, `true` standing for the divider.
    use nokkvi_data::types::pane_layout::PanelKind;

    use crate::{
        update::layout::PlayingSurface,
        widgets::context_menu::{PanelMenuEntry, PanelMenuLead, StripMenuRow, strip_menu_rows},
    };
    fn panel_row(entry: &PanelMenuEntry<Message>) -> Vec<bool> {
        match entry.lead {
            PanelMenuLead::Divider | PanelMenuLead::Title(_) => vec![true, false],
            PanelMenuLead::None | PanelMenuLead::Heading(_) | PanelMenuLead::MenuTitle(_) => {
                vec![false]
            }
            PanelMenuLead::Headings(..) => vec![false, true, false],
        }
    }
    let mut app = test_app();
    for mode in nokkvi_data::types::player_settings::VisualizationMode::ALL {
        app.settings.visualization_mode = mode;
        for surface in [
            PlayingSurface::Theater,
            PlayingSurface::NowPlaying,
            PlayingSurface::Visualizer,
            PlayingSurface::Lyrics,
        ] {
            let rows: Vec<bool> = app
                .playing_panel_menu(surface, true)
                .iter()
                .flat_map(panel_row)
                .collect();
            assert!(
                dividers_are_clean(&rows, |divider| *divider),
                "{surface:?} panel in {mode:?}: {rows:?}"
            );
        }
    }
    // The Metadata Strip pane: the strip's song actions, then its settings.
    for (is_radio, there) in [(false, false), (false, true), (true, false)] {
        let rows: Vec<bool> = strip_menu_rows(
            is_radio,
            crate::widgets::context_menu::StripOffers {
                folder: there,
                plays: there,
            },
            app.pane_setting_menu(PanelKind::MetadataStrip),
        )
        .iter()
        .flat_map(|row| match row {
            StripMenuRow::Action(StripContextEntry::Separator) => vec![true],
            StripMenuRow::Action(_) => vec![false],
            StripMenuRow::Setting(entry) => panel_row(entry),
        })
        .collect();
        assert!(
            rows.len() > 10 && dividers_are_clean(&rows, |divider| *divider),
            "metadata strip pane (radio {is_radio}): {rows:?}"
        );
    }
}

#[test]
fn instant_mix_sits_right_under_shuffle_play() {
    for (name, entries) in library_menus() {
        let shuffle = entries
            .iter()
            .position(|e| matches!(e, LibraryContextEntry::ShufflePlay));
        let mix = entries
            .iter()
            .position(|e| matches!(e, LibraryContextEntry::InstantMix))
            .unwrap_or_else(|| panic!("{name} offers Instant Mix"));
        match shuffle {
            Some(shuffle) => assert_eq!(mix, shuffle + 1, "{name}: the plays-now group"),
            // The Similar tab has no Shuffle Play; the mix is its own group.
            None => assert_eq!(name, "similar"),
        }
    }
}

#[test]
fn playlist_queue_and_strip_menus_offer_instant_mix() {
    for bits in 0..8u8 {
        let flags = crate::views::playlists::view::PlaylistRowFlags {
            has_custom_art: bits & 1 != 0,
            is_smart: bits & 2 != 0,
            is_owned: bits & 4 != 0,
            ..Default::default()
        };
        let entries = crate::views::playlists::view::playlist_context_entries(flags);
        assert!(
            matches!(
                entries.first(),
                Some(PlaylistContextEntry::Library(
                    LibraryContextEntry::InstantMix
                ))
            ),
            "{flags:?}: the plays-now group leads"
        );
        assert!(
            matches!(entries.last(), Some(PlaylistContextEntry::Delete)),
            "{flags:?}: Delete is last, on its own"
        );
    }
    let queue = crate::views::queue::queue_row_entries();
    assert!(
        matches!(
            queue[..4],
            [
                QueueContextEntry::Play,
                QueueContextEntry::PlayNext,
                QueueContextEntry::Library(LibraryContextEntry::InstantMix),
                QueueContextEntry::Separator
            ]
        ),
        "{queue:?}"
    );
    for flag in [false, true] {
        assert!(
            crate::widgets::context_menu::strip_entries(
                crate::widgets::context_menu::StripOffers {
                    folder: flag,
                    plays: flag
                }
            )
            .iter()
            .any(|e| matches!(e, StripContextEntry::InstantMix))
        );
    }
}

#[test]
fn album_rows_offer_find_similar() {
    use crate::views::{AlbumsPage, ArtistsPage, GenresPage};
    for (name, entries) in [
        ("Albums", AlbumsPage::parent_menu()),
        ("an artist's albums", ArtistsPage::child_menu()),
        ("a genre's albums", GenresPage::child_menu()),
    ] {
        assert!(
            entries
                .iter()
                .any(|e| matches!(e, LibraryContextEntry::FindSimilar)),
            "{name}: the handler was always there, the entry was not"
        );
    }
}

#[test]
fn a_destructive_entry_is_the_last_group() {
    use crate::widgets::context_menu::{playlist_child_entries, radio_entries};
    let tracks = playlist_child_entries(false);
    assert!(matches!(
        tracks[tracks.len() - 2..],
        [
            LibraryContextEntry::Separator,
            LibraryContextEntry::RemoveFromPlaylist
        ]
    ));
    for flag in [false, true] {
        let radio = radio_entries(flag);
        assert!(matches!(
            radio[radio.len() - 2..],
            [RadioContextEntry::Separator, RadioContextEntry::Delete]
        ));
    }
}

#[test]
fn join_groups_skips_empty_groups() {
    use crate::widgets::context_menu::join_groups;
    assert_eq!(join_groups(&[&[1, 2], &[], &[3]], &0), vec![1, 2, 0, 3]);
    assert_eq!(join_groups(&[&[], &[1], &[]], &0), vec![1]);
    assert_eq!(join_groups::<i32>(&[&[], &[]], &0), Vec::<i32>::new());
}

// ---- The key and the verb ----------------------------------------------------

use crate::update::instant_mix::NOTHING_FOCUSED_TOAST;

fn press_key(app: &mut Nokkvi) {
    let _ = app.handle_instant_mix_hotkey();
}

#[test]
fn the_key_mixes_the_focused_row_of_each_view() {
    use crate::View;

    let mut app = test_app();
    app.current_view = View::Albums;
    crate::test_helpers::seed_albums(&mut app, vec![make_album("al1", "Loveless", "MBV")]);
    press_key(&mut app);
    assert_eq!(building(&app).as_deref(), Some("'Loveless'"), "albums");

    let mut app = test_app();
    app.current_view = View::Artists;
    crate::test_helpers::seed_artists(&mut app, vec![make_artist("ar1", "Burial")]);
    press_key(&mut app);
    assert_eq!(building(&app).as_deref(), Some("'Burial'"), "artists");

    let mut app = test_app();
    app.current_view = View::Genres;
    crate::test_helpers::seed_genres(&mut app, vec![make_genre("g1", "Phonk")]);
    press_key(&mut app);
    assert_eq!(building(&app).as_deref(), Some("'Phonk'"), "genres");

    let mut app = test_app();
    app.current_view = View::Songs;
    crate::test_helpers::seed_songs(&mut app, vec![make_song("s1", "Archangel", "Burial")]);
    press_key(&mut app);
    assert_eq!(building(&app).as_deref(), Some("'Archangel'"), "songs");

    let mut app = test_app();
    app.current_view = View::Playlists;
    app.library
        .playlists
        .set_from_vec(vec![playlist("p1", "Night Drive")]);
    press_key(&mut app);
    assert_eq!(
        building(&app).as_deref(),
        Some("'Night Drive'"),
        "playlists"
    );

    let mut app = test_app();
    app.current_view = View::Queue;
    app.library.queue_songs =
        vec![make_queue_song("q1", "Nightcrawler", "Soudiere", "Trilogy")].into();
    press_key(&mut app);
    assert_eq!(building(&app).as_deref(), Some("'Nightcrawler'"), "queue");
}

#[test]
fn the_key_mixes_an_expanded_row() {
    // A playlist's track row takes the track menu's entry, not the
    // playlist's: the two menus are different message types.
    let mut app = test_app();
    app.current_view = crate::View::Playlists;
    app.library
        .playlists
        .set_from_vec(vec![playlist("p1", "Night Drive")]);
    app.playlists_page.expansion.expanded_id = Some("p1".into());
    app.playlists_page.expansion.children = vec![make_song("s1", "Archangel", "Burial")].into();
    app.playlists_page.common.slot_list.set_selected(1, 2);

    press_key(&mut app);

    assert_eq!(building(&app).as_deref(), Some("'Archangel'"));
}

#[test]
fn the_key_mixes_an_albums_track_row() {
    let mut app = test_app();
    app.current_view = crate::View::Albums;
    crate::test_helpers::seed_albums(
        &mut app,
        vec![
            make_album("al1", "Loveless", "MBV"),
            make_album("al2", "Isn't Anything", "MBV"),
        ],
    );
    app.albums_page.expansion.expanded_id = Some("al1".into());
    app.albums_page.expansion.children = vec![
        make_song("s1", "Only Shallow", "MBV"),
        make_song("s2", "Loomer", "MBV"),
    ]
    .into();
    // Flattened: al1, s1, s2, al2. The second track is row 2.
    app.albums_page.common.slot_list.set_selected(2, 4);

    press_key(&mut app);

    assert_eq!(building(&app).as_deref(), Some("'Loomer'"));
}

#[test]
fn the_key_under_a_queue_search_mixes_the_row_shown() {
    let mut app = test_app();
    app.current_view = crate::View::Queue;
    app.library.queue_songs = vec![
        make_queue_song("q1", "Alpha", "A", "X"),
        make_queue_song("q2", "Beta", "B", "Y"),
        make_queue_song("q3", "Betamax", "C", "Z"),
    ]
    .into();
    app.queue_page.common.search_query = "beta".into();
    // The filtered list is [Beta, Betamax]; its second row is focused.
    app.queue_page.common.slot_list.set_selected(1, 2);

    press_key(&mut app);

    assert_eq!(
        building(&app).as_deref(),
        Some("'Betamax'"),
        "the index is into the rows the search shows, not the whole queue"
    );
}

#[test]
fn the_key_takes_a_selection_whole() {
    let mut app = test_app();
    app.current_view = crate::View::Songs;
    crate::test_helpers::seed_songs(
        &mut app,
        vec![
            make_song("s1", "One", "A"),
            make_song("s2", "Two", "B"),
            make_song("s3", "Three", "C"),
        ],
    );
    let page = &mut app.songs_page.common;
    page.handle_selection_toggle(1, 3);
    page.handle_selection_toggle(2, 3);

    press_key(&mut app);

    assert_eq!(
        building(&app).as_deref(),
        Some("2 songs"),
        "the ticked rows, as Shift+A takes them, not the centred one"
    );
}

#[test]
fn the_key_under_similar_focus_mixes_the_similar_row() {
    let mut app = crate::test_helpers::similar_focused_over_a_queue();
    press_key(&mut app);
    assert_eq!(building(&app).as_deref(), Some("'Similar One'"));
}

#[test]
fn the_key_on_harbour_mixes_an_item_row() {
    use crate::views::harbour::{HarbourRow, HarbourSectionId};

    let mut app = test_app();
    app.current_view = crate::View::Harbour;
    app.settings.harbour_expandable_shelves = true;
    app.harbour.recently_added = vec![make_album("a1", "Added", "Artist")];
    app.harbour_page
        .collapsed
        .remove(&HarbourSectionId::RecentlyAdded);
    let rows = app.harbour_rows();
    let item = rows
        .iter()
        .position(|r| matches!(r, HarbourRow::Item { .. }))
        .expect("the Recently Added item row");
    app.harbour_page
        .common
        .slot_list
        .set_selected(item, rows.len());

    press_key(&mut app);

    assert_eq!(building(&app).as_deref(), Some("'Added'"));
}

#[test]
fn the_key_on_harbours_instant_mix_row_is_its_enter() {
    use crate::views::harbour::HarbourRow;

    let mut app = test_app();
    app.current_view = crate::View::Harbour;
    app.harbour.instant_mix_seeds = vec![
        make_song("s1", "Alpha", "A").into(),
        make_song("s2", "Beta", "B").into(),
    ];
    let rows = app.harbour_rows();
    let row = rows
        .iter()
        .position(|r| matches!(r, HarbourRow::InstantMix { .. }))
        .expect("the Instant Mix row");
    app.harbour_page
        .common
        .slot_list
        .set_selected(row, rows.len());

    press_key(&mut app);

    assert_eq!(building(&app).as_deref(), Some("2 songs"));
}

#[test]
fn the_key_with_nothing_to_mix_from_says_so() {
    use crate::View;
    // An empty list, a view with no mixable rows, and a Harbour row that
    // names nothing.
    for view in [View::Albums, View::Radios, View::Settings, View::Harbour] {
        let mut app = test_app();
        app.current_view = view;
        press_key(&mut app);
        assert!(building(&app).is_none(), "{view:?}");
        assert!(!app.harbour.instant_mix_building, "{view:?}");
        assert_eq!(
            app.toast.toasts.back().map(|t| t.message.as_str()),
            Some(NOTHING_FOCUSED_TOAST),
            "{view:?}"
        );
    }
}

#[test]
fn the_verb_reports_whether_a_build_started() {
    use serde_json::json;

    use super::ipc::drive_on;

    let mut app = crate::test_helpers::home_app();
    app.current_view = crate::View::Albums;
    crate::test_helpers::seed_albums(&mut app, vec![make_album("al1", "Loveless", "MBV")]);
    let resp = drive_on(&mut app, "instant-mix");
    assert_eq!(resp.data, Some(json!({ "building": true })));
    assert_eq!(building(&app).as_deref(), Some("'Loveless'"));

    // A second ask while that one builds starts nothing.
    let resp = drive_on(&mut app, "instant-mix");
    assert_eq!(resp.data, Some(json!({ "building": false })));

    // Nothing focused.
    let mut app = crate::test_helpers::home_app();
    let resp = drive_on(&mut app, "instant-mix");
    assert_eq!(resp.data, Some(json!({ "building": false })));
}

#[test]
fn the_verb_in_theater_leaves_it_without_mixing() {
    use serde_json::json;

    use super::ipc::drive_on;

    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.main_window_id = Some(iced::window::Id::unique());
    app.current_view = crate::View::Queue;
    app.library.queue_songs =
        vec![make_queue_song("q1", "Nightcrawler", "Soudiere", "Trilogy")].into();
    let _ = app.enter_theater();
    assert!(app.theater.active);

    let resp = drive_on(&mut app, "instant-mix");

    assert_eq!(
        resp.data,
        Some(json!({ "building": false, "theater": "exited" }))
    );
    assert!(!app.theater.active);
    assert!(
        building(&app).is_none(),
        "the hidden list's row is not mixed"
    );
}

#[test]
fn the_default_key_is_ctrl_m() {
    use nokkvi_data::types::hotkey_config::{HotkeyAction, HotkeyConfig, KeyCode, KeyCombo};
    let config = HotkeyConfig::default();
    assert_eq!(
        config.lookup_combo(&KeyCombo::ctrl(KeyCode::Char('m'))),
        Some(HotkeyAction::InstantMix)
    );
}
