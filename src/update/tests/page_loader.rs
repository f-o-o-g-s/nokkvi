//! Tests for the shared paged-loader dispatch (`Nokkvi::load_paged`).
//!
//! The three paged library views (Albums, Artists, Songs) all funnel through
//! `Nokkvi::load_paged<T: LoaderTarget>` for their initial-load, page-append,
//! and force-load paths. The handler owns the invariant body — page_size +
//! defensive `needs_fetch` gate + `PaginatedFetch` build + debug log +
//! `set_loading(true)` BEFORE dispatch. These tests pin that body's
//! observable contracts so a future refactor can't regress them.
//!
//! Critical invariant (CLAUDE.md gotcha): `set_loading(true)` MUST run
//! before the fetch dispatch. Without this, rapid scroll triggers duplicate
//! fetches — `PagedBuffer::needs_fetch` only returns `None` when `loading`
//! is true, so a second scroll-driven dispatch would pass the gate and
//! enqueue a second in-flight fetch for the same page.
//!
//! Tests run without `app_service` (cf. `test_app()`); `shell_task` returns
//! `Task::none()` in that case but the pre-dispatch state mutations still
//! run synchronously — which is exactly the invariant being pinned.

use crate::test_helpers::*;

// ============================================================================
// Albums paged loader
// ============================================================================

#[test]
fn load_paged_albums_sets_loading_before_dispatch() {
    // The bug-class pin: `set_loading(true)` must flip the loading flag
    // synchronously, BEFORE returning the Task. If a future refactor
    // accidentally moves the flip inside the spawned async closure, rapid
    // scroll will trigger duplicate fetches because `needs_fetch` will see
    // `loading == false` on the second poll.
    let mut app = test_app();
    seed_albums(&mut app, albums_indexed(50));
    // Force a state where `needs_fetch` would return `Some` if checked —
    // viewport near the loaded edge with more on the server.
    app.library.albums.set_first_page(albums_indexed(500), 1000);
    app.albums_page.common.slot_list.viewport_offset = 400;

    assert!(
        !app.library.albums.is_loading(),
        "precondition: buffer not loading"
    );

    let _task = app.handle_albums_load_page(500);

    assert!(
        app.library.albums.is_loading(),
        "set_loading(true) MUST flip the flag synchronously, before the task \
         is spawned — otherwise rapid scroll triggers duplicate fetches"
    );
}

#[test]
fn load_paged_albums_skips_dispatch_when_needs_fetch_returns_none() {
    // Defensive gate: when `offset > 0` and `force == false`, the loader
    // must early-return without flipping `is_loading()` if the buffer is
    // fully loaded (or the viewport is far from the edge). This is the
    // "Phase 5A" gate that catches duplicate dispatches racing past the
    // upstream `needs_fetch` check at the action site.
    let mut app = test_app();
    // Fully-loaded buffer → `needs_fetch` returns None unconditionally.
    seed_albums(&mut app, albums_indexed(50));
    app.albums_page.common.slot_list.viewport_offset = 0;

    let _task = app.handle_albums_load_page(50);

    assert!(
        !app.library.albums.is_loading(),
        "fully-loaded buffer + offset > 0 must not flip set_loading — the \
         defensive gate caught the redundant dispatch"
    );
}

#[test]
fn load_paged_albums_force_bypasses_needs_fetch_gate() {
    // The find-and-expand chain uses `force_load_albums_page` to walk the
    // entire library while the viewport stays at 0; the scroll-edge gate
    // would otherwise short-circuit every page after the first.
    let mut app = test_app();
    seed_albums(&mut app, albums_indexed(50));
    app.albums_page.common.slot_list.viewport_offset = 0;

    let _task = app.force_load_albums_page(50);

    assert!(
        app.library.albums.is_loading(),
        "force_load_albums_page MUST bypass the needs_fetch gate so the \
         find-and-expand chain can page through the whole library"
    );
}

#[test]
fn load_paged_albums_offset_zero_always_dispatches() {
    // Initial loads (offset == 0) always proceed — sort/search changes need
    // a fresh page even when the buffer is fully loaded. The defensive gate
    // explicitly carves this out (`offset > 0 && ...`).
    let mut app = test_app();
    // Fully-loaded buffer that would otherwise block a page-load.
    seed_albums(&mut app, albums_indexed(50));
    app.albums_page.common.slot_list.viewport_offset = 0;

    // `handle_load_albums` is the offset == 0 path.
    let _task = app.handle_load_albums(None);

    assert!(
        app.library.albums.is_loading(),
        "offset == 0 (initial load / sort change / search change) MUST \
         always dispatch even when the buffer is fully loaded"
    );
}

