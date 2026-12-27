//! Tests for queue sort, removal, and multi-select update handlers.

use crate::test_helpers::*;

// ============================================================================
// "Playing From" strip quad cover (app_view.rs)
// ============================================================================

fn blank_handle() -> iced::widget::image::Handle {
    iced::widget::image::Handle::from_bytes(Vec::<u8>::new())
}

/// Activate a playlist context with a queue whose rows span the given albums
/// (one song per album, `make_queue_song` keys album ids as `album_<song
/// id>`). The strip quad snapshot is NOT taken — tests arrange the queue
/// first, then call `snapshot_strip_quad_ids()` to freeze.
fn app_with_active_playlist_queue(song_ids: &[&str]) -> crate::Nokkvi {
    let mut app = test_app();
    app.active_playlist_info = Some(crate::state::ActivePlaylistContext::minimal(
        "pl-1".to_string(),
        "Mix".to_string(),
        String::new(),
    ));
    app.library.queue_songs = song_ids
        .iter()
        .map(|id| make_queue_song(id, "Title", "Artist", "Album"))
        .collect();
    app
}

/// The strip's frozen quad tiles are fetched when cold, once, and the claim
/// holds them while they load. The prefetch once claimed its ids BEFORE
/// handing the in-flight set to the planner, which skips claimed ids, so it
/// never planned a fetch and the tiles came only from the viewport.
#[tokio::test]
async fn strip_quad_prefetch_fetches_cold_frozen_tiles_once() {
    let (mut app, db_path) = super::library::test_app_with_shell().await;
    app.active_playlist_info = Some(crate::state::ActivePlaylistContext::minimal(
        "pl-1".to_string(),
        "Mix".to_string(),
        String::new(),
    ));
    app.library.queue_songs = ["s1", "s2"]
        .iter()
        .map(|id| {
            let mut song = make_queue_song(id, "Title", "Artist", "Album");
            song.artwork_url = format!("http://srv/art/album_{id}");
            song
        })
        .collect();
    app.snapshot_strip_quad_ids();

    assert_eq!(app.strip_quad_prefetch_tasks().len(), 2, "cold tiles fetch");
    assert!(
        app.strip_quad_prefetch_tasks().is_empty(),
        "a second pass while they load requests nothing"
    );

    drop(app);
    let _ = std::fs::remove_file(&db_path);
}

#[test]
fn strip_quad_none_without_active_playlist() {
    let mut app = app_with_active_playlist_queue(&["s1", "s2", "s3", "s4"]);
    app.snapshot_strip_quad_ids();
    for s in &["s1", "s2", "s3", "s4"] {
        app.artwork
            .album_art
            .put(format!("album_{s}"), blank_handle());
    }
    app.active_playlist_info = None;

    assert!(app.active_playlist_strip_quad().is_none());
}

#[test]
fn strip_quad_resolves_first_four_distinct_queue_albums() {
    let mut app = app_with_active_playlist_queue(&["s1", "s2", "s3", "s4", "s5"]);
    // A repeated album in the leading rows must not consume a quad slot.
    app.library.queue_songs[1].album_id = "album_s1".to_string();
    app.snapshot_strip_quad_ids();
    for s in &["s1", "s3", "s4", "s5"] {
        app.artwork
            .album_art
            .put(format!("album_{s}"), blank_handle());
    }
    // The quad reads the snapshot, not the rendered list — an active search
    // that matches nothing must not blank the strip cover.
    app.queue_page.common.search_query = "no-match".to_string();

    let tiles = app
        .active_playlist_strip_quad()
        .expect("4 distinct cached albums resolve");
    assert_eq!(tiles.len(), 4);
}

#[test]
fn strip_quad_none_when_queue_spans_one_album() {
    let mut app = app_with_active_playlist_queue(&["s1", "s2", "s3"]);
    for song in app.library.queue_songs.iter_mut() {
        song.album_id = "album_s1".to_string();
    }
    app.snapshot_strip_quad_ids();
    app.artwork
        .album_art
        .put("album_s1".to_string(), blank_handle());

    assert!(app.active_playlist_strip_quad().is_none());
}

#[test]
fn strip_quad_none_while_any_tile_cold() {
    let mut app = app_with_active_playlist_queue(&["s1", "s2"]);
    app.snapshot_strip_quad_ids();
    app.artwork
        .album_art
        .put("album_s1".to_string(), blank_handle());

    assert!(app.active_playlist_strip_quad().is_none());
}

/// Queue mutations after the freeze (consume advance, sort, play-next
/// insertions) must not morph the strip quad's identity.
#[test]
fn strip_quad_identity_frozen_across_queue_mutations() {
    let mut app = app_with_active_playlist_queue(&["s1", "s2", "s3", "s4"]);
    app.snapshot_strip_quad_ids();
    let frozen = app.strip_quad_album_ids.clone();
    for s in &["s1", "s2", "s3", "s4"] {
        app.artwork
            .album_art
            .put(format!("album_{s}"), blank_handle());
    }

    // Simulate a consume-mode reload with a foreign play-next insertion: the
    // queue head now leads with different albums.
    app.library.queue_songs = ["s9", "s8", "s3", "s4"]
        .iter()
        .map(|id| make_queue_song(id, "Title", "Artist", "Album"))
        .collect();

    assert_eq!(app.strip_quad_album_ids, frozen);
    let tiles = app
        .active_playlist_strip_quad()
        .expect("frozen ids keep resolving after queue mutation");
    assert_eq!(tiles.len(), 4);
}

// ============================================================================
// "Playing From" strip — quick-save gate for smart playlists (app_view.rs)
//
// `active_playlist_is_smart` drives whether the strip renders its quick-save
// button: a smart playlist's tracks are rules-derived, so saving the queue
// over it is meaningless. It resolves the freshest signal — the live library
// row first, then the play-time context flag — mirroring the Edit-from-queue
// precedence so the save and edit buttons agree.
// ============================================================================

/// Minimal library playlist row — only `id` and `is_smart` matter to
/// `active_playlist_is_smart`; every other field is a neutral placeholder.
fn playlist_lib_row(
    id: &str,
    is_smart: bool,
) -> nokkvi_data::backend::playlists::PlaylistUIViewData {
    nokkvi_data::backend::playlists::PlaylistUIViewData {
        is_starred: false,
        rating: None,
        id: id.to_string(),
        name: "Row".to_string(),
        comment: String::new(),
        duration: 0.0,
        song_count: 0,
        owner_name: String::new(),
        public: false,
        updated_at: String::new(),
        artwork_album_ids: vec![],
        uploaded_image: None,
        is_smart,
        rules: None,
        evaluated_at: None,
        is_file_backed: false,
        sync: false,
        owner_id: String::new(),
        searchable_lower: String::new(),
        image: Default::default(),
    }
}

/// A minimal active-playlist context (id `pl-1`) with the smartness flag set.
fn active_ctx(smart: Option<bool>) -> crate::state::ActivePlaylistContext {
    let mut ctx =
        crate::state::ActivePlaylistContext::minimal("pl-1".into(), "Mix".into(), String::new());
    ctx.smart = smart;
    ctx
}

#[test]
fn active_playlist_is_smart_false_without_active_playlist() {
    let mut app = test_app();
    app.active_playlist_info = None;
    assert!(!app.active_playlist_is_smart());
}

#[test]
fn active_playlist_is_smart_reads_context_flag_when_no_library_row() {
    // Played straight from the Playlists view: the context carries the flag,
    // no library-row lookup needed.
    let mut app = test_app();
    app.active_playlist_info = Some(active_ctx(Some(true)));
    assert!(app.active_playlist_is_smart());

    app.active_playlist_info = Some(active_ctx(Some(false)));
    assert!(!app.active_playlist_is_smart());
}

#[test]
fn active_playlist_is_smart_false_when_smartness_unknown() {
    // Restored / minimal context (smart: None) whose playlists list has not
    // reloaded yet: keep the save affordance until a definite signal arrives.
    let mut app = test_app();
    app.active_playlist_info = Some(active_ctx(None));
    assert!(!app.active_playlist_is_smart());
}

#[test]
fn active_playlist_is_smart_upgrades_unknown_from_library_row() {
    // The freshest signal — the live library row — resolves the None window.
    let mut app = test_app();
    app.active_playlist_info = Some(active_ctx(None));
    app.library
        .playlists
        .set_from_vec(vec![playlist_lib_row("pl-1", true)]);
    assert!(app.active_playlist_is_smart());
}

#[test]
fn active_playlist_is_smart_library_row_overrides_stale_context() {
    // A library row that says "not smart" wins over a stale context flag — the
    // save button must not stay hidden when the fresh signal disagrees.
    let mut app = test_app();
    app.active_playlist_info = Some(active_ctx(Some(true)));
    app.library
        .playlists
        .set_from_vec(vec![playlist_lib_row("pl-1", false)]);
    assert!(!app.active_playlist_is_smart());
}

// ============================================================================
// "Playing From" strip — the playlist's uploaded cover (app_view.rs,
// playlist_artwork.rs)
//
// A playlist with an uploaded image shows that image everywhere else; the strip
// must too, over its album quad. The library row's `uploaded_image` is the
// authority, the play-time context flag stands in until the row loads.
// ============================================================================

/// Library row for `pl-1` with an uploaded cover.
fn uploaded_row() -> nokkvi_data::backend::playlists::PlaylistUIViewData {
    let mut row = playlist_lib_row("pl-1", true);
    row.uploaded_image = Some("pl-1".to_string());
    row.updated_at = "2026-10-08T10:00:00Z".to_string();
    row
}

/// Active `pl-1` context with every quad tile cached, so a regression that
/// falls back to the quad is visible.
fn app_with_warm_strip_quad() -> crate::Nokkvi {
    let mut app = app_with_active_playlist_queue(&["s1", "s2", "s3", "s4"]);
    app.snapshot_strip_quad_ids();
    for s in &["s1", "s2", "s3", "s4"] {
        app.artwork
            .album_art
            .put(format!("album_{s}"), blank_handle());
    }
    app
}

#[test]
fn strip_shows_the_uploaded_cover_when_the_row_has_one() {
    let mut app = app_with_warm_strip_quad();
    app.library.playlists.set_from_vec(vec![uploaded_row()]);
    app.artwork
        .playlist_custom_art
        .put("pl-1".to_string(), blank_handle());

    assert!(app.active_playlist_custom_cover().is_some());
}

#[test]
fn strip_ignores_a_cached_cover_the_row_no_longer_has() {
    // Reset elsewhere: the row says no upload, so a leftover cache entry must
    // not keep showing.
    let mut app = app_with_warm_strip_quad();
    app.library
        .playlists
        .set_from_vec(vec![playlist_lib_row("pl-1", true)]);
    app.artwork
        .playlist_custom_art
        .put("pl-1".to_string(), blank_handle());

    assert!(app.active_playlist_custom_cover().is_none());
}

#[test]
fn strip_uses_the_play_time_flag_until_the_row_loads() {
    // Played from Harbour: the context knows about the upload, the library
    // list has not loaded.
    let mut app = app_with_warm_strip_quad();
    if let Some(ctx) = app.active_playlist_info.as_mut() {
        ctx.custom_cover = Some(true);
    }
    app.artwork
        .playlist_custom_art
        .put("pl-1".to_string(), blank_handle());

    assert!(app.active_playlist_custom_cover().is_some());
}

#[test]
fn strip_fetches_the_uploaded_cover_when_it_is_cold() {
    let mut app = app_with_warm_strip_quad();
    app.library.playlists.set_from_vec(vec![uploaded_row()]);

    let (id, version) = app
        .active_playlist_custom_cover_to_fetch()
        .expect("a cold uploaded cover is fetched");
    assert_eq!(id, "pl-1");
    assert_eq!(version.as_deref(), Some("2026-10-08T10:00:00Z"));
}

#[test]
fn strip_fetch_uses_the_play_time_flag_until_the_row_loads() {
    let mut app = app_with_warm_strip_quad();
    if let Some(ctx) = app.active_playlist_info.as_mut() {
        ctx.custom_cover = Some(true);
    }

    assert!(app.active_playlist_custom_cover_to_fetch().is_some());
}

#[test]
fn strip_fetch_skips_warm_in_flight_and_upload_free_playlists() {
    // Warm at the row's version.
    let mut app = app_with_warm_strip_quad();
    app.library.playlists.set_from_vec(vec![uploaded_row()]);
    app.artwork
        .playlist_custom_art
        .put("pl-1".to_string(), blank_handle());
    app.artwork
        .playlist_custom_art_versions
        .insert("pl-1".to_string(), Some("2026-10-08T10:00:00Z".to_string()));
    assert!(app.active_playlist_custom_cover_to_fetch().is_none());

    // Already in flight.
    let mut app = app_with_warm_strip_quad();
    app.library.playlists.set_from_vec(vec![uploaded_row()]);
    app.artwork
        .playlist_custom_art_pending
        .claim("pl-1".to_string(), ());
    assert!(app.active_playlist_custom_cover_to_fetch().is_none());

    // No upload at all (context flag unknown, row says none).
    let mut app = app_with_warm_strip_quad();
    app.library
        .playlists
        .set_from_vec(vec![playlist_lib_row("pl-1", true)]);
    assert!(app.active_playlist_custom_cover_to_fetch().is_none());
}

/// `handle_queue_loaded` freezes the snapshot only while it is empty — the
/// first queue for a context wins; later reloads leave it alone.
#[test]
fn queue_loaded_freezes_strip_quad_ids_once() {
    let mut app = test_app();
    app.active_playlist_info = Some(crate::state::ActivePlaylistContext::minimal(
        "pl-1".to_string(),
        "Mix".to_string(),
        String::new(),
    ));

    let first: Vec<_> = ["s1", "s2"]
        .iter()
        .map(|id| make_queue_song(id, "Title", "Artist", "Album"))
        .collect();
    let _ = app.handle_queue_loaded(Ok(first));
    let frozen = app.strip_quad_album_ids.clone();
    assert_eq!(frozen, vec!["album_s1".to_string(), "album_s2".to_string()]);

    let second: Vec<_> = ["s7", "s8"]
        .iter()
        .map(|id| make_queue_song(id, "Title", "Artist", "Album"))
        .collect();
    let _ = app.handle_queue_loaded(Ok(second));
    assert_eq!(app.strip_quad_album_ids, frozen);
}

/// Clearing the playlist context drops the frozen quad identity with it.
#[test]
fn clear_active_playlist_drops_strip_quad_ids() {
    let mut app = app_with_active_playlist_queue(&["s1", "s2"]);
    app.snapshot_strip_quad_ids();
    assert!(!app.strip_quad_album_ids.is_empty());

    app.clear_active_playlist();

    assert!(app.strip_quad_album_ids.is_empty());
    assert!(app.active_playlist_strip_quad().is_none());
}

// ============================================================================
// Queue Sorting (main.rs)
// ============================================================================

fn make_sorting_queue() -> Vec<nokkvi_data::backend::queue::QueueSongUIViewData> {
    vec![
        make_queue_song_full("s1", "Zebra", "Charlie", "Beta", 3, 240, "Pop"),
        make_queue_song_full("s2", "Alpha", "Alice", "Gamma", 1, 120, "Rock"),
        make_queue_song_full("s3", "Mango", "Bob", "Alpha", 2, 180, "Jazz"),
    ]
}

#[test]
fn sort_queue_by_title_ascending() {
    let mut app = test_app();
    app.library.queue_songs = make_sorting_queue().into();
    app.queue_page.queue_sort_mode = nokkvi_data::types::queue_sort_mode::QueueSortMode::Title;
    app.queue_page.common.sort_ascending = true;

    app.sort_queue_songs();

    let titles: Vec<&str> = app
        .library
        .queue_songs
        .iter()
        .map(|s| s.title.as_str())
        .collect();
    assert_eq!(titles, vec!["Alpha", "Mango", "Zebra"]);
}

