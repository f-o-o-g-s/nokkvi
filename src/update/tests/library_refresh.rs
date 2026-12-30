//! Tests for library refresh, viewport clamp, and seek-driven artwork load update handlers.

use crate::{View, services::navidrome_sse::LibraryChange, test_helpers::*};

/// Construct a wildcard (full-scan) library change — every kind treated as
/// changed, no ids carried.
fn wildcard_change() -> LibraryChange {
    LibraryChange {
        is_wildcard: true,
        ..Default::default()
    }
}

// Library Refresh Toast Suppression (library_refresh.rs)
// ============================================================================

/// A star, rating or scrobble result that lands after logout replays its
/// library refresh. On the login screen there is no library to refresh, so
/// nothing may load and no "Library refreshed" toast may appear.
#[test]
fn library_changed_on_the_login_screen_toasts_and_loads_nothing() {
    let mut app = test_app();
    assert_eq!(app.screen, crate::Screen::Login);
    app.library
        .albums
        .set_from_vec(vec![make_album("a1", "A", "Artist")]);

    let task = app.handle_library_changed(wildcard_change());

    assert!(app.toast.toasts.is_empty(), "no toast on the login screen");
    assert!(
        !app.library.albums.is_loading(),
        "no reload is started on the login screen"
    );
    assert_eq!(task.units(), 0, "no task is dispatched");
}

#[test]
fn library_refreshed_emits_toast_while_toasts_are_not_suppressed() {
    let mut app = home_app();
    // A fresh install suppresses them; this checks the toast itself.
    app.settings.suppress_library_refresh_toasts = false;
    assert!(app.toast.toasts.is_empty());

    let _ = app.handle_library_changed(wildcard_change());

    assert_eq!(
        app.toast.toasts.len(),
        1,
        "Wildcard refresh should emit one info toast while toasts are not suppressed"
    );
    let toast = &app.toast.toasts[0];
    assert!(
        toast.message.contains("Library refreshed"),
        "Expected 'Library refreshed' message, got: {}",
        toast.message
    );
    assert_eq!(toast.level, nokkvi_data::types::toast::ToastLevel::Info);
}

#[test]
fn library_refreshed_suppresses_toast_when_flag_set() {
    let mut app = home_app();
    app.settings.suppress_library_refresh_toasts = true;
    assert!(app.toast.toasts.is_empty());

    let _ = app.handle_library_changed(wildcard_change());

    assert!(
        app.toast.toasts.is_empty(),
        "No toast should be pushed when suppress_library_refresh_toasts is true"
    );
}

// ============================================================================
// Resource-kind routing (Tier 0 defect #0.7)
//
// The SSE consumer used to extract only `resources.get("album")` and discard
// every other kind. `handle_library_changed` then reloaded artists/albums/songs
// unconditionally on ANY LibraryChanged, while playlists and genres never
// reloaded from SSE at all. These tests pin the per-kind branching so a
// future refactor can't quietly regress the routing.
//
// Observable state: each entity reload calls `library.<kind>.set_loading(true)`
// before dispatching the async fetch, so `is_loading()` is the cheap, sync
// signal that the branch fired. The buffer-non-empty gate is preserved (the
// reload only runs for views the user has visited), so each test seeds a
// non-empty buffer first.
// ============================================================================

/// Construct a library change that flags only the given resource kinds. Each
/// kind gets a single placeholder id so the per-kind branch in
/// `handle_library_changed` fires; pass `[]` to leave a kind empty.
fn change_with(
    albums: &[&str],
    artists: &[&str],
    songs: &[&str],
    playlists: &[&str],
    genres: &[&str],
) -> LibraryChange {
    let v = |s: &[&str]| s.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
    LibraryChange {
        album_ids: v(albums),
        artist_ids: v(artists),
        song_ids: v(songs),
        playlist_ids: v(playlists),
        genre_ids: v(genres),
        library_ids: Vec::new(),
        is_wildcard: false,
    }
}

/// Seed every entity buffer with one indexed item — keeps the
/// non-empty gate happy for all five kinds in a single helper.
fn seed_all(app: &mut crate::Nokkvi) {
    seed_albums(app, vec![make_album("a0", "Album 0", "Artist")]);
    seed_artists(app, vec![make_artist("ar0", "Artist 0")]);
    seed_songs(app, vec![make_song("s0", "Song 0", "Artist")]);
    app.library
        .playlists
        .set_from_vec(vec![nokkvi_data::backend::playlists::PlaylistUIViewData {
            is_starred: false,
            rating: None,
            id: "p0".into(),
            name: "Playlist 0".into(),
            comment: String::new(),
            duration: 0.0,
            song_count: 0,
            owner_name: String::new(),
            public: false,
            updated_at: String::new(),
            artwork_album_ids: Vec::new(),
            uploaded_image: None,
            is_smart: false,
            rules: None,
            evaluated_at: None,
            is_file_backed: false,
            sync: false,
            owner_id: String::new(),
            searchable_lower: String::new(),
            image: Default::default(),
        }]);
    seed_genres(app, vec![make_genre("g0", "Genre 0")]);
}

/// Snapshot every entity buffer's loading flag so we can assert which kinds
/// the handler kicked into a refresh.
struct LoadingSnapshot {
    albums: bool,
    artists: bool,
    songs: bool,
    playlists: bool,
    genres: bool,
}

fn snapshot(app: &crate::Nokkvi) -> LoadingSnapshot {
    LoadingSnapshot {
        albums: app.library.albums.is_loading(),
        artists: app.library.artists.is_loading(),
        songs: app.library.songs.is_loading(),
        playlists: app.library.playlists.is_loading(),
        genres: app.library.genres.is_loading(),
    }
}