// ============================================================================
// Cross-entity invariant pins
// ============================================================================
//
// The same set_loading-before-dispatch invariant binds the Artists and Songs
// loaders. One pin per entity proves the trait dispatch reaches all three.

#[test]
fn load_paged_artists_sets_loading_before_dispatch() {
    let mut app = test_app();
    app.library.artists.set_first_page(
        (0..500)
            .map(|i| make_artist(&format!("ar{i}"), "n"))
            .collect(),
        1000,
    );
    app.artists_page.common.slot_list.viewport_offset = 400;

    let _task = app.handle_artists_load_page(500);

    assert!(
        app.library.artists.is_loading(),
        "Artists loader must flip set_loading(true) before dispatch — the \
         shared load_paged body owns this invariant for every paged entity"
    );
}

#[test]
fn load_paged_songs_sets_loading_before_dispatch() {
    let mut app = test_app();
    app.library.songs.set_first_page(
        (0..500)
            .map(|i| make_song(&format!("s{i}"), "t", "a"))
            .collect(),
        1000,
    );
    app.songs_page.common.slot_list.viewport_offset = 400;

    let _task = app.handle_songs_load_page(500);

    assert!(
        app.library.songs.is_loading(),
        "Songs loader must flip set_loading(true) before dispatch — the \
         shared load_paged body owns this invariant for every paged entity"
    );
}

// ============================================================================
// prefetch_and_maybe_load_next_page (loader_target.rs)
// ============================================================================
//
// The shared tail used by every paged view's LoadLargeArtwork action: prefetch
// the viewport's mini artwork and chain a page-load if scrolling near the
// loaded edge. Tests assert the load-page chain trigger (the user-observable
// scroll-edge behavior); without `app_service` the prefetch helpers
// short-circuit to empty Vecs, so we pin the needs_fetch chain.

#[test]
fn prefetch_and_maybe_load_next_page_chains_load_page_when_near_edge() {
    use crate::update::AlbumsTarget;

    let mut app = test_app();
    // Buffer reports 500 loaded of 1000 total → needs_fetch will fire when
    // viewport is near the loaded edge.
    app.library.albums.set_first_page(albums_indexed(500), 1000);
    app.albums_page.common.slot_list.viewport_offset = 480;

    // Use a sentinel closure so we can observe whether the load_page chain
    // fired. The `load_page` closure receives `&mut Self` + `offset`; the
    // helper invokes it exactly when needs_fetch returns Some.
    let mut chain_offset: Option<usize> = None;
    let _tasks = app.prefetch_and_maybe_load_next_page::<AlbumsTarget>(|_app, offset| {
        chain_offset = Some(offset);
        iced::Task::none()
    });

    assert!(
        chain_offset.is_some(),
        "needs_fetch should have fired the load_page chain when viewport is near loaded edge"
    );
}

#[test]
fn prefetch_and_maybe_load_next_page_skips_load_page_when_fully_loaded() {
    use crate::update::AlbumsTarget;

    let mut app = test_app();
    // Fully-loaded buffer: 50 of 50 total → needs_fetch always returns None.
    seed_albums(&mut app, albums_indexed(50));
    app.albums_page.common.slot_list.viewport_offset = 0;

    let mut chain_fired = false;
    let _tasks = app.prefetch_and_maybe_load_next_page::<AlbumsTarget>(|_app, _offset| {
        chain_fired = true;
        iced::Task::none()
    });

    assert!(
        !chain_fired,
        "fully-loaded buffer must not chain a page-load — needs_fetch returns None"
    );
}

// ============================================================================
// pin_after_load (loader_target.rs)
// ============================================================================
//
// Common helper for the 3 set_children-triggering load handlers (Albums
// TracksLoaded, Artists/Genres AlbumsLoaded) that need to re-pin the
// find-and-expand chain's intended highlight after the page's `update`
// clears `selected_offset`. Tests pin the 4 observable contracts:
// 1. Match + position-found → pin fires + pending_top_pin clears.
// 2. Match + position-miss → no pin, no clear.
// 3. No-match (kind/id) → no pin, no clear.
// 4. No pin set → no-op.