/// With the playing song queued twice, a sort centres the copy that plays,
/// not the first row that holds the song.
#[test]
fn a_sort_centres_the_playing_copy_of_a_song_queued_twice() {
    use nokkvi_data::types::queue_sort_mode::QueueSortMode;
    let mut app = test_app();
    app.library.queue_songs = vec![
        make_queue_song_full("a", "Same", "Artist", "Album", 1, 100, "Pop"),
        make_queue_song_full("b", "Other", "Artist", "Album", 2, 200, "Pop"),
        make_queue_song_full("a", "Same", "Artist", "Album", 1, 100, "Pop"),
        make_queue_song_full("c", "Third", "Artist", "Album", 3, 300, "Pop"),
    ]
    .into();
    let playing = app.library.queue_songs[2].entry_id;
    app.scrobble.tracked_song_id = Some("a".to_string());
    app.queue_current.entry_id = Some(playing);
    app.queue_page.queue_sort_mode = QueueSortMode::Title;
    app.queue_page.common.sort_ascending = true;

    app.apply_queue_sort(QueueSortMode::Title, true);

    let rows = &app.library.queue_songs;
    let titles: Vec<&str> = rows.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(titles, ["Other", "Same", "Same", "Third"]);
    let centre = app.queue_page.common.get_center_item_index(rows.len());
    assert_eq!(centre.map(|i| rows[i].entry_id), Some(playing));
}

#[test]
fn sort_queue_by_title_descending() {
    let mut app = test_app();
    app.library.queue_songs = make_sorting_queue().into();
    app.queue_page.queue_sort_mode = nokkvi_data::types::queue_sort_mode::QueueSortMode::Title;
    app.queue_page.common.sort_ascending = false;

    app.sort_queue_songs();

    let titles: Vec<&str> = app
        .library
        .queue_songs
        .iter()
        .map(|s| s.title.as_str())
        .collect();
    assert_eq!(titles, vec!["Zebra", "Mango", "Alpha"]);
}

#[test]
fn sort_queue_by_artist() {
    let mut app = test_app();
    app.library.queue_songs = make_sorting_queue().into();
    app.queue_page.queue_sort_mode = nokkvi_data::types::queue_sort_mode::QueueSortMode::Artist;
    app.queue_page.common.sort_ascending = true;

    app.sort_queue_songs();

    let artists: Vec<&str> = app
        .library
        .queue_songs
        .iter()
        .map(|s| s.artist.as_str())
        .collect();
    assert_eq!(artists, vec!["Alice", "Bob", "Charlie"]);
}

#[test]
fn sort_queue_by_album() {
    let mut app = test_app();
    app.library.queue_songs = make_sorting_queue().into();
    app.queue_page.queue_sort_mode = nokkvi_data::types::queue_sort_mode::QueueSortMode::Album;
    app.queue_page.common.sort_ascending = true;

    app.sort_queue_songs();

    let albums: Vec<&str> = app
        .library
        .queue_songs
        .iter()
        .map(|s| s.album.as_str())
        .collect();
    assert_eq!(albums, vec!["Alpha", "Beta", "Gamma"]);
}

#[test]
fn sort_queue_by_duration() {
    let mut app = test_app();
    app.library.queue_songs = make_sorting_queue().into();
    app.queue_page.queue_sort_mode = nokkvi_data::types::queue_sort_mode::QueueSortMode::Duration;
    app.queue_page.common.sort_ascending = true;

    app.sort_queue_songs();

    let durations: Vec<u32> = app
        .library
        .queue_songs
        .iter()
        .map(|s| s.duration_seconds)
        .collect();
    assert_eq!(durations, vec![120, 180, 240]);
}

#[test]
fn sort_queue_by_genre() {
    let mut app = test_app();
    app.library.queue_songs = make_sorting_queue().into(); // genres: Pop, Rock, Jazz
    app.queue_page.queue_sort_mode = nokkvi_data::types::queue_sort_mode::QueueSortMode::Genre;
    app.queue_page.common.sort_ascending = true;

    app.sort_queue_songs();

    let genres: Vec<&str> = app
        .library
        .queue_songs
        .iter()
        .map(|s| s.genre.as_str())
        .collect();
    assert_eq!(genres, vec!["Jazz", "Pop", "Rock"]);
}

#[test]
fn sort_queue_by_rating() {
    let mut app = test_app();
    let mut songs = make_sorting_queue();
    // s1: rating 3, s2: no rating, s3: rating 5
    songs[0].rating = Some(3);
    songs[1].rating = None;
    songs[2].rating = Some(5);
    app.library.queue_songs = songs.into();
    app.queue_page.queue_sort_mode = nokkvi_data::types::queue_sort_mode::QueueSortMode::Rating;
    app.queue_page.common.sort_ascending = true; // ascending = highest first for rating

    app.sort_queue_songs();

    let ratings: Vec<Option<u32>> = app.library.queue_songs.iter().map(|s| s.rating).collect();
    // Rated items first (5, 3), then unrated (None)
    assert_eq!(ratings, vec![Some(5), Some(3), None]);
}

// Queue Sort Stability (main.rs)
// ============================================================================

#[test]
fn sort_queue_stable_for_equal_values() {
    let mut app = test_app();
    // Three songs with the same artist — stable sort should preserve original order
    app.library.queue_songs = vec![
        make_queue_song_full("s1", "First", "SameArtist", "Album A", 1, 120, "Rock"),
        make_queue_song_full("s2", "Second", "SameArtist", "Album B", 2, 180, "Pop"),
        make_queue_song_full("s3", "Third", "SameArtist", "Album C", 3, 240, "Jazz"),
    ]
    .into();
    app.queue_page.queue_sort_mode = nokkvi_data::types::queue_sort_mode::QueueSortMode::Artist;
    app.queue_page.common.sort_ascending = true;

    app.sort_queue_songs();

    let ids: Vec<&str> = app
        .library
        .queue_songs
        .iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(
        ids,
        vec!["s1", "s2", "s3"],
        "stable sort should preserve insertion order for equal artists"
    );
}

/// Rows that tie under a sort keep their queue order in BOTH directions,
/// as the backend's physical sort leaves them (the parity test in the data
/// crate pins the two together). The UI used to sort ascending and then
/// reverse for a descending sort, which flipped every run of ties: under
/// Rating descending (lowest first) a queue's unrated block showed its last
/// song on top, Enter played it, the play changed the backend's index, and
/// the reload that follows put the block back in queue order, so the song
/// just played jumped to the bottom of the block. Each field takes two
/// values over two interleaved groups; under Title they also differ in case
/// only, which ties too, and under any other field they run against the queue
/// order, so a tie settled by title shows.
#[test]
fn sort_queue_keeps_tied_rows_in_queue_order_in_both_directions() {
    use nokkvi_data::types::queue_sort_mode::QueueSortMode;

    let queue = |mode| {
        ["a", "b", "c", "d", "e", "f"]
            .into_iter()
            .enumerate()
            .map(|(i, id)| {
                let first_group = i % 2 == 0;
                let title = match i {
                    _ if mode != QueueSortMode::Title => ["6", "5", "4", "3", "2", "1"][i],
                    0 => "Same",
                    2 => "SAME",
                    4 => "same",
                    _ => "Other",
                };
                let mut song = make_queue_song_full(
                    id,
                    title,
                    if first_group { "Xavier" } else { "Yara" },
                    if first_group { "One" } else { "Two" },
                    i as i32 + 1,
                    if first_group { 200 } else { 100 },
                    if first_group { "Rock" } else { "Jazz" },
                );
                song.rating = (!first_group).then_some(3);
                song.play_count = (!first_group).then_some(5);
                song
            })
            .collect::<Vec<_>>()
    };

    let deterministic = [
        QueueSortMode::Title,
        QueueSortMode::Artist,
        QueueSortMode::Album,
        QueueSortMode::Genre,
        QueueSortMode::Duration,
        QueueSortMode::Rating,
        QueueSortMode::MostPlayed,
    ];
    for mode in deterministic {
        for ascending in [true, false] {
            let mut app = test_app();
            app.library.queue_songs = queue(mode).into();
            app.queue_page.queue_sort_mode = mode;
            app.queue_page.common.sort_ascending = ascending;

            app.sort_queue_songs();

            let ids: Vec<&str> = app
                .library
                .queue_songs
                .iter()
                .map(|s| s.id.as_str())
                .collect();
            let group = |members: [&str; 3]| -> Vec<&str> {
                ids.iter()
                    .copied()
                    .filter(|id| members.contains(id))
                    .collect()
            };
            assert!(
                app.queue_is_sorted(mode, ascending),
                "{mode:?} ascending={ascending}: not sorted: {ids:?}"
            );
            assert_eq!(
                group(["a", "c", "e"]),
                ["a", "c", "e"],
                "{mode:?} ascending={ascending}: tied rows left queue order: {ids:?}"
            );
            assert_eq!(
                group(["b", "d", "f"]),
                ["b", "d", "f"],
                "{mode:?} ascending={ascending}: tied rows left queue order: {ids:?}"
            );
        }
    }
}

/// Phase 4B: re-sorting with the same `(mode, ascending, len)` signature
/// must be a no-op — the cached signature short-circuits redundant work.
/// We assert via a custom marker: shuffle the queue manually after the first
/// sort, then call sort again; the cache should keep the marker order.
#[test]
fn sort_queue_short_circuits_when_signature_unchanged() {
    let mut app = test_app();
    app.library.queue_songs = make_sorting_queue().into();
    app.queue_page.queue_sort_mode = nokkvi_data::types::queue_sort_mode::QueueSortMode::Title;
    app.queue_page.common.sort_ascending = true;

    app.sort_queue_songs();
    let first: Vec<String> = app
        .library
        .queue_songs
        .iter()
        .map(|s| s.title.clone())
        .collect();
    assert_eq!(first, vec!["Alpha", "Mango", "Zebra"]);

    // Manually permute. With the short-circuit in place, the next sort call
    // (with identical mode + ascending + len) should NOT touch the order.
    app.library.queue_songs.swap(0, 2);
    app.sort_queue_songs();
    let second: Vec<String> = app
        .library
        .queue_songs
        .iter()
        .map(|s| s.title.clone())
        .collect();
    assert_eq!(
        second,
        vec!["Zebra", "Mango", "Alpha"],
        "sort signature unchanged → short-circuit must skip re-sorting"
    );
}

#[test]
fn sort_queue_ascending_then_descending_inverts() {
    let mut app = test_app();
    app.library.queue_songs = make_sorting_queue().into();

    // Sort ascending by title
    app.queue_page.queue_sort_mode = nokkvi_data::types::queue_sort_mode::QueueSortMode::Title;
    app.queue_page.common.sort_ascending = true;
    app.sort_queue_songs();
    let asc: Vec<&str> = app
        .library
        .queue_songs
        .iter()
        .map(|s| s.title.as_str())
        .collect();
    assert_eq!(asc, vec!["Alpha", "Mango", "Zebra"]);

    // Sort descending by same mode
    app.queue_page.common.sort_ascending = false;
    app.sort_queue_songs();
    let desc: Vec<&str> = app
        .library
        .queue_songs
        .iter()
        .map(|s| s.title.as_str())
        .collect();
    assert_eq!(desc, vec!["Zebra", "Mango", "Alpha"]);
}

// ============================================================================
// Queue Removal & Selection Clear (queue.rs)
// ============================================================================
//
// Two intertwined bugs the user reported as "remove sometimes targets the
// wrong song, sometimes nothing":
//
// 1. The handler used `track_number` (set in `transform_songs_from_pool` from
//    the backend's `song_ids` order) to map filtered display index → backend
//    queue index. After any optimistic in-place mutation or client-side sort,
//    `track_number` no longer matches positions, so subsequent removes
//    targeted the wrong row in the backend.
// 2. `selected_indices` was never cleared on cross-source queue refreshes
//    (e.g. consume-mode auto-advance fires `LoadQueue`), so the indices kept
//    pointing at the rows now occupying those positions — different songs.
//
// Fix shape: `QueueAction::RemoveFromQueue` carries `Vec<u64>` of per-row
// `entry_id`s — distinct even when two rows share a song_id, so right-click
// removal targets one row instead of every duplicate. The optimistic local
// removal echoes the same `entry_id` set; `handle_queue_loaded` puts each tick
// back on its own song, and `apply_queue_sort` clears `selected_indices`.

/// A tick goes back on its own song after a reload
/// (`queue_list::ticks_stay_on_their_songs_through_a_song_change`); with that
/// song gone it must not land on the one now in its place.
#[test]
fn a_replaced_queue_takes_no_ticks_over() {
    let songs = |ids: [&str; 3]| ids.map(|id| make_queue_song(id, id, "Artist", "Album"));
    let mut app = test_app();
    app.library.queue_songs = songs(["x", "y", "z"]).to_vec().into();
    app.queue_page.common.slot_list.selected_indices.insert(0);
    app.queue_page.common.slot_list.selected_indices.insert(2);

    let _ = app.handle_queue_loaded(Ok(songs(["a", "b", "c"]).to_vec()));

    let ticks = &app.queue_page.common.slot_list.selected_indices;
    assert!(ticks.is_empty(), "{ticks:?}");
}

#[test]
fn apply_queue_sort_clears_selected_indices() {
    use nokkvi_data::types::queue_sort_mode::QueueSortMode;

    let mut app = test_app();
    app.library.queue_songs = vec![
        make_queue_song("a", "Charlie", "Artist", "Album"),
        make_queue_song("b", "Alpha", "Artist", "Album"),
        make_queue_song("c", "Bravo", "Artist", "Album"),
    ]
    .into();
    app.queue_page.common.slot_list.selected_indices.insert(0);
    app.queue_page.common.slot_list.selected_indices.insert(1);

    app.apply_queue_sort(QueueSortMode::Title, true);

    assert!(
        app.queue_page.common.slot_list.selected_indices.is_empty(),
        "selected_indices must clear on sort — sort reorders rows so indices now point at different songs"
    );
}

#[test]
fn remove_from_queue_uses_id_lookup_immune_to_stale_track_number() {
    use crate::views::{QueueMessage, queue::QueueContextEntry};

    let mut app = test_app();
    // Reproduce the post-mutation state: originally [A(tn=1), B(tn=2), C(tn=3)],
    // B was removed in-place, leaving the surviving C with stale track_number=3.
    let mut song_a = make_queue_song("a", "A", "Artist", "Album");
    song_a.track_number = 1;
    let mut song_c = make_queue_song("c", "C", "Artist", "Album");
    song_c.track_number = 3; // stale — should be 2 after compaction
    app.library.queue_songs = vec![song_a, song_c].into();

    // Right-click row 1 (C) → Remove from queue. The pre-fix handler computed
    // raw_idx = stale_track_number - 1 = 2, then `library.queue_songs.remove(2)`
    // — out of bounds, so nothing happened locally; the backend received an
    // index that pointed at a different song.
    let _ = app.handle_queue(QueueMessage::ContextMenuAction(
        1,
        QueueContextEntry::RemoveFromQueue,
    ));

    assert_eq!(
        app.library.queue_songs.len(),
        1,
        "exactly one song should be removed regardless of stale track_number"
    );
    assert_eq!(
        app.library.queue_songs[0].id, "a",
        "A should remain — the user clicked C"
    );
}