#[test]
fn library_refresh_album_only_reloads_albums_only() {
    let mut app = home_app();
    seed_all(&mut app);

    let _ = app.handle_library_changed(change_with(&["a1"], &[], &[], &[], &[]));

    let s = snapshot(&app);
    assert!(s.albums, "album-only SSE should kick the albums reload");
    assert!(!s.artists, "album-only SSE must not reload artists");
    assert!(!s.songs, "album-only SSE must not reload songs");
    assert!(!s.playlists, "album-only SSE must not reload playlists");
    assert!(!s.genres, "album-only SSE must not reload genres");
}

#[test]
fn library_refresh_artist_only_reloads_artists_only() {
    let mut app = home_app();
    seed_all(&mut app);

    let _ = app.handle_library_changed(change_with(&[], &["ar1"], &[], &[], &[]));

    let s = snapshot(&app);
    assert!(s.artists, "artist-only SSE should kick the artists reload");
    assert!(!s.albums, "artist-only SSE must not reload albums");
    assert!(!s.songs, "artist-only SSE must not reload songs");
    assert!(!s.playlists, "artist-only SSE must not reload playlists");
    assert!(!s.genres, "artist-only SSE must not reload genres");
}

#[test]
fn library_refresh_song_only_reloads_songs_only() {
    let mut app = home_app();
    seed_all(&mut app);

    let _ = app.handle_library_changed(change_with(&[], &[], &["s1"], &[], &[]));

    let s = snapshot(&app);
    assert!(s.songs, "song-only SSE should kick the songs reload");
    assert!(!s.albums, "song-only SSE must not reload albums");
    assert!(!s.artists, "song-only SSE must not reload artists");
    assert!(!s.playlists, "song-only SSE must not reload playlists");
    assert!(!s.genres, "song-only SSE must not reload genres");
}

#[test]
fn library_refresh_playlist_only_reloads_playlists_only() {
    let mut app = home_app();
    seed_all(&mut app);

    let _ = app.handle_library_changed(change_with(&[], &[], &[], &["p1"], &[]));

    let s = snapshot(&app);
    assert!(
        s.playlists,
        "playlist-only SSE should kick the playlists reload"
    );
    assert!(!s.albums, "playlist-only SSE must not reload albums");
    assert!(!s.artists, "playlist-only SSE must not reload artists");
    assert!(!s.songs, "playlist-only SSE must not reload songs");
    assert!(!s.genres, "playlist-only SSE must not reload genres");
}

#[test]
fn library_refresh_genre_only_reloads_genres_only() {
    let mut app = home_app();
    seed_all(&mut app);

    let _ = app.handle_library_changed(change_with(&[], &[], &[], &[], &["g1"]));

    let s = snapshot(&app);
    assert!(s.genres, "genre-only SSE should kick the genres reload");
    assert!(!s.albums, "genre-only SSE must not reload albums");
    assert!(!s.artists, "genre-only SSE must not reload artists");
    assert!(!s.songs, "genre-only SSE must not reload songs");
    assert!(!s.playlists, "genre-only SSE must not reload playlists");
}

#[test]
fn library_refresh_album_and_playlist_reloads_both() {
    let mut app = home_app();
    seed_all(&mut app);

    let _ = app.handle_library_changed(change_with(&["a1"], &[], &[], &["p1"], &[]));

    let s = snapshot(&app);
    assert!(s.albums, "mixed payload should reload albums");
    assert!(s.playlists, "mixed payload should reload playlists");
    assert!(!s.artists, "unflagged kind (artists) must not reload");
    assert!(!s.songs, "unflagged kind (songs) must not reload");
    assert!(!s.genres, "unflagged kind (genres) must not reload");
}

#[test]
fn library_refresh_wildcard_reloads_all_kinds() {
    let mut app = home_app();
    seed_all(&mut app);

    let _ = app.handle_library_changed(wildcard_change());

    let s = snapshot(&app);
    assert!(s.albums, "wildcard should reload albums");
    assert!(s.artists, "wildcard should reload artists");
    assert!(s.songs, "wildcard should reload songs");
    assert!(s.playlists, "wildcard should reload playlists");
    assert!(s.genres, "wildcard should reload genres");
}

#[test]
fn library_refresh_does_not_trigger_artwork_refetch() {
    // SSE library-changed events MUST NOT auto-trigger artwork refresh —
    // Navidrome fires the event on every play-count bump and the
    // `Handle::from_bytes` cache-busting reupload causes a one-frame
    // flicker. Cover-art replacements propagate via the parallel paged
    // reload + the user-initiated right-click "Refresh Artwork" path.
    let mut session = crate::test_session::Session::start();
    seed_all(&mut session.app);
    // A cover on screen: only one the app holds is worth fetching again.
    session.app.artwork.album_art.put(
        "a0".to_string(),
        iced::widget::image::Handle::from_bytes(vec![]),
    );

    session.run(|app| app.handle_library_changed(change_with(&["a0"], &[], &[], &[], &[])));

    let requests = session.server.requests();
    assert!(
        requests.iter().any(|r| r.path == "/api/album"),
        "precondition: the albums load again: {requests:?}"
    );
    let covers = session.asked("getCoverArt");
    assert!(covers.is_empty(), "{covers:?}");
    assert!(session.app.artwork.album_art.snapshot.contains_key("a0"));
}

#[test]
fn library_refresh_skips_kinds_with_empty_buffers() {
    // First-launch state: nothing has been loaded yet. SSE arrives. The
    // non-empty gate protects against starting reloads for views the user
    // hasn't visited — they'll fetch fresh on first entry.
    let mut app = home_app();
    // Deliberately do NOT seed any buffers.

    let _ = app.handle_library_changed(wildcard_change());

    let s = snapshot(&app);
    assert!(!s.albums, "empty albums buffer should skip reload");
    assert!(!s.artists, "empty artists buffer should skip reload");
    assert!(!s.songs, "empty songs buffer should skip reload");
    assert!(!s.playlists, "empty playlists buffer should skip reload");
    assert!(!s.genres, "empty genres buffer should skip reload");
}

