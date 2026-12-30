//! Row-menu coverage: every entry a row's right-click menu offers must
//! produce an action, for every row kind of the four expandable views; and,
//! for every view with row menus, what each entry acts on (the selection or
//! the clicked row) and that the single-row entries keep the ticks.
//!
//! The menus and their handlers are separate lists (the renderer offers
//! entries, `update` matches them), so an offered entry without a handler
//! arm compiles green and does nothing. These tests read the same lists the
//! renderers do (`*Page::parent_menu` / `child_menu`, and for Playlists
//! `playlist_context_entries` / `playlist_child_entries`) and fail on any
//! entry that resolves to `Action::None`.

use crate::{
    test_helpers::{make_album, make_artist, make_genre, make_song},
    views::{
        AlbumsAction, AlbumsMessage, AlbumsPage, ArtistsAction, ArtistsMessage, ArtistsPage,
        GenresAction, GenresMessage, GenresPage, PlaylistsAction, PlaylistsMessage, PlaylistsPage,
        playlists::{
            PlaylistContextEntry,
            view::{PlaylistRowFlags, playlist_context_entries},
        },
    },
    widgets::context_menu::{LibraryContextEntry, day_entries, playlist_child_entries},
};

/// Flattened index of the parent row and of its first expanded child.
const PARENT_ROW: usize = 0;
const CHILD_ROW: usize = 1;

/// The entries a click can fire (separators are not buttons).
fn clickable(entries: Vec<LibraryContextEntry>) -> impl Iterator<Item = LibraryContextEntry> {
    entries
        .into_iter()
        .filter(|e| !matches!(e, LibraryContextEntry::Separator))
}

#[test]
fn every_albums_row_menu_entry_has_an_action() {
    let albums = vec![make_album("a1", "Record", "Band")];
    let rows = [
        (PARENT_ROW, AlbumsPage::parent_menu()),
        (CHILD_ROW, AlbumsPage::child_menu()),
    ];
    for (row, offered) in rows {
        for entry in clickable(offered) {
            let mut page = AlbumsPage::new();
            page.expansion.expanded_id = Some("a1".into());
            page.expansion.children = vec![make_song("s1", "Track", "Band")].into();

            let (_, action) = page.update(
                AlbumsMessage::ContextMenuAction(row, entry),
                albums.len(),
                &albums,
            );
            assert!(
                !matches!(action, AlbumsAction::None),
                "Albums row {row} offers {entry:?}, which does nothing"
            );
        }
    }
}

#[test]
fn every_artists_row_menu_entry_has_an_action() {
    use nokkvi_data::types::discography::ReleaseType;

    let artists = vec![make_artist("ar1", "Band")];
    // An EP puts a release-type section header between the artist and the
    // album: flattened [ar1, #EPs, a1].
    const SECTION_ROW: usize = 1;
    const ALBUM_ROW: usize = 2;
    let rows = [
        (PARENT_ROW, ArtistsPage::parent_menu()),
        (SECTION_ROW, ArtistsPage::section_menu()),
        (ALBUM_ROW, ArtistsPage::child_menu()),
    ];
    for (row, offered) in rows {
        for entry in clickable(offered) {
            let mut page = ArtistsPage::new();
            let mut ep = make_album("a1", "Record", "Band");
            ep.release_types = vec![ReleaseType::Ep];
            page.expansion.await_children("ar1");
            let _ = page.update(
                ArtistsMessage::AlbumsLoaded("ar1".into(), vec![ep]),
                artists.len(),
                &artists,
            );
            assert_eq!(page.expansion.children.len(), 2, "a header and the EP");

            let (_, action) = page.update(
                ArtistsMessage::ContextMenuAction(row, entry),
                artists.len(),
                &artists,
            );
            assert!(
                !matches!(action, ArtistsAction::None),
                "Artists row {row} offers {entry:?}, which does nothing"
            );
        }
    }
}