#[test]
fn pin_after_load_clears_pin_on_match() {
    let mut app = test_app();
    seed_albums(&mut app, albums_indexed(3));
    app.pending_expand.top_pin = Some(crate::state::PendingTopPin::Album("a2".to_string()));

    app.pin_after_load(
        "a2",
        |pin, id| matches!(pin, crate::state::PendingTopPin::Album(p) if p == id),
        |app, id| app.library.albums.iter().position(|a| a.id == id),
        |app, _idx| {
            // No-op for the test; we observe pending_top_pin clearing.
            // `pin_after_load` must have called this — which it can't if it
            // bailed early. The clear-state assertion below proves it ran.
            let _ = app;
        },
    );

    assert!(
        app.pending_expand.top_pin.is_none(),
        "matching pin must be consumed after the pin fn runs"
    );
}

#[test]
fn pin_after_load_preserves_pin_on_kind_mismatch() {
    // Pin is an Album but the matches_pin closure looks for Genre — no fire.
    let mut app = test_app();
    seed_albums(&mut app, albums_indexed(3));
    app.pending_expand.top_pin = Some(crate::state::PendingTopPin::Album("a2".to_string()));

    let mut pin_called = false;
    app.pin_after_load(
        "a2",
        // Mismatched kind: looking for Genre, pin is Album → never matches.
        |pin, id| matches!(pin, crate::state::PendingTopPin::Genre(p) if p == id),
        |app, id| app.library.albums.iter().position(|a| a.id == id),
        |_app, _idx| {
            pin_called = true;
        },
    );

    assert!(!pin_called, "pin fn must not run when kinds disagree");
    assert!(
        app.pending_expand.top_pin.is_some(),
        "pin must NOT be cleared on kind mismatch"
    );
}

#[test]
fn pin_after_load_preserves_pin_on_position_miss() {
    // Match on kind+id, but find_position returns None → pin survives so
    // a subsequent load with the same id can still resolve it.
    let mut app = test_app();
    seed_albums(&mut app, albums_indexed(3)); // a0..a2
    app.pending_expand.top_pin = Some(crate::state::PendingTopPin::Album("missing".to_string()));

    let mut pin_called = false;
    app.pin_after_load(
        "missing",
        |pin, id| matches!(pin, crate::state::PendingTopPin::Album(p) if p == id),
        |app, id| app.library.albums.iter().position(|a| a.id == id),
        |_app, _idx| {
            pin_called = true;
        },
    );

    assert!(!pin_called, "pin fn must not run on position miss");
    assert!(
        app.pending_expand.top_pin.is_some(),
        "pin must survive a position miss so the next load can resolve it"
    );
}

#[test]
fn pin_after_load_no_op_when_no_pin_set() {
    let mut app = test_app();
    seed_albums(&mut app, albums_indexed(3));
    assert!(app.pending_expand.top_pin.is_none(), "precondition: no pin");

    let mut pin_called = false;
    app.pin_after_load(
        "a2",
        |pin, id| matches!(pin, crate::state::PendingTopPin::Album(p) if p == id),
        |app, id| app.library.albums.iter().position(|a| a.id == id),
        |_app, _idx| {
            pin_called = true;
        },
    );

    assert!(
        !pin_called,
        "pin fn must not run when pending_top_pin is None"
    );
}

#[test]
fn prefetch_and_maybe_load_next_page_skips_load_page_when_library_empty() {
    use crate::update::SongsTarget;

    let mut app = test_app();
    // Empty library — needs_fetch can't meaningfully apply; the helper's
    // `is_empty()` guard skips the chain entirely.
    assert_eq!(app.library.songs.len(), 0);

    let mut chain_fired = false;
    let _tasks = app.prefetch_and_maybe_load_next_page::<SongsTarget>(|_app, _offset| {
        chain_fired = true;
        iced::Task::none()
    });

    assert!(
        !chain_fired,
        "empty library must not chain a page-load — the is_empty() guard fires first"
    );
}

// ============================================================================
// apply_viewport_on_load: background reload clears stale multi-selection (N6)
// ============================================================================
//
// `selected_indices` (BTreeSet<usize>) stores ABSOLUTE positional indices.
// `set_first_page` wholesale-replaces the buffer, so an SSE-driven background
// reload can reorder / replace membership — retained in-range indices then
// point at DIFFERENT songs, and a later batch op (Add to Queue / Play / Add
// to Playlist) resolves them positionally, silently targeting the wrong
// songs. The old background branch only ran `retain(|&i| i < new_len)`, which
// guards the out-of-range case but not the wrong-target case. Matching the
// foreground branch and the queue precedent (gotchas/queue.md), clear both
// `selected_indices` and `anchor_index` on background reload too.