#[test]
fn library_refresh_skips_random_sort_for_paginated_kinds() {
    // Random-sort SSE protection (per gotchas/artwork.md): a background reload during
    // Random sort would return a new random order, corrupting the artwork ref
    // and jarring the user mid-browse. The user can press F5 to re-randomize
    // intentionally. Applies to the three paged kinds (albums/artists/songs);
    // playlists and genres don't have a Random sort mode so they always run.
    let mut app = home_app();
    seed_all(&mut app);
    app.albums_page.common.current_sort_mode = SortMode::Random;
    app.artists_page.common.current_sort_mode = SortMode::Random;
    app.songs_page.common.current_sort_mode = SortMode::Random;

    let _ = app.handle_library_changed(wildcard_change());

    let s = snapshot(&app);
    assert!(
        !s.albums,
        "albums random-sort must skip SSE-driven background reload"
    );
    assert!(
        !s.artists,
        "artists random-sort must skip SSE-driven background reload"
    );
    assert!(
        !s.songs,
        "songs random-sort must skip SSE-driven background reload"
    );
    assert!(
        s.playlists,
        "playlists have no random sort and should still reload on wildcard"
    );
    assert!(
        s.genres,
        "genres have no random sort and should still reload on wildcard"
    );
}

// Bring SortMode into scope for the random-sort test above.
use crate::widgets::view_header::SortMode;

// ============================================================================
// Albums library-refresh: viewport reconciliation (PROMPT 16)
// ============================================================================
//
// Repro: idle on Albums view (sort=RecentlyAdded), SSE refresh fires, slots
// render blank — borders and backgrounds remain but text/artwork are gone.
//
// Root cause: `handle_library_changed` snapshots `viewport_offset` and the
// album at that offset as an anchor, then `handle_albums_loaded` only updates
// `viewport_offset` when the anchor is *found* in the new list. If the new
// list is shorter than the old offset (server pruned, reordered, or the
// anchor album was removed), `viewport_offset` is left pointing past the end
// of the buffer. `get_slot_item_index_with_center` then returns `None` for
// every slot, and `build_slot_list_slots` falls back to `empty_slot()` —
// which is exactly the "border/background remains, text blank" symptom.
//
// Tests target observable state: `viewport_offset` against new buffer length,
// `selected_indices` purge, and the `library.counts.albums` / buffer-length
// agreement after the load completes.

#[test]
fn albums_loaded_clamps_viewport_when_anchor_missing() {
    // Old buffer had 50 albums, viewport was deep at 40. SSE-driven refresh
    // returns 15 albums and the anchor ID isn't present. viewport_offset must
    // land within the new buffer to keep slots rendering real items.
    let mut app = home_app();
    app.current_view = View::Albums;
    let old_albums: Vec<_> = (0..50)
        .map(|i| make_album(&format!("a{i}"), &format!("Album {i}"), "Artist"))
        .collect();
    app.library.albums.set_from_vec(old_albums);
    app.albums_page.common.slot_list.viewport_offset = 40;

    let new_albums: Vec<_> = (0..15)
        .map(|i| make_album(&format!("b{i}"), &format!("New {i}"), "Artist"))
        .collect();
    let _ = app.handle_albums_loaded(Ok(new_albums), 15, true, Some("a40".to_string()), None);

    assert_eq!(app.library.albums.len(), 15);
    assert!(
        app.albums_page.common.slot_list.viewport_offset < app.library.albums.len(),
        "viewport_offset {} must stay within new buffer length {}",
        app.albums_page.common.slot_list.viewport_offset,
        app.library.albums.len()
    );
}

#[test]
fn albums_loaded_clamps_viewport_when_anchor_id_none() {
    // Background reload with no anchor (pre-existing buffer empty at snapshot
    // time, then offset advanced somehow). viewport_offset still must land
    // within the new buffer.
    let mut app = home_app();
    app.current_view = View::Albums;
    let old_albums: Vec<_> = (0..30)
        .map(|i| make_album(&format!("a{i}"), &format!("Album {i}"), "Artist"))
        .collect();
    app.library.albums.set_from_vec(old_albums);
    app.albums_page.common.slot_list.viewport_offset = 25;

    let new_albums: Vec<_> = (0..10)
        .map(|i| make_album(&format!("b{i}"), &format!("New {i}"), "Artist"))
        .collect();
    let _ = app.handle_albums_loaded(Ok(new_albums), 10, true, None, None);

    assert!(
        app.albums_page.common.slot_list.viewport_offset < app.library.albums.len(),
        "viewport_offset {} must stay within new buffer length {}",
        app.albums_page.common.slot_list.viewport_offset,
        app.library.albums.len()
    );
}

#[test]
fn albums_loaded_anchor_match_takes_precedence_over_clamp() {
    // When the anchor IS found, anchor wins — viewport jumps to the new
    // index, even though that index is also within bounds. Locks the existing
    // anchor-restore behavior so the clamp fix can't quietly override it.
    let mut app = home_app();
    app.current_view = View::Albums;
    let old_albums: Vec<_> = (0..50)
        .map(|i| make_album(&format!("a{i}"), &format!("Album {i}"), "Artist"))
        .collect();
    app.library.albums.set_from_vec(old_albums);
    app.albums_page.common.slot_list.viewport_offset = 40;

    // New list: a40 sits at index 5 (5 newer albums prepended, recently-added
    // sort behavior).
    let mut new_albums: Vec<_> = (0..5)
        .map(|i| make_album(&format!("new{i}"), &format!("Newest {i}"), "Artist"))
        .collect();
    new_albums.push(make_album("a40", "Album 40", "Artist"));
    new_albums
        .extend((41..50).map(|i| make_album(&format!("a{i}"), &format!("Album {i}"), "Artist")));

    let _ = app.handle_albums_loaded(Ok(new_albums), 15, true, Some("a40".to_string()), None);

    assert_eq!(
        app.albums_page.common.slot_list.viewport_offset, 5,
        "anchor lookup should jump viewport to the anchor's new index"
    );
}