#[test]
fn every_genres_row_menu_entry_has_an_action() {
    let genres = vec![make_genre("g1", "Rock")];
    let rows = [
        (PARENT_ROW, GenresPage::parent_menu()),
        (CHILD_ROW, GenresPage::child_menu()),
    ];
    for (row, offered) in rows {
        for entry in clickable(offered) {
            let mut page = GenresPage::new();
            page.expansion.expanded_id = Some("g1".into());
            page.expansion.children = vec![make_album("a1", "Record", "Band")].into();

            let (_, action) = page.update(
                GenresMessage::ContextMenuAction(row, entry),
                genres.len(),
                &genres,
            );
            assert!(
                !matches!(action, GenresAction::None),
                "Genres row {row} offers {entry:?}, which does nothing"
            );
        }
    }
}

#[test]
fn every_playlists_row_menu_entry_has_an_action() {
    let playlists = vec![super::playlists::playlist_row("p1", "Mix", false)];
    let fresh_page = || {
        let mut page = PlaylistsPage::new();
        page.expansion.expanded_id = Some("p1".into());
        page.expansion.children = vec![make_song("s1", "Track", "Band")].into();
        page
    };

    // Parent rows: every combination of the flags that gate the menu.
    for bits in 0..8u8 {
        let flags = PlaylistRowFlags {
            has_custom_art: bits & 1 != 0,
            is_smart: bits & 2 != 0,
            is_owned: bits & 4 != 0,
            ..Default::default()
        };
        for entry in playlist_context_entries(flags) {
            if matches!(entry, PlaylistContextEntry::Separator) {
                continue;
            }
            let (_, action) = fresh_page().update(
                PlaylistsMessage::PlaylistContextAction(PARENT_ROW, entry),
                playlists.len(),
                &playlists,
            );
            assert!(
                !matches!(action, PlaylistsAction::None),
                "Playlists parent row ({flags:?}) offers {entry:?}, which does nothing"
            );
        }
    }

    // Child rows, under a regular and under a smart parent.
    for parent_is_smart in [false, true] {
        for entry in clickable(playlist_child_entries(parent_is_smart)) {
            let (_, action) = fresh_page().update(
                PlaylistsMessage::ContextMenuAction(CHILD_ROW, entry),
                playlists.len(),
                &playlists,
            );
            assert!(
                !matches!(action, PlaylistsAction::None),
                "Playlists child row (smart parent: {parent_is_smart}) offers {entry:?}, \
                 which does nothing"
            );
        }
    }
}

// ============================================================================
// What each entry acts on (`views::row_menu`), for every view with row menus
// ============================================================================

use nokkvi_data::types::trawl::batch_item_key;

use crate::{
    app_message::MixSeeds,
    test_helpers::make_queue_song,
    views::{
        QueueAction, QueueMessage, QueuePage, RowAction, SimilarAction, SimilarMessage,
        SimilarPage, SongsAction, SongsMessage, SongsPage, queue::QueueContextEntry,
    },
    widgets::context_menu::{similar_entries, song_entries_with_folder},
};