/// Regression: `QueueAction::FocusOnSong` must find the playing row by
/// per-row `entry_id`, drift-immune across the optimistic-mutation window
/// where `track_number` would still carry stale stamps from the
/// pre-mutation projection. The legacy handler did
/// `position(|s| s.track_number == queue_index + 1)`, which silently picked
/// the wrong row when filtered_queue carried out-of-date stamps.
#[test]
fn focus_on_song_finds_row_by_entry_id_through_stale_track_number() {
    use crate::views::QueueMessage;

    let mut app = test_app();
    // Simulate a post-reorder UI: track_numbers are stale (still labelled
    // {1, 2, 3} from the pre-reorder projection, but the rows now sit in
    // a different physical order). entry_ids carry the true row identity.
    let mut song_a = make_queue_song("a", "A", "Artist", "Album");
    song_a.track_number = 3; // stale — UI shows "A" but the pre-reorder
    //                          backend slot for A was index 2 (track_number=3)
    song_a.entry_id = 100;
    let mut song_b = make_queue_song("b", "B", "Artist", "Album");
    song_b.track_number = 1;
    song_b.entry_id = 101;
    let mut song_c = make_queue_song("c", "C", "Artist", "Album");
    song_c.track_number = 2;
    song_c.entry_id = 102;
    app.library.queue_songs = vec![song_a, song_b, song_c].into();

    // Backend reports "play the row identified by entry_id 101" — that's B,
    // physically at filtered index 1. (The pre-fix handler would have done
    // queue_index + 1 = N+1 and searched track_number == N+1, which would
    // have picked a different row entirely.)
    let _ = app.handle_queue(QueueMessage::FocusCurrentPlaying(101, false));

    assert_eq!(
        app.queue_page.common.slot_list.viewport_offset, 1,
        "FocusOnSong must scroll to entry_id 101's current filtered index, not derive it from stale track_number"
    );
}

/// Regression: two queue rows with the same `song_id` (e.g. "Speak to Me" by
/// Pink Floyd queued twice). Right-clicking one row → Remove must take only
/// that row, never the duplicate sibling. The legacy `Vec<String>` payload
/// keyed by song_id removed both at the optimistic-UI step.
#[test]
fn remove_from_queue_with_duplicate_song_id_removes_only_clicked_row() {
    use crate::views::{QueueMessage, queue::QueueContextEntry};

    let mut app = test_app();
    // Two rows of the same song. `make_queue_song` hands out distinct
    // entry_ids per call, so the duplicate rows are individually addressable.
    let row_first = make_queue_song("dup", "Speak to Me", "Pink Floyd", "Dark Side");
    let row_second = make_queue_song("dup", "Speak to Me", "Pink Floyd", "Dark Side");
    let first_entry_id = row_first.entry_id;
    let second_entry_id = row_second.entry_id;
    assert_ne!(first_entry_id, second_entry_id);
    app.library.queue_songs = vec![row_first, row_second].into();

    // Right-click filtered row 0 → Remove. Only that row must disappear.
    let _ = app.handle_queue(QueueMessage::ContextMenuAction(
        0,
        QueueContextEntry::RemoveFromQueue,
    ));

    assert_eq!(
        app.library.queue_songs.len(),
        1,
        "removing one of two duplicate rows must leave the other intact"
    );
    assert_eq!(
        app.library.queue_songs[0].entry_id, second_entry_id,
        "the surviving row should be the one the user did not click"
    );
}

#[test]
fn remove_from_queue_via_filtered_view_removes_correct_song() {
    use crate::views::{QueueMessage, queue::QueueContextEntry};

    let mut app = test_app();
    app.library.queue_songs = vec![
        make_queue_song("s1", "Alpha", "Artist A", "Album"),
        make_queue_song("s2", "Beta Ballad", "Artist B", "Album"),
        make_queue_song("s3", "Gamma", "Artist C", "Album"),
        make_queue_song("s4", "Beta Bop", "Artist D", "Album"),
    ]
    .into();
    // Filter to "Beta" → filtered display = [s2, s4].
    app.queue_page.common.search_query = "Beta".to_string();

    // Right-click filtered row 1 (s4 "Beta Bop") → Remove.
    let _ = app.handle_queue(QueueMessage::ContextMenuAction(
        1,
        QueueContextEntry::RemoveFromQueue,
    ));

    let remaining_ids: Vec<&str> = app
        .library
        .queue_songs
        .iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(
        remaining_ids,
        vec!["s1", "s2", "s3"],
        "only s4 (filtered row 1) should be removed"
    );
}

// ══════════════════════════════════════════════════════════════════════════════
//  Multi-select checkbox column on expansion children
//
//  The per-row select column originally rendered only on parent rows; the
//  toggle handlers were already wired to the flattened (parents+children)
//  index space, but no checkbox UI existed on child rows so those indices
//  were unreachable. These tests pin the flattened-index contract for the
//  toggle dispatch on each expansion-capable view, so a regression on the
//  render side (or the handler side) trips here instead of silently leaving
//  expansion children unselectable.
// ══════════════════════════════════════════════════════════════════════════════

#[test]
fn albums_selection_toggle_on_expansion_child_lands_in_selected_indices() {
    let mut app = test_app();
    let albums = vec![
        make_album("a1", "Album 1", "Artist"),
        make_album("a2", "Album 2", "Artist"),
    ];
    app.library.albums.set_from_vec(albums.clone());

    // Expand album a1 with two tracks. Flattened: [a1=0, t1=1, t2=2, a2=3].
    expand_albums_with(
        &mut app,
        "a1",
        vec![
            make_song("t1", "Track 1", "Artist"),
            make_song("t2", "Track 2", "Artist"),
        ],
    );

    // Toggle the second child track (flattened index 2).
    let (_, _action) = app.albums_page.update(
        crate::views::AlbumsMessage::SlotList(
            crate::widgets::SlotListPageMessage::SelectionToggle(2),
        ),
        albums.len(),
        &albums,
    );

    assert!(
        app.albums_page
            .common
            .slot_list
            .selected_indices
            .contains(&2),
        "child track at flattened index 2 should be in selected_indices after toggle"
    );
}

#[test]
fn albums_select_all_with_expansion_covers_child_indices() {
    let mut app = test_app();
    let albums = vec![make_album("a1", "Album 1", "Artist")];
    app.library.albums.set_from_vec(albums.clone());

    expand_albums_with(
        &mut app,
        "a1",
        vec![
            make_song("t1", "Track 1", "Artist"),
            make_song("t2", "Track 2", "Artist"),
            make_song("t3", "Track 3", "Artist"),
        ],
    );

    // Flattened length is 1 parent + 3 children = 4.
    let (_, _action) = app.albums_page.update(
        crate::views::AlbumsMessage::SlotList(crate::widgets::SlotListPageMessage::SelectAllToggle),
        albums.len(),
        &albums,
    );

    let selected = &app.albums_page.common.slot_list.selected_indices;
    assert_eq!(
        selected.len(),
        4,
        "select-all must cover the flattened range"
    );
    for i in 0..4 {
        assert!(selected.contains(&i), "index {i} missing from select-all");
    }
}

#[test]
fn playlists_selection_toggle_on_expansion_child_lands_in_selected_indices() {
    let mut app = test_app();
    let playlists: Vec<nokkvi_data::backend::playlists::PlaylistUIViewData> =
        vec![nokkvi_data::backend::playlists::PlaylistUIViewData {
            is_starred: false,
            rating: None,
            id: "p1".to_string(),
            name: "Playlist 1".to_string(),
            comment: String::new(),
            duration: 0.0,
            song_count: 2,
            owner_name: String::new(),
            public: false,
            updated_at: String::new(),
            artwork_album_ids: vec![],
            uploaded_image: None,
            is_smart: false,
            rules: None,
            evaluated_at: None,
            is_file_backed: false,
            sync: false,
            owner_id: String::new(),
            searchable_lower: "playlist 1".to_string(),
            image: Default::default(),
        }];
    app.library
        .playlists
        .append_page(playlists.clone(), playlists.len());

    // Expand playlist p1. Flattened: [p1=0, t1=1, t2=2].
    expand_playlists_with(
        &mut app,
        "p1",
        vec![
            make_song("t1", "Track 1", "Artist"),
            make_song("t2", "Track 2", "Artist"),
        ],
    );

    let (_, _action) = app.playlists_page.update(
        crate::views::PlaylistsMessage::SlotList(
            crate::widgets::SlotListPageMessage::SelectionToggle(2),
        ),
        playlists.len(),
        &playlists,
    );

    assert!(
        app.playlists_page
            .common
            .slot_list
            .selected_indices
            .contains(&2),
        "child track at flattened index 2 should be in selected_indices after toggle"
    );
}

#[test]
fn artists_selection_toggle_on_album_child_lands_in_selected_indices() {
    let mut app = test_app();
    let artists = vec![make_artist("ar1", "Artist 1")];
    app.library.artists.set_from_vec(artists.clone());

    // Outer expansion: artist ar1 → 2 albums. Flattened: [ar1=0, a1=1, a2=2].
    expand_artists_with(
        &mut app,
        "ar1",
        vec![
            make_album("a1", "Album 1", "Artist 1"),
            make_album("a2", "Album 2", "Artist 1"),
        ],
    );

    let (_, _action) = app.artists_page.update(
        crate::views::ArtistsMessage::SlotList(
            crate::widgets::SlotListPageMessage::SelectionToggle(2),
        ),
        artists.len(),
        &artists,
    );

    assert!(
        app.artists_page
            .common
            .slot_list
            .selected_indices
            .contains(&2),
        "album child at flattened index 2 should be in selected_indices after toggle"
    );
}

#[test]
fn genres_selection_toggle_on_album_child_lands_in_selected_indices() {
    let mut app = test_app();
    let genres = vec![make_genre("g1", "Rock")];
    app.library.genres.set_from_vec(genres.clone());

    // Outer expansion: genre g1 → 2 albums. Flattened: [g1=0, a1=1, a2=2].
    expand_genres_with(
        &mut app,
        "g1",
        vec![
            make_album("a1", "Album 1", "Artist"),
            make_album("a2", "Album 2", "Artist"),
        ],
    );

    let (_, _action) = app.genres_page.update(
        crate::views::GenresMessage::SlotList(
            crate::widgets::SlotListPageMessage::SelectionToggle(2),
        ),
        genres.len(),
        &genres,
    );

    assert!(
        app.genres_page
            .common
            .slot_list
            .selected_indices
            .contains(&2),
        "album child at flattened index 2 should be in selected_indices after toggle"
    );
}

// ============================================================================
// Hover must not re-run artwork prefetch (b58bee3 flicker regression)
// ============================================================================

/// Regression guard for the queue mini-thumbnail hover flicker introduced by
/// b58bee3. The slot list republishes `HoverEnterSlot` on every `CursorMoved`
/// (`slot_list.rs` `on_move`), so a hover that merely tracks the cursor used to
/// fall through to the `prefetch_album_artwork_tasks` tail. Because the
/// version-aware dedup is keyed by `album_id` but fed the per-song `updated_at`,
/// a same-album queue re-fetched and re-`put` the `album_art` handle every
/// frame, and iced's `Handle::from_bytes` mints a fresh `Id::unique()` texture
/// for identical bytes → continuous flicker while the cursor moved. The hover
/// fast path must short-circuit before the prefetch dispatch while still
/// keeping `hovered_slot` current for cross-pane drag.
///
/// Discriminator: with a real shell and an uncached queue whose rows carry an
/// artwork URL, the pre-fix fall-through batches one fetch task per uncached
/// row (`Task::units() >= 1`); the fast path returns `Task::none()`
/// (`units() == 0`). The center row's `LoadLarge` is a `Task::done`, which
/// counts zero units, so the fetches are the whole signal. `units()` cannot
/// discriminate without a shell because the prefetch tail short-circuits when
/// `app_service` is `None`.
#[tokio::test]
async fn queue_slot_hover_does_not_dispatch_artwork_prefetch() {
    use super::library::test_app_with_shell;
    use crate::{
        app_message::Message,
        views::QueueMessage,
        widgets::{HoveredSlot, SlotListPageMessage},
    };

    let (mut app, db_path) = test_app_with_shell().await;
    app.settings.queue_layout = nokkvi_data::types::player_settings::QueueLayout::Slots;

    // Seed a non-empty queue + viewport so the (pre-fix) prefetch tail has
    // uncached slots to dispatch fetches for (rows need an artwork URL, or the
    // prefetch skips them and the tail is invisible to `units()`).
    app.library.queue_songs = make_queue_songs_with_art(2).into();
    app.queue_page.common.slot_list.slot_count = 8;
    app.queue_page.common.slot_list.viewport_offset = 0;

    let hovered = HoveredSlot::Item {
        slot_index: 0,
        item_index: 0,
        items_len: 2,
    };
    let task = app.update(Message::Queue(QueueMessage::SlotList(
        SlotListPageMessage::HoverEnterSlot(hovered),
    )));

    assert_eq!(
        task.units(),
        0,
        "hovering a queue slot must not spawn artwork prefetch / large-artwork tasks",
    );
    assert_eq!(
        app.queue_page.common.slot_list.hovered_slot,
        Some(hovered),
        "the hover fast path must still record hovered_slot for cross-pane drag",
    );

    let _ = std::fs::remove_file(db_path);
}

/// Regression guard for the huge-queue drag freeze. `DragColumn` publishes
/// `DragEvent::Dragged` on every `CursorMoved` during a drag
/// (`drag_column.rs`), and the root handler used to clone the whole filtered
/// queue and re-run the artwork-prefetch tail for each one. On a ~20k-row queue
/// the events arrived faster than they drained and the window stopped
/// responding. The motion must return before the row list is touched while
/// still recording the live cursor / edge / target slot for the ghost and the
/// tick auto-scroll.
///
/// Discriminator: same as the hover guard above — with a real shell and
/// uncached rows that carry an artwork URL, the tail batches fetch tasks
/// (`units() >= 1`); the fast path returns `Task::none()` (`units() == 0`).
#[tokio::test]
async fn queue_drag_motion_does_not_dispatch_artwork_prefetch() {
    use super::library::test_app_with_shell;
    use crate::{
        app_message::Message,
        views::QueueMessage,
        widgets::drag_column::{DragEvent, EdgeZone},
    };

    let (mut app, db_path) = test_app_with_shell().await;
    app.settings.queue_layout = nokkvi_data::types::player_settings::QueueLayout::Slots;
    app.library.queue_songs = make_queue_songs_with_art(20).into();
    app.queue_page.common.slot_list.set_offset(5, 20);
    // An accepted pick, armed directly: `handle_queue` resyncs `slot_count`
    // from the window, so a `Picked` through the root path would map against
    // whatever the test window height yields.
    app.queue_page.drag_source = Some(vec![app.library.queue_songs[5].entry_id]);

    let cursor = iced::Point::new(120.0, 456.0);
    let task = app.update(Message::Queue(QueueMessage::DragReorder(
        DragEvent::Dragged {
            cursor,
            edge: EdgeZone::Bottom,
            target_slot: 7,
        },
    )));

    assert_eq!(
        task.units(),
        0,
        "drag motion must not spawn artwork prefetch / large-artwork tasks",
    );
    assert_eq!(app.queue_page.drag_cursor, Some(cursor));
    assert_eq!(app.queue_page.drag_edge, EdgeZone::Bottom);
    assert_eq!(app.queue_page.drag_target_slot, Some(7));

    let _ = std::fs::remove_file(db_path);
}

#[test]
fn queue_drag_motion_under_search_cancels_drag_through_root() {
    // A search that activates mid-drag must cancel the gesture on the next
    // cursor move, so it can't resume when the search clears. Pins that branch
    // through the root path, which the drag-motion fast path must keep.
    use crate::{
        app_message::Message,
        views::QueueMessage,
        widgets::drag_column::{DragEvent, EdgeZone},
    };

    let mut app = app_with_numbered_queue(20);
    app.queue_page.drag_source = Some(vec![app.library.queue_songs[5].entry_id]);
    app.queue_page.drag_cursor = Some(iced::Point::new(1.0, 2.0));
    app.queue_page.drag_edge = EdgeZone::Top;
    app.queue_page.drag_target_slot = Some(3);
    app.queue_page.common.search_query = "T1".to_string();

    let _ = app.update(Message::Queue(QueueMessage::DragReorder(
        DragEvent::Dragged {
            cursor: iced::Point::new(5.0, 6.0),
            edge: EdgeZone::Bottom,
            target_slot: 4,
        },
    )));

    assert!(app.queue_page.drag_source.is_none());
    assert_eq!(app.queue_page.drag_cursor, None);
    assert_eq!(app.queue_page.drag_edge, EdgeZone::None);
    assert_eq!(app.queue_page.drag_target_slot, None);
}