#[test]
fn albums_loaded_purges_stale_selected_indices() {
    // Selected indices that point past the new buffer must be removed —
    // otherwise the slot list highlight + batch-action paths see phantom
    // selections against items that no longer exist.
    let mut app = home_app();
    app.current_view = View::Albums;
    let old_albums: Vec<_> = (0..50)
        .map(|i| make_album(&format!("a{i}"), &format!("Album {i}"), "Artist"))
        .collect();
    app.library.albums.set_from_vec(old_albums);
    app.albums_page.common.slot_list.viewport_offset = 40;
    app.albums_page
        .common
        .slot_list
        .selected_indices
        .extend([3, 35, 40, 45]);

    let new_albums: Vec<_> = (0..10)
        .map(|i| make_album(&format!("b{i}"), &format!("New {i}"), "Artist"))
        .collect();
    let _ = app.handle_albums_loaded(Ok(new_albums), 10, true, None, None);

    let stale: Vec<_> = app
        .albums_page
        .common
        .slot_list
        .selected_indices
        .iter()
        .copied()
        .filter(|&i| i >= app.library.albums.len())
        .collect();
    assert!(
        stale.is_empty(),
        "selected_indices should not retain entries past new buffer length, got stale: {stale:?}"
    );
}

#[test]
fn albums_loaded_total_count_matches_buffer_length() {
    // Header total count and buffer length come from the same load — they
    // must agree after `handle_albums_loaded` returns. Locks the assignment
    // ordering so a future reorder doesn't introduce a transient mismatch.
    let mut app = home_app();
    app.current_view = View::Albums;
    let old_albums: Vec<_> = (0..50)
        .map(|i| make_album(&format!("a{i}"), &format!("Album {i}"), "Artist"))
        .collect();
    app.library.albums.set_from_vec(old_albums);
    app.library.counts.albums = 50;

    let new_albums: Vec<_> = (0..30)
        .map(|i| make_album(&format!("b{i}"), &format!("New {i}"), "Artist"))
        .collect();
    let _ = app.handle_albums_loaded(Ok(new_albums), 30, true, None, None);

    assert_eq!(app.library.albums.len(), 30);
    assert_eq!(app.library.counts.albums, 30);
}

#[test]
fn albums_loaded_background_preserves_viewport_when_safe() {
    // Background refresh with anchor found at the same index must NOT reset
    // viewport to 0 (foreground refresh resets, background preserves).
    // Regression guard around the existing `if !background` branch in
    // `handle_albums_loaded`.
    let mut app = home_app();
    app.current_view = View::Albums;
    let albums: Vec<_> = (0..50)
        .map(|i| make_album(&format!("a{i}"), &format!("Album {i}"), "Artist"))
        .collect();
    app.library.albums.set_from_vec(albums.clone());
    app.albums_page.common.slot_list.viewport_offset = 12;

    let _ = app.handle_albums_loaded(Ok(albums), 50, true, Some("a12".to_string()), None);

    assert_eq!(
        app.albums_page.common.slot_list.viewport_offset, 12,
        "background refresh with stable anchor should preserve viewport_offset"
    );
}

// ============================================================================
// Scrollbar Seek → Large Artwork Loading (regression: missing large artwork
// after rapid scroll in albums view)
// ============================================================================
//
// User-reported bug: after scrolling rapidly via the scrollbar in the Albums
// view and then stopping, the large artwork column sometimes stays blank. The
// mini thumbnails for visible slots load fine, and stepping one slot up/down
// with the keyboard then back fixes it. Eventually an SSE-driven artwork
// refresh races in and populates the missing artwork ("Updated artwork for 1
// album" toast).
//
// Architecture intent: SlotListScrollSeek is a hot-path event that should NOT
// trigger a fetch. After 150ms idle, `seek_settled_timer` fires
// `SlotListMessage::SeekSettled`, which synthesises a `SlotListSetOffset` for
// the target view; that path is supposed to dispatch LoadLargeArtwork for the
// centred album.
//
// The `LoadLargeArtwork` action is also dispatched by the existing nav paths,
// so its handler is what eventually puts the album into `loading_large_artwork`
// and kicks off the fetch — which means a synchronous side-effect on
// `loading_large_artwork` is the right TDD signal that the chain is wired
// correctly without depending on the async iced runtime.

#[test]
fn albums_scroll_seek_does_not_load_artwork_immediately() {
    // Hot-path scroll events should only update viewport state. Artwork loading
    // is deferred to the seek_settled debounce timer.
    let mut app = home_app();
    app.current_view = View::Albums;
    let albums: Vec<_> = (0..50)
        .map(|i| make_album(&format!("a{i}"), &format!("Album {i}"), "Artist"))
        .collect();
    app.library.albums.set_from_vec(albums);

    let _ = app.handle_albums(crate::views::AlbumsMessage::SlotList(
        crate::widgets::SlotListPageMessage::ScrollSeek(25),
    ));

    assert_eq!(app.albums_page.common.slot_list.viewport_offset, 25);
    assert_eq!(
        app.artwork.loading_large_artwork, None,
        "scroll seek alone should not start a fetch"
    );
}