#[test]
fn apply_viewport_on_load_background_clears_stale_multiselection() {
    use crate::update::SongsTarget;

    let mut app = test_app();
    seed_songs(&mut app, songs_indexed(3));
    app.songs_page.common.slot_list.selected_indices = [0usize, 1, 2].into_iter().collect();
    app.songs_page.common.slot_list.anchor_index = Some(0);

    // Content-replacing background reload: same length, entirely new ids.
    let _ = app.handle_loaded_with::<SongsTarget>(
        Ok(vec![
            make_song("sX", "X", "a"),
            make_song("sY", "Y", "a"),
            make_song("sZ", "Z", "a"),
        ]),
        3,
        /* background = */ true,
        Some("sX".into()),
        None,
    );

    assert!(
        app.songs_page.common.slot_list.selected_indices.is_empty(),
        "background reload must clear the stale multi-selection (retained \
         absolute indices would point at different songs after the swap)"
    );
    assert!(
        app.songs_page.common.slot_list.anchor_index.is_none(),
        "background reload must also clear anchor_index, matching the \
         foreground branch and the queue precedent"
    );
}

// ============================================================================
// Chunked first page (loader_target.rs)
// ============================================================================
//
// A paged view's first page arrives as chunks instead of one atomic swap:
// `PagedLoad::First` fetches one chunk (`chunk_rows`), and each landing
// chains the next while the buffer holds fewer rows than `library_page_size`
// and the server has more. The list grows in as the chunks land — the first
// paint waits on a chunk-sized query, not the whole page. The tests pin the
// chain's observable contracts: the continuation dispatch after a partial
// landing, both stop conditions, the epoch guard against a replaced list,
// and the error path. Tests run without `app_service`, so the chained
// dispatches are `Task::none()` — but `load_paged`'s pre-dispatch loading
// flip runs synchronously, which is exactly what the chain is observed by.

#[test]
fn chunk_rows_is_a_fifth_of_the_page_never_under_100() {
    use crate::update::loader_target::chunk_rows;
    // Default (500): five chunks of 100.
    assert_eq!(chunk_rows(500, 0), 100);
    // Mid-fill: a full chunk.
    assert_eq!(chunk_rows(500, 400), 100);
    // Clamped so the fill never overshoots the page.
    assert_eq!(chunk_rows(500, 450), 50);
    // Small (100): one chunk — a 100-row page is not chopped.
    assert_eq!(chunk_rows(100, 0), 100);
    // Large / Massive: still five chunks.
    assert_eq!(chunk_rows(1000, 0), 200);
    assert_eq!(chunk_rows(5000, 0), 1000);
}

#[test]
fn foreground_first_load_chains_the_next_chunk() {
    let mut app = test_app();
    let _ = app.handle_load_albums(None);
    assert!(
        app.library.albums.is_loading(),
        "precondition: the first load covers the rows"
    );

    // Chunk 0 lands: 100 of 1000 on the server.
    let _ = app.handle_albums_loaded(Ok(albums_indexed(100)), 1000, false, None, None);
    assert_eq!(app.library.albums.loaded_count(), 100);
    assert!(
        !app.library.albums.shows_loading(),
        "the chunk's rows are on screen — the fill must not re-cover them"
    );
    assert!(
        app.library.albums.is_loading(),
        "the next chunk must be chained while the buffer holds fewer rows \
         than the page size and the server has more"
    );
}

#[test]
fn chunk_chain_stops_at_the_page_size() {
    let mut app = test_app();
    let _ = app.handle_load_albums(None);
    let _ = app.handle_albums_loaded(Ok(albums_indexed(100)), 1000, false, None, None);
    // Chunks land until the buffer holds the full page (500 on the default).
    for _ in 0..4 {
        let slot = app
            .library
            .albums
            .page_slot(app.library.albums.loaded_count());
        let _ = app.handle_albums_page_loaded(slot, Ok(albums_indexed(100)), 1000);
    }
    assert_eq!(app.library.albums.loaded_count(), 500);
    assert!(
        !app.library.albums.is_loading(),
        "the fill stops at the page size — scroll-driven pages take over from there"
    );
}

#[test]
fn chunk_chain_stops_when_fully_loaded() {
    let mut app = test_app();
    let _ = app.handle_load_albums(None);
    let _ = app.handle_albums_loaded(Ok(albums_indexed(100)), 250, false, None, None);
    assert!(app.library.albums.is_loading());
    let slot = app.library.albums.page_slot(100);
    let _ = app.handle_albums_page_loaded(slot, Ok(albums_indexed(100)), 250);
    assert_eq!(app.library.albums.loaded_count(), 200);
    assert!(app.library.albums.is_loading());
    // The last chunk is the remainder: 50 of the 250.
    let slot = app.library.albums.page_slot(200);
    let _ = app.handle_albums_page_loaded(slot, Ok(albums_indexed(50)), 250);
    assert_eq!(app.library.albums.loaded_count(), 250);
    assert!(
        !app.library.albums.is_loading(),
        "a fully loaded buffer chains no more chunks"
    );
}