// ============================================================================
// Manual perf probe: per-event handle_queue cost on a huge queue
// ============================================================================

/// Dispatch `events` messages built by `make` through the root `update` and
/// print the mean wall-clock cost per event. Returned tasks are dropped inside
/// the timed loop, as the runtime would drop a finished one.
fn probe_per_event(
    app: &mut crate::Nokkvi,
    label: &str,
    events: u32,
    make: impl Fn(u32) -> crate::app_message::Message,
) {
    // One untimed warm-up so a first-call allocation doesn't skew the mean.
    let _ = app.update(make(0));
    let start = std::time::Instant::now();
    for i in 1..=events {
        let _ = app.update(make(i));
    }
    let per_event = start.elapsed() / events;
    eprintln!("[queue_perf_probe] {label:<14} {per_event:>12.2?} per event ({events} events)");
}

/// Manual perf probe for the huge-queue drag freeze: the per-event cost of
/// `handle_queue` on a 20,000-row queue for the per-cursor-move drag message,
/// a keyboard step, and the hover fast path as the control, plus one
/// multi-selection drop, then the view's row list with and without a search
/// (last: copies of the rows grow the heap, which would hide the drop's own
/// allocation cost). Asserts nothing about time (wall-clock thresholds
/// stay out of CI); the owner runs release builds, so the optimized figure is
/// the one to quote.
///
/// Debug: `cargo test -p nokkvi queue_perf_probe -- --ignored --nocapture`
///
/// Optimized: plain `--release` can't build the test suite (iced's null
/// renderer, which the nav_bar layout tests use, exists only with debug
/// assertions), so use a release profile with them on, in its own target dir:
/// `cargo test -p nokkvi --config 'profile.probe.inherits="release"'
/// --config 'profile.probe.debug-assertions=true' --profile probe
/// queue_perf_probe -- --ignored --nocapture`
#[tokio::test]
#[ignore = "manual perf probe"]
async fn queue_perf_probe() {
    use super::library::test_app_with_shell;
    use crate::{
        app_message::Message,
        views::QueueMessage,
        widgets::{
            HoveredSlot, SlotListPageMessage,
            base_slot_list_layout::ArtworkBleed,
            drag_column::{DragEvent, EdgeZone},
        },
    };

    const ROWS: usize = 20_000;
    const EVENTS: u32 = 200;

    // A real shell, so the artwork-prefetch tail runs as it does in the app.
    let (mut app, db_path) = test_app_with_shell().await;
    // Fill the two strings `make_queue_song` leaves empty (an empty `String`
    // clones without allocating), so each row costs what a real one does.
    app.library.queue_songs = (0..ROWS)
        .map(|i| {
            let mut row =
                make_queue_song(&format!("s{i}"), &format!("Title {i}"), "Artist", "Album");
            row.updated_at = Some("2026-07-01T12:34:56.789Z".to_string());
            row.artwork_url = format!(
                "https://music.example.com/rest/getCoverArt?id=al-{i}&u=user&t=0123456789abcdef\
                 &s=salt01&size=80&square=true&f=json&v=1.8.0&c=nokkvi&_u=2026-07-01T12:34:56Z"
            );
            row
        })
        .collect();
    app.queue_page.common.slot_list.set_offset(ROWS / 2, ROWS);
    // An accepted pick, so `Dragged` records live state like a real drag.
    app.queue_page.drag_source = Some(vec![app.library.queue_songs[ROWS / 2].entry_id]);

    probe_per_event(&mut app, "HoverEnterSlot", EVENTS, |i| {
        Message::Queue(QueueMessage::SlotList(SlotListPageMessage::HoverEnterSlot(
            HoveredSlot::Item {
                slot_index: (i % 5) as usize,
                item_index: ROWS / 2,
                items_len: ROWS,
            },
        )))
    });
    probe_per_event(&mut app, "Dragged", EVENTS, |i| {
        Message::Queue(QueueMessage::DragReorder(DragEvent::Dragged {
            cursor: iced::Point::new(200.0, 300.0 + (i % 50) as f32),
            edge: EdgeZone::None,
            target_slot: 4,
        }))
    });
    probe_per_event(&mut app, "NavigateDown", EVENTS, |_| {
        Message::Queue(QueueMessage::SlotList(SlotListPageMessage::NavigateDown))
    });

    // A multi-selection drop: every 4th row (5,000 rows) dropped above the
    // row under slot 1. Each drop needs its pick-time snapshot re-armed, so
    // this one times its own loop.
    const DROPS: u32 = 3;
    let picked: Vec<u64> = app
        .library
        .queue_songs
        .iter()
        .step_by(4)
        .map(|s| s.entry_id)
        .collect();
    let mut elapsed = std::time::Duration::ZERO;
    for _ in 0..DROPS {
        app.queue_page.drag_source = Some(picked.clone());
        let start = std::time::Instant::now();
        let _ = app.update(Message::Queue(QueueMessage::DragReorder(
            DragEvent::Dropped {
                index: 0,
                target_index: 1,
            },
        )));
        elapsed += start.elapsed();
    }
    assert_eq!(app.library.queue_songs.len(), ROWS);
    eprintln!(
        "[queue_perf_probe] {:<14} {:>12.2?} per drop ({DROPS} drops of {} rows)",
        "MoveBatch",
        elapsed / DROPS,
        picked.len()
    );

    // A view rebuild's row list (`build_queue_view_data`), with no search and
    // with a one-letter search left in the box: the view rebuilds at the
    // display's rate while a visualizer or timed lyrics run.
    for (label, query) in [("view, no search", ""), ("view, search t", "t")] {
        app.queue_page.common.search_query = query.to_string();
        let shown = app
            .build_queue_view_data(ArtworkBleed::NONE)
            .queue_songs
            .len();
        let start = std::time::Instant::now();
        for _ in 0..EVENTS {
            let data = app.build_queue_view_data(ArtworkBleed::NONE);
            std::hint::black_box(&data);
        }
        let per_build = start.elapsed() / EVENTS;
        eprintln!(
            "[queue_perf_probe] {label:<14} {per_build:>12.2?} per build ({shown} rows shown)"
        );
        // The whole page: its rows, its toolbar and the total it shows.
        let start = std::time::Instant::now();
        for _ in 0..EVENTS {
            std::hint::black_box(app.page_content(crate::View::Queue, ArtworkBleed::NONE));
        }
        let per_page = start.elapsed() / EVENTS;
        eprintln!("[queue_perf_probe] {label:<14} {per_page:>12.2?} per page");
    }

    let _ = std::fs::remove_file(db_path);
}

// ============================================================================
// build_queue_view_data helper (app_view.rs)
//
// The split-pane and single-view branches share one builder; these pin the
// pane width it derives, the `bleed` parameter, and the non-parametrized
// field wiring, so a future field re-order/mis-wire in the single helper is
// caught.
// ============================================================================

#[test]
fn build_queue_view_data_wires_pane_width_and_bleed() {
    use crate::widgets::base_slot_list_layout::ArtworkBleed;
    let mut app = test_app();
    app.window.width = 1400.0;
    let full = app.content_pane_width();

    let bleed = ArtworkBleed {
        top: Some(44.0),
        bottom: Some(640.0),
    };
    let vd = app.build_queue_view_data(bleed);
    assert_eq!(vd.window_width, full, "single view renders the full pane");
    assert_eq!(vd.chrome.pane_width, vd.window_width);
    assert_eq!(vd.bleed, bleed);

    // Browsing panel open, no editor session: the queue renders in the
    // split view's left pane.
    app.browsing_panel = Some(crate::views::BrowsingPanel::new());
    let vd2 = app.build_queue_view_data(ArtworkBleed::NONE);
    assert_eq!(
        vd2.window_width,
        full * crate::app_view::QUEUE_PANE_FRACTION,
        "split view renders the queue pane"
    );
    assert_eq!(vd2.chrome.pane_width, vd2.window_width);
    assert_eq!(vd2.bleed, ArtworkBleed::NONE);
}

#[test]
fn build_queue_view_data_matches_settings_and_counts() {
    let mut app = test_app();
    // Distinct, non-default values so a stable_viewport <-> queue_show_default_playlist
    // cross-wire (or a wrong count source) FAILS. Under plain defaults these fields
    // can both be false, which would let a field swap pass silently.
    app.settings.stable_viewport = true;
    app.settings.queue_show_default_playlist = false;
    app.library.start_progressive_queue_load(7);

    let vd = app.build_queue_view_data(crate::widgets::base_slot_list_layout::ArtworkBleed::NONE);
    assert!(
        vd.stable_viewport,
        "stable_viewport must wire from settings.stable_viewport"
    );
    let toolbar = app.queue_toolbar_data(
        vd.chrome.header_room().expect("the queue draws its header"),
        &vd.queue_songs,
        &vd.chrome,
    );
    assert_eq!(
        toolbar.default_playlist_name, None,
        "the default playlist's pin must wire from settings.queue_show_default_playlist"
    );
    assert_eq!(toolbar.base.total, 7, "the toolbar counts the same total");
    assert_eq!(
        vd.total_queue_count, 7,
        "total_queue_count must use the progressive loading total"
    );
}

// ============================================================================
// "Unsorted" queue state — the dropdown shows a grayed "Unsorted" placeholder
// until the user applies a queue sort, and reverts honestly thereafter.
// `queue_sorted` is promoted ONLY by `apply_queue_sort`; `handle_queue_loaded`
// demotes it (never promotes) so a queue that merely coincides with a mode is
// never shown as if the user applied it.
// ============================================================================

#[test]
fn queue_unsorted_by_default() {
    let app = test_app();
    assert!(
        !app.queue_page.queue_sorted,
        "a fresh queue shows 'Unsorted' until the user applies a sort"
    );
}

#[test]
fn apply_queue_sort_marks_sorted() {
    use nokkvi_data::types::queue_sort_mode::QueueSortMode;

    let mut app = test_app();
    app.library.queue_songs = vec![
        make_queue_song("a", "Charlie", "Artist", "Album"),
        make_queue_song("b", "Alpha", "Artist", "Album"),
    ]
    .into();
    assert!(!app.queue_page.queue_sorted, "precondition: unsorted");

    app.apply_queue_sort(QueueSortMode::Title, true);

    assert!(
        app.queue_page.queue_sorted,
        "applying a queue sort is the sole promoter of the sorted state"
    );
}

#[test]
fn random_shuffle_marks_unsorted() {
    let mut app = test_app();
    app.queue_page.queue_sorted = true;

    // Synchronous mutation runs before the (no-op without app_service) shell task.
    let _ = app.dispatch_random_queue_shuffle();

    assert!(
        !app.queue_page.queue_sorted,
        "a random shuffle has no verifiable sort — the dropdown shows 'Unsorted'"
    );
}

#[test]
fn queue_loaded_preserves_sorted_when_order_still_matches() {
    use nokkvi_data::types::queue_sort_mode::QueueSortMode;

    let mut app = test_app();
    app.queue_page.queue_sort_mode = QueueSortMode::Title;
    app.queue_page.common.sort_ascending = true;
    app.queue_page.queue_sorted = true; // a sort was applied

    // The backend reactive echo arrives in the same (Title-ascending) order.
    let _ = app.handle_queue_loaded(Ok(vec![
        make_queue_song("a", "Apple", "Artist", "Album"),
        make_queue_song("b", "Zebra", "Artist", "Album"),
    ]));

    assert!(
        app.queue_page.queue_sorted,
        "a reload whose order still matches the applied sort keeps the label"
    );
}

#[test]
fn queue_loaded_reverts_to_unsorted_on_external_order() {
    use nokkvi_data::types::queue_sort_mode::QueueSortMode;

    let mut app = test_app();
    app.queue_page.queue_sort_mode = QueueSortMode::Title;
    app.queue_page.common.sort_ascending = true;
    app.queue_page.queue_sorted = true; // a sort was applied

    // An external repopulation (e.g. played an album) lands out of Title order.
    let _ = app.handle_queue_loaded(Ok(vec![
        make_queue_song("a", "Zebra", "Artist", "Album"),
        make_queue_song("b", "Apple", "Artist", "Album"),
    ]));

    assert!(
        !app.queue_page.queue_sorted,
        "a reload whose order no longer matches the applied sort reverts to 'Unsorted'"
    );
}

#[test]
fn queue_loaded_never_promotes_unsorted_even_if_order_coincides() {
    use nokkvi_data::types::queue_sort_mode::QueueSortMode;

    let mut app = test_app();
    app.queue_page.queue_sort_mode = QueueSortMode::Title;
    app.queue_page.common.sort_ascending = true;
    app.queue_page.queue_sorted = false; // unsorted (e.g. just played an album)

    // The incoming order happens to be Title-ascending, but the user never
    // applied a sort — it must stay unsorted (demote-only invariant).
    let _ = app.handle_queue_loaded(Ok(vec![
        make_queue_song("a", "Apple", "Artist", "Album"),
        make_queue_song("b", "Zebra", "Artist", "Album"),
    ]));

    assert!(
        !app.queue_page.queue_sorted,
        "a coincidentally-ordered queue is never auto-promoted — only apply_queue_sort promotes"
    );
}

#[test]
fn queue_is_sorted_trivial_for_short_queues() {
    use nokkvi_data::types::queue_sort_mode::QueueSortMode;

    let mut app = test_app();
    assert!(
        app.queue_is_sorted(QueueSortMode::Title, true),
        "an empty queue is trivially sorted"
    );
    app.library.queue_songs = vec![make_queue_song("a", "Solo", "Artist", "Album")].into();
    assert!(
        app.queue_is_sorted(QueueSortMode::Title, true),
        "a single-item queue is trivially sorted"
    );
}

#[test]
fn queue_is_sorted_false_for_random() {
    use nokkvi_data::types::queue_sort_mode::QueueSortMode;

    let mut app = test_app();
    app.library.queue_songs = vec![
        make_queue_song("a", "A", "Artist", "Album"),
        make_queue_song("b", "B", "Artist", "Album"),
    ]
    .into();
    assert!(
        !app.queue_is_sorted(QueueSortMode::Random, true),
        "a shuffled order has no verifiable sort"
    );
}

#[test]
fn queue_is_sorted_detects_misordered_queue() {
    use nokkvi_data::types::queue_sort_mode::QueueSortMode;

    let mut app = test_app();
    app.library.queue_songs = vec![
        make_queue_song("a", "Zebra", "Artist", "Album"),
        make_queue_song("b", "Apple", "Artist", "Album"),
    ]
    .into();
    assert!(
        !app.queue_is_sorted(QueueSortMode::Title, true),
        "Zebra before Apple is not Title-ascending"
    );
    assert!(
        app.queue_is_sorted(QueueSortMode::Title, false),
        "Zebra before Apple IS Title-descending"
    );
}

#[test]
fn revalidate_queue_sorted_demotes_on_broken_order_keeps_on_intact() {
    use nokkvi_data::types::queue_sort_mode::QueueSortMode;

    let mut app = test_app();
    app.queue_page.queue_sort_mode = QueueSortMode::Title;
    app.queue_page.common.sort_ascending = true;
    app.queue_page.queue_sorted = true;
    app.library.queue_songs = vec![
        make_queue_song("a", "Apple", "Artist", "Album"),
        make_queue_song("b", "Mango", "Artist", "Album"),
        make_queue_song("c", "Zebra", "Artist", "Album"),
    ]
    .into();

    // Order still matches Title-ascending → stays sorted (e.g. after a removal,
    // which preserves relative order).
    app.revalidate_queue_sorted();
    assert!(
        app.queue_page.queue_sorted,
        "an intact sorted order keeps the sort label"
    );

    // Simulate a drag reorder that breaks Title order → demotes to unsorted.
    app.library.queue_songs.swap(0, 2);
    app.revalidate_queue_sorted();
    assert!(
        !app.queue_page.queue_sorted,
        "a drag reorder that breaks the applied order reverts to 'Unsorted'"
    );
}