#[test]
fn albums_scroll_seek_bumps_scroll_generation_id() {
    // The seek_settled timer is gated by scroll_generation_id; each scroll
    // event must bump it so stale timers from earlier seeks are skipped.
    let mut app = home_app();
    app.current_view = View::Albums;
    let albums: Vec<_> = (0..20)
        .map(|i| make_album(&format!("a{i}"), &format!("Album {i}"), "Artist"))
        .collect();
    app.library.albums.set_from_vec(albums);

    let initial = app.albums_page.common.slot_list.scroll_generation_id;
    let _ = app.handle_albums(crate::views::AlbumsMessage::SlotList(
        crate::widgets::SlotListPageMessage::ScrollSeek(5),
    ));

    assert!(
        app.albums_page.common.slot_list.scroll_generation_id > initial,
        "scroll seek should bump scroll_generation_id"
    );
}

#[test]
fn albums_seek_settled_dispatches_load_large_artwork_for_centered_album() {
    // The bug: this is the chain that fails to fire the artwork load after a
    // rapid-scroll-then-stop in the Albums view. Synthesising the SeekSettled
    // message reproduces what the 150ms debounce timer does in production.
    use crate::app_message::SlotListMessage;

    let mut app = home_app();
    app.current_view = View::Albums;
    let albums: Vec<_> = (0..50)
        .map(|i| make_album(&format!("a{i}"), &format!("Album {i}"), "Artist"))
        .collect();
    app.library.albums.set_from_vec(albums);

    let _ = app.handle_albums(crate::views::AlbumsMessage::SlotList(
        crate::widgets::SlotListPageMessage::ScrollSeek(25),
    ));
    let gen_id = app.albums_page.common.slot_list.scroll_generation_id;

    let _ = app.handle_slot_list_message(SlotListMessage::SeekSettled(View::Albums, gen_id));

    assert_eq!(
        app.artwork.loading_large_artwork.as_deref(),
        Some("a25"),
        "seek_settled should trigger LoadLargeArtwork for the centered album"
    );
}

#[test]
fn songs_seek_settled_dispatches_load_large_artwork_for_centered_song_album() {
    // Songs view is reported to never have the bug — keep it green as a
    // regression sentinel so the fix in albums doesn't break the working path.
    use crate::app_message::SlotListMessage;

    let mut app = home_app();
    app.current_view = View::Songs;
    app.library.songs.set_from_vec(
        (0..50)
            .map(|i| make_song(&format!("s{i}"), &format!("Song {i}"), "Artist"))
            .collect(),
    );

    let _ = app.handle_songs(crate::views::SongsMessage::SlotList(
        crate::widgets::SlotListPageMessage::ScrollSeek(25),
    ));
    let gen_id = app.songs_page.common.slot_list.scroll_generation_id;

    let _ = app.handle_slot_list_message(SlotListMessage::SeekSettled(View::Songs, gen_id));

    // make_song defaults album_id to "album_{id}", so song s25 → album_s25.
    assert_eq!(
        app.artwork.loading_large_artwork.as_deref(),
        Some("album_s25"),
        "seek_settled should trigger LoadLargeArtwork for the centered song's album"
    );
}

#[test]
fn albums_seek_settled_skipped_when_generation_id_is_stale() {
    // Sanity check: if a newer scroll has bumped gen_id, a stale timer's gen_id
    // is rejected and no artwork load happens. Verifies the guard keeps working
    // alongside the fix.
    use crate::app_message::SlotListMessage;

    let mut app = home_app();
    app.current_view = View::Albums;
    let albums: Vec<_> = (0..20)
        .map(|i| make_album(&format!("a{i}"), &format!("Album {i}"), "Artist"))
        .collect();
    app.library.albums.set_from_vec(albums);

    let _ = app.handle_albums(crate::views::AlbumsMessage::SlotList(
        crate::widgets::SlotListPageMessage::ScrollSeek(5),
    ));
    let stale_gen = app.albums_page.common.slot_list.scroll_generation_id;
    // Subsequent scroll bumps gen_id, leaving stale_gen behind.
    let _ = app.handle_albums(crate::views::AlbumsMessage::SlotList(
        crate::widgets::SlotListPageMessage::ScrollSeek(10),
    ));

    let _ = app.handle_slot_list_message(SlotListMessage::SeekSettled(View::Albums, stale_gen));

    assert_eq!(
        app.artwork.loading_large_artwork, None,
        "stale-generation seek_settled timer must not start a fetch"
    );
}

// ============================================================================
// Artists rating-sort carve-out (Phase 3B regression net)
//
// The Subsonic API does not expose a "by rating" sort, so the artists handler
// sorts client-side after each page load. The shared `load_paged` path
// must preserve this behaviour — these tests pin the contract
// of `Nokkvi::artists_rating_sort`.
// ============================================================================

#[test]
fn artists_rating_sort_some_before_none_then_desc_by_value() {
    use nokkvi_data::backend::artists::ArtistUIViewData;

    use crate::Nokkvi;

    fn make(id: &str, rating: Option<u32>) -> ArtistUIViewData {
        ArtistUIViewData {
            id: id.into(),
            name: format!("Artist {id}"),
            album_count: 0,
            song_count: 0,
            is_starred: false,
            image_url: None,
            artwork_url: None,
            rating,
            play_count: None,
            play_date: None,
            size: None,
            mbz_artist_id: None,
            biography: None,
            external_url: None,
            image: Default::default(),
            searchable_lower: String::new(),
        }
    }

    let mut artists = vec![
        make("none1", None),
        make("low", Some(1)),
        make("none2", None),
        make("high", Some(5)),
        make("mid", Some(3)),
    ];
    Nokkvi::artists_rating_sort(&mut artists);

    let order: Vec<&str> = artists.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(
        order,
        vec!["high", "mid", "low", "none1", "none2"],
        "rated artists come first sorted desc by value; unrated artists tail in original order"
    );
}