/// A view's three rows (0, 1, 2) for these tests: row 0 a parent (or the
/// first song), rows 1 and 2 under it (or the next songs).
struct Fixture {
    view: &'static str,
    /// What each row stands for in a batch.
    ids: [&'static str; 3],
    /// The entries each row's menu offers.
    menus: [Vec<LibraryContextEntry>; 3],
    /// Click `entry` on `row` of a fresh page with `ticked` rows ticked:
    /// the view's action (as text), the row action in it, the ticks after.
    click: fn(&[usize], usize, LibraryContextEntry) -> Click,
}

struct Click {
    action: String,
    row: Option<RowAction>,
    ticks: Vec<usize>,
}

fn ticks_of(common: &crate::widgets::SlotListPageState) -> Vec<usize> {
    let mut ticks: Vec<usize> = common.slot_list.selected_indices.iter().copied().collect();
    ticks.sort_unstable();
    ticks
}

fn tick(common: &mut crate::widgets::SlotListPageState, rows: &[usize], len: usize) {
    for &row in rows {
        common.handle_selection_toggle(row, len);
    }
}

fn albums_click(ticked: &[usize], row: usize, entry: LibraryContextEntry) -> Click {
    let albums = vec![make_album("a1", "Record", "Band")];
    let mut page = AlbumsPage::new();
    page.expansion.expanded_id = Some("a1".into());
    page.expansion.children = vec![
        make_song("s1", "One", "Band"),
        make_song("s2", "Two", "Band"),
    ]
    .into();
    tick(&mut page.common, ticked, 3);
    let (_, action) = page.update(AlbumsMessage::ContextMenuAction(row, entry), 1, &albums);
    Click {
        action: format!("{action:?}"),
        row: match action {
            AlbumsAction::Row(row) => Some(row),
            _ => None,
        },
        ticks: ticks_of(&page.common),
    }
}

fn artists_click(ticked: &[usize], row: usize, entry: LibraryContextEntry) -> Click {
    use crate::views::DiscographyRow;
    let artists = vec![make_artist("ar1", "Band")];
    let mut page = ArtistsPage::new();
    page.expansion.expanded_id = Some("ar1".into());
    page.expansion.children = vec![
        DiscographyRow::Album(make_album("a1", "One", "Band")),
        DiscographyRow::Album(make_album("a2", "Two", "Band")),
    ]
    .into();
    tick(&mut page.common, ticked, 3);
    let (_, action) = page.update(ArtistsMessage::ContextMenuAction(row, entry), 1, &artists);
    Click {
        action: format!("{action:?}"),
        row: match action {
            ArtistsAction::Row(row) => Some(row),
            _ => None,
        },
        ticks: ticks_of(&page.common),
    }
}

fn genres_click(ticked: &[usize], row: usize, entry: LibraryContextEntry) -> Click {
    let genres = vec![make_genre("g1", "Rock")];
    let mut page = GenresPage::new();
    page.expansion.expanded_id = Some("g1".into());
    page.expansion.children = vec![
        make_album("a1", "One", "Band"),
        make_album("a2", "Two", "Band"),
    ]
    .into();
    tick(&mut page.common, ticked, 3);
    let (_, action) = page.update(GenresMessage::ContextMenuAction(row, entry), 1, &genres);
    Click {
        action: format!("{action:?}"),
        row: match action {
            GenresAction::Row(row) => Some(row),
            _ => None,
        },
        ticks: ticks_of(&page.common),
    }
}

fn playlists_click(ticked: &[usize], row: usize, entry: LibraryContextEntry) -> Click {
    let playlists = vec![super::playlists::playlist_row("p1", "Mix", false)];
    let mut page = PlaylistsPage::new();
    page.expansion.expanded_id = Some("p1".into());
    page.expansion.children = vec![
        make_song("s1", "One", "Band"),
        make_song("s2", "Two", "Band"),
    ]
    .into();
    tick(&mut page.common, ticked, 3);
    // A playlist row's menu carries the shared entries as `Library(..)`.
    let message = if row == PARENT_ROW {
        PlaylistsMessage::PlaylistContextAction(row, PlaylistContextEntry::Library(entry))
    } else {
        PlaylistsMessage::ContextMenuAction(row, entry)
    };
    let (_, action) = page.update(message, 1, &playlists);
    Click {
        action: format!("{action:?}"),
        row: match action {
            PlaylistsAction::Row(row) => Some(row),
            _ => None,
        },
        ticks: ticks_of(&page.common),
    }
}

fn songs_click(ticked: &[usize], row: usize, entry: LibraryContextEntry) -> Click {
    let songs = vec![
        make_song("s0", "Zero", "Band"),
        make_song("s1", "One", "Band"),
        make_song("s2", "Two", "Band"),
    ];
    let mut page = SongsPage::default();
    tick(&mut page.common, ticked, 3);
    let (_, action) = page.update(SongsMessage::ContextMenuAction(row, entry), &songs);
    Click {
        action: format!("{action:?}"),
        row: match action {
            SongsAction::Row(row) => Some(row),
            _ => None,
        },
        ticks: ticks_of(&page.common),
    }
}

fn similar_click(ticked: &[usize], row: usize, entry: LibraryContextEntry) -> Click {
    let songs: Vec<nokkvi_data::types::song::Song> = ["s0", "s1", "s2"]
        .into_iter()
        .map(|id| make_song(id, id, "Band").into())
        .collect();
    let mut page = SimilarPage::new();
    tick(&mut page.common, ticked, 3);
    let (_, action) = page.update(SimilarMessage::ContextMenuAction(row, entry), &songs);
    Click {
        action: format!("{action:?}"),
        row: match action {
            SimilarAction::Row(row) => Some(row),
            _ => None,
        },
        ticks: ticks_of(&page.common),
    }
}

/// Three folded days of one play each.
fn history_click(ticked: &[usize], row: usize, entry: LibraryContextEntry) -> Click {
    let plays = [("s0", 9), ("s1", 8), ("s2", 7)];
    let mut history = crate::test_helpers::history_of(&plays);
    for (_, day) in plays {
        history.toggle_day(crate::test_helpers::history_day(day));
    }
    history.rebuild("");
    let mut page = crate::views::HistoryPage::default();
    tick(&mut page.common, ticked, 3);
    let action = page.update(
        crate::views::HistoryMessage::ContextMenuAction(row, entry),
        &history,
    );
    Click {
        action: format!("{action:?}"),
        row: match action {
            crate::views::HistoryAction::Row(row) => Some(row),
            _ => None,
        },
        ticks: ticks_of(&page.common),
    }
}

fn queue_click(ticked: &[usize], row: usize, entry: LibraryContextEntry) -> Click {
    let songs: Vec<_> = ["s0", "s1", "s2"]
        .into_iter()
        .map(|id| make_queue_song(id, id, "Band", "Album"))
        .collect();
    let mut page = QueuePage::new();
    tick(&mut page.common, ticked, 3);
    let (_, action) = page.update(
        QueueMessage::ContextMenuAction(row, QueueContextEntry::Library(entry)),
        &songs,
    );
    // The entry ids differ per fresh row set; the rest of the text must not.
    let text = format!("{action:?}");
    Click {
        action: text,
        row: match action {
            QueueAction::Row(row) => Some(row),
            _ => None,
        },
        ticks: ticks_of(&page.common),
    }
}

/// The shared entries a playlist row's menu offers, for any flags.
fn playlist_row_entries() -> Vec<LibraryContextEntry> {
    let flags = PlaylistRowFlags {
        has_custom_art: false,
        is_smart: false,
        is_owned: true,
        ..Default::default()
    };
    playlist_context_entries(flags)
        .into_iter()
        .filter_map(|entry| match entry {
            PlaylistContextEntry::Library(entry) => Some(entry),
            _ => None,
        })
        .collect()
}

fn queue_entries() -> Vec<LibraryContextEntry> {
    crate::views::queue::queue_row_entries()
        .into_iter()
        .filter_map(|entry| match entry {
            QueueContextEntry::Library(entry) => Some(entry),
            _ => None,
        })
        .collect()
}

/// The views' menus as they are drawn with Quick Add on.
fn fixtures() -> Vec<Fixture> {
    let mut fixtures = plain_fixtures();
    for menu in fixtures.iter_mut().flat_map(|fixture| &mut fixture.menus) {
        *menu = crate::widgets::context_menu::with_quick_add(
            std::mem::take(menu),
            Some("Road Trip"),
            |entry| matches!(entry, LibraryContextEntry::AddToPlaylist),
            LibraryContextEntry::AddToDefaultPlaylist,
        );
    }
    fixtures
}

fn plain_fixtures() -> Vec<Fixture> {
    vec![
        Fixture {
            view: "Albums",
            ids: ["a1", "s1", "s2"],
            menus: [
                AlbumsPage::parent_menu(),
                AlbumsPage::child_menu(),
                AlbumsPage::child_menu(),
            ],
            click: albums_click,
        },
        Fixture {
            view: "Artists",
            ids: ["ar1", "a1", "a2"],
            menus: [
                ArtistsPage::parent_menu(),
                ArtistsPage::child_menu(),
                ArtistsPage::child_menu(),
            ],
            click: artists_click,
        },
        Fixture {
            view: "Genres",
            ids: ["g1", "a1", "a2"],
            menus: [
                GenresPage::parent_menu(),
                GenresPage::child_menu(),
                GenresPage::child_menu(),
            ],
            click: genres_click,
        },
        Fixture {
            view: "Playlists",
            ids: ["p1", "s1", "s2"],
            menus: [
                playlist_row_entries(),
                playlist_child_entries(false),
                playlist_child_entries(false),
            ],
            click: playlists_click,
        },
        Fixture {
            view: "Songs",
            ids: ["s0", "s1", "s2"],
            menus: [
                song_entries_with_folder(),
                song_entries_with_folder(),
                song_entries_with_folder(),
            ],
            click: songs_click,
        },
        Fixture {
            view: "Similar",
            ids: ["s0", "s1", "s2"],
            menus: [similar_entries(), similar_entries(), similar_entries()],
            click: similar_click,
        },
        Fixture {
            view: "History",
            ids: ["s0", "s1", "s2"],
            menus: [day_entries(), day_entries(), day_entries()],
            click: history_click,
        },
        Fixture {
            view: "Queue",
            ids: ["s0", "s1", "s2"],
            menus: [queue_entries(), queue_entries(), queue_entries()],
            click: queue_click,
        },
    ]
}

/// What a batch row action acts on, by the rows' ids.
fn batch_ids(action: &RowAction) -> Option<Vec<String>> {
    let keys = |items: &[nokkvi_data::types::batch::BatchItem]| {
        items
            .iter()
            .map(|item| batch_item_key(item).1.to_owned())
            .collect()
    };
    match action {
        RowAction::Play(payload)
        | RowAction::ShufflePlay(payload)
        | RowAction::AddToQueue(payload)
        | RowAction::AddToDefaultPlaylist(payload)
        | RowAction::AddToPlaylist(payload) => Some(keys(&payload.items)),
        RowAction::AddToMix(seeds) => Some(
            seeds
                .iter()
                .map(|seed| batch_item_key(&seed.item).1.to_owned())
                .collect(),
        ),
        RowAction::InstantMix(request) => Some(match &request.seeds {
            MixSeeds::Items(items) => keys(items),
            MixSeeds::QueueSongs(ids) => ids.clone(),
        }),
        RowAction::ShowPlays(_)
        | RowAction::ShowInfo(_)
        | RowAction::ShowInFolder(_)
        | RowAction::FindSimilar { .. }
        | RowAction::TopSongs { .. }
        | RowAction::SimilarArtists(_) => None,
    }
}

/// The offered entries of `menu` that take the selection, or don't.
fn offered(menu: &[LibraryContextEntry], batch: bool) -> Vec<LibraryContextEntry> {
    menu.iter()
        .copied()
        .filter(|entry| !matches!(entry, LibraryContextEntry::Separator))
        // The Similar tab's whole-list entries take every result, ticked or not.
        .filter(|entry| {
            !matches!(
                entry,
                LibraryContextEntry::ReplaceQueueWithAllFound
                    | LibraryContextEntry::AddAllFoundToQueue
                    | LibraryContextEntry::AddAllFoundToPlaylist
            )
        })
        .filter(|entry| entry.takes_selection() == batch)
        .collect()
}

/// A batch entry on a ticked row acts on every ticked row, in list order,
/// and spends the selection.
#[test]
fn a_batch_entry_on_a_ticked_row_takes_the_selection() {
    for fixture in fixtures() {
        for entry in offered(&fixture.menus[CHILD_ROW], true) {
            let click = (fixture.click)(&[1, 2], CHILD_ROW, entry);
            let action = click
                .row
                .unwrap_or_else(|| panic!("{} {entry:?}: no row action", fixture.view));
            assert_eq!(
                batch_ids(&action),
                Some(vec![fixture.ids[1].to_owned(), fixture.ids[2].to_owned()]),
                "{} {entry:?}",
                fixture.view
            );
            assert!(click.ticks.is_empty(), "{} {entry:?}", fixture.view);
        }
    }
}

/// A batch entry on a row outside the selection acts on that row alone.
#[test]
fn a_batch_entry_on_an_unticked_row_takes_that_row() {
    for fixture in fixtures() {
        for entry in offered(&fixture.menus[PARENT_ROW], true) {
            let click = (fixture.click)(&[1, 2], PARENT_ROW, entry);
            let action = click
                .row
                .unwrap_or_else(|| panic!("{} {entry:?}: no row action", fixture.view));
            assert_eq!(
                batch_ids(&action),
                Some(vec![fixture.ids[0].to_owned()]),
                "{} {entry:?}",
                fixture.view
            );
            assert!(click.ticks.is_empty(), "{} {entry:?}", fixture.view);
        }
    }
}

/// A single-row entry acts on the clicked row exactly as it would with
/// nothing ticked, and leaves the ticks alone (the Songs view once dropped
/// them, and Get Info / Find Similar then lost the user's selection).
#[test]
fn a_single_row_entry_acts_on_the_clicked_row_and_keeps_the_ticks() {
    for fixture in fixtures() {
        for (row, menu) in fixture.menus.iter().enumerate() {
            for entry in offered(menu, false) {
                let with_ticks = (fixture.click)(&[0, 2], row, entry);
                let alone = (fixture.click)(&[], row, entry);
                // Remove from Playlist is the Playlists view's own action.
                assert_ne!(
                    with_ticks.action, "None",
                    "{} row {row} {entry:?} does nothing",
                    fixture.view
                );
                // Queue rows get fresh entry ids per fixture, which no
                // single-row action carries.
                assert_eq!(
                    with_ticks.action, alone.action,
                    "{} row {row} {entry:?}",
                    fixture.view
                );
                assert_eq!(
                    with_ticks.ticks,
                    vec![0, 2],
                    "{} row {row} {entry:?} kept the ticks",
                    fixture.view
                );
            }
        }
    }
}

fn entry_names(entries: Vec<LibraryContextEntry>) -> Vec<String> {
    entries
        .into_iter()
        .map(|entry| format!("{entry:?}"))
        .collect()
}

/// A playlist's track offers what the same song offers under an album, and
/// Remove from Playlist (last, on its own) under a playlist the server lets
/// the user edit. It once lacked Find Similar, Top Songs and Show in File
/// Manager.
#[test]
fn a_playlist_track_offers_the_song_menu() {
    let song_menu = entry_names(AlbumsPage::child_menu());
    assert_eq!(entry_names(playlist_child_entries(true)), song_menu);

    let mut with_remove = song_menu;
    with_remove.extend(entry_names(vec![
        LibraryContextEntry::Separator,
        LibraryContextEntry::RemoveFromPlaylist,
    ]));
    assert_eq!(entry_names(playlist_child_entries(false)), with_remove);
}

/// Show in File Manager on a playlist's track asks the server for the song's
/// path: the tracks come from `getPlaylist`, whose paths Navidrome makes up
/// (album artist / album / track - title) unless the player reports real
/// paths.
#[test]
fn a_playlist_track_shows_its_folder_by_song_id() {
    use crate::views::row_menu::FolderTarget;
    let click = playlists_click(&[], CHILD_ROW, LibraryContextEntry::ShowInFolder);
    assert!(
        matches!(
            click.row,
            Some(RowAction::ShowInFolder(FolderTarget::Song(ref id))) if id == "s1"
        ),
        "{}",
        click.action
    );
}

/// Show in File Manager on a Similar / Top Songs result asks the server for
/// the song's path: the results come from Subsonic, whose paths Navidrome
/// makes up unless the player reports real paths.
#[test]
fn a_similar_result_shows_its_folder_by_song_id() {
    use crate::views::row_menu::FolderTarget;
    let click = similar_click(&[], CHILD_ROW, LibraryContextEntry::ShowInFolder);
    assert!(
        matches!(
            click.row,
            Some(RowAction::ShowInFolder(FolderTarget::Song(ref id))) if id == "s1"
        ),
        "{}",
        click.action
    );
}

/// In a list, a row that opens says so in its menu, first of the entries that
/// open something.
#[test]
fn a_list_s_menu_offers_what_a_row_holds() {
    use crate::widgets::context_menu::{RowHolds, with_unfold};

    fn place(entries: &[LibraryContextEntry]) -> (usize, usize) {
        let groups: Vec<_> = entries
            .split(|entry| matches!(entry, LibraryContextEntry::Separator))
            .collect();
        let found = groups.iter().enumerate().find_map(|(group, entries)| {
            let at = entries
                .iter()
                .position(|entry| matches!(entry, LibraryContextEntry::Unfold { .. }))?;
            Some((group, at))
        });
        assert!(groups.iter().all(|group| !group.is_empty()));
        found.expect("the entry")
    }
    for menu in [AlbumsPage::parent_menu(), ArtistsPage::parent_menu()] {
        let with = with_unfold(&menu, RowHolds::Songs, false);
        assert_eq!(place(&with), (2, 0));
        assert_eq!(with.len(), menu.len() + 1);
    }
    // A genre's has nothing that opens a panel: a group of its own, the last.
    let genre = with_unfold(&GenresPage::parent_menu(), RowHolds::Albums, true);
    assert_eq!(place(&genre), (2, 0));
}

/// The pick does what Shift+Enter does.
#[test]
fn a_list_s_menu_shows_and_hides_what_a_row_holds() {
    use crate::widgets::context_menu::RowHolds;

    let albums = vec![
        make_album("a1", "Record", "Band"),
        make_album("a2", "Next", "Band"),
    ];
    let mut page = AlbumsPage::new();
    let pick = |page: &mut AlbumsPage, row: usize, open: bool| {
        let entry = LibraryContextEntry::Unfold {
            holds: RowHolds::Songs,
            open,
        };
        let message = AlbumsMessage::ContextMenuAction(row, entry);
        page.update(message, albums.len(), &albums).1
    };
    let action = pick(&mut page, 1, false);
    assert!(matches!(action, AlbumsAction::ExpandAlbum(id) if id == "a2"));
    let songs = vec![make_song("s1", "Track", "Band")];
    let _ = page.update(
        AlbumsMessage::TracksLoaded("a2".into(), songs),
        albums.len(),
        &albums,
    );
    assert!(page.expansion.is_expanded_parent("a2"));
    let _ = pick(&mut page, 1, true);
    assert!(!page.expansion.is_expanded());

    let artists = vec![make_artist("ar1", "Band")];
    let entry = LibraryContextEntry::Unfold {
        holds: RowHolds::Albums,
        open: false,
    };
    let message = ArtistsMessage::ContextMenuAction(0, entry);
    let (_, action) = ArtistsPage::new().update(message, artists.len(), &artists);
    assert!(matches!(action, ArtistsAction::ExpandArtist(id) if id == "ar1"));
}

// What the root does with an entry (`Nokkvi::handle_row_action`): the tests
// above stop at the action a view asks for.

fn a_song(id: &str) -> nokkvi_data::types::batch::BatchPayload {
    use nokkvi_data::types::batch::{BatchItem, BatchPayload};
    let song = serde_json::from_value(serde_json::json!({
        "id": id, "title": id, "artist": "A", "album": "B", "albumId": "a", "duration": 1,
    }))
    .expect("a song");
    BatchPayload::new().with_item(BatchItem::Song(Box::new(song)))
}

#[test]
fn add_to_playlist_asks_for_the_playlists_and_opens_the_dialog() {
    let mut session = crate::test_session::Session::start();
    let add = RowAction::AddToPlaylist(a_song("s1"));
    let answers = session.run(|app| app.handle_row_action(add));
    let requests = session.server.requests();
    assert!(
        requests.iter().any(|r| r.path == "/api/playlist"),
        "{requests:?}"
    );
    assert_eq!(answers.len(), 1, "{answers:?}");
    session.send(answers[0].clone());
    assert!(session.app.text_input_dialog.visible, "{answers:?}");
}

/// The two adds side by side with Quick Add on: the default playlist's goes
/// to it with no dialog, Add to Playlist asks as ever (it once skipped the
/// dialog too, and so did Create Playlist from All Found).
#[test]
fn with_quick_add_on_one_entry_adds_and_the_other_asks() {
    use nokkvi_data::services::api::test_server::subsonic_ok;
    let mut session = crate::test_session::Session::answering(|request| {
        (request.path == "/rest/getPlaylist").then(|| {
            subsonic_ok(r#""playlist":{"id":"pl1","name":"Road Trip","songCount":0,"entry":[]}"#)
        })
    });
    session.app.settings.quick_add_to_playlist = true;
    session.app.settings.default_playlist_id = Some("pl1".into());
    session.app.settings.default_playlist_name = "Road Trip".into();
    let target_of = |answers: &[crate::app_message::Message]| match answers {
        [
            crate::app_message::Message::PlaylistsFetchedForAddToPlaylist {
                song_ids,
                quick_add,
                ..
            },
        ] => (song_ids.clone(), quick_add.clone()),
        other => panic!("{other:?}"),
    };

    let quick = RowAction::AddToDefaultPlaylist(a_song("s1"));
    let answers = session.run(|app| app.handle_row_action(quick));
    let target = crate::state::QuickAddTarget {
        id: "pl1".into(),
        name: "Road Trip".into(),
    };
    assert_eq!(
        target_of(&answers),
        (vec!["s1".to_owned()], Some(target.clone()))
    );
    let playlists = vec![
        ("pl1".to_owned(), "Road Trip".to_owned(), false),
        ("pl2".to_owned(), "Gym".to_owned(), false),
    ];
    session.send(
        crate::app_message::Message::PlaylistsFetchedForAddToPlaylist {
            playlists,
            song_ids: vec!["s1".into()],
            quick_add: Some(target),
        },
    );
    assert!(!session.app.text_input_dialog.visible);
    let adds = |session: &crate::test_session::Session| -> Vec<(String, String)> {
        let requests = session.server.requests().into_iter();
        requests
            .filter(|r| r.path.ends_with("/tracks"))
            .map(|r| (r.path, r.body))
            .collect()
    };
    let written = vec![(
        "/api/playlist/pl1/tracks".to_owned(),
        r#"{"ids":["s1"]}"#.to_owned(),
    )];
    assert_eq!(adds(&session), written);

    let ask = RowAction::AddToPlaylist(a_song("s2"));
    let answers = session.run(|app| app.handle_row_action(ask));
    assert_eq!(target_of(&answers), (vec!["s2".to_owned()], None));
    session.send(answers[0].clone());
    assert!(session.app.text_input_dialog.visible);
    assert_eq!(adds(&session), written);
}

#[test]
fn get_info_on_a_queue_song_asks_for_that_song() {
    use crate::views::row_menu::InfoTarget;
    let mut session = crate::test_session::Session::start();
    let info = RowAction::ShowInfo(InfoTarget::Song("s1".to_owned()));
    session.run(|app| app.handle_row_action(info));
    let requests = session.server.requests();
    let song = |r: &&nokkvi_data::services::api::test_server::Recorded| r.path == "/api/song";
    let asked = requests.iter().find(song).expect("a request for a song");
    assert_eq!(asked.param("id").as_deref(), Some("s1"));
}

/// Without a music folder it says what is missing and opens nothing.
#[test]
fn show_in_file_manager_on_a_song_answers() {
    use crate::views::row_menu::FolderTarget;
    let mut app = crate::test_helpers::home_app();
    app.settings.local_music_path.clear();
    let show = RowAction::ShowInFolder(FolderTarget::Path("a/b.flac".to_owned()));
    let _ = app.handle_row_action(show);
    let toasts = &app.toast.toasts;
    assert_eq!(toasts.len(), 1);
    assert!(toasts[0].message.contains("Local Music Path"), "{toasts:?}");
}