/// Regression (review finding): the Shift+↑/↓ hotkey reorder (`handle_move_track`)
/// is a same-length in-place reorder like drag MoveItem, so it must also revert
/// a sorted queue to "Unsorted" when it breaks the applied order.
#[test]
fn move_track_hotkey_reverts_sorted_queue_to_unsorted() {
    use nokkvi_data::types::queue_sort_mode::QueueSortMode;

    let mut app = test_app();
    app.current_view = crate::View::Queue;
    app.queue_page.queue_sort_mode = QueueSortMode::Title;
    app.queue_page.common.sort_ascending = true;
    app.queue_page.queue_sorted = true;
    app.library.queue_songs = vec![
        make_queue_song("a", "Apple", "Artist", "Album"),
        make_queue_song("b", "Bravo", "Artist", "Album"),
        make_queue_song("c", "Charlie", "Artist", "Album"),
    ]
    .into();

    // Fresh viewport (offset 0) centers on row 0; moving it down breaks Title order.
    let _ = app.handle_move_track(false);

    assert!(
        !app.queue_page.queue_sorted,
        "a Shift+Down hotkey reorder of a sorted queue reverts to 'Unsorted'"
    );
}

/// Regression (review finding): after an external same-length reorder reload,
/// the `sort_queue_songs` short-circuit cache (`last_sort_signature`) must be
/// invalidated so re-applying the same mode actually re-sorts — not render the
/// stale order under the sort label.
#[test]
fn reapplying_sort_after_same_length_reload_actually_resorts() {
    use nokkvi_data::types::queue_sort_mode::QueueSortMode;

    let mut app = test_app();
    app.queue_page.common.sort_ascending = true;
    // `sort_queue_songs` (the local sort inside `apply_queue_sort`) reads
    // `queue_sort_mode`; the real flow sets it via `SortModeSelected` first.
    app.queue_page.queue_sort_mode = QueueSortMode::Title;

    // 1. Apply a Title sort to a scrambled queue.
    app.library.queue_songs = vec![
        make_queue_song("c", "Charlie", "Artist", "Album"),
        make_queue_song("a", "Apple", "Artist", "Album"),
        make_queue_song("b", "Bravo", "Artist", "Album"),
    ]
    .into();
    app.apply_queue_sort(QueueSortMode::Title, true);
    assert_eq!(
        app.library
            .queue_songs
            .iter()
            .map(|s| s.title.as_str())
            .collect::<Vec<_>>(),
        vec!["Apple", "Bravo", "Charlie"],
        "precondition: sorted by Title"
    );

    // 2. External reload replaces with the SAME length in a different order
    //    (e.g. a play action / SSE). This demotes to unsorted and must clear
    //    the cached signature.
    let _ = app.handle_queue_loaded(Ok(vec![
        make_queue_song("c", "Charlie", "Artist", "Album"),
        make_queue_song("b", "Bravo", "Artist", "Album"),
        make_queue_song("a", "Apple", "Artist", "Album"),
    ]));
    assert!(
        !app.queue_page.queue_sorted,
        "external reorder reverts to unsorted"
    );
    assert!(
        app.queue_page.last_sort_signature.is_none(),
        "the sort short-circuit cache must be invalidated on out-of-band reorder"
    );

    // 3. Re-apply the same Title sort — it must actually re-sort, not no-op.
    app.apply_queue_sort(QueueSortMode::Title, true);
    assert_eq!(
        app.library
            .queue_songs
            .iter()
            .map(|s| s.title.as_str())
            .collect::<Vec<_>>(),
        vec!["Apple", "Bravo", "Charlie"],
        "re-applying the same mode after a same-length reload must re-sort the queue"
    );
    assert!(
        app.queue_page.queue_sorted,
        "re-applied sort is shown as sorted"
    );
}

#[test]
fn revalidate_queue_sorted_never_promotes() {
    use nokkvi_data::types::queue_sort_mode::QueueSortMode;

    let mut app = test_app();
    app.queue_page.queue_sort_mode = QueueSortMode::Title;
    app.queue_page.common.sort_ascending = true;
    app.queue_page.queue_sorted = false; // unsorted
    // Perfectly Title-ascending order, but the user never applied a sort.
    app.library.queue_songs = vec![
        make_queue_song("a", "Apple", "Artist", "Album"),
        make_queue_song("b", "Zebra", "Artist", "Album"),
    ]
    .into();

    app.revalidate_queue_sorted();
    assert!(
        !app.queue_page.queue_sorted,
        "revalidate is demote-only — it never promotes a coincidentally-ordered queue"
    );
}

/// `queue_is_sorted` agrees with `sort_queue_songs` for every deterministic
/// mode and direction: after a real sort, the verifier reports the queue as
/// sorted. Both key through `QueueSortMode::sort_key`; this keeps either from
/// growing a per-mode copy of its own again.
#[test]
fn queue_is_sorted_matches_sort_queue_songs() {
    use nokkvi_data::types::queue_sort_mode::QueueSortMode;

    // A queue with every sortable field varied and deliberately scrambled.
    let varied = || {
        let mut songs = vec![
            make_queue_song("a", "Charlie", "Zoe", "Mango"),
            make_queue_song("b", "alpha", "anna", "apple"),
            make_queue_song("c", "Bravo", "Mike", "Banana"),
        ];
        songs[0].duration_seconds = 300;
        songs[0].rating = Some(2);
        songs[0].play_count = Some(50);
        songs[0].genre = "Rock".to_string();
        songs[1].duration_seconds = 120;
        songs[1].rating = Some(5);
        songs[1].play_count = Some(10);
        songs[1].genre = "Ambient".to_string();
        songs[2].duration_seconds = 200;
        songs[2].rating = None;
        songs[2].play_count = Some(99);
        songs[2].genre = "Jazz".to_string();
        songs
    };

    let deterministic = [
        QueueSortMode::Title,
        QueueSortMode::Artist,
        QueueSortMode::Album,
        QueueSortMode::Genre,
        QueueSortMode::Duration,
        QueueSortMode::Rating,
        QueueSortMode::MostPlayed,
    ];

    for mode in deterministic {
        for ascending in [true, false] {
            let mut app = test_app();
            app.library.queue_songs = varied().into();
            app.queue_page.queue_sort_mode = mode;
            app.queue_page.common.sort_ascending = ascending;
            app.queue_page.last_sort_signature = None; // force the sort to run

            app.sort_queue_songs();

            assert!(
                app.queue_is_sorted(mode, ascending),
                "after sort_queue_songs by {mode:?} (ascending={ascending}), \
                 queue_is_sorted must agree"
            );
        }
    }
}

// ============================================================================
// Drag-reorder: source identity is captured by entry_id at PICK time
//
// Regression for the queue reorder-mislanding bug. `DragColumn` freezes the
// pick SLOT index for the whole gesture; re-resolving it to an item index at
// DROP time against the live `viewport_offset` moves the WRONG row whenever the
// viewport (or buffer) shifted between pick and drop. The common trigger is
// playback auto-follow re-centering the queue on a track change, but a mid-drag
// wheel scroll or queue reload does it too. The fix snapshots the source
// row(s)' per-row `entry_id` at pick time; the destination stays live (it
// follows the cursor on release).
// ============================================================================

/// Build a queue of `n` rows (`s0..s{n-1}`) longer than the slot window so the
/// non-top-packing slot→item mapping (which depends on `viewport_offset`) is
/// exercised.
fn app_with_numbered_queue(n: usize) -> crate::Nokkvi {
    let mut app = test_app();
    app.library.queue_songs = (0..n)
        .map(|i| make_queue_song(&format!("s{i}"), &format!("T{i}"), "Artist", "Album"))
        .collect();
    // Pin the Slots layout and a deterministic 9-slot window (center 4) so the
    // math below is fixed; the list layouts' own is in `queue_list.rs`.
    app.settings.queue_layout = nokkvi_data::types::player_settings::QueueLayout::Slots;
    app.queue_page.common.slot_list.slot_count = 9;
    app
}

#[test]
fn drag_reorder_moves_pick_time_row_after_midwait_viewport_shift() {
    use crate::{
        views::{QueueAction, QueueMessage},
        widgets::drag_column::DragEvent,
    };

    let mut app = app_with_numbered_queue(20);
    app.queue_page.common.slot_list.set_offset(5, 20);
    let songs = app.library.queue_songs.clone();

    // At offset 5 (effective_center 4): slot s → item s+1, so slot 3 → item 4.
    let grabbed = songs[4].entry_id;
    let _ = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Picked { index: 3 }),
        &songs,
    );

    // Mid-drag the playing track advances → auto-follow re-centers the viewport.
    app.queue_page.common.slot_list.set_offset(11, 20);

    // Release over slot 7. The frozen pick slot 3 now maps to item 10 — the bug.
    let (_t, action) = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Dropped {
            index: 3,
            target_index: 7,
        }),
        &songs,
    );

    match action {
        QueueAction::MoveItem {
            source_entry_id,
            to,
        } => {
            assert_eq!(
                source_entry_id, grabbed,
                "the moved row must be the one picked (entry_id snapshotted at pick), \
                 not whatever the frozen pick slot maps to after the viewport shifted"
            );
            // At offset 11: slot 7 → item 14. Destination follows the live cursor.
            assert_eq!(to, 14, "destination tracks the live cursor at drop time");
        }
        other => panic!("expected MoveItem, got {other:?}"),
    }
}

#[test]
fn drag_reorder_batch_captured_at_pick_survives_selection_clear() {
    use crate::{
        views::{QueueAction, QueueMessage},
        widgets::drag_column::DragEvent,
    };

    let mut app = app_with_numbered_queue(20);
    app.queue_page.common.slot_list.set_offset(5, 20);
    for i in [3usize, 4, 5] {
        app.queue_page.common.slot_list.selected_indices.insert(i);
    }
    let songs = app.library.queue_songs.clone();
    let want: std::collections::HashSet<u64> =
        [songs[3].entry_id, songs[4].entry_id, songs[5].entry_id]
            .into_iter()
            .collect();

    // Pick a selected member: slot 3 → item 4 ∈ {3,4,5} → batch drag.
    let _ = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Picked { index: 3 }),
        &songs,
    );

    // A consume-mode reload mid-drag clears the multi-selection and re-centers.
    app.queue_page.common.slot_list.selected_indices.clear();
    app.queue_page.common.slot_list.set_offset(11, 20);

    let (_t, action) = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Dropped {
            index: 3,
            target_index: 7,
        }),
        &songs,
    );

    match action {
        QueueAction::MoveBatch { entry_ids, target } => {
            let got: std::collections::HashSet<u64> = entry_ids.into_iter().collect();
            assert_eq!(
                got, want,
                "the whole pick-time selection must move as a batch even after the \
                 selection set was cleared by a mid-drag reload"
            );
            assert_eq!(target, 14);
        }
        other => panic!("expected MoveBatch, got {other:?}"),
    }
}

#[test]
fn queue_dragged_stores_live_state_when_pick_active() {
    // A DragEvent::Dragged during an accepted drag records the live cursor, edge
    // band, and drop-target slot (which drive the floating ghost + auto-scroll).
    use crate::{
        views::QueueMessage,
        widgets::drag_column::{DragEvent, EdgeZone},
    };

    let mut app = app_with_numbered_queue(20);
    app.queue_page.common.slot_list.set_offset(5, 20);
    let songs = app.library.queue_songs.clone();

    let _ = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Picked { index: 3 }),
        &songs,
    );
    assert!(app.queue_page.drag_source.is_some());

    let p = iced::Point::new(120.0, 456.0);
    let _ = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Dragged {
            cursor: p,
            edge: EdgeZone::Bottom,
            target_slot: 7,
        }),
        &songs,
    );

    assert_eq!(app.queue_page.drag_cursor, Some(p));
    assert_eq!(app.queue_page.drag_edge, EdgeZone::Bottom);
    assert_eq!(app.queue_page.drag_target_slot, Some(7));
}

#[test]
fn queue_dragged_does_not_clear_captured_source() {
    // Regression guard: the explicit Dragged arm MUST precede the `_` catch-all
    // (which clears drag_source). Without it, every cursor move would drop the
    // pick and the drop would silently no-op.
    use crate::{
        views::QueueMessage,
        widgets::drag_column::{DragEvent, EdgeZone},
    };

    let mut app = app_with_numbered_queue(20);
    app.queue_page.common.slot_list.set_offset(5, 20);
    let songs = app.library.queue_songs.clone();

    let _ = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Picked { index: 3 }),
        &songs,
    );
    let _ = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Dragged {
            cursor: iced::Point::new(1.0, 2.0),
            edge: EdgeZone::None,
            target_slot: 4,
        }),
        &songs,
    );

    assert!(
        app.queue_page.drag_source.is_some(),
        "Dragged must not clear the captured source (the catch-all trap)"
    );
}

#[test]
fn queue_dragged_ignored_without_accepted_pick() {
    // With no accepted pick (drag_source None), a Dragged is inert — no ghost or
    // auto-scroll state leaks in (e.g. from a search-swallowed drag).
    use crate::{
        views::QueueMessage,
        widgets::drag_column::{DragEvent, EdgeZone},
    };

    let mut app = app_with_numbered_queue(20);
    app.queue_page.common.slot_list.set_offset(5, 20);
    let songs = app.library.queue_songs.clone();

    let _ = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Dragged {
            cursor: iced::Point::new(9.0, 9.0),
            edge: EdgeZone::Bottom,
            target_slot: 2,
        }),
        &songs,
    );

    assert_eq!(app.queue_page.drag_cursor, None);
    assert_eq!(app.queue_page.drag_edge, EdgeZone::None);
    assert_eq!(app.queue_page.drag_target_slot, None);
}

#[test]
fn within_list_drag_ghost_identity_constant_across_offset_shift() {
    // THE regression for the reported bug: the floating ghost resolves from the
    // grabbed row's snapshotted entry_id, so it stays pinned to the same track
    // even as the viewport scrolls (or auto-scrolls) under the drag — it no
    // longer cycles content each tick.
    use crate::{views::QueueMessage, widgets::drag_column::DragEvent};

    let mut app = app_with_numbered_queue(20);
    app.queue_page.common.slot_list.set_offset(5, 20);
    let songs = app.library.queue_songs.clone();

    let _ = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Picked { index: 3 }),
        &songs,
    );

    // At offset 5 (effective_center 4): slot 3 → item 4 (id "s4").
    let ghost_before = app
        .active_within_list_drag()
        .and_then(|d| d.ghost_song().map(|s| s.id.clone()));
    assert_eq!(ghost_before.as_deref(), Some("s4"));

    // Scroll the window under the drag.
    app.queue_page.common.slot_list.set_offset(11, 20);

    let ghost_after = app
        .active_within_list_drag()
        .and_then(|d| d.ghost_song().map(|s| s.id.clone()));
    assert_eq!(
        ghost_after, ghost_before,
        "the ghost must stay pinned to the grabbed track across a mid-drag \
         viewport shift (no cycling)"
    );
}

#[test]
fn within_list_drag_tracks_cursor_and_target() {
    use crate::{
        views::QueueMessage,
        widgets::drag_column::{DragEvent, EdgeZone},
    };

    let mut app = app_with_numbered_queue(20);
    app.queue_page.common.slot_list.set_offset(5, 20);
    let songs = app.library.queue_songs.clone();

    let _ = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Picked { index: 3 }),
        &songs,
    );
    let p = iced::Point::new(200.0, 300.0);
    let _ = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Dragged {
            cursor: p,
            edge: EdgeZone::None,
            target_slot: 5,
        }),
        &songs,
    );

    assert_eq!(
        app.active_within_list_drag().and_then(|d| d.cursor),
        Some(p)
    );
    assert_eq!(
        app.active_within_list_drag().and_then(|d| d.target_slot),
        Some(5)
    );
}