#[test]
fn small_page_size_does_not_chunk_the_first_load() {
    let mut app = test_app();
    app.settings.library_page_size = nokkvi_data::types::player_settings::LibraryPageSize::Small;
    let _ = app.handle_load_albums(None);
    let _ = app.handle_albums_loaded(Ok(albums_indexed(100)), 1000, false, None, None);
    assert_eq!(app.library.albums.loaded_count(), 100);
    assert!(
        !app.library.albums.is_loading(),
        "a 100-row page is one chunk — the fill must not chain past the page size"
    );
}

#[test]
fn stale_chunk_is_dropped_after_the_list_is_replaced() {
    let mut app = test_app();
    let _ = app.handle_load_albums(None);
    let _ = app.handle_albums_loaded(Ok(albums_indexed(100)), 1000, false, None, None);
    // The chunk the fill chained, asked for on the old list.
    let stale_slot = app.library.albums.page_slot(100);
    // A newer list-replacing load (sort / search) lands over the fill.
    let _ = app.handle_load_albums(None);
    let _ = app.handle_albums_loaded(Ok(albums_indexed(30)), 1000, false, None, None);
    assert_eq!(app.library.albums.loaded_count(), 30);
    // The old chunk lands: the epoch guard must drop it, not append over the
    // rows of the list it was no longer a part of.
    let _ = app.handle_albums_page_loaded(stale_slot, Ok(albums_indexed(100)), 1000);
    assert_eq!(
        app.library.albums.loaded_count(),
        30,
        "a chunk of the replaced list must not append over the new one"
    );
}

#[test]
fn chunk_error_stops_the_fill() {
    let mut app = test_app();
    let _ = app.handle_load_albums(None);
    let _ = app.handle_albums_loaded(Ok(albums_indexed(100)), 1000, false, None, None);
    let slot = app.library.albums.page_slot(100);
    let _ = app.handle_albums_page_loaded(slot, Err("boom".to_string()), 1000);
    assert_eq!(app.library.albums.loaded_count(), 100);
    assert!(
        !app.library.albums.is_loading(),
        "a failed chunk clears the loading flag and chains nothing more"
    );
}

#[test]
fn songs_first_load_chains_the_next_chunk() {
    let mut app = test_app();
    let _ = app.handle_load_songs(None);
    let _ = app.handle_songs_loaded(Ok(songs_indexed(100)), 1000, false, None, None);
    assert_eq!(app.library.songs.loaded_count(), 100);
    assert!(
        app.library.songs.is_loading(),
        "Songs chains its first page's next chunk like Albums does"
    );
}

#[test]
fn artists_first_load_chains_the_next_chunk() {
    let mut app = test_app();
    let _ = app.handle_load_artists(None);
    let _ = app.handle_artists_loaded(Ok(artists_indexed(100)), 1000, false, None, None);
    assert_eq!(app.library.artists.loaded_count(), 100);
    assert!(
        app.library.artists.is_loading(),
        "Artists chains its first page's next chunk like Albums does"
    );
}

#[test]
fn apply_viewport_on_load_foreground_clears_anchor_index() {
    use crate::update::SongsTarget;

    // Foreground reload already cleared selected_indices; pin that it now also
    // clears anchor_index (the latent inconsistency the queue path lacked).
    let mut app = test_app();
    seed_songs(&mut app, songs_indexed(3));
    app.songs_page.common.slot_list.selected_indices = [0usize, 2].into_iter().collect();
    app.songs_page.common.slot_list.anchor_index = Some(2);

    let _ = app.handle_loaded_with::<SongsTarget>(
        Ok(vec![
            make_song("s0", "Song 0", "Artist"),
            make_song("s1", "Song 1", "Artist"),
            make_song("s2", "Song 2", "Artist"),
        ]),
        3,
        /* background = */ false,
        None,
        None,
    );

    assert!(
        app.songs_page.common.slot_list.selected_indices.is_empty(),
        "foreground reload must clear the multi-selection"
    );
    assert!(
        app.songs_page.common.slot_list.anchor_index.is_none(),
        "foreground reload must clear anchor_index"
    );
}