#[test]
fn artists_rating_sort_empty_is_noop() {
    use nokkvi_data::backend::artists::ArtistUIViewData;

    use crate::Nokkvi;

    let mut artists: Vec<ArtistUIViewData> = vec![];
    Nokkvi::artists_rating_sort(&mut artists);
    assert!(artists.is_empty());
}

// ============================================================================
// System Tray (services/tray.rs + update/tray.rs)
// ============================================================================

#[test]
fn tray_settings_default_off() {
    let app = test_app();
    assert!(!app.settings.show_tray_icon);
    assert!(!app.settings.close_to_tray);
    assert!(!app.tray_window_hidden);
    assert!(app.tray_connection.is_none());
    assert!(app.main_window_id.is_none());
}

#[test]
fn window_opened_replaces_main_window_id() {
    let mut app = home_app();
    let id1 = iced::window::Id::unique();
    let id2 = iced::window::Id::unique();

    let _ = app.handle_window_opened(id1);
    assert_eq!(app.main_window_id, Some(id1));
    assert!(!app.tray_window_hidden);

    // Daemon mode: close-to-tray destroys the surface; tray Activate opens
    // a fresh window with a different id. handle_window_opened must adopt
    // the new id (the old one was destroyed) and mark the app as visible.
    app.tray_window_hidden = true;
    let _ = app.handle_window_opened(id2);
    assert_eq!(app.main_window_id, Some(id2));
    assert!(!app.tray_window_hidden);
}

#[test]
fn window_close_requested_with_close_to_tray_off_does_not_hide() {
    let mut app = home_app();
    app.settings.show_tray_icon = true;
    app.settings.close_to_tray = false;
    let id = iced::window::Id::unique();

    let _ = app.handle_window_close_requested(id);

    assert!(
        !app.tray_window_hidden,
        "close_to_tray off → window must not be marked hidden (X should quit)"
    );
}

#[test]
fn window_close_requested_with_close_to_tray_on_destroys_window() {
    let mut app = home_app();
    app.settings.show_tray_icon = true;
    app.settings.close_to_tray = true;
    app.main_window_id = Some(iced::window::Id::unique());
    let id = iced::window::Id::unique();

    let _ = app.handle_window_close_requested(id);

    assert!(app.tray_window_hidden);
    // The window is being destroyed — its id is no longer addressable.
    // Cleared so the next tray Activate goes through the "open" branch.
    assert_eq!(app.main_window_id, None);
}

/// The hamburger's Close to Tray closes the window into the tray, whether or
/// not the X button does (`close_to_tray`).
#[test]
fn hamburger_close_to_tray_destroys_the_window() {
    for close_to_tray in [false, true] {
        let mut app = home_app();
        app.settings.show_tray_icon = true;
        app.settings.close_to_tray = close_to_tray;
        app.main_window_id = Some(iced::window::Id::unique());

        let _ = app.handle_close_to_tray();

        assert!(app.tray_window_hidden, "close_to_tray = {close_to_tray}");
        assert_eq!(app.main_window_id, None, "close_to_tray = {close_to_tray}");
    }
}

/// The player bar's hamburger (no nav bar) reaches the same close.
#[test]
fn player_bar_hamburger_close_to_tray_destroys_the_window() {
    use crate::widgets::player_bar::PlayerBarMessage;

    let mut app = home_app();
    app.settings.show_tray_icon = true;
    app.main_window_id = Some(iced::window::Id::unique());

    let _ = app.handle_player_bar(PlayerBarMessage::CloseToTray);

    assert!(app.tray_window_hidden);
    assert_eq!(app.main_window_id, None);
}

/// With the tray icon off nothing could bring the window back, so Close to
/// Tray leaves it open (the menu doesn't list the row then either).
#[test]
fn close_to_tray_without_the_tray_icon_keeps_the_window() {
    let mut app = home_app();
    app.settings.show_tray_icon = false;
    let id = iced::window::Id::unique();
    app.main_window_id = Some(id);

    let _ = app.handle_close_to_tray();

    assert!(!app.tray_window_hidden);
    assert_eq!(app.main_window_id, Some(id));
}

#[test]
fn tray_activate_toggles_window_hidden_flag() {
    use crate::services::tray::TrayEvent;

    let mut app = home_app();
    app.main_window_id = Some(iced::window::Id::unique());
    assert!(!app.tray_window_hidden);

    // First Activate: visible → hidden. Closes the window, clears the id.
    let _ = app.handle_tray(TrayEvent::Activate);
    assert!(
        app.tray_window_hidden,
        "first Activate hides (closes window)"
    );
    assert_eq!(
        app.main_window_id, None,
        "closed window's id is not re-usable"
    );

    // Second Activate: hidden → visible. Dispatches window::open; the new
    // id arrives via WindowOpened later. We flip the flag synchronously
    // so a third rapid Activate reads the right intent.
    let _ = app.handle_tray(TrayEvent::Activate);
    assert!(
        !app.tray_window_hidden,
        "second Activate shows (opens new window)"
    );
}

#[test]
fn tray_activate_without_window_id_is_noop() {
    use crate::services::tray::TrayEvent;

    let mut app = home_app();
    assert!(app.main_window_id.is_none());

    let _ = app.handle_tray(TrayEvent::Activate);
    assert!(
        !app.tray_window_hidden,
        "Activate before window id captured leaves state unchanged"
    );
}