#[test]
fn within_list_drag_gated_off_by_no_pick_search_and_editor() {
    use crate::{views::QueueMessage, widgets::drag_column::DragEvent};

    let mut app = app_with_numbered_queue(20);
    let songs = app.library.queue_songs.clone();

    // No pick → no active drag.
    assert!(app.active_within_list_drag().is_none());

    // Pick → active.
    let _ = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Picked { index: 3 }),
        &songs,
    );
    assert!(app.active_within_list_drag().is_some());

    // Active search → gated off (slot indices would be filtered).
    app.queue_page.common.search_query = "s1".to_string();
    assert!(
        app.active_within_list_drag().is_none(),
        "an active search must gate off the within-list drag"
    );
    app.queue_page.common.search_query.clear();
    assert!(app.active_within_list_drag().is_some());

    // Editor mounted → it owns the left pane, so the queue drag is not the
    // active surface even though drag_source is still set.
    app.playlist_editor = Some(crate::state::PlaylistEditorState::new(
        nokkvi_data::types::playlist_edit::PlaylistEditState::new(
            "p".into(),
            "n".into(),
            "c".into(),
            true,
            Vec::new(),
        ),
    ));
    assert!(
        app.active_within_list_drag().is_none(),
        "editor precedence: a queue drag is hidden while the editor is mounted"
    );
}

#[test]
fn tick_edge_bottom_autoscrolls_queue_viewport() {
    use crate::{
        app_message::{Message, PlaybackMessage},
        views::QueueMessage,
        widgets::drag_column::{DragEvent, EdgeZone},
    };

    let mut app = app_with_numbered_queue(20);
    app.queue_page.common.slot_list.set_offset(5, 20);
    let songs = app.library.queue_songs.clone();

    // Accept a pick, then hold the cursor at the bottom edge.
    let _ = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Picked { index: 3 }),
        &songs,
    );
    app.queue_page.drag_edge = EdgeZone::Bottom;

    // The first tick is absorbed by the pick's focus-marker snap (move_down's
    // selected_offset.take() re-centers on the pick before +1). Steady-state
    // advance shows from the second tick on.
    let _ = app.update(Message::Playback(PlaybackMessage::Tick));
    let v1 = app.queue_page.common.slot_list.viewport_offset;
    let _ = app.update(Message::Playback(PlaybackMessage::Tick));
    let v2 = app.queue_page.common.slot_list.viewport_offset;

    assert!(
        v2 > v1,
        "holding the bottom edge must advance the viewport each tick (v1={v1}, v2={v2})"
    );
}

#[test]
fn tick_edge_none_does_not_autoscroll() {
    use crate::{
        app_message::{Message, PlaybackMessage},
        views::QueueMessage,
        widgets::drag_column::DragEvent,
    };

    let mut app = app_with_numbered_queue(20);
    app.queue_page.common.slot_list.set_offset(5, 20);
    let songs = app.library.queue_songs.clone();

    let _ = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Picked { index: 3 }),
        &songs,
    );
    // drag_edge defaults to None (cursor centred).
    let _ = app.update(Message::Playback(PlaybackMessage::Tick));

    assert_eq!(
        app.queue_page.common.slot_list.viewport_offset, 5,
        "a centred cursor (edge None) must not auto-scroll"
    );
}

#[test]
fn tick_after_drop_does_not_autoscroll() {
    use crate::{
        app_message::{Message, PlaybackMessage},
        views::QueueMessage,
        widgets::drag_column::{DragEvent, EdgeZone},
    };

    let mut app = app_with_numbered_queue(20);
    app.queue_page.common.slot_list.set_offset(5, 20);
    let songs = app.library.queue_songs.clone();

    let _ = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Picked { index: 3 }),
        &songs,
    );
    app.queue_page.drag_edge = EdgeZone::Bottom;
    // Drop clears all drag state (clear_drag), so a held edge can't keep
    // scrolling after release.
    let _ = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Dropped {
            index: 3,
            target_index: 7,
        }),
        &songs,
    );
    let before = app.queue_page.common.slot_list.viewport_offset;
    let _ = app.update(Message::Playback(PlaybackMessage::Tick));

    assert_eq!(
        app.queue_page.common.slot_list.viewport_offset, before,
        "no auto-scroll after the drag ends (drag_source + drag_edge cleared)"
    );
}

#[test]
fn tick_without_drag_does_not_autoscroll() {
    use crate::{
        app_message::{Message, PlaybackMessage},
        widgets::drag_column::EdgeZone,
    };

    let mut app = app_with_numbered_queue(20);
    app.queue_page.common.slot_list.set_offset(5, 20);
    // An edge set without an accepted pick must stay inert (proves the
    // drag_source gate; also proves the normal Tick path is untouched).
    app.queue_page.drag_edge = EdgeZone::Bottom;

    let _ = app.update(Message::Playback(PlaybackMessage::Tick));

    assert_eq!(
        app.queue_page.common.slot_list.viewport_offset, 5,
        "no auto-scroll without an accepted pick (drag_source is None)"
    );
}

/// Edge auto-scroll moves the viewport from the tick and dispatches nothing
/// else, so the rows it scrolls in need their artwork from the tick itself.
/// (Drag motion no longer runs the prefetch tail, which used to cover them.)
/// With a real shell and uncached rows that carry an artwork URL, a tick that
/// moved the viewport returns fetch tasks; a tick that left it in place
/// returns none.
#[tokio::test]
async fn tick_edge_autoscroll_prefetches_queue_artwork_for_scrolled_rows() {
    use super::library::test_app_with_shell;
    use crate::{
        views::QueueMessage,
        widgets::drag_column::{DragEvent, EdgeZone},
    };

    const N: usize = 200;
    let (mut app, db_path) = test_app_with_shell().await;
    app.library.queue_songs = make_queue_songs_with_art(N).into();
    app.queue_page.common.slot_list.slot_count = 9;
    app.queue_page.common.slot_list.set_offset(5, N);
    let songs = app.library.queue_songs.clone();
    let _ = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Picked { index: 3 }),
        &songs,
    );
    assert!(app.queue_page.drag_source.is_some());
    app.queue_page.drag_edge = EdgeZone::Bottom;

    // The pick's focus-marker snap can absorb the first tick, so tick until
    // the viewport moves. A tick that leaves it in place dispatches nothing.
    let mut moved = false;
    for _ in 0..3 {
        let before = app.queue_page.common.slot_list.viewport_offset;
        let task = app.tick_within_list_autoscroll();
        if app.queue_page.common.slot_list.viewport_offset == before {
            assert_eq!(task.units(), 0, "an unmoved tick must not dispatch artwork");
        } else {
            assert!(
                task.units() >= 1,
                "a tick that scrolled rows in must dispatch their artwork"
            );
            moved = true;
            break;
        }
    }
    assert!(moved, "holding the bottom edge must advance the viewport");

    // Cursor back in the middle: no scroll, nothing dispatched.
    app.queue_page.drag_edge = EdgeZone::None;
    let before = app.queue_page.common.slot_list.viewport_offset;
    let task = app.tick_within_list_autoscroll();
    assert_eq!(app.queue_page.common.slot_list.viewport_offset, before);
    assert_eq!(task.units(), 0, "edge None must not dispatch artwork");

    // Already at the end: the clamp leaves the offset in place.
    app.queue_page.common.slot_list.set_offset(N - 1, N);
    app.queue_page.drag_edge = EdgeZone::Bottom;
    let task = app.tick_within_list_autoscroll();
    assert_eq!(app.queue_page.common.slot_list.viewport_offset, N - 1);
    assert_eq!(
        task.units(),
        0,
        "a clamped tick at the end must not dispatch"
    );

    let _ = std::fs::remove_file(db_path);
}

#[test]
fn view_switch_clears_stranded_queue_drag() {
    use crate::{
        View,
        app_message::{Message, PlaybackMessage},
        views::QueueMessage,
        widgets::drag_column::{DragEvent, EdgeZone},
    };

    let mut app = app_with_numbered_queue(20);
    let songs = app.library.queue_songs.clone();
    let _ = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Picked { index: 3 }),
        &songs,
    );
    app.queue_page.drag_edge = EdgeZone::Bottom;
    assert!(app.queue_page.drag_source.is_some());

    // A keyboard-driven main-view switch mid-drag unmounts the queue DragColumn
    // before its ButtonReleased fires — the stranded drag must clear here.
    let _ = app.handle_switch_view(View::Albums);

    assert!(
        app.queue_page.drag_source.is_none(),
        "a main-view switch must clear a stranded queue drag"
    );
    assert_eq!(app.queue_page.drag_edge, EdgeZone::None);

    // And a subsequent tick must not auto-scroll.
    let before = app.queue_page.common.slot_list.viewport_offset;
    let _ = app.update(Message::Playback(PlaybackMessage::Tick));
    assert_eq!(app.queue_page.common.slot_list.viewport_offset, before);
}

#[test]
fn clear_stranded_within_list_drag_clears_queue_and_editor() {
    use crate::widgets::drag_column::EdgeZone;

    let mut app = app_with_numbered_queue(20);
    app.queue_page.drag_source = Some(vec![1]);
    app.queue_page.drag_edge = EdgeZone::Top;
    app.queue_page.drag_cursor = Some(iced::Point::new(3.0, 4.0));
    app.queue_page.drag_target_slot = Some(5);

    // Mount an editor carrying its own stranded drag.
    app.playlist_editor = Some(crate::state::PlaylistEditorState::new(
        nokkvi_data::types::playlist_edit::PlaylistEditState::new(
            "p".into(),
            "n".into(),
            "c".into(),
            true,
            Vec::new(),
        ),
    ));
    {
        let editor = app.playlist_editor.as_mut().unwrap();
        editor.drag_source = Some(vec![2]);
        editor.drag_edge = EdgeZone::Bottom;
    }

    app.clear_stranded_within_list_drag();

    assert!(app.queue_page.drag_source.is_none());
    assert_eq!(app.queue_page.drag_edge, EdgeZone::None);
    assert!(app.queue_page.drag_cursor.is_none());
    assert!(app.queue_page.drag_target_slot.is_none());
    let editor = app.playlist_editor.as_ref().unwrap();
    assert!(
        editor.drag_source.is_none(),
        "the editor's drag must clear on the same unmount edge"
    );
    assert_eq!(editor.drag_edge, EdgeZone::None);
}

#[test]
fn tick_edge_top_autoscrolls_queue_viewport_upward() {
    use crate::{
        app_message::{Message, PlaybackMessage},
        views::QueueMessage,
        widgets::drag_column::{DragEvent, EdgeZone},
    };

    let mut app = app_with_numbered_queue(20);
    app.queue_page.common.slot_list.set_offset(15, 20);
    let songs = app.library.queue_songs.clone();

    let _ = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Picked { index: 3 }),
        &songs,
    );
    app.queue_page.drag_edge = EdgeZone::Top;

    let _ = app.update(Message::Playback(PlaybackMessage::Tick));
    let v1 = app.queue_page.common.slot_list.viewport_offset;
    let _ = app.update(Message::Playback(PlaybackMessage::Tick));
    let v2 = app.queue_page.common.slot_list.viewport_offset;

    assert!(
        v2 < v1,
        "holding the top edge must move the viewport up each tick (v1={v1}, v2={v2})"
    );
}

#[test]
fn queue_dragged_during_search_cancels_drag() {
    // A search activating mid-drag cancels the queue gesture (clears the captured
    // source), matching the editor — so it can't silently resume when the search
    // clears while the button is still held.
    use crate::{
        views::QueueMessage,
        widgets::drag_column::{DragEvent, EdgeZone},
    };

    let mut app = app_with_numbered_queue(20);
    let songs = app.library.queue_songs.clone();
    let _ = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Picked { index: 3 }),
        &songs,
    );
    assert!(app.queue_page.drag_source.is_some());

    app.queue_page.common.search_query = "s1".to_string();
    let _ = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Dragged {
            cursor: iced::Point::new(1.0, 2.0),
            edge: EdgeZone::Bottom,
            target_slot: 4,
        }),
        &songs,
    );

    assert!(
        app.queue_page.drag_source.is_none(),
        "a search activating mid-drag must cancel the queue drag"
    );
}

#[test]
fn drag_reorder_drop_past_last_row_appends_to_end() {
    use crate::{
        views::{QueueAction, QueueMessage},
        widgets::drag_column::DragEvent,
    };

    // Short queue (top-packing): 3 rows in a 9-slot window.
    let mut app = app_with_numbered_queue(3);
    app.queue_page.common.slot_list.set_offset(0, 3);
    let songs = app.library.queue_songs.clone();
    let grabbed = songs[0].entry_id;

    let _ = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Picked { index: 0 }),
        &songs,
    );

    // Cursor released below all rows → `compute_target_index` reports
    // `children.len()` (== slot_count, 9), which maps past the last item.
    let (_t, action) = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Dropped {
            index: 0,
            target_index: 9,
        }),
        &songs,
    );

    match action {
        QueueAction::MoveItem {
            source_entry_id,
            to,
        } => {
            assert_eq!(source_entry_id, grabbed);
            assert_eq!(
                to, 3,
                "a drop past the last row appends at end (to == len), not a silent no-op"
            );
        }
        other => panic!("expected MoveItem appending to end, got {other:?}"),
    }
}

/// The destination must be resolved against the LIVE viewport at drop time,
/// including the boundary `effective_center` clamp. When a mid-drag viewport
/// shift moves the list into its end region, `effective_center` clamps away
/// from `slot_count/2`; `slot_to_item_index_for_drop` accounts for that, where
/// a frozen-at-pick mapping would misland by the clamp delta.
#[test]
fn drag_reorder_destination_uses_live_boundary_effective_center() {
    use crate::{
        views::{QueueAction, QueueMessage},
        widgets::drag_column::DragEvent,
    };

    // 14 rows, 9 slots (center 4).
    let mut app = app_with_numbered_queue(14);
    // Pick in the mid region (offset 4 → effective_center 4): slot 4 → item 4.
    app.queue_page.common.slot_list.set_offset(4, 14);
    let songs = app.library.queue_songs.clone();
    let grabbed = songs[4].entry_id;

    let _ = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Picked { index: 4 }),
        &songs,
    );

    // Mid-drag auto-follow re-centers near the END: offset 10 → items_after=4,
    // end_push=5, so effective_center clamps to 5 (not 4).
    app.queue_page.common.slot_list.set_offset(10, 14);

    // Drop at slot 3. Live mapping: 10 + (3 - 5) = item 8. A frozen-center
    // formula would have given 10 + (3 - 4) ... = 9 — off by the clamp delta.
    let (_t, action) = app.queue_page.update(
        QueueMessage::DragReorder(DragEvent::Dropped {
            index: 4,
            target_index: 3,
        }),
        &songs,
    );

    match action {
        QueueAction::MoveItem {
            source_entry_id,
            to,
        } => {
            assert_eq!(source_entry_id, grabbed, "source stays the pick-time row");
            assert_eq!(
                to, 8,
                "destination must use the live boundary effective_center (item 8), not 9"
            );
        }
        other => panic!("expected MoveItem, got {other:?}"),
    }
}

// ============================================================================
// Server queue sync — push/pull (OpenSubsonic indexBasedQueue)
// ============================================================================

/// Page-level passthrough: the header buttons' messages map 1:1 onto their
/// root actions with no page-state side effects.
#[test]
fn push_pull_messages_pass_through_to_actions() {
    let mut page = crate::views::QueuePage::default();

    let (_task, action) = page.update(crate::views::QueueMessage::PushQueue, &[]);
    assert!(
        matches!(action, crate::views::QueueAction::PushQueue),
        "PushQueue passes through, got {action:?}"
    );

    let (_task, action) = page.update(crate::views::QueueMessage::PullQueue, &[]);
    assert!(
        matches!(action, crate::views::QueueAction::PullQueue),
        "PullQueue passes through, got {action:?}"
    );
}

/// Owner default for the empty-queue PUSH edge: block + warn — an empty save
/// would CLEAR the server's stored queue. The guard fires before any
/// backend dispatch, so it is observable without an `app_service`.
#[test]
fn push_queue_with_empty_queue_warns_and_blocks() {
    let mut app = test_app();
    assert!(app.library.queue_songs.is_empty());
    assert!(app.toast.toasts.is_empty());

    let _ = app.handle_queue(crate::views::QueueMessage::PushQueue);

    assert!(
        app.toast.toasts.iter().any(|t| {
            t.level == nokkvi_data::types::toast::ToastLevel::Warning
                && t.message.contains("nothing to push")
        }),
        "empty-queue push warns instead of clearing the server queue"
    );
}

// ============================================================================
// handle_queue row source (characterization)
//
// `handle_queue` resolves slot indices against the rows the queue view shows:
// the search-filtered list while a search is active, the full queue otherwise.
// These pin that contract through the root path for every arm with an
// observable result, with a search whose filtered positions differ from the
// full-queue positions, so a change to how the handler obtains its rows
// (clone vs borrow) can't silently switch an arm to the other list.
// ============================================================================

/// Queue whose "beta" search keeps rows 1 and 3 (filtered positions 0 and 1).
fn app_with_beta_queue() -> crate::Nokkvi {
    let mut app = test_app();
    app.library.queue_songs = vec![
        make_queue_song("s0", "Alpha", "Artist", "Album"),
        make_queue_song("s1", "Beta One", "Artist", "Album"),
        make_queue_song("s2", "Gamma", "Artist", "Album"),
        make_queue_song("s3", "Beta Two", "Artist", "Album"),
    ]
    .into();
    app
}

#[test]
fn focus_on_song_under_search_scrolls_to_filtered_position() {
    use crate::views::QueueMessage;

    let mut app = app_with_beta_queue();
    app.queue_page.common.search_query = "beta".to_string();
    let s3 = app.library.queue_songs[3].entry_id;
    let s2 = app.library.queue_songs[2].entry_id;

    let _ = app.handle_queue(QueueMessage::FocusCurrentPlaying(s3, false));
    assert_eq!(
        app.queue_page.common.slot_list.viewport_offset, 1,
        "s3 sits at filtered position 1 (full position 3)"
    );

    // A row the search hides is not in the list the view shows: no scroll.
    let _ = app.handle_queue(QueueMessage::FocusCurrentPlaying(s2, false));
    assert_eq!(app.queue_page.common.slot_list.viewport_offset, 1);
}

#[test]
fn search_changed_resets_offset_against_filtered_length() {
    use crate::{views::QueueMessage, widgets::SlotListPageMessage};

    let mut app = app_with_numbered_queue(20);
    app.queue_page.common.slot_list.set_offset(5, 20);

    let _ = app.handle_queue(QueueMessage::SlotList(
        SlotListPageMessage::SearchQueryChanged("T1".to_string()),
    ));
    assert_eq!(app.queue_page.common.slot_list.viewport_offset, 0);

    // With the old AND the new search both matching nothing, neither reset
    // applies (an offset needs a non-empty list), so a stale offset stays.
    // Resetting against the full queue's length would move it to 0.
    app.queue_page.common.search_query = "zzz".to_string();
    app.queue_page.common.slot_list.viewport_offset = 5;
    let _ = app.handle_queue(QueueMessage::SlotList(
        SlotListPageMessage::SearchQueryChanged("zzzz".to_string()),
    ));
    assert_eq!(app.queue_page.common.slot_list.viewport_offset, 5);
}

#[test]
fn search_changed_clears_selection_left_by_a_click() {
    use crate::{views::QueueMessage, widgets::SlotListPageMessage};

    let mut app = app_with_numbered_queue(20);
    let _ = app.handle_queue(QueueMessage::SlotList(SlotListPageMessage::SetOffset(
        7,
        iced::keyboard::Modifiers::empty(),
    )));
    assert!(
        app.queue_page
            .common
            .slot_list
            .selected_indices
            .contains(&7)
    );

    // "T1" keeps T1 and T10..T19; filtered row 7 is T16, not the clicked T7.
    let _ = app.handle_queue(QueueMessage::SlotList(
        SlotListPageMessage::SearchQueryChanged("T1".to_string()),
    ));

    let sl = &app.queue_page.common.slot_list;
    assert!(sl.selected_indices.is_empty());
    assert_eq!(sl.anchor_index, None);
    assert_eq!(sl.selected_offset, None);
}

/// Title order of `app_with_sortable_queue`: Alpha(s1), Bravo Beta(s3),
/// Echo(s4), Mike Beta(s2), Zulu Beta(s0). A "beta" search keeps
/// [Bravo Beta, Mike Beta, Zulu Beta].
fn app_with_sortable_queue() -> crate::Nokkvi {
    use nokkvi_data::types::queue_sort_mode::QueueSortMode;

    let mut app = test_app();
    app.library.queue_songs = vec![
        make_queue_song("s0", "Zulu Beta", "Artist", "Album"),
        make_queue_song("s1", "Alpha", "Artist", "Album"),
        make_queue_song("s2", "Mike Beta", "Artist", "Album"),
        make_queue_song("s3", "Bravo Beta", "Artist", "Album"),
        make_queue_song("s4", "Echo", "Artist", "Album"),
    ]
    .into();
    app.queue_page.common.sort_ascending = true;
    app.queue_page.queue_sort_mode = QueueSortMode::Album;
    app.queue_page.common.slot_list.selected_indices.insert(0);
    app.queue_page.common.slot_list.selected_indices.insert(1);
    app
}

fn queue_titles(app: &crate::Nokkvi) -> Vec<&str> {
    app.library
        .queue_songs
        .iter()
        .map(|s| s.title.as_str())
        .collect()
}

#[test]
fn sort_mode_selected_recenters_on_playing_song_in_full_queue() {
    use nokkvi_data::types::queue_sort_mode::QueueSortMode;

    use crate::views::QueueMessage;

    let mut app = app_with_sortable_queue();
    app.scrobble.tracked_song_id = Some("s2".to_string());

    let _ = app.handle_queue(QueueMessage::SortModeSelected(QueueSortMode::Title));

    assert_eq!(
        queue_titles(&app),
        vec!["Alpha", "Bravo Beta", "Echo", "Mike Beta", "Zulu Beta"]
    );
    assert_eq!(
        app.queue_page.common.slot_list.viewport_offset, 3,
        "Mike Beta sits at full position 3"
    );
    assert!(app.queue_page.queue_sorted);
    assert!(app.queue_page.common.slot_list.selected_indices.is_empty());
}

#[test]
fn sort_mode_selected_under_search_recenters_on_filtered_position() {
    use nokkvi_data::types::queue_sort_mode::QueueSortMode;

    use crate::views::QueueMessage;

    let mut app = app_with_sortable_queue();
    app.queue_page.common.search_query = "beta".to_string();
    app.scrobble.tracked_song_id = Some("s2".to_string());

    let _ = app.handle_queue(QueueMessage::SortModeSelected(QueueSortMode::Title));

    assert_eq!(
        queue_titles(&app),
        vec!["Alpha", "Bravo Beta", "Echo", "Mike Beta", "Zulu Beta"],
        "the sort reorders the full queue, not only the filtered rows"
    );
    assert_eq!(
        app.queue_page.common.slot_list.viewport_offset, 1,
        "Mike Beta sits at filtered position 1 (full position 3)"
    );
    assert!(app.queue_page.queue_sorted);
    assert!(app.queue_page.common.slot_list.selected_indices.is_empty());
}

#[test]
fn sort_mode_selected_under_search_clamps_to_start_when_playing_song_hidden() {
    use nokkvi_data::types::queue_sort_mode::QueueSortMode;

    use crate::views::QueueMessage;

    let mut app = app_with_sortable_queue();
    app.queue_page.common.search_query = "beta".to_string();
    // Alpha doesn't match the search.
    app.scrobble.tracked_song_id = Some("s1".to_string());
    app.queue_page.common.slot_list.viewport_offset = 2;

    let _ = app.handle_queue(QueueMessage::SortModeSelected(QueueSortMode::Title));

    assert_eq!(app.queue_page.common.slot_list.viewport_offset, 0);
}

#[test]
fn sort_order_toggle_under_search_recenters_on_filtered_position() {
    use nokkvi_data::types::queue_sort_mode::QueueSortMode;

    use crate::{views::QueueMessage, widgets::SlotListPageMessage};

    let mut app = app_with_sortable_queue();
    app.queue_page.queue_sort_mode = QueueSortMode::Title;
    app.queue_page.common.search_query = "beta".to_string();
    app.scrobble.tracked_song_id = Some("s3".to_string());

    // Ascending → descending: Zulu Beta, Mike Beta, Echo, Bravo Beta, Alpha.
    let _ = app.handle_queue(QueueMessage::SlotList(SlotListPageMessage::ToggleSortOrder));

    assert_eq!(
        queue_titles(&app),
        vec!["Zulu Beta", "Mike Beta", "Echo", "Bravo Beta", "Alpha"]
    );
    assert_eq!(
        app.queue_page.common.slot_list.viewport_offset, 2,
        "Bravo Beta sits at filtered position 2 (full position 3)"
    );
    assert!(app.queue_page.queue_sorted);
    assert!(app.queue_page.common.slot_list.selected_indices.is_empty());
}

#[test]
fn play_song_under_search_indexes_filtered_rows() {
    use crate::{
        app_message::Message,
        views::{QueueMessage, queue::QueueContextEntry},
    };

    let play = |row| {
        Message::Queue(QueueMessage::ContextMenuAction(
            row,
            QueueContextEntry::Play,
        ))
    };
    let mut session = crate::test_session::Session::start();
    session.queue(13, 0);
    session.app.queue_page.common.search_query = "song 1".to_owned();

    // The search keeps Song 1, 10, 11 and 12: there is no row 5, though the
    // whole queue has one.
    session.send(play(5));
    assert!(session.streamed().is_empty(), "{:?}", session.streamed());

    session.send(play(1));
    assert_eq!(session.streamed(), ["s10"]);
}

/// The artwork tail prefetches the rows the view shows. With a real shell and
/// rows that carry an artwork URL, a search that matches nothing leaves the
/// tail nothing to fetch, while the full queue (or a matching search) has
/// uncached rows.
#[tokio::test]
async fn queue_artwork_tail_reads_filtered_rows_under_search() {
    use super::library::test_app_with_shell;
    use crate::{app_message::Message, views::QueueMessage, widgets::SlotListPageMessage};

    let (mut app, db_path) = test_app_with_shell().await;
    app.settings.queue_layout = nokkvi_data::types::player_settings::QueueLayout::Slots;
    app.library.queue_songs = make_queue_songs_with_art(20).into();
    let nav_down = || Message::Queue(QueueMessage::SlotList(SlotListPageMessage::NavigateDown));

    let task = app.update(nav_down());
    assert!(
        task.units() >= 1,
        "no search: the full queue has rows to fetch"
    );

    app.queue_page.common.search_query = "T1".to_string();
    let task = app.update(nav_down());
    assert!(task.units() >= 1, "a matching search has rows to fetch");

    app.queue_page.common.search_query = "zzz".to_string();
    let task = app.update(nav_down());
    assert_eq!(
        task.units(),
        0,
        "a search matching nothing leaves nothing to fetch"
    );

    // Switching the search on in the same message: the tail reads the NEW
    // filter, not the rows from before it.
    app.queue_page.common.search_query.clear();
    let task = app.update(Message::Queue(QueueMessage::SlotList(
        SlotListPageMessage::SearchQueryChanged("zzz".to_string()),
    )));
    assert_eq!(
        task.units(),
        0,
        "the tail must read the list the new search produced"
    );

    let _ = std::fs::remove_file(db_path);
}

/// After a remove, the artwork tail reads the rows the view shows next, so
/// the removed row gets no fetch, with or without a search. With a real shell
/// and uncached rows that carry an artwork URL, each remaining row in the
/// prefetch window is one fetch task (`LoadLarge` is a `Task::done`, zero
/// units).
#[tokio::test]
async fn remove_from_queue_tail_prefetches_only_remaining_rows() {
    use super::library::test_app_with_shell;
    use crate::{
        app_message::Message,
        views::{QueueMessage, queue::QueueContextEntry},
    };

    let (mut app, db_path) = test_app_with_shell().await;
    let remove_row_0 = || {
        Message::Queue(QueueMessage::ContextMenuAction(
            0,
            QueueContextEntry::RemoveFromQueue,
        ))
    };

    app.library.queue_songs = make_queue_songs_with_art(3).into();
    let task = app.update(remove_row_0());
    assert_eq!(app.library.queue_songs.len(), 2);
    assert_eq!(task.units(), 2, "no search: fetches for the two rows left");

    // "T1" keeps T1, T10, T11; filtered row 0 is T1.
    app.library.queue_songs = make_queue_songs_with_art(12).into();
    app.queue_page.common.search_query = "T1".to_string();
    let task = app.update(remove_row_0());
    assert_eq!(app.library.queue_songs.len(), 11);
    assert!(app.library.queue_songs.iter().all(|s| s.title != "T1"));
    assert_eq!(
        task.units(),
        2,
        "under a search: fetches for the two matches left"
    );

    let _ = std::fs::remove_file(db_path);
}

/// Expected entry_id order after dropping `moved` (queue positions, any
/// order) before the row at `raw_target` (`len` = append): the old
/// remove/insert semantics, written as a filter.
fn expected_batch_order(ids: &[u64], moved: &[usize], raw_target: usize) -> Vec<u64> {
    let is_moved = |i: &usize| moved.contains(i);
    let kept: Vec<usize> = (0..ids.len()).filter(|i| !is_moved(i)).collect();
    let block: Vec<usize> = (0..ids.len()).filter(|i| is_moved(i)).collect();
    let k = kept.iter().filter(|&&i| i < raw_target).count();
    kept[..k]
        .iter()
        .chain(&block)
        .chain(&kept[k..])
        .map(|&i| ids[i])
        .collect()
}

/// The queue position a drop on `target_slot` resolves to (`len` = append),
/// against the slot count `handle_queue` resyncs before the page maps it.
fn drop_target_item(app: &mut crate::Nokkvi, target_slot: usize) -> usize {
    let total = app.library.queue_songs.len();
    app.resync_slot_counts();
    app.queue_page
        .common
        .slot_list
        .slot_to_item_index_for_drop(target_slot, total)
        .unwrap_or(total)
}

/// Drop a pick-time batch (`moved`, queue positions) through the root handler
/// onto `target_slot`, and return (expected, actual) entry_id orders.
fn drop_batch_through_root(
    app: &mut crate::Nokkvi,
    moved: &[usize],
    target_slot: usize,
) -> (Vec<u64>, Vec<u64>) {
    use crate::{views::QueueMessage, widgets::drag_column::DragEvent};

    let ids: Vec<u64> = app.library.queue_songs.iter().map(|s| s.entry_id).collect();
    assert!(
        moved.iter().all(|&i| i < ids.len()),
        "moved rows must exist"
    );
    let raw_target = drop_target_item(app, target_slot);
    // Pick-time snapshot, deliberately not in queue order.
    app.queue_page.drag_source = Some(moved.iter().rev().map(|&i| ids[i]).collect());

    let _ = app.handle_queue(QueueMessage::DragReorder(DragEvent::Dropped {
        index: 0,
        target_index: target_slot,
    }));

    let actual = app.library.queue_songs.iter().map(|s| s.entry_id).collect();
    (expected_batch_order(&ids, moved, raw_target), actual)
}

#[test]
fn batch_drop_through_root_moves_block_before_target_row() {
    let mut app = app_with_numbered_queue(40);
    app.queue_page.common.slot_list.set_offset(20, 40);
    let target = drop_target_item(&mut app, 1);
    let target_id = app.library.queue_songs[target].entry_id;
    // Rows on both sides of the target, none of them the target itself.
    let moved = [2, 5, 30, 31];
    assert!(
        target > 5 && target < 30,
        "precondition: target at {target}"
    );

    let (expected, actual) = drop_batch_through_root(&mut app, &moved, 1);
    assert_eq!(actual, expected);
    let at = actual.iter().position(|&id| id == target_id);
    assert_eq!(
        at,
        Some(target - 2 + 4),
        "the block of 4 lands right above the target"
    );
    assert!(app.queue_page.drag_source.is_none());
}