#[test]
fn tray_activate_never_opens_a_second_window() {
    use crate::services::tray::TrayEvent;

    // The reopen half of the toggle goes through `show_window`, which checks
    // for a live window before opening. No known path pairs a live id with
    // the hidden flag, but if one does, the click must not open a second
    // window beside it.
    let mut app = home_app();
    let id = iced::window::Id::unique();
    app.main_window_id = Some(id);
    app.tray_window_hidden = true;

    let _ = app.handle_tray(TrayEvent::Activate);

    assert_eq!(app.main_window_id, Some(id), "the live window is kept");
    assert!(app.tray_window_hidden, "nothing was opened");
}

// ============================================================================
// LargeArtistLoaded — id-gated marker clear (negative-path coverage for the
// stuck-marker regression).
//
// Setup:
// 1. Artists view sets `loading_large_artwork = Some("X")` before kicking
//    off `fetch_album_artwork`.
// 2. The completion mapper now ALWAYS dispatches
//    `Message::Artwork(ArtworkMessage::LargeArtistLoaded(id, handle))`,
//    even on failure (`handle = None`) — previously it returned `NoOp`,
//    leaving the marker stuck and blocking retries.
// 3. The handler clears the marker iff it still matches the completing
//    id (the user may have scrolled to another artist mid-flight; B is
//    in flight now, A's late completion must NOT clear B's marker).

use crate::app_message::{ArtworkMessage, Message};

#[test]
fn large_artist_loaded_with_none_clears_matching_marker() {
    let mut app = home_app();
    app.artwork.loading_large_artwork = Some("artist_a".to_string());

    let _ = app.update(Message::Artwork(ArtworkMessage::LargeArtistLoaded(
        "artist_a".to_string(),
        None,
    )));

    assert_eq!(
        app.artwork.loading_large_artwork, None,
        "completion for the in-flight id must clear the marker even when handle is None",
    );
    assert!(
        !app.artwork.large_artwork.snapshot.contains_key("artist_a"),
        "None handle must not write into the artwork cache",
    );
}

#[test]
fn large_artist_loaded_for_stale_id_preserves_active_marker() {
    use iced::widget::image;

    let mut app = home_app();
    app.artwork.loading_large_artwork = Some("artist_b".to_string());

    // Simulate A's late completion arriving after the user moved on to B.
    // A's handle is fine to cache; the marker must stay pointed at B.
    let _ = app.update(Message::Artwork(ArtworkMessage::LargeArtistLoaded(
        "artist_a".to_string(),
        Some(image::Handle::from_bytes(vec![0u8; 64])),
    )));

    assert_eq!(
        app.artwork.loading_large_artwork.as_deref(),
        Some("artist_b"),
        "stale A completion must not clear B's in-flight marker",
    );
    assert!(
        app.artwork.large_staging.contains_key("artist_a"),
        "A's cover is still kept (on its way onto the GPU, then into the \
         cache) so the user sees it when they return",
    );
}

#[test]
fn large_artist_loaded_with_handle_clears_matching_marker_and_caches() {
    use iced::widget::image;

    let mut app = home_app();
    app.artwork.loading_large_artwork = Some("artist_a".to_string());

    let _ = app.update(Message::Artwork(ArtworkMessage::LargeArtistLoaded(
        "artist_a".to_string(),
        Some(image::Handle::from_bytes(vec![0u8; 64])),
    )));

    assert_eq!(
        app.artwork.loading_large_artwork, None,
        "happy-path completion clears the in-flight marker",
    );
    assert!(
        app.artwork.large_staging.contains_key("artist_a"),
        "happy-path completion keeps the cover: staged for the GPU first, \
         then into the artwork cache (`handle_large_staged`)",
    );
}

// ============================================================================
// Interaction guard: skip SSE reload during an active playlist edit / drag (I19)
//
// A server-pushed refreshResource arriving mid-gesture would otherwise reload
// the backing slot list and reset scroll / selection / viewport under an
// in-progress playlist edit or cross-pane drag. handle_library_changed now
// returns Task::none() while either gesture is active (skip-and-rely-on-
// manual-refresh), short-circuiting the reload and the misleading
// "Library refreshed automatically" toast. The decoupled edit / drag state
// survives, so the next post-gesture SSE event (or the manual Refresh button)
// reconciles the library.
//
// Observable signal: the per-kind reload calls `set_loading(true)`, so
// `is_loading()` distinguishes "reload fired" from "reload skipped".
// ============================================================================

#[test]
fn library_changed_skips_reload_during_playlist_edit() {
    use nokkvi_data::types::playlist_edit::PlaylistEditState;

    use crate::state::PlaylistEditorState;

    let mut app = home_app();
    seed_songs(&mut app, songs_indexed(3));
    app.playlist_editor = Some(PlaylistEditorState::new(PlaylistEditState::new(
        "p1".into(),
        "P".into(),
        String::new(),
        false,
        vec![],
    )));

    let _ = app.handle_library_changed(wildcard_change());

    assert!(
        !app.library.songs.is_loading(),
        "reload must be skipped while a playlist edit is in progress"
    );
    assert!(
        app.playlist_editor.is_some(),
        "the guard must not disturb the active editor"
    );
    assert!(
        app.toast.toasts.is_empty(),
        "no 'Library refreshed' toast should fire during a skipped reload"
    );
}

/// The library list is no list on screen: an open rules editor went on
/// judging its library rules by the libraries there were before.
#[test]
fn the_library_list_is_fetched_while_a_playlist_is_edited() {
    use nokkvi_data::types::playlist_edit::PlaylistEditState;

    let mut session = crate::test_session::Session::start();
    seed_songs(&mut session.app, songs_indexed(3));
    session.app.playlist_editor = Some(crate::state::PlaylistEditorState::new(
        PlaylistEditState::new("p1".into(), "P".into(), String::new(), false, vec![]),
    ));
    session.run(|app| app.handle_library_changed(wildcard_change()));

    let requests = session.server.requests();
    let paths: Vec<&str> = requests.iter().map(|r| r.path.as_str()).collect();
    assert!(
        paths
            .iter()
            .any(|p| p.contains("getMusicFolders") || *p == "/api/library"),
        "{paths:?}"
    );
    assert!(!paths.contains(&"/api/song"), "the lists wait: {paths:?}");
}