#[test]
fn batch_drop_through_root_onto_a_moved_row_lands_where_it_sat() {
    let mut app = app_with_numbered_queue(40);
    app.queue_page.common.slot_list.set_offset(20, 40);
    let target = drop_target_item(&mut app, 1);
    assert!(
        target > 3 && target + 2 < 40,
        "precondition: target at {target}"
    );

    let (expected, actual) = drop_batch_through_root(&mut app, &[3, target, target + 2], 1);
    assert_eq!(actual, expected);
}

#[test]
fn batch_drop_through_root_past_the_end_appends() {
    let mut app = app_with_numbered_queue(6);
    app.queue_page.common.slot_list.set_offset(5, 6);
    // The last slot sits past the final row of a short, end-scrolled list.
    let last_slot = app.queue_page.common.slot_list.slot_count - 1;
    assert_eq!(
        drop_target_item(&mut app, last_slot),
        6,
        "precondition: past-end drop"
    );
    let ids: Vec<u64> = app.library.queue_songs.iter().map(|s| s.entry_id).collect();

    let (expected, actual) = drop_batch_through_root(&mut app, &[0, 2], last_slot);
    assert_eq!(actual, expected);
    assert_eq!(
        &actual[4..],
        &[ids[0], ids[2]],
        "the moved rows land at the end in their queue order"
    );
}

// ============================================================================
// Within-list drag maps slots through the RENDERED slot count
//
// The pick and drop handlers map a drag slot to a row through the stored
// `slot_count`; the rows under the cursor come from the count the render
// budgets. With extra chrome up (once the "Playing From" banner, now the
// playing playlist's open detail block), a resync that ignores it stores a
// larger count, so mid-list the pick grabbed the row above the one under the
// cursor and near the end it was off by two.
// ============================================================================

/// A 40-row queue with the playing playlist's detail block open, at a window
/// height where the block changes the slot count (and at least 9 rows
/// render). Holds the theme lock and the Full toolbar (the detail block opens
/// only under it) for the test's lifetime, so the artwork / auto-hide atomics
/// stay put.
fn detail_drag_app() -> (crate::Nokkvi, crate::test_helpers::FullToolbar) {
    use nokkvi_data::types::player_settings::ArtworkColumnMode;

    let guard = crate::test_helpers::FullToolbar::locked();
    crate::theme::set_artwork_column_mode(ArtworkColumnMode::Auto);
    crate::theme::set_autohide_toolbar(false);

    let mut app = app_with_numbered_queue(40);
    app.window.width = 1400.0;
    app.active_playlist_info = Some(active_ctx(None));
    app.queue_page.playlist_strip_expanded = true;
    let height = (400..=2000)
        .map(|h| h as f32)
        .find(|&h| {
            app.window.height = h;
            let with_detail = rendered_slot_count(&app);
            app.queue_page.playlist_strip_expanded = false;
            let without_detail = rendered_slot_count(&app);
            app.queue_page.playlist_strip_expanded = true;
            with_detail >= 9 && with_detail != without_detail
        })
        .expect("setup invariant: a height where the detail block changes the slot count");
    app.window.height = height;
    (app, guard)
}

/// The slot count `QueuePage::view` renders for the app's current state.
fn rendered_slot_count(app: &crate::Nokkvi) -> usize {
    rendered_slot_config(app).slot_count
}

fn rendered_slot_config(app: &crate::Nokkvi) -> crate::widgets::slot_list::SlotListConfig {
    use crate::{views::queue::view::queue_effective_chrome, widgets::slot_list::SlotListConfig};
    let vd = app.build_queue_view_data(crate::widgets::base_slot_list_layout::ArtworkBleed::NONE);
    SlotListConfig::with_dynamic_slots(vd.window_height, queue_effective_chrome(&vd.chrome))
}

/// The queue row the render shows at `slot` (`allow_end`: a drop past the
/// last row maps to `len`).
fn rendered_item(app: &crate::Nokkvi, slot: usize, allow_end: bool) -> Option<usize> {
    let cfg = rendered_slot_config(app);
    app.queue_page.common.slot_list.slot_to_item(
        slot,
        app.library.queue_songs.len(),
        cfg.slot_count,
        cfg.center_slot,
        allow_end,
    )
}

/// Top of the list, mid-list, and near the end.
const DRAG_OFFSETS: [usize; 3] = [0, 20, 38];

#[test]
fn drag_pick_grabs_the_rendered_row_with_the_detail_block_open() {
    use crate::{app_message::Message, views::QueueMessage, widgets::drag_column::DragEvent};

    let (mut app, _guard) = detail_drag_app();
    let total = app.library.queue_songs.len();
    let slots = rendered_slot_count(&app);

    let mut mismatches = Vec::new();
    for offset in DRAG_OFFSETS {
        for slot in 0..slots {
            app.queue_page.common.slot_list.set_offset(offset, total);
            app.queue_page.drag_source = None;
            let expected =
                rendered_item(&app, slot, false).map(|i| vec![app.library.queue_songs[i].entry_id]);

            let _ = app.update(Message::Queue(QueueMessage::DragReorder(
                DragEvent::Picked { index: slot },
            )));

            if app.queue_page.drag_source != expected {
                mismatches.push((offset, slot, app.queue_page.drag_source.clone(), expected));
            }
        }
    }
    assert!(
        mismatches.is_empty(),
        "picks that grabbed a row other than the one rendered under the cursor \
         ({slots} rendered slots), as (offset, slot, grabbed, rendered): {mismatches:?}"
    );
}

#[test]
fn drag_drop_lands_on_the_rendered_row_with_the_detail_block_open() {
    use crate::{app_message::Message, views::QueueMessage, widgets::drag_column::DragEvent};

    let (mut app, _guard) = detail_drag_app();
    let original = app.library.queue_songs.clone();
    let ids: Vec<u64> = original.iter().map(|s| s.entry_id).collect();
    let total = ids.len();
    let slots = rendered_slot_count(&app);

    let mut mismatches = Vec::new();
    for offset in DRAG_OFFSETS {
        for slot in 0..slots {
            app.library.queue_songs = original.clone();
            app.queue_page.common.slot_list.set_offset(offset, total);
            let target = rendered_item(&app, slot, true).unwrap_or(total);
            // A source row well clear of the target, so every drop moves it.
            let source = if target >= total / 2 { 0 } else { total - 1 };
            app.queue_page.drag_source = Some(vec![ids[source]]);

            let _ = app.update(Message::Queue(QueueMessage::DragReorder(
                DragEvent::Dropped {
                    index: 0,
                    target_index: slot,
                },
            )));

            let actual: Vec<u64> = app.library.queue_songs.iter().map(|s| s.entry_id).collect();
            if actual != expected_batch_order(&ids, &[source], target) {
                let landed_above = actual
                    .iter()
                    .position(|&id| id == ids[source])
                    .and_then(|at| actual.get(at + 1))
                    .and_then(|id| ids.iter().position(|i| i == id));
                mismatches.push((offset, slot, target, landed_above));
            }
        }
    }
    assert!(
        mismatches.is_empty(),
        "drops that landed somewhere other than above the row rendered under the \
         cursor ({slots} rendered slots), as (offset, slot, rendered row, landed above \
         row): {mismatches:?}"
    );
}

// ══════════════════════════════════════════════════════════════════════════════
//  Remove Duplicates (queue row menu)
// ══════════════════════════════════════════════════════════════════════════════

/// A queue with one row per id in `ids` (repeats are duplicate rows with
/// their own entry_ids); titles are `Song <id>` so a search can target one.
/// A queue of `ids` in the Slots layout, whose focus is a slot offset.
fn app_with_queue(ids: &[&str]) -> crate::Nokkvi {
    let mut app = test_app();
    app.settings.queue_layout = nokkvi_data::types::player_settings::QueueLayout::Slots;
    app.library.queue_songs = ids
        .iter()
        .map(|id| make_queue_song(id, &format!("Song {id}"), "Artist", "Album"))
        .collect();
    app
}

fn queue_ids(app: &crate::Nokkvi) -> Vec<&str> {
    app.library
        .queue_songs
        .iter()
        .map(|s| s.id.as_str())
        .collect()
}

fn remove_queue_duplicates(app: &mut crate::Nokkvi) {
    use crate::views::{QueueMessage, queue::QueueContextEntry};

    let _ = app.handle_queue(QueueMessage::ContextMenuAction(
        0,
        QueueContextEntry::RemoveDuplicates,
    ));
}

/// The backend's answer to Remove Duplicates: the rows it dropped.
fn duplicates_removed(app: &mut crate::Nokkvi, dropped: Vec<u64>) {
    let _ = app.update(crate::app_message::Message::QueueLoader(
        crate::app_message::QueueLoaderMessage::DuplicatesRemoved(dropped),
    ));
}

fn entry_ids_at(app: &crate::Nokkvi, rows: &[usize]) -> Vec<u64> {
    rows.iter()
        .map(|&i| app.library.queue_songs[i].entry_id)
        .collect()
}

fn last_queue_toast(
    app: &crate::Nokkvi,
) -> Option<(nokkvi_data::types::toast::ToastLevel, String)> {
    app.toast
        .toasts
        .back()
        .map(|t| (t.level, t.message.clone()))
}

#[test]
fn queue_remove_duplicates_waits_for_the_backend() {
    // Which copy of the playing song stays hangs on the live play cursor,
    // which the UI mirror lags; the menu entry asks the backend and the rows
    // stay until its answer arrives. The selection's indices are dropped at
    // once (they shift either way).
    let mut app = app_with_queue(&["a", "b", "a", "c"]);
    app.queue_page.common.slot_list.selected_indices.insert(1);
    app.queue_page.common.slot_list.selected_indices.insert(3);
    let before: Vec<u64> = app.library.queue_songs.iter().map(|s| s.entry_id).collect();

    remove_queue_duplicates(&mut app);

    let after: Vec<u64> = app.library.queue_songs.iter().map(|s| s.entry_id).collect();
    assert_eq!(after, before, "no optimistic guess at the kept copies");
    assert!(app.queue_page.common.slot_list.selected_indices.is_empty());
}

#[test]
fn queue_duplicates_removed_drops_the_backend_rows() {
    // The backend kept the playing second a and dropped the first.
    let mut app = app_with_queue(&["a", "b", "a", "c"]);
    let dropped = entry_ids_at(&app, &[0]);

    duplicates_removed(&mut app, dropped);

    assert_eq!(queue_ids(&app), ["b", "a", "c"]);
}

#[test]
fn queue_duplicates_removed_under_a_search_shows_the_survivors() {
    // The search shows both b; the dropped hidden a goes too, and the rows
    // the view reads afterwards are the filtered survivors.
    let mut app = app_with_queue(&["a", "b", "a", "b"]);
    app.queue_page.common.search_query = "song b".to_string();
    assert_eq!(app.filter_queue_songs().len(), 2, "the search shows both b");
    let dropped = entry_ids_at(&app, &[2, 3]);

    duplicates_removed(&mut app, dropped);

    assert_eq!(queue_ids(&app), ["a", "b"]);
    let shown: Vec<String> = app
        .filter_queue_songs()
        .iter()
        .map(|s| s.id.clone())
        .collect();
    assert_eq!(shown, ["b"]);
}

#[test]
fn queue_duplicates_removed_with_none_found_says_so() {
    use nokkvi_data::types::toast::ToastLevel;

    let mut app = app_with_queue(&["a", "b", "c"]);
    let before: Vec<u64> = app.library.queue_songs.iter().map(|s| s.entry_id).collect();

    duplicates_removed(&mut app, Vec::new());

    let after: Vec<u64> = app.library.queue_songs.iter().map(|s| s.entry_id).collect();
    assert_eq!(after, before, "nothing removed");
    assert_eq!(
        last_queue_toast(&app),
        Some((ToastLevel::Info, "No duplicates found".to_string()))
    );
}

#[test]
fn queue_duplicates_removed_settles_the_slot_list() {
    // One album queued four times, row 18 clicked (the focus marker the next
    // scroll snaps to): after the shrink to 5 rows neither the viewport nor
    // the marker may sit past the end.
    let ids: Vec<String> = (0..20).map(|i| format!("s{}", i % 5)).collect();
    let id_refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    let mut app = app_with_queue(&id_refs);
    {
        let slot_list = &mut app.queue_page.common.slot_list;
        slot_list.selected_indices.insert(12);
        slot_list.anchor_index = Some(12);
        slot_list.selected_offset = Some(18);
        slot_list.viewport_offset = 18;
    }
    let dropped = entry_ids_at(&app, &(5..20).collect::<Vec<_>>());

    duplicates_removed(&mut app, dropped);

    assert_eq!(app.library.queue_songs.len(), 5);
    let slot_list = &app.queue_page.common.slot_list;
    assert!(slot_list.selected_indices.is_empty(), "selection cleared");
    assert_eq!(slot_list.anchor_index, None, "anchor cleared");
    assert_eq!(slot_list.selected_offset, None, "focus marker cleared");
    assert!(
        slot_list.viewport_offset < 5,
        "viewport offset {} clamped into the shrunk queue",
        slot_list.viewport_offset
    );
}

#[test]
fn queue_duplicates_removed_toast_counts() {
    let mut app = app_with_queue(&["a", "b", "a"]);
    let dropped = entry_ids_at(&app, &[2]);
    duplicates_removed(&mut app, dropped);
    assert_eq!(
        last_queue_toast(&app).map(|(_, m)| m),
        Some("Removed 1 duplicate".to_string())
    );

    let mut app = app_with_queue(&["a", "a", "a", "b", "b"]);
    let dropped = entry_ids_at(&app, &[1, 2, 4]);
    duplicates_removed(&mut app, dropped);
    assert_eq!(
        last_queue_toast(&app).map(|(_, m)| m),
        Some("Removed 3 duplicates".to_string())
    );
}

#[test]
fn remove_from_queue_settles_the_slot_list_after_a_large_removal() {
    use crate::views::{QueueMessage, queue::QueueContextEntry};

    let ids: Vec<String> = (0..20).map(|i| format!("s{i}")).collect();
    let id_refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    let mut app = app_with_queue(&id_refs);
    for i in 5..20 {
        app.queue_page.common.slot_list.selected_indices.insert(i);
    }
    app.queue_page.common.slot_list.selected_offset = Some(18);
    app.queue_page.common.slot_list.viewport_offset = 18;

    let _ = app.handle_queue(QueueMessage::ContextMenuAction(
        18,
        QueueContextEntry::RemoveFromQueue,
    ));

    assert_eq!(app.library.queue_songs.len(), 5);
    let slot_list = &app.queue_page.common.slot_list;
    assert_eq!(slot_list.selected_offset, Some(4), "the last row left");
    assert!(
        slot_list.viewport_offset < 5,
        "the viewport must not sit past the end, where every slot renders empty"
    );
}

/// The rows leave the view at once; the queue that plays must lose the same
/// ones, or they still play and are back at the next start.
#[test]
fn removing_ticked_songs_removes_every_one_from_the_queue_that_plays() {
    use crate::{
        app_message::Message,
        views::{QueueMessage, queue::QueueContextEntry},
        widgets::SlotListPageMessage,
    };
    let mut session = crate::test_session::Session::start();
    session.queue(4, 0);
    for row in [1, 2] {
        let tick = SlotListPageMessage::SelectionToggle(row);
        session.send(Message::Queue(QueueMessage::SlotList(tick)));
    }
    let remove = QueueMessage::ContextMenuAction(1, QueueContextEntry::RemoveFromQueue);
    session.send(Message::Queue(remove));
    session.until("s0 and s3 are left", |s| s.queued() == ["s0", "s3"]);
}