#[test]
fn library_changed_skips_reload_during_cross_pane_drag() {
    use crate::state::CrossPaneDragState;

    let mut app = home_app();
    seed_songs(&mut app, songs_indexed(3));
    app.cross_pane_drag.active = Some(CrossPaneDragState {
        origin: iced::Point::ORIGIN,
        cursor: iced::Point::ORIGIN,
        center_index: None,
        selection_count: 1,
    });

    let _ = app.handle_library_changed(wildcard_change());

    assert!(
        !app.library.songs.is_loading(),
        "reload must be skipped while a cross-pane drag is in progress"
    );
    assert!(
        app.cross_pane_drag.active.is_some(),
        "the guard must not disturb the active drag"
    );
    assert!(
        app.toast.toasts.is_empty(),
        "no 'Library refreshed' toast should fire during a skipped reload"
    );
}

// ============================================================================

/// Navidrome announces a library created, deleted or newly granted as a
/// `library` refresh, not a full scan; the picker refetches on it too.
#[test]
fn a_library_event_refreshes_the_library_list() {
    let library = LibraryChange {
        library_ids: vec!["3".into()],
        ..Default::default()
    };
    assert!(library.refreshes_libraries());
    assert!(wildcard_change().refreshes_libraries());
    let album = LibraryChange {
        album_ids: vec!["a1".into()],
        ..Default::default()
    };
    assert!(!album.refreshes_libraries());
}

#[test]
fn seek_settled_keeps_the_ticked_rows() {
    // The settle synthesizes a click for its artwork and page loads, but a
    // scrollbar drag selects nothing: rows ticked in the checkbox column
    // before it stay ticked, as through a keyboard scroll.
    use crate::app_message::SlotListMessage;

    let mut app = home_app();
    app.current_view = View::Albums;
    app.library.albums.set_from_vec(
        (0..50)
            .map(|i| make_album(&format!("a{i}"), &format!("Album {i}"), "Artist"))
            .collect(),
    );
    for row in [2, 3] {
        let _ = app.handle_albums(crate::views::AlbumsMessage::SlotList(
            crate::widgets::SlotListPageMessage::SelectionToggle(row),
        ));
    }
    let _ = app.handle_albums(crate::views::AlbumsMessage::SlotList(
        crate::widgets::SlotListPageMessage::ScrollSeek(25),
    ));
    let gen_id = app.albums_page.common.slot_list.scroll_generation_id;

    let _ = app.handle_slot_list_message(SlotListMessage::SeekSettled(View::Albums, gen_id));

    let list = &app.albums_page.common.slot_list;
    assert_eq!(
        list.selected_indices.iter().copied().collect::<Vec<_>>(),
        [2, 3],
        "the ticks survive"
    );
    assert_eq!(list.selected_offset, None, "no highlight outside them");
    assert_eq!(
        app.artwork.loading_large_artwork.as_deref(),
        Some("a25"),
        "the settle still loads the centred cover"
    );
}

#[test]
fn seek_settled_after_a_plain_click_focuses_the_centre_row() {
    // A plain click leaves its row as a one-row selection that is the focus
    // marker. The scrollbar drag drops the marker, and the one-row set with
    // it (as a keyboard step does), so the settle's click focuses the centre
    // row instead of keeping the clicked row as an unseen selection that
    // Enter would play and Shift+A would add.
    use crate::app_message::SlotListMessage;

    let mut app = home_app();
    app.current_view = View::Albums;
    app.library.albums.set_from_vec(
        (0..50)
            .map(|i| make_album(&format!("a{i}"), &format!("Album {i}"), "Artist"))
            .collect(),
    );
    let _ = app.handle_albums(crate::views::AlbumsMessage::SlotList(
        crate::widgets::SlotListPageMessage::SetOffset(5, iced::keyboard::Modifiers::default()),
    ));
    let _ = app.handle_albums(crate::views::AlbumsMessage::SlotList(
        crate::widgets::SlotListPageMessage::ScrollSeek(25),
    ));
    let gen_id = app.albums_page.common.slot_list.scroll_generation_id;

    let _ = app.handle_slot_list_message(SlotListMessage::SeekSettled(View::Albums, gen_id));

    let list = &app.albums_page.common.slot_list;
    assert_eq!(list.selected_offset, Some(25), "the centre row is focused");
    assert_eq!(
        list.selected_indices.iter().copied().collect::<Vec<_>>(),
        [25],
        "and is the only selected row"
    );
}

/// A background reload of an expansion view anchors the viewport on the row
/// it shows, in the flattened list (an expanded album's tracks sit between
/// the albums), not on the album at that index of the album list, which may
/// not exist: the viewport jumped to the last album.
#[test]
fn a_background_reload_keeps_an_expanded_views_viewport() {
    let mut app = home_app();
    app.current_view = View::Albums;
    let albums: Vec<_> = (0..60)
        .map(|i| make_album(&format!("al{i}"), &format!("Album {i}"), "Artist"))
        .collect();
    app.library.albums.set_from_vec(albums.clone());
    expand_albums_with(
        &mut app,
        "al10",
        (0..20)
            .map(|i| make_song(&format!("t{i}"), &format!("Track {i}"), "Artist"))
            .collect(),
    );
    // Flat 70 is album al50 (20 tracks sit above it).
    app.albums_page.common.slot_list.viewport_offset = 70;

    let _ = app.handle_albums_loaded(Ok(albums), 60, true, None, None);

    assert_eq!(app.albums_page.common.slot_list.viewport_offset, 70);
}
