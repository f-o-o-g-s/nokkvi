//! Tests for the Harbour home view's update handlers.
//!
//! Harbour is now a slot-list `ViewPage`: a single flattened, heterogeneous
//! row list (sections + items + hints) built by `build_harbour_rows`, driven
//! through the shared `SlotList(SlotListPageMessage)` carrier. All assertions
//! are on observable `Nokkvi` / `HarbourPage` state — `app_service` is `None`
//! under `test_app()`, so `shell_task` / play helpers yield no async work. The
//! tests at the end run it, with a [`Session`].

use nokkvi_data::types::player_settings::TrackArtwork;

use super::playback::{make_playback_update, radio_playing};
use crate::{
    View,
    app_message::{HarbourLoaderMessage, HarbourShelvesData, PlaybackStateUpdate},
    test_helpers::*,
    test_session::Session,
    views::{
        HarbourMessage,
        harbour::{HarbourRow, HarbourSection, HarbourSectionId},
    },
    widgets::SlotListPageMessage,
};

/// A test app with the collapsible shelf headers on (Settings → General →
/// Expandable Harbour Shelves). Most of this file pins that mode's headers and
/// picks; the one-press shelves (the default) have their own block at the end.
fn expandable_app() -> crate::Nokkvi {
    let mut app = test_app();
    app.settings.harbour_expandable_shelves = true;
    app
}

fn search_results_with_genre() -> Box<nokkvi_data::types::library_search::LibrarySearchResults> {
    use nokkvi_data::types::{genre::Genre, library_search::LibrarySearchResults};
    Box::new(LibrarySearchResults {
        genres: vec![Genre {
            id: "g1".into(),
            name: "Ambient".into(),
            album_count: 0,
            song_count: 0,
        }],
        ..Default::default()
    })
}

/// Minimal played `Song` for Recently Played shelf tests. `play_date` is set so
/// the subtitle exercises the "Played <relative>" formatting; clear it in a test
/// that needs the no-date path. Mirrors the Similar view's `test_song` fixture
/// (the data crate's `Song::test_default` is `#[cfg(test)]`-gated to that crate).
fn make_recent_song(
    id: &str,
    title: &str,
    artist: &str,
    album_id: &str,
) -> nokkvi_data::types::song::Song {
    nokkvi_data::types::song::Song {
        id: id.to_string(),
        title: title.to_string(),
        artist: artist.to_string(),
        artist_id: None,
        album: "Album".to_string(),
        album_id: Some(album_id.to_string()),
        cover_art: None,
        duration: 180,
        track: None,
        disc: None,
        year: None,
        genre: None,
        path: String::new(),
        size: 0,
        bitrate: None,
        starred: false,
        play_count: None,
        bpm: None,
        channels: None,
        comment: None,
        rating: None,
        album_artist: None,
        suffix: None,
        sample_rate: None,
        created_at: None,
        play_date: Some("2020-01-01T00:00:00Z".to_string()),
        compilation: None,
        bit_depth: None,
        updated_at: None,
        replay_gain: None,
        tags: None,
        participants: None,
        original_position: None,
    }
}

fn shelves_with_albums() -> Box<HarbourShelvesData> {
    Box::new(HarbourShelvesData {
        recently_played: vec![make_recent_song("s1", "Recent Track", "Artist", "al1")],
        recently_added: vec![make_album("a1", "Added", "Artist")],
        most_played_songs: Vec::new(),
        most_played_albums: Vec::new(),
        most_played_artists: Vec::new(),
        most_played_genres: vec![make_genre("g1", "Ambient")],
        random_album: Some(make_album("ra1", "Drawn", "Artist")),
        random_artist: Some(search_artist("rar1", "Draw Artist")),
        random_songs: vec![make_recent_song("rs1", "Draw Track", "Artist", "al9")],
        random_genre: Some(make_genre("Rock", "Rock")),
        random_playlist: Some(make_playlist("p1", "Mix")),
    })
}

#[test]
fn switch_view_to_harbour_sets_current_view() {
    let mut app = test_app();
    assert_eq!(app.current_view, View::Queue); // default

    let _ = app.handle_switch_view(View::Harbour);
    assert_eq!(app.current_view, View::Harbour);
}

#[test]
fn load_harbour_arms_shelf_loading_and_bumps_generation() {
    let mut app = test_app();
    assert!(!app.harbour.shelves_loading);
    let gen_before = app.harbour.shelves_generation.current();

    let _ = app.handle_load_harbour();

    assert!(
        app.harbour.shelves_loading,
        "LoadHarbour must set the loading flag before dispatching the fetch"
    );
    assert_eq!(
        app.harbour.shelves_generation.current(),
        gen_before.wrapping_add(1),
        "each load bumps the stale-drop generation"
    );
}

#[test]
fn search_changed_captures_query() {
    let mut app = test_app();
    assert!(app.harbour.search_query.is_empty());

    let _ = app.handle_harbour(HarbourMessage::SearchChanged("night".into()));
    assert_eq!(app.harbour.search_query, "night");

    // Clearing the query empties it again.
    let _ = app.handle_harbour(HarbourMessage::SearchChanged(String::new()));
    assert!(app.harbour.search_query.is_empty());
}

#[test]
fn harbour_is_start_view_eligible_and_round_trips() {
    assert_eq!(View::Harbour.start_view_option(), Some("Harbour"));
    assert_eq!(View::from_start_view_name("Harbour"), Some(View::Harbour));
}

/// The keys that steer a list, and Refresh, act on the page these answer.
#[test]
fn harbour_has_a_view_page() {
    let mut app = test_app();
    assert!(app.view_page(View::Harbour).is_some());
    assert!(app.view_page_mut(View::Harbour).is_some());
}

#[test]
fn switching_off_harbour_does_not_wedge_current_view() {
    // Round-trip through Harbour and back — guards against a missing switch-view
    // arm silently trapping the user.
    let mut app = test_app();
    let _ = app.handle_switch_view(View::Harbour);
    assert_eq!(app.current_view, View::Harbour);
    let _ = app.handle_switch_view(View::Albums);
    assert_eq!(app.current_view, View::Albums);
}

// --- Shelf pipeline ---

#[test]
fn shelves_loaded_populates_all_shelves_and_clears_loading() {
    let mut app = test_app();
    app.harbour.shelves_loading = true;
    let generation = app.harbour.shelves_generation.current();

    let _ = app.handle_harbour_loader(HarbourLoaderMessage::ShelvesLoaded {
        generation,
        result: Ok(shelves_with_albums()),
    });

    assert!(!app.harbour.shelves_loading, "loading flag cleared");
    assert_eq!(app.harbour.recently_played.len(), 1);
    assert_eq!(app.harbour.recently_added.len(), 1);
    assert_eq!(app.harbour.most_played_genres.len(), 1);
    assert!(
        app.harbour.random_album.is_some(),
        "random album pick lands"
    );
    assert!(
        app.harbour.random_artist.is_some(),
        "random artist pick lands"
    );
    assert_eq!(app.harbour.random_songs.len(), 1);
    assert!(
        app.harbour.random_genre.is_some(),
        "random genre pick lands"
    );
    assert!(
        app.harbour.random_playlist.is_some(),
        "random playlist pick lands"
    );
    assert!(!app.harbour.shelves_empty());
}

#[test]
fn shelves_loaded_with_stale_generation_is_dropped() {
    let mut app = test_app();
    // Simulate a newer load having bumped the generation after this result's
    // fetch was dispatched.
    app.harbour.shelves_generation = crate::state::StaleDropGen::at(5);
    app.harbour.shelves_loading = true;

    let _ = app.handle_harbour_loader(HarbourLoaderMessage::ShelvesLoaded {
        generation: 4, // stale
        result: Ok(shelves_with_albums()),
    });

    assert!(
        app.harbour.shelves_empty(),
        "stale result must not populate"
    );
    assert!(
        app.harbour.shelves_loading,
        "stale result must not clear the loading flag of the newer load"
    );
}

#[test]
fn shelves_load_error_clears_loading_and_toasts() {
    let mut app = test_app();
    app.harbour.shelves_loading = true;
    let generation = app.harbour.shelves_generation.current();
    assert!(app.toast.toasts.is_empty());

    let _ = app.handle_harbour_loader(HarbourLoaderMessage::ShelvesLoaded {
        generation,
        result: Err("boom".to_string()),
    });

    assert!(!app.harbour.shelves_loading, "loading cleared on error");
    assert!(app.harbour.shelves_empty(), "no shelves on error");
    assert!(!app.toast.toasts.is_empty(), "error surfaces a toast");
}

#[test]
fn playlist_quad_ids_loaded_sets_ids_on_the_random_pick() {
    let mut app = test_app();
    app.harbour.random_playlist = Some(make_playlist("p1", "Mix"));
    let generation = app.harbour.shelves_generation.current();

    let _ = app.handle_harbour_loader(HarbourLoaderMessage::PlaylistQuadIdsLoaded {
        generation,
        results: vec![("p1".to_string(), vec!["al1".to_string(), "al2".to_string()])],
    });

    assert_eq!(
        app.harbour
            .random_playlist
            .as_ref()
            .map(|p| p.artwork_album_ids.clone())
            .unwrap_or_default(),
        vec!["al1".to_string(), "al2".to_string()]
    );
}

#[test]
fn playlist_quad_ids_loaded_stale_generation_dropped() {
    let mut app = test_app();
    app.harbour.random_playlist = Some(make_playlist("p1", "Mix"));
    app.harbour.shelves_generation = crate::state::StaleDropGen::at(9);

    let _ = app.handle_harbour_loader(HarbourLoaderMessage::PlaylistQuadIdsLoaded {
        generation: 8, // stale
        results: vec![("p1".to_string(), vec!["al1".to_string()])],
    });

    assert!(
        app.harbour
            .random_playlist
            .as_ref()
            .is_some_and(|p| p.artwork_album_ids.is_empty()),
        "stale quad ids must not be applied"
    );
}

#[test]
fn genre_quad_ids_loaded_sets_artwork_album_ids() {
    let mut app = test_app();
    app.harbour.most_played_genres = vec![make_genre("Rock", "Rock")];
    let generation = app.harbour.shelves_generation.current();

    let _ = app.handle_harbour_loader(HarbourLoaderMessage::GenreQuadIdsLoaded {
        generation,
        results: vec![(
            "Rock".to_string(),
            vec!["al1".to_string(), "al2".to_string()],
        )],
    });

    assert_eq!(
        app.harbour.most_played_genres[0].artwork_album_ids,
        vec!["al1".to_string(), "al2".to_string()]
    );
}

#[test]
fn genre_quad_ids_loaded_stale_generation_dropped() {
    let mut app = test_app();
    app.harbour.most_played_genres = vec![make_genre("Rock", "Rock")];
    app.harbour.shelves_generation = crate::state::StaleDropGen::at(9);

    let _ = app.handle_harbour_loader(HarbourLoaderMessage::GenreQuadIdsLoaded {
        generation: 8, // stale
        results: vec![("Rock".to_string(), vec!["al1".to_string()])],
    });

    assert!(
        app.harbour.most_played_genres[0]
            .artwork_album_ids
            .is_empty(),
        "stale genre quad ids must not be applied"
    );
}

// --- Row model (build_harbour_rows) ---

#[test]
fn shelves_mode_builds_sections_then_random_block_in_nav_order() {
    use crate::views::harbour::RandomKind;

    let mut app = expandable_app();
    app.harbour.recently_played = vec![make_recent_song("s3", "Recent", "Artist", "al3")];
    app.harbour.recently_added = vec![make_album("a1", "Added", "Artist")];

    let rows = app.harbour_rows();

    // Section rows for every ungated shelf, top to bottom.
    let sections: Vec<(HarbourSectionId, bool)> = rows
        .iter()
        .filter_map(|r| match r {
            HarbourRow::Section { id, expanded, .. } => Some((*id, *expanded)),
            _ => None,
        })
        .collect();
    assert_eq!(
        sections,
        vec![
            (HarbourSectionId::RecentlyPlayed, false),
            (HarbourSectionId::RecentlyAdded, false),
        ],
        "every section is collapsed by default"
    );

    // The Random block closes the list: five one-press rows mirroring the
    // top-nav tab order (Albums, Artists, Songs, Genres, Playlists —
    // `NAV_TABS`), no data required.
    let random_kinds: Vec<RandomKind> = rows
        .iter()
        .filter_map(|r| match r {
            HarbourRow::RandomPlay { kind } => Some(*kind),
            _ => None,
        })
        .collect();
    // Literal sequence, NOT RandomKind::ALL — the renderer iterates ALL, so an
    // ALL-vs-ALL assert could never catch a reorder breaking the nav mirror.
    assert_eq!(
        random_kinds,
        vec![
            RandomKind::Albums,
            RandomKind::Artists,
            RandomKind::Songs,
            RandomKind::Genres,
            RandomKind::Playlists,
        ],
        "the random block mirrors the top-nav tab order"
    );
    assert!(
        matches!(rows.last(), Some(HarbourRow::RandomPlay { kind }) if *kind == RandomKind::Playlists),
        "the random block sits at the bottom of the shelves"
    );

    // All sections collapsed, so no item rows are injected even with data seeded.
    let item_titles: Vec<&str> = rows
        .iter()
        .filter_map(|r| match r {
            HarbourRow::Item { title, .. } => Some(title.as_str()),
            _ => None,
        })
        .collect();
    assert!(item_titles.is_empty(), "collapsed sections inject no items");
}

#[test]
fn shelves_mode_caps_each_section_at_hot_picks() {
    use crate::views::harbour::HOT_PICKS_PER_SECTION;
    let mut app = expandable_app();
    // More songs than the cap allows — the view must clamp to HOT_PICKS.
    app.harbour.recently_played = (0..HOT_PICKS_PER_SECTION + 3)
        .map(|i| {
            make_recent_song(
                &format!("s{i}"),
                &format!("Track {i}"),
                "Artist",
                &format!("al{i}"),
            )
        })
        .collect();
    // Sections start collapsed — expand the one under test so its items render.
    app.harbour_page
        .collapsed
        .remove(&HarbourSectionId::RecentlyPlayed);

    let rows = app.harbour_rows();
    let item_count = rows
        .iter()
        .filter(|r| matches!(r, HarbourRow::Item { .. }))
        .count();
    assert_eq!(
        item_count, HOT_PICKS_PER_SECTION,
        "an expanded section renders at most HOT_PICKS_PER_SECTION items"
    );
}

#[test]
fn toggling_collapsed_flips_a_sections_expanded() {
    let mut app = expandable_app();
    app.harbour.recently_added = vec![make_album("a1", "Added", "Artist")];

    // Recently Added starts collapsed — removing it from the set expands it.
    app.harbour_page
        .collapsed
        .remove(&HarbourSectionId::RecentlyAdded);
    let rows = app.harbour_rows();
    let recently_added_expanded = rows.iter().any(|r| {
        matches!(
            r,
            HarbourRow::Section {
                id: HarbourSectionId::RecentlyAdded,
                expanded: true,
                ..
            }
        )
    });
    assert!(
        recently_added_expanded,
        "removing from collapsed set expands the shelf"
    );
}

#[test]
fn search_query_builds_search_sections_expanded_with_see_all() {
    let mut app = test_app();
    app.harbour.search_query = "amb".into();
    app.harbour.search_results = Some(*search_results_with_genre());

    let rows = app.harbour_rows();

    // A single non-empty group (genres) → one Section (expanded, See-all) + item.
    assert!(matches!(
        rows.first(),
        Some(HarbourRow::Section {
            id: HarbourSectionId::SearchGenres,
            expanded: true,
            see_all: Some(HarbourSection::Genres),
            ..
        })
    ));
    assert!(matches!(
        rows.get(1),
        Some(HarbourRow::Item { title, .. }) if title == "Ambient"
    ));
}

#[test]
fn short_query_builds_a_single_hint_row() {
    let mut app = test_app();
    app.harbour.search_query = "a".into();

    let rows = app.harbour_rows();
    assert_eq!(rows.len(), 1);
    assert!(matches!(rows.first(), Some(HarbourRow::Hint(_))));
}

// --- Item subtitle enrichment (build_harbour_rows) ---

/// The subtitle of the single item under an expanded shelf section.
fn item_subtitle(app: &crate::Nokkvi, id: HarbourSectionId) -> String {
    let rows = app.harbour_rows();
    // Find the section, then the first following Item row.
    let sec = rows
        .iter()
        .position(|r| matches!(r, HarbourRow::Section { id: sid, .. } if *sid == id))
        .expect("section present");
    match rows.get(sec + 1) {
        Some(HarbourRow::Item { subtitle, .. }) => subtitle.clone(),
        other => panic!("expected an item row after the section, got {other:?}"),
    }
}

#[test]
fn recently_played_subtitle_is_artist_when_no_play_date() {
    let mut app = expandable_app();
    // No play_date → the song subtitle collapses to just the artist.
    let mut s = make_recent_song("s1", "Kiara", "Bonobo", "al1");
    s.play_date = None;
    app.harbour.recently_played = vec![s];
    app.harbour_page
        .collapsed
        .remove(&HarbourSectionId::RecentlyPlayed);

    assert_eq!(
        item_subtitle(&app, HarbourSectionId::RecentlyPlayed),
        "Bonobo"
    );
}

#[test]
fn recently_played_subtitle_prefixes_played_when_dated() {
    let mut app = expandable_app();
    // make_recent_song sets play_date → subtitle is "Artist • Played <relative>".
    app.harbour.recently_played = vec![make_recent_song("s1", "Kiara", "Bonobo", "al1")];
    app.harbour_page
        .collapsed
        .remove(&HarbourSectionId::RecentlyPlayed);

    let sub = item_subtitle(&app, HarbourSectionId::RecentlyPlayed);
    assert!(
        sub.starts_with("Bonobo • Played ") && sub.ends_with("ago"),
        "got: {sub}"
    );
}

#[test]
fn recently_added_subtitle_joins_artist_and_year() {
    let mut app = expandable_app();
    // created_at None (deterministic) leaves artist + year.
    let mut a = make_album("a1", "Album", "Aphex Twin");
    a.year = Some(2023);
    app.harbour.recently_added = vec![a];
    app.harbour_page
        .collapsed
        .remove(&HarbourSectionId::RecentlyAdded);

    assert_eq!(
        item_subtitle(&app, HarbourSectionId::RecentlyAdded),
        "Aphex Twin • 2023"
    );
}

#[test]
fn recently_added_subtitle_prefixes_added_when_dated() {
    let mut app = expandable_app();
    let mut a = make_album("a1", "Album", "Aphex Twin");
    a.created_at = Some("2020-01-01T00:00:00Z".to_string());
    app.harbour.recently_added = vec![a];
    app.harbour_page
        .collapsed
        .remove(&HarbourSectionId::RecentlyAdded);

    let sub = item_subtitle(&app, HarbourSectionId::RecentlyAdded);
    assert!(
        sub.starts_with("Aphex Twin • Added ") && sub.ends_with("ago"),
        "got: {sub}"
    );
}

#[test]
fn random_play_rows_carry_singular_titles_and_action_subtitles() {
    use crate::views::harbour::RandomKind;

    // One press = ONE item, so the titles read singular — except Songs, whose
    // draw is a batch and stays honestly plural. Subtitles name exactly what a
    // press plays, sharing RANDOM_SONGS_DRAW with the fetch cap.
    assert_eq!(RandomKind::Albums.title(), "Random Album");
    assert_eq!(RandomKind::Artists.title(), "Random Artist");
    assert_eq!(RandomKind::Songs.title(), "Random Songs");
    assert_eq!(RandomKind::Genres.title(), "Random Genre");
    assert_eq!(RandomKind::Playlists.title(), "Random Playlist");

    assert_eq!(RandomKind::Albums.subtitle(), "Play a random album");
    assert_eq!(RandomKind::Artists.subtitle(), "Play a random artist");
    assert_eq!(RandomKind::Songs.subtitle(), "Play 100 random songs");
    assert_eq!(
        RandomKind::Genres.subtitle(),
        "Play 100 songs from a random genre"
    );
    assert_eq!(RandomKind::Playlists.subtitle(), "Play a random playlist");
}

#[test]
fn random_teaser_falls_back_to_action_copy_without_a_pick() {
    use crate::views::harbour::{RandomKind, random_teaser};

    let app = test_app();
    for kind in RandomKind::ALL {
        let t = random_teaser(&app.harbour, kind);
        assert_eq!(t.subtitle, kind.subtitle(), "{kind:?} falls back");
        assert!(
            t.art_album_id.is_none()
                && t.art_album_ids.is_empty()
                && t.custom_playlist_id.is_none(),
            "{kind:?}: no pick, no art keys — the glyph square renders"
        );
    }
}

#[test]
fn random_teaser_shows_the_picks_facts_and_art_keys() {
    use crate::views::harbour::{RandomKind, random_teaser};

    let mut app = test_app();
    let mut a = make_album("ra1", "Drawn", "Aphex Twin");
    a.year = Some(1992);
    app.harbour.random_album = Some(a);
    let mut ar = search_artist("rar1", "Boards of Canada");
    ar.album_count = Some(1);
    app.harbour.random_artist = Some(ar);
    app.harbour.random_songs = vec![make_recent_song("rs1", "Kiara", "Bonobo", "al9")];
    let mut g = make_genre("Rock", "Rock");
    g.artwork_album_ids = vec!["g1".into(), "g2".into()];
    app.harbour.random_genre = Some(g);
    let mut p = make_playlist("p1", "Morning Mix");
    p.song_count = 32;
    p.duration = 8100.0; // 2h 15m
    p.artwork_album_ids = vec!["pl1".into()];
    app.harbour.random_playlist = Some(p);

    let t = random_teaser(&app.harbour, RandomKind::Albums);
    assert_eq!(t.subtitle, "Drawn • Aphex Twin • 1992");
    assert_eq!(t.art_album_id.as_deref(), Some("ra1"));

    let t = random_teaser(&app.harbour, RandomKind::Artists);
    assert_eq!(t.subtitle, "Boards of Canada • 1 album");
    assert_eq!(
        t.art_album_id.as_deref(),
        Some("rar1"),
        "artist minis key on the artist id"
    );

    let t = random_teaser(&app.harbour, RandomKind::Songs);
    assert_eq!(t.subtitle, "Kiara • Bonobo • 1 song");
    assert_eq!(t.art_album_id.as_deref(), Some("al9"));

    // The genre teaser names what ONE PRESS PLAYS, not the genre's size: the
    // draw is capped at RANDOM_SONGS_DRAW, and the old "3 albums • 30 songs"
    // line promised the whole catalogue on a big genre.
    let t = random_teaser(&app.harbour, RandomKind::Genres);
    assert_eq!(t.subtitle, "Rock • 30 songs");
    assert_eq!(t.art_album_ids, vec!["g1".to_string(), "g2".to_string()]);

    let t = random_teaser(&app.harbour, RandomKind::Playlists);
    assert_eq!(t.subtitle, "Morning Mix • 32 songs • 2h 15m");
    assert_eq!(
        t.custom_playlist_id.as_deref(),
        Some("p1"),
        "a cached custom cover wins the row square"
    );
}

/// A genre bigger than the capped draw must say so rather than advertising its
/// whole catalogue — activation plays RANDOM_SONGS_DRAW songs, no more.
#[test]
fn random_genre_teaser_caps_its_song_fact_at_the_draw_size() {
    use crate::views::harbour::{RANDOM_SONGS_DRAW, RandomKind, random_teaser};

    let mut app = test_app();
    let mut g = make_genre("Rock", "Rock");
    g.song_count = 4210;
    app.harbour.random_genre = Some(g);

    let t = random_teaser(&app.harbour, RandomKind::Genres);
    assert_eq!(
        t.subtitle,
        format!("Rock • {RANDOM_SONGS_DRAW} of 4210 songs")
    );
}

/// `song_count` rides the opportunistic Subsonic `getGenres` enrichment, which
/// degrades to zeros when that side-call fails. An unknown count must DROP the
/// fact, never render "0 songs" on a genre that plays fine.
#[test]
fn random_genre_teaser_drops_an_unknown_song_count() {
    use crate::views::harbour::{RandomKind, random_teaser};

    let mut app = test_app();
    let mut g = make_genre("Rock", "Rock");
    g.song_count = 0;
    g.album_count = 0;
    app.harbour.random_genre = Some(g);

    let t = random_teaser(&app.harbour, RandomKind::Genres);
    assert_eq!(t.subtitle, "Rock");
}

/// Every count fact in the Random block pluralises — the genre and playlist arms
/// used to hardcode "albums"/"songs" and rendered "1 songs" on a one-track pick.
#[test]
fn random_teasers_pluralise_single_counts() {
    use crate::views::harbour::{RandomKind, random_teaser};

    let mut app = test_app();
    let mut g = make_genre("Ambient", "Ambient");
    g.song_count = 1;
    app.harbour.random_genre = Some(g);
    let mut p = make_playlist("p1", "Solo");
    p.song_count = 1;
    app.harbour.random_playlist = Some(p);
    app.harbour.random_songs = vec![make_recent_song("s1", "Only", "A", "al1")];

    assert_eq!(
        random_teaser(&app.harbour, RandomKind::Genres).subtitle,
        "Ambient • 1 song"
    );
    assert!(
        random_teaser(&app.harbour, RandomKind::Playlists)
            .subtitle
            .starts_with("Solo • 1 song •"),
        "playlist teaser pluralises its song fact"
    );
    assert_eq!(
        random_teaser(&app.harbour, RandomKind::Songs).subtitle,
        "Only • A • 1 song"
    );
}

/// Seed EXACTLY one Random-block pick, leaving the other four undrawn.
fn seed_only_pick(app: &mut crate::Nokkvi, kind: crate::views::harbour::RandomKind) {
    use crate::views::harbour::RandomKind;
    match kind {
        RandomKind::Albums => app.harbour.random_album = Some(make_album("ra1", "Drawn", "Artist")),
        RandomKind::Artists => app.harbour.random_artist = Some(search_artist("rar1", "Artist")),
        RandomKind::Songs => {
            app.harbour.random_songs = vec![make_recent_song("rs1", "Song", "Artist", "al1")];
        }
        RandomKind::Genres => app.harbour.random_genre = Some(make_genre("Rock", "Rock")),
        RandomKind::Playlists => app.harbour.random_playlist = Some(make_playlist("p1", "Mix")),
    }
}

/// `has_random_pick` is the ONE predicate the activate-SFX classifier, the play
/// handler and the add-to-queue handler share, so the "activates nothing" escape
/// cue can never drift from the no-pick toast. Seed ONE kind at a time: an
/// all-empty-then-all-full check would pass even with two kinds cross-wired.
#[test]
fn has_random_pick_tracks_each_kind_independently() {
    use crate::views::harbour::{RandomKind, has_random_pick};

    let app = test_app();
    for kind in RandomKind::ALL {
        assert!(
            !has_random_pick(&app.harbour, kind),
            "{kind:?}: a fresh state has drawn nothing"
        );
    }

    for seeded in RandomKind::ALL {
        let mut app = test_app();
        seed_only_pick(&mut app, seeded);
        for kind in RandomKind::ALL {
            assert_eq!(
                has_random_pick(&app.harbour, kind),
                kind == seeded,
                "seeded {seeded:?}: {kind:?} must report {}",
                kind == seeded
            );
        }
    }
}

// --- Section toggling via message + activate-center ---

#[test]
fn toggle_section_flips_page_collapsed_set() {
    let mut app = test_app();
    // RecentlyAdded starts collapsed (in the set) → toggling expands it.
    assert!(
        app.harbour_page
            .collapsed
            .contains(&HarbourSectionId::RecentlyAdded)
    );
    let _ = app.handle_harbour(HarbourMessage::ToggleSection(
        HarbourSectionId::RecentlyAdded,
    ));
    assert!(
        !app.harbour_page
            .collapsed
            .contains(&HarbourSectionId::RecentlyAdded)
    );
    // Toggling again re-collapses it.
    let _ = app.handle_harbour(HarbourMessage::ToggleSection(
        HarbourSectionId::RecentlyAdded,
    ));
    assert!(
        app.harbour_page
            .collapsed
            .contains(&HarbourSectionId::RecentlyAdded)
    );
}

#[test]
fn activate_center_on_section_row_toggles_it() {
    let mut app = expandable_app();
    app.harbour.recently_played = vec![make_recent_song("s1", "A", "Artist", "al1")];

    // Focus the RecentlyPlayed section header (below the Trawl and Instant
    // Mix action rows).
    let (header, total) = section_row_index(&app, HarbourSectionId::RecentlyPlayed);
    app.harbour_page
        .common
        .slot_list
        .set_selected(header, total);

    let _ = app.handle_harbour(HarbourMessage::SlotList(
        SlotListPageMessage::ActivateCenter(false),
    ));

    assert!(
        !app.harbour_page
            .collapsed
            .contains(&HarbourSectionId::RecentlyPlayed),
        "activating a centered collapsed section row expands it"
    );
}

#[test]
fn activate_center_on_item_row_transitions_radio_to_queue() {
    let mut app = expandable_app();
    app.harbour.recently_played = vec![make_recent_song("s1", "A", "Artist", "al1")];
    seed_radio_playback(&mut app);
    // Expand RecentlyPlayed so its item row exists right under its header.
    app.harbour_page
        .collapsed
        .remove(&HarbourSectionId::RecentlyPlayed);

    let (header, total) = section_row_index(&app, HarbourSectionId::RecentlyPlayed);
    // The song item under the expanded RecentlyPlayed section.
    assert!(matches!(
        app.harbour_rows().get(header + 1),
        Some(HarbourRow::Item { .. })
    ));
    app.harbour_page
        .common
        .slot_list
        .set_selected(header + 1, total);

    let _ = app.handle_harbour(HarbourMessage::SlotList(
        SlotListPageMessage::ActivateCenter(false),
    ));

    assert!(
        matches!(app.active_playback, crate::state::ActivePlayback::Queue),
        "activating a centered item row plays it and runs the radio-to-queue guard"
    );
}

#[test]
fn activate_center_on_genre_item_transitions_radio_to_queue() {
    let mut app = expandable_app();
    // A genre item plays via PlayTarget::GenreRandom, a separate play arm that
    // must run the same guard_play_action radio->queue transition as the
    // batch-item arm (an easy copy/paste divergence otherwise). Genre items
    // live under the (plays-gated) Most Played Genres shelf.
    let mut played = make_recent_song("s1", "Track", "Artist", "al1");
    played.play_count = Some(5);
    app.harbour.most_played_songs = vec![played];
    let mut g = make_genre("Rock", "Rock");
    g.artwork_album_ids = vec!["al1".into()];
    app.harbour.most_played_genres = vec![g];
    seed_radio_playback(&mut app);
    app.harbour_page
        .collapsed
        .remove(&HarbourSectionId::MostPlayedGenres);

    let rows = app.harbour_rows();
    let idx = rows
        .iter()
        .position(|r| {
            matches!(
                r,
                HarbourRow::Item {
                    play: crate::views::harbour::PlayTarget::GenreRandom(_),
                    ..
                }
            )
        })
        .expect("a genre item row (GenreRandom)");
    let total = rows.len();
    app.harbour_page.common.slot_list.set_selected(idx, total);

    let _ = app.handle_harbour(HarbourMessage::SlotList(
        SlotListPageMessage::ActivateCenter(false),
    ));

    assert!(
        matches!(app.active_playback, crate::state::ActivePlayback::Queue),
        "activating a centered genre item runs the radio-to-queue guard"
    );
}

// --- RandomPlay rows (the one-press Random block) ---

/// Center the RandomPlay row of `kind` (always present in shelves mode).
fn center_random_play_row(app: &mut crate::Nokkvi, kind: crate::views::harbour::RandomKind) {
    let rows = app.harbour_rows();
    let idx = rows
        .iter()
        .position(|r| matches!(r, HarbourRow::RandomPlay { kind: k } if *k == kind))
        .expect("the RandomPlay row is present");
    app.harbour_page
        .common
        .slot_list
        .set_selected(idx, rows.len());
}

#[test]
fn activate_center_on_random_play_row_transitions_radio_to_queue() {
    let mut app = test_app();
    // The one-press play of the pre-drawn pick must run the same
    // guard_play_action radio->queue transition as every other Harbour play.
    app.harbour.random_album = Some(make_album("ra1", "Drawn", "Artist"));
    seed_radio_playback(&mut app);
    center_random_play_row(&mut app, crate::views::harbour::RandomKind::Albums);

    let _ = app.handle_harbour(HarbourMessage::SlotList(
        SlotListPageMessage::ActivateCenter(false),
    ));

    assert!(
        matches!(app.active_playback, crate::state::ActivePlayback::Queue),
        "activating a RandomPlay row runs the radio-to-queue guard"
    );
    assert_eq!(
        app.harbour_page.collapsed,
        crate::views::harbour::HarbourPage::default().collapsed,
        "a RandomPlay activation toggles no section"
    );
}

#[test]
fn activate_center_on_random_play_row_without_a_pick_toasts_and_stays() {
    let mut app = test_app();
    // No pick drawn (shelves still loading / empty library): activation must
    // not run the play guard — nothing is previewed, nothing plays.
    seed_radio_playback(&mut app);
    center_random_play_row(&mut app, crate::views::harbour::RandomKind::Albums);

    let _ = app.handle_harbour(HarbourMessage::SlotList(
        SlotListPageMessage::ActivateCenter(false),
    ));

    assert!(
        matches!(app.active_playback, crate::state::ActivePlayback::Radio(_)),
        "no pick, no play — the radio guard must not run"
    );
    assert!(!app.toast.toasts.is_empty(), "the user is told why");
}

#[test]
fn activate_center_on_random_playlist_sets_playing_from_context() {
    let mut app = test_app();
    // The queue's "Playing From" strip renders from active_playlist_info — the
    // Playlists view's play path sets it BEFORE playing, and the Random
    // Playlist row must too (regression: the strip vanished for random plays).
    let mut p = make_playlist("p1", "Comeback Queue");
    p.song_count = 12;
    app.harbour.random_playlist = Some(p);
    center_random_play_row(&mut app, crate::views::harbour::RandomKind::Playlists);

    let _ = app.handle_harbour(HarbourMessage::SlotList(
        SlotListPageMessage::ActivateCenter(false),
    ));

    let ctx = app
        .active_playlist_info
        .as_ref()
        .expect("playing the random playlist sets the active-playlist context");
    assert_eq!(ctx.id, "p1");
    assert_eq!(ctx.name, "Comeback Queue");
}

#[test]
fn expand_center_on_random_play_row_is_a_noop() {
    let mut app = test_app();
    center_random_play_row(&mut app, crate::views::harbour::RandomKind::Genres);

    let collapsed_before = app.harbour_page.collapsed.clone();
    let _ = app.handle_harbour(HarbourMessage::ExpandCenter);
    assert_eq!(
        app.harbour_page.collapsed, collapsed_before,
        "Shift+Enter on a RandomPlay row toggles no section — nothing to collapse"
    );
}

/// Shift+A on a RandomPlay row whose draw hasn't landed has nothing to enqueue,
/// so it explains itself rather than enqueuing a bogus target — and the copy must
/// match the STATE: a load still in flight is retryable, a settled one is not
/// diagnosable, so neither branch may claim the library is empty.
#[test]
fn add_center_to_queue_on_random_play_row_without_a_pick_toasts_per_state() {
    use crate::views::harbour::RandomKind;

    let mut settled = test_app();
    settled.harbour.shelves_loading = false;
    center_random_play_row(&mut settled, RandomKind::Playlists);
    let _ = settled.handle_harbour(HarbourMessage::SlotList(
        SlotListPageMessage::AddCenterToQueue,
    ));
    let msg = settled
        .toast
        .toasts
        .front()
        .map(|t| t.message.clone())
        .expect("no pick to enqueue — the user is told instead of nothing happening");
    assert!(
        msg.contains("No random playlist drawn"),
        "settled copy names the kind: {msg}"
    );
    assert!(
        !msg.to_lowercase().contains("library"),
        "an absent pick can be a FAILED draw, so the copy must not blame the \
         library: {msg}"
    );

    let mut loading = test_app();
    loading.harbour.shelves_loading = true;
    center_random_play_row(&mut loading, RandomKind::Albums);
    let _ = loading.handle_harbour(HarbourMessage::SlotList(
        SlotListPageMessage::AddCenterToQueue,
    ));
    let msg = loading
        .toast
        .toasts
        .front()
        .map(|t| t.message.clone())
        .expect("an in-flight load still explains itself");
    assert!(
        msg.contains("Still drawing"),
        "in-flight copy says to wait, not to retry: {msg}"
    );
}

/// Shift+A on a RandomPlay row with a landed pick must enqueue THAT pick: the row
/// previews a concrete album/artist/playlist that Enter already plays, so the
/// Add-to-Queue hotkey silently doing nothing read as a broken key.
///
/// Asserted against the resolved `BatchPayload` rather than the handler's task —
/// under `test_app()` `app_service` is `None`, so a handler-level "no toast"
/// assertion is exactly what the pre-fix silent no-op produced and would pass with
/// the whole feature reverted.
#[test]
fn random_kind_batch_payload_resolves_each_picks_batch_items() {
    use nokkvi_data::types::batch::BatchItem;

    use crate::{update::harbour::random_kind_batch_payload, views::harbour::RandomKind};

    // No pick drawn: nothing to enqueue, for every kind.
    let empty = test_app();
    for kind in RandomKind::ALL {
        assert!(
            random_kind_batch_payload(&empty.harbour, kind).is_none(),
            "{kind:?}: an undrawn pick resolves no batch"
        );
    }

    let mut app = test_app();
    app.harbour.random_album = Some(make_album("ra1", "Drawn", "Artist"));
    app.harbour.random_artist = Some(search_artist("rar1", "Artist"));
    app.harbour.random_songs = vec![
        make_recent_song("rs1", "One", "A", "al1"),
        make_recent_song("rs2", "Two", "B", "al2"),
    ];
    app.harbour.random_playlist = Some(make_playlist("p1", "Mix"));
    app.harbour.random_genre = Some(make_genre("Rock", "Rock"));

    let items = |kind| {
        random_kind_batch_payload(&app.harbour, kind)
            .map(|p| p.items)
            .unwrap_or_default()
    };

    assert!(
        matches!(items(RandomKind::Albums).as_slice(), [BatchItem::Album(id)] if id == "ra1"),
        "the album pick enqueues exactly its own album id"
    );
    assert!(
        matches!(items(RandomKind::Artists).as_slice(), [BatchItem::Artist(id)] if id == "rar1"),
        "the artist pick enqueues exactly its own artist id"
    );
    assert!(
        matches!(items(RandomKind::Playlists).as_slice(), [BatchItem::Playlist(id)] if id == "p1"),
        "the playlist pick enqueues exactly its own playlist id"
    );

    let songs = items(RandomKind::Songs);
    assert_eq!(songs.len(), 2, "the song batch enqueues every drawn track");
    let ids: Vec<&str> = songs
        .iter()
        .map(|item| match item {
            BatchItem::Song(s) => s.id.as_str(),
            _ => "not-a-song",
        })
        .collect();
    assert_eq!(
        ids,
        vec!["rs1", "rs2"],
        "drawn order is preserved — the batch IS the previewed batch"
    );

    // Genres resolve through a fetch (`enqueue_genre_draw`), not a pre-built
    // payload: `BatchItem::Genre` would enqueue the whole genre, over-delivering
    // against a row that promises a capped draw.
    assert!(
        random_kind_batch_payload(&app.harbour, RandomKind::Genres).is_none(),
        "the genre pick is resolved by fetch, not by a pre-built batch"
    );
}

/// An in-flight shelf load must not be superseded by an overlapping fan-out: each
/// one is ~10 requests including a 100-song draw, and the generation gate then
/// discards all but the last.
///
/// The guard lives in `handle_load_harbour` itself, because the header Refresh
/// button (`RefreshViewData`) and the `r` hotkey / Escape-on-empty-search
/// (`reload_message()` → `Message::LoadHarbour`) reach it by different routes —
/// a guard on the action arm alone left the held-`r` storm live. Both routes are
/// exercised here.
#[test]
fn every_refresh_route_is_skipped_while_a_shelf_load_is_in_flight() {
    let button = HarbourMessage::SlotList(SlotListPageMessage::RefreshViewData);

    // Route 1: the header Refresh button.
    let mut app = test_app();
    app.harbour.shelves_loading = true;
    let before = app.harbour.shelves_generation.current();
    let _ = app.handle_harbour(button);
    assert_eq!(
        app.harbour.shelves_generation.current(),
        before,
        "header Refresh must not supersede an in-flight load"
    );
    app.harbour.shelves_loading = false;
    let _ = app.handle_harbour(HarbourMessage::SlotList(
        SlotListPageMessage::RefreshViewData,
    ));
    assert_ne!(
        app.harbour.shelves_generation.current(),
        before,
        "an idle Harbour still refreshes on demand"
    );

    // Route 2: the `r` hotkey / Escape-on-empty-search, which dispatch the view's
    // `reload_message()` rather than a slot-list action.
    let mut app = test_app();
    app.current_view = View::Harbour;
    let reload = app
        .current_view_page()
        .and_then(|p| p.reload_message())
        .expect("Harbour is reloadable");
    app.harbour.shelves_loading = true;
    let before = app.harbour.shelves_generation.current();
    let _ = app.update(reload);
    assert_eq!(
        app.harbour.shelves_generation.current(),
        before,
        "the reload_message route must share the in-flight guard — a held `r` \
         otherwise fires N overlapping fan-outs"
    );
}

// --- ExpandCenter (Shift+Enter) ---

#[test]
fn expand_center_on_collapsed_section_expands_it() {
    let mut app = expandable_app();
    app.harbour.recently_added = vec![make_album("a1", "Added", "Artist")];

    // Locate the (default-collapsed) Recently Added header row and center it.
    let rows = app.harbour_rows();
    let total = rows.len();
    let idx = rows
        .iter()
        .position(|r| {
            matches!(
                r,
                HarbourRow::Section {
                    id: HarbourSectionId::RecentlyAdded,
                    ..
                }
            )
        })
        .expect("Recently Added section is present");
    app.harbour_page.common.slot_list.set_selected(idx, total);

    assert!(
        app.harbour_page
            .collapsed
            .contains(&HarbourSectionId::RecentlyAdded),
        "Recently Added starts collapsed"
    );
    let _ = app.handle_harbour(HarbourMessage::ExpandCenter);
    assert!(
        !app.harbour_page
            .collapsed
            .contains(&HarbourSectionId::RecentlyAdded),
        "Shift+Enter on a centered collapsed section expands it"
    );
}

#[test]
fn expand_center_on_expanded_section_header_collapses_it() {
    let mut app = expandable_app();
    app.harbour.recently_added = vec![make_album("a1", "Added", "Artist")];
    // Expand Recently Added so the header under test starts expanded.
    app.harbour_page
        .collapsed
        .remove(&HarbourSectionId::RecentlyAdded);

    // Center the expanded header via the keyboard path (viewport_offset, no
    // click-to-focus marker) — the flow the hotkey uses.
    let rows = app.harbour_rows();
    let idx = rows
        .iter()
        .position(|r| {
            matches!(
                r,
                HarbourRow::Section {
                    id: HarbourSectionId::RecentlyAdded,
                    ..
                }
            )
        })
        .expect("Recently Added section is present");
    app.harbour_page.common.slot_list.viewport_offset = idx;

    let _ = app.handle_harbour(HarbourMessage::ExpandCenter);
    assert!(
        app.harbour_page
            .collapsed
            .contains(&HarbourSectionId::RecentlyAdded),
        "Shift+Enter on a centered expanded section collapses it"
    );
}

#[test]
fn expand_center_on_item_row_collapses_owning_section() {
    let mut app = expandable_app();
    app.harbour.recently_played = vec![
        make_recent_song("s1", "A", "Artist", "al1"),
        make_recent_song("s2", "B", "Artist", "al2"),
    ];
    // Expand RecentlyPlayed so its item rows exist under the header at row 1.
    app.harbour_page
        .collapsed
        .remove(&HarbourSectionId::RecentlyPlayed);

    // Center the SECOND item under the header (row 3: Trawl, header, s1, s2)
    // via click-to-focus — the state after expanding and browsing downward.
    let total = app.harbour_rows().len();
    app.harbour_page.common.slot_list.set_selected(3, total);

    let _ = app.handle_harbour(HarbourMessage::ExpandCenter);

    assert!(
        app.harbour_page
            .collapsed
            .contains(&HarbourSectionId::RecentlyPlayed),
        "Shift+Enter centered on an item collapses its owning section \
         (the expansion views' collapse-from-child contract)"
    );
    // The center must land back on the collapsed header so the highlight
    // doesn't strand on a vanished row and a second Shift+Enter re-expands.
    let rows = app.harbour_rows();
    let center = app
        .harbour_page
        .common
        .get_center_item_index(rows.len())
        .expect("a center resolves after the collapse");
    assert!(
        matches!(
            rows.get(center),
            Some(HarbourRow::Section {
                id: HarbourSectionId::RecentlyPlayed,
                ..
            })
        ),
        "the center re-anchors on the collapsed section's header"
    );
}

#[test]
fn expand_center_on_search_item_row_collapses_its_search_group() {
    let mut app = test_app();
    // Search mode has no Trawl row — the group header sits at row 0 and its
    // item directly below it at row 1, the boundary case of the
    // nearest-Section-above scan.
    app.harbour.search_query = "amb".into();
    app.harbour.search_results = Some(*search_results_with_genre());
    let total = app.harbour_rows().len();
    app.harbour_page.common.slot_list.set_selected(1, total);

    let _ = app.handle_harbour(HarbourMessage::ExpandCenter);

    assert!(
        app.harbour_page
            .collapsed
            .contains(&HarbourSectionId::SearchGenres),
        "Shift+Enter centered on a search-result item collapses its group"
    );
    let rows = app.harbour_rows();
    let center = app
        .harbour_page
        .common
        .get_center_item_index(rows.len())
        .expect("a center resolves after the collapse");
    assert!(
        matches!(
            rows.get(center),
            Some(HarbourRow::Section {
                id: HarbourSectionId::SearchGenres,
                ..
            })
        ),
        "the center re-anchors on the collapsed group's header"
    );
}

#[test]
fn expand_center_roundtrip_via_keyboard_center_toggles_both_ways() {
    let mut app = expandable_app();
    app.harbour.recently_played = vec![make_recent_song("s1", "A", "Artist", "al1")];
    // RecentlyPlayed starts collapsed (the default landing state).
    assert!(
        app.harbour_page
            .collapsed
            .contains(&HarbourSectionId::RecentlyPlayed)
    );

    // Keyboard-center the header (below the Trawl and Instant Mix rows).
    let (header, _) = section_row_index(&app, HarbourSectionId::RecentlyPlayed);
    app.harbour_page.common.slot_list.viewport_offset = header;

    let _ = app.handle_harbour(HarbourMessage::ExpandCenter);
    assert!(
        !app.harbour_page
            .collapsed
            .contains(&HarbourSectionId::RecentlyPlayed),
        "first Shift+Enter expands the centered header"
    );
    let _ = app.handle_harbour(HarbourMessage::ExpandCenter);
    assert!(
        app.harbour_page
            .collapsed
            .contains(&HarbourSectionId::RecentlyPlayed),
        "second Shift+Enter collapses it again — the center never moved"
    );
}

// --- Whole-library search lifecycle ---

#[test]
fn search_below_threshold_clears_results_without_loading() {
    let mut app = test_app();
    app.harbour.search_results = Some(*search_results_with_genre());
    let gen_before = app.harbour.search_generation.current();

    // One char is below the 2-char network threshold.
    let _ = app.handle_harbour(HarbourMessage::SearchChanged("a".into()));

    assert_eq!(app.harbour.search_query, "a");
    assert!(app.harbour.search_results.is_none(), "results cleared");
    assert!(!app.harbour.search_loading, "no load below threshold");
    assert_eq!(
        app.harbour.search_generation.current(),
        gen_before.wrapping_add(1),
        "generation still bumps so a late in-flight result is dropped"
    );
}

#[test]
fn search_at_threshold_sets_loading_and_bumps_generation() {
    let mut app = test_app();
    let gen_before = app.harbour.search_generation.current();

    let _ = app.handle_harbour(HarbourMessage::SearchChanged("ni".into()));

    assert!(app.harbour.search_loading, "≥2 chars arms the fan-out");
    assert_eq!(
        app.harbour.search_generation.current(),
        gen_before.wrapping_add(1)
    );
}

#[test]
fn search_loaded_populates_results_and_clears_loading() {
    let mut app = test_app();
    // Mirror the state after a keystroke fired the fan-out.
    let _ = app.handle_harbour(HarbourMessage::SearchChanged("night".into()));
    let generation = app.harbour.search_generation.current();

    let _ = app.handle_harbour_loader(HarbourLoaderMessage::SearchLoaded {
        generation,
        result: Ok(search_results_with_genre()),
    });

    assert!(!app.harbour.search_loading);
    assert_eq!(
        app.harbour.search_results.as_ref().map(|r| r.genres.len()),
        Some(1)
    );
}

#[test]
fn search_loaded_stale_generation_is_dropped() {
    let mut app = test_app();
    app.harbour.search_generation = crate::state::StaleDropGen::at(7);
    app.harbour.search_loading = true;

    let _ = app.handle_harbour_loader(HarbourLoaderMessage::SearchLoaded {
        generation: 6, // stale
        result: Ok(search_results_with_genre()),
    });

    assert!(app.harbour.search_results.is_none(), "stale search dropped");
    assert!(
        app.harbour.search_loading,
        "newer search's loading untouched"
    );
}

#[test]
fn search_error_toasts_clears_loading_and_drops_stale_results() {
    let mut app = test_app();
    let _ = app.handle_harbour(HarbourMessage::SearchChanged("night".into()));
    // Results from the PREVIOUS query are still on screen when the new
    // query's fan-out fails — they must not keep rendering as if they
    // matched the new query.
    app.harbour.search_results = Some(*search_results_with_genre());
    let generation = app.harbour.search_generation.current();
    assert!(app.toast.toasts.is_empty());

    let _ = app.handle_harbour_loader(HarbourLoaderMessage::SearchLoaded {
        generation,
        result: Err("boom".into()),
    });

    assert!(!app.harbour.search_loading);
    assert!(
        app.harbour.search_results.is_none(),
        "a failed search drops the previous query's stale results"
    );
    assert!(
        !app.toast.toasts.is_empty(),
        "search failure surfaces a toast"
    );
}

#[test]
fn clearing_query_drops_results() {
    let mut app = test_app();
    app.harbour.search_results = Some(*search_results_with_genre());

    let _ = app.handle_harbour(HarbourMessage::SearchChanged(String::new()));

    assert!(app.harbour.search_query.is_empty());
    assert!(
        app.harbour.search_results.is_none(),
        "an empty query restores the shelves (results cleared)"
    );
}

#[test]
fn see_all_albums_routes_to_albums_with_query() {
    let mut app = test_app();
    app.harbour.search_query = "night".into();

    let _ = app.handle_harbour(HarbourMessage::SeeAll(HarbourSection::Albums));

    assert_eq!(app.current_view, View::Albums);
    assert_eq!(app.albums_page.common.search_query, "night");
    assert!(app.albums_page.common.active_filter.is_none());
}

#[test]
fn see_all_playlists_routes_to_playlists_with_query() {
    // Playlists is the target `NavigateAndFilter` never supported — pin it.
    let mut app = test_app();
    app.harbour.search_query = "late".into();

    let _ = app.handle_harbour(HarbourMessage::SeeAll(HarbourSection::Playlists));

    assert_eq!(app.current_view, View::Playlists);
    assert_eq!(app.playlists_page.common.search_query, "late");
    assert!(app.playlists_page.common.active_filter.is_none());
}

/// The two tests above, for the other groups of a search.
#[test]
fn see_all_opens_the_groups_own_view() {
    for (section, view) in [
        (HarbourSection::Artists, View::Artists),
        (HarbourSection::Songs, View::Songs),
        (HarbourSection::Genres, View::Genres),
    ] {
        let mut app = test_app();
        app.harbour.search_query = "night".into();

        let _ = app.handle_harbour(HarbourMessage::SeeAll(section));

        assert_eq!(app.current_view, view);
        let page = app.view_page(view).expect("a list view");
        assert_eq!(page.common().search_query, "night", "{view:?}");
    }
}

#[test]
fn invalidate_shelves_clears_data_and_bumps_generation() {
    let mut app = test_app();
    app.harbour.recently_added = vec![make_album("a1", "A", "Artist")];
    app.harbour.recently_played = vec![make_recent_song("s2", "R", "Artist", "al2")];
    // A Most Played shelf too, so the shelves_empty() assertion pins every
    // clear (a dropped clear would leak stale rows across a scope change).
    app.harbour.most_played_genres = vec![make_genre("g1", "Ambient")];
    app.harbour.search_query = "night".into();
    app.harbour.search_results = Some(*search_results_with_genre());
    let gen_before = app.harbour.shelves_generation.current();
    let search_gen_before = app.harbour.search_generation.current();

    app.harbour.invalidate_shelves();

    assert!(app.harbour.shelves_empty());
    assert_eq!(
        app.harbour.shelves_generation.current(),
        gen_before.wrapping_add(1),
        "invalidation bumps the generation so in-flight loads drop"
    );
    assert!(
        app.harbour.search_results.is_none(),
        "scope-stale search results are dropped (the query is kept for re-fire)"
    );
    assert_eq!(app.harbour.search_query, "night", "the query survives");
    assert_eq!(
        app.harbour.search_generation.current(),
        search_gen_before.wrapping_add(1),
        "an in-flight old-scope search fan-out is generation-dropped"
    );
}

// ============================================================================
// Stationary-center re-warms: the row list / data changes under an unmoved
// center (shelf load, quad-id arrival, section toggle, view entry) — the
// centered row's large art must warm without any NavigateUp/Down/SetOffset.
// ============================================================================

/// Row index of a section's header in the current row list, plus the total —
/// resolved dynamically so shelf reorderings don't silently retarget these
/// stationary-center tests.
fn section_row_index(app: &crate::Nokkvi, id: HarbourSectionId) -> (usize, usize) {
    let rows = app.harbour_rows();
    let idx = rows
        .iter()
        .position(|r| matches!(r, HarbourRow::Section { id: sid, .. } if *sid == id))
        .expect("section present");
    (idx, rows.len())
}

/// Seed the (plays-gated) Most Played Genres shelf with one "Rock" genre whose
/// quad ids are `ids` — the one remaining collection shelf, the subject of the
/// stationary-center collage-warm tests.
fn seed_most_played_genre(app: &mut crate::Nokkvi, ids: Vec<String>) {
    let mut played = make_recent_song("mp1", "Track", "Artist", "al1");
    played.play_count = Some(5);
    app.harbour.most_played_songs = vec![played];
    let mut g = make_genre("Rock", "Rock");
    g.artwork_album_ids = ids;
    app.harbour.most_played_genres = vec![g];
}

#[test]
fn genre_quad_ids_loaded_warms_the_centered_collection() {
    let mut app = expandable_app();
    // Center the Most Played Genres header while its album ids are still
    // unresolved — the ShelvesLoaded-time warm no-ops on empty ids, so the
    // quad-id arrival is the first moment the collage CAN warm.
    seed_most_played_genre(&mut app, Vec::new());
    let (idx, total) = section_row_index(&app, HarbourSectionId::MostPlayedGenres);
    app.harbour_page.common.slot_list.set_selected(idx, total);
    let generation = app.harbour.shelves_generation.current();

    let _ = app.handle_harbour_loader(HarbourLoaderMessage::GenreQuadIdsLoaded {
        generation,
        results: vec![("Rock".to_string(), vec!["al1".to_string()])],
    });

    assert!(
        app.artwork.genre.pending.contains("Rock"),
        "freshly-resolved genre album ids must warm the centered header's collage"
    );
}

#[test]
fn shelves_loaded_warms_the_centered_random_pick() {
    let mut app = test_app();
    // Center the RandomPlay Artist row BEFORE the load: a fresh shelf load
    // never moves the center, so only the ShelvesLoaded arm's explicit
    // stationary-center warm can light the pick's large image. (The row list
    // keeps its shape across this load — the fixture's Most Played shelves
    // stay gated — so the centered index still names the same row after.)
    center_random_play_row(&mut app, crate::views::harbour::RandomKind::Artists);
    let generation = app.harbour.shelves_generation.current();

    let _ = app.handle_harbour_loader(HarbourLoaderMessage::ShelvesLoaded {
        generation,
        result: Ok(shelves_with_albums()),
    });

    assert_eq!(
        app.artwork.loading_large_artwork.as_deref(),
        Some("rar1"),
        "a landed shelf load must warm the already-centered pick's large image \
         — no navigation event fires on first load"
    );
}

#[test]
fn centering_the_random_genre_pick_warms_its_collage() {
    let mut app = test_app();
    // A REAL server genre: `id` is a tag.id hash, distinct from the name. The
    // collage must key on the NAME (Harbour's genre identity everywhere) — an
    // id-keyed warm would cache under the hash while the render reads the name.
    let mut g = make_genre("1b9a7fc06e21f14b6b1e35c22bcb0d0a", "Rock");
    g.artwork_album_ids = vec!["al1".into()];
    app.harbour.random_genre = Some(g);

    warm_center_matching(&mut app, |r| {
        matches!(
            r,
            HarbourRow::RandomPlay {
                kind: crate::views::harbour::RandomKind::Genres
            }
        )
    });

    assert!(
        app.artwork.genre.pending.contains("Rock"),
        "centering the Random Genre pick marks its 300px collage pending under the NAME"
    );
    assert!(
        !app.artwork
            .genre
            .pending
            .contains("1b9a7fc06e21f14b6b1e35c22bcb0d0a"),
        "the tag.id hash is not a Harbour collage key"
    );
}

/// The shelf quad fan-out and its reply are keyed by genre NAME: a real server
/// pick's `id` is a `tag.id` hash, so id-keyed matching would never fill the
/// pick's `artwork_album_ids` (and its row would stay quad-less forever).
#[test]
fn genre_quad_ids_land_on_the_pick_and_tally_by_name() {
    let mut app = test_app();
    app.harbour.shelves_generation = crate::state::StaleDropGen::at(3);
    // The pick: real server genre (hash id). The tally twin: its stamp
    // missed (id == name). One NAME-keyed reply must fill both.
    app.harbour.random_genre = Some(make_genre("1b9a7fc06e21f14b6b1e35c22bcb0d0a", "Rock"));
    app.harbour.most_played_genres = vec![make_genre("Rock", "Rock")];

    let _ = app.handle_harbour_loader(HarbourLoaderMessage::GenreQuadIdsLoaded {
        generation: 3,
        results: vec![(
            "Rock".to_string(),
            vec!["al1".to_string(), "al2".to_string()],
        )],
    });

    assert_eq!(
        app.harbour
            .random_genre
            .as_ref()
            .map(|g| g.artwork_album_ids.clone()),
        Some(vec!["al1".to_string(), "al2".to_string()]),
        "the hash-id pick is matched by NAME"
    );
    assert_eq!(
        app.harbour.most_played_genres[0].artwork_album_ids,
        vec!["al1".to_string(), "al2".to_string()],
        "the same-name tally genre cross-fills from the one reply"
    );

    // A reply keyed by the HASH must fill nothing — it would mean the fan-out
    // regressed to sending `Genre::id`, the drift this test exists to catch.
    let mut app = test_app();
    app.harbour.shelves_generation = crate::state::StaleDropGen::at(3);
    app.harbour.random_genre = Some(make_genre("1b9a7fc06e21f14b6b1e35c22bcb0d0a", "Rock"));
    let _ = app.handle_harbour_loader(HarbourLoaderMessage::GenreQuadIdsLoaded {
        generation: 3,
        results: vec![(
            "1b9a7fc06e21f14b6b1e35c22bcb0d0a".to_string(),
            vec!["al1".to_string()],
        )],
    });
    assert_eq!(
        app.harbour
            .random_genre
            .as_ref()
            .map(|g| g.artwork_album_ids.len()),
        Some(0),
        "a hash-keyed reply matches no genre — the convention is NAME"
    );
}

#[test]
fn toggle_section_warms_the_row_newly_centered() {
    use crate::views::harbour::RandomKind;

    let mut app = expandable_app();
    app.harbour.recently_played = vec![make_recent_song("s1", "A", "Artist", "al1")];
    seed_most_played_genre(&mut app, vec!["al1".into()]);
    // All collapsed — center the first RandomPlay row (the row directly below
    // the Most Played Genres header).
    let rows = app.harbour_rows();
    let idx = rows
        .iter()
        .position(|r| matches!(r, HarbourRow::RandomPlay { kind } if *kind == RandomKind::Albums))
        .expect("the RandomPlay Albums row is present");
    app.harbour_page
        .common
        .slot_list
        .set_selected(idx, rows.len());

    // Expanding Recently Played inserts its song row ABOVE the center, so the
    // Most Played Genres header shifts into the centered index — a different
    // row now sits under the panel with no navigation event.
    let _ = app.handle_harbour(HarbourMessage::ToggleSection(
        HarbourSectionId::RecentlyPlayed,
    ));

    assert!(
        app.artwork.genre.pending.contains("Rock"),
        "toggling a section must re-warm whatever row now occupies the center"
    );
}

#[test]
fn activating_a_centered_header_warms_its_preview() {
    let mut app = expandable_app();
    seed_most_played_genre(&mut app, vec!["al1".into()]);
    let (idx, total) = section_row_index(&app, HarbourSectionId::MostPlayedGenres);
    app.harbour_page.common.slot_list.set_selected(idx, total);

    // Enter on a centered header toggles it — the header stays centered and
    // its preview must warm through the same stationary-center path.
    let _ = app.handle_harbour(HarbourMessage::SlotList(
        SlotListPageMessage::ActivateCenter(false),
    ));

    assert!(
        app.artwork.genre.pending.contains("Rock"),
        "Enter-toggling a centered header must warm its preview collage"
    );
}

#[test]
fn entering_harbour_refires_an_active_search_with_no_results() {
    let mut app = test_app();
    // A library-scope change from another view invalidated the old results
    // (invalidate_shelves keeps the query, drops the results).
    app.harbour.search_query = "night".into();
    app.harbour.search_results = None;
    app.harbour.recently_played = vec![make_recent_song("s1", "A", "Artist", "al1")];
    let gen_before = app.harbour.search_generation.current();

    let _ = app.handle_switch_view(View::Harbour);

    assert!(
        app.harbour.search_loading,
        "entering Harbour with an orphaned query re-fires the search"
    );
    assert_eq!(
        app.harbour.search_generation.current(),
        gen_before.wrapping_add(1)
    );
}

#[test]
fn search_changed_mirrors_common_query_and_resets_viewport() {
    let mut app = test_app();
    // Deep-scroll expanded shelves, then type: the query must mirror into the
    // shared common state (the Escape handler and browsing-panel guard read
    // common.search_query) and the viewport must reset to the top like every
    // other view's search path.
    app.harbour.recently_played = (0..4)
        .map(|i| make_recent_song(&format!("s{i}"), "T", "A", "al"))
        .collect();
    app.harbour_page
        .collapsed
        .remove(&HarbourSectionId::RecentlyPlayed);
    let total = app.harbour_rows().len();
    app.harbour_page
        .common
        .slot_list
        .set_selected(total - 1, total);

    let _ = app.handle_harbour(HarbourMessage::SearchChanged("ni".into()));

    assert_eq!(
        app.harbour_page.common.search_query, "ni",
        "the live query mirrors into the shared slot-list state"
    );
    assert_eq!(
        app.harbour_page.common.slot_list.viewport_offset, 0,
        "a search transition resets the viewport to the top"
    );
    assert!(
        app.harbour_page.common.slot_list.selected_offset.is_none(),
        "a search transition clears the click-to-focus marker"
    );
}

#[test]
fn reset_session_state_preserves_harbour_generations() {
    let mut app = test_app();
    app.harbour.shelves_generation = crate::state::StaleDropGen::at(5);
    app.harbour.search_generation = crate::state::StaleDropGen::at(7);
    app.harbour.recently_played = vec![make_recent_song("s1", "A", "Artist", "al1")];

    let _ = app.reset_session_state(crate::update::components::SessionEnd::Ended);

    assert!(app.harbour.shelves_empty(), "logout drops all shelf data");
    assert_eq!(
        app.harbour.shelves_generation.current(),
        6,
        "the stale-drop generation carries forward bumped — zeroing it would \
         let a pre-logout in-flight fetch match a fresh post-login load"
    );
    assert_eq!(app.harbour.search_generation.current(), 8);
}

// ============================================================================
// On-center collage warming (300px large-column mosaic)
// ============================================================================

/// Center the first row matching `pred` and warm its artwork, returning nothing
/// — assertions read `app.artwork.{playlist,genre}.pending` afterwards.
fn warm_center_matching(app: &mut crate::Nokkvi, pred: impl Fn(&HarbourRow) -> bool) {
    let rows = app.harbour_rows();
    let idx = rows
        .iter()
        .position(pred)
        .expect("a row matching the predicate");
    let center = rows.get(idx);
    let _ = app.warm_harbour_center_art(center);
}

#[test]
fn centering_playlist_item_warms_its_collage() {
    use nokkvi_data::types::library_search::LibrarySearchResults;

    let mut app = test_app();
    // Playlist items live in SEARCH mode now (the Random Playlists shelf is a
    // one-press row); their quad ids come from the search side-map.
    app.harbour.search_query = "mix".into();
    app.harbour.search_results = Some(LibrarySearchResults {
        playlists: vec![search_playlist("p1", "Mix", 10)],
        ..Default::default()
    });
    app.harbour
        .search_playlist_album_ids
        .insert("p1".into(), vec!["al1".into(), "al2".into(), "al3".into()]);

    warm_center_matching(&mut app, |r| matches!(r, HarbourRow::Item { .. }));

    assert!(
        app.artwork.playlist.pending.contains("p1"),
        "centering a playlist item marks its 300px collage pending"
    );
}

#[test]
fn centering_genre_item_warms_its_collage() {
    let mut app = expandable_app();
    // Harbour keys genre collages by NAME: a genre item plays via
    // GenreRandom(name), and a tally genre's id is its stamped tag id (or the
    // name when the stamp missed), so only the name is stable.
    seed_most_played_genre(&mut app, vec!["al1".into(), "al2".into()]);
    app.harbour_page
        .collapsed
        .remove(&HarbourSectionId::MostPlayedGenres);

    warm_center_matching(&mut app, |r| matches!(r, HarbourRow::Item { .. }));

    assert!(
        app.artwork.genre.pending.contains("Rock"),
        "centering a genre item marks its 300px collage pending"
    );
}

#[test]
fn centering_genres_section_header_warms_first_picks_collage() {
    let mut app = expandable_app();
    seed_most_played_genre(&mut app, vec!["al1".into(), "al2".into()]);
    let mut second = make_genre("Jazz", "Jazz");
    second.artwork_album_ids = vec!["al9".into()];
    app.harbour.most_played_genres.push(second);
    // Most Played Genres starts collapsed — its header is the centered row.

    warm_center_matching(&mut app, |r| {
        matches!(
            r,
            HarbourRow::Section {
                id: HarbourSectionId::MostPlayedGenres,
                ..
            }
        )
    });

    assert!(
        app.artwork.genre.pending.contains("Rock"),
        "centering the header warms its first pick's collage (the one the pill names)"
    );
    assert!(
        !app.artwork.genre.pending.contains("Jazz"),
        "only the first pick warms from the header"
    );
}

#[test]
fn centering_album_item_warms_no_collage() {
    let mut app = expandable_app();
    app.harbour.recently_added = vec![make_album("a1", "Album", "Artist")];
    app.harbour_page
        .collapsed
        .remove(&HarbourSectionId::RecentlyAdded);

    warm_center_matching(&mut app, |r| matches!(r, HarbourRow::Item { .. }));

    assert!(
        app.artwork.playlist.pending.is_empty() && app.artwork.genre.pending.is_empty(),
        "an album item warms only its single large cover — no collage pipeline"
    );
}

#[test]
fn centering_collection_without_album_ids_warms_no_collage() {
    let mut app = expandable_app();
    // A genre whose album ids have not resolved yet: nothing to tile, so the
    // collage warm must not mark it pending (it would fetch zero tiles).
    seed_most_played_genre(&mut app, Vec::new());
    app.harbour_page
        .collapsed
        .remove(&HarbourSectionId::MostPlayedGenres);

    warm_center_matching(&mut app, |r| matches!(r, HarbourRow::Item { .. }));

    assert!(
        !app.artwork.genre.pending.contains("Rock"),
        "a collection with no resolved album ids is not marked pending"
    );
}

// ============================================================================
// Whole-library search artwork warming
// ============================================================================

#[test]
fn search_warm_album_ids_covers_albums_and_songs_only() {
    use nokkvi_data::types::{genre::Genre, library_search::LibrarySearchResults};

    use crate::update::harbour::search_warm_album_ids;

    let mut song_no_album = make_recent_song("s2", "No Album", "Artist", "unused");
    song_no_album.album_id = None;

    let results = LibrarySearchResults {
        albums: vec![search_album("al1", "Album", "Artist")],
        // Songs contribute their album_id; one without an album_id is skipped.
        songs: vec![
            make_recent_song("s1", "Track", "Artist", "song_al"),
            song_no_album,
        ],
        // Genres/playlists have no resolved album ids → contribute nothing.
        genres: vec![Genre {
            id: "g1".into(),
            name: "Ambient".into(),
            album_count: 0,
            song_count: 0,
        }],
        ..Default::default()
    };

    let ids = search_warm_album_ids(&results, TrackArtwork::AlbumCover);
    assert_eq!(
        ids,
        ["al1", "song_al"],
        "an album's own cover and a song's album cover; genres and playlists have none"
    );
}

// ============================================================================
// Full-parity search thumbnails (artists / genres / playlists)
// ============================================================================

/// Minimal raw `Artist` for search-result tests (no Default derive on the type).
pub(super) fn search_artist(id: &str, name: &str) -> nokkvi_data::types::artist::Artist {
    nokkvi_data::types::artist::Artist {
        stats: Default::default(),
        id: id.to_string(),
        name: name.to_string(),
        album_count: None,
        song_count: None,
        starred: None,
        starred_at: None,
        large_image_url: None,
        medium_image_url: None,
        small_image_url: None,
        play_count: None,
        play_date: None,
        size: None,
        mbz_artist_id: None,
        biography: None,
        similar_artists: None,
        external_url: None,
        external_info_updated_at: None,
        rating: None,
        image: Default::default(),
    }
}

#[test]
fn artist_search_row_resolves_its_image_from_the_artist_id() {
    use nokkvi_data::types::library_search::LibrarySearchResults;

    let mut app = test_app();
    app.harbour.search_query = "aphex".into();
    app.harbour.search_results = Some(LibrarySearchResults {
        artists: vec![search_artist("ar1", "Aphex Twin")],
        ..Default::default()
    });

    let rows = app.harbour_rows();
    // The artist Item row (subtitle "Artist") must key its thumbnail on the
    // artist id — artist images live in album_art keyed by artist id.
    let art = rows
        .iter()
        .find_map(|r| match r {
            HarbourRow::Item {
                subtitle,
                art_album_id,
                ..
            } if subtitle == "Artist" => Some(art_album_id.clone()),
            _ => None,
        })
        .expect("an artist search row");
    assert_eq!(art, Some("ar1".to_string()));
}

#[test]
fn genre_search_row_reads_resolved_album_ids_from_the_side_map() {
    let mut app = test_app();
    app.harbour.search_query = "amb".into();
    app.harbour.search_results = Some(*search_results_with_genre()); // genre "Ambient"
    app.harbour
        .search_genre_album_ids
        .insert("Ambient".into(), vec!["al1".into(), "al2".into()]);

    let rows = app.harbour_rows();
    let ids = rows
        .iter()
        .find_map(|r| match r {
            HarbourRow::Item { art_album_ids, .. } if !art_album_ids.is_empty() => {
                Some(art_album_ids.clone())
            }
            _ => None,
        })
        .expect("a genre search row with resolved quad ids");
    assert_eq!(ids, vec!["al1".to_string(), "al2".to_string()]);
}

#[test]
fn search_collage_ids_loaded_fills_the_target_side_map() {
    use crate::app_message::CollageTarget;

    let mut app = test_app();
    let generation = app.harbour.search_generation.current();

    let _ = app.handle_harbour_loader(HarbourLoaderMessage::SearchCollageIdsLoaded {
        generation,
        target: CollageTarget::Genre,
        results: vec![("Rock".into(), vec!["al1".into(), "al2".into()])],
    });
    assert_eq!(
        app.harbour.search_genre_album_ids.get("Rock"),
        Some(&vec!["al1".to_string(), "al2".to_string()]),
    );
    // Wrong target's map stays empty.
    assert!(app.harbour.search_playlist_album_ids.is_empty());
}

#[test]
fn search_collage_ids_loaded_still_caches_under_stale_generation() {
    use crate::app_message::CollageTarget;

    let mut app = test_app();
    app.harbour.search_generation = crate::state::StaleDropGen::at(5);

    // A stale result (older keystroke) still populates the side-map: album ids
    // are query-independent, so caching them dedups the fan-out across
    // keystrokes. Only the warm/re-render is gated on the current generation.
    let _ = app.handle_harbour_loader(HarbourLoaderMessage::SearchCollageIdsLoaded {
        generation: 4, // stale — a newer keystroke has moved on
        target: CollageTarget::Playlist,
        results: vec![("p1".into(), vec!["al1".into()])],
    });
    assert_eq!(
        app.harbour.search_playlist_album_ids.get("p1"),
        Some(&vec!["al1".to_string()]),
        "resolved album ids are cached regardless of generation to dedup re-fan-out"
    );
}

#[test]
fn invalidate_shelves_clears_search_collage_side_maps() {
    let mut app = test_app();
    app.harbour
        .search_genre_album_ids
        .insert("Rock".into(), vec!["al1".into()]);
    app.harbour
        .search_playlist_album_ids
        .insert("p1".into(), vec!["al2".into()]);

    app.harbour.invalidate_shelves();

    assert!(app.harbour.search_genre_album_ids.is_empty());
    assert!(app.harbour.search_playlist_album_ids.is_empty());
}

#[test]
fn centering_artist_search_row_warms_the_artist_large_image() {
    use nokkvi_data::types::library_search::LibrarySearchResults;

    let mut app = test_app();
    app.harbour.search_query = "aphex".into();
    app.harbour.search_results = Some(LibrarySearchResults {
        artists: vec![search_artist("ar1", "Aphex Twin")],
        ..Default::default()
    });

    // Centering an artist row warms its large image via the artist endpoint
    // (observable in-flight marker), NOT an album LoadLarge that would 404.
    warm_center_matching(
        &mut app,
        |r| matches!(r, HarbourRow::Item { subtitle, .. } if subtitle == "Artist"),
    );

    assert_eq!(
        app.artwork.loading_large_artwork.as_deref(),
        Some("ar1"),
        "an artist row warms its large image via handle_load_artist_large_artwork"
    );
}

#[test]
fn centering_most_played_artists_header_warms_the_artist_large_image() {
    let mut app = expandable_app();
    let mut ar = search_artist("mpa1", "Top Artist");
    ar.play_count = Some(9);
    app.harbour.most_played_artists = vec![ar];

    // The header previews its first artist — the large image must route
    // through the artist loader, not an album LoadLarge (which would 404).
    warm_center_matching(&mut app, |r| {
        matches!(
            r,
            HarbourRow::Section {
                id: HarbourSectionId::MostPlayedArtists,
                ..
            }
        )
    });

    assert_eq!(
        app.artwork.loading_large_artwork.as_deref(),
        Some("mpa1"),
        "the Most Played Artists header warms via the artist large-art loader"
    );
}

// ============================================================================
// Most Played shelves
// ============================================================================

fn played_song(id: &str, genre: &str, plays: u32) -> nokkvi_data::types::song::Song {
    let mut s = make_recent_song(id, "Track", "Artist", "al1");
    s.genre = Some(genre.to_string());
    s.play_count = Some(plays);
    s
}

#[test]
fn tally_genres_by_play_ranks_by_summed_plays() {
    use crate::update::harbour::tally_genres_by_play;

    // Ambient: 100 plays (1 track). Techno: 50+30 = 80 (2 tracks). Jazz: 5 (1).
    let songs = vec![
        played_song("1", "Techno", 50),
        played_song("2", "Techno", 30),
        played_song("3", "Ambient", 100),
        played_song("4", "Jazz", 5),
    ];
    let genres = tally_genres_by_play(&songs);

    let names: Vec<&str> = genres.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["Ambient", "Techno", "Jazz"],
        "ranked by summed plays"
    );
    let techno = genres.iter().find(|g| g.name == "Techno").unwrap();
    assert_eq!(techno.song_count, 2, "song_count carries the track share");
}

#[test]
fn tally_genres_skips_songs_without_a_genre_and_caps_at_hot_picks() {
    use crate::{update::harbour::tally_genres_by_play, views::harbour::HOT_PICKS_PER_SECTION};

    // A genreless song with the highest play count of all: if it were counted it
    // would rank #1 with an empty genre name. It must contribute nothing.
    let mut genreless = played_song("x", "unused", 9999);
    genreless.genre = None;
    let mut songs = vec![genreless];
    // Comfortably more distinct genres than the cap so truncation is exercised
    // (a plain literal, not an enum discriminant repurposed as a count).
    for i in 0..12 {
        songs.push(played_song(
            &format!("g{i}"),
            &format!("Genre {i}"),
            (i as u32) + 1,
        ));
    }

    let genres = tally_genres_by_play(&songs);

    assert!(
        genres.len() <= HOT_PICKS_PER_SECTION,
        "tally is capped at HOT_PICKS_PER_SECTION"
    );
    assert!(
        !genres.is_empty(),
        "the genre'd songs still produce a tally"
    );
    assert!(
        genres.iter().all(|g| !g.name.is_empty()),
        "the high-play genreless song contributes no empty-name genre"
    );
}

fn server_genre(id: &str, name: &str, song_count: u32) -> nokkvi_data::types::genre::Genre {
    nokkvi_data::types::genre::Genre {
        id: id.to_string(),
        name: name.to_string(),
        album_count: 1,
        song_count,
    }
}

#[test]
fn stamp_tally_genre_ids_takes_the_exact_name_match() {
    use crate::update::harbour::stamp_tally_genre_ids;

    let mut tally = vec![make_genre("Rock", "Rock"), make_genre("rock", "rock")];
    // Both spellings listed, to pin that an exact match wins over the
    // case-insensitive fallback.
    let server = vec![
        server_genre("h-jazz", "Jazz", 4),
        server_genre("h-rock-upper", "Rock", 9),
        server_genre("h-rock-lower", "rock", 2),
    ];

    stamp_tally_genre_ids(&mut tally, &server);

    assert_eq!(tally[0].id, "h-rock-upper");
    assert_eq!(tally[1].id, "h-rock-lower");
}

#[test]
fn stamp_tally_genre_ids_falls_back_to_a_case_insensitive_match() {
    use crate::update::harbour::stamp_tally_genre_ids;

    // A song's genre string can differ in case from the `/api/genre` name
    // (Navidrome derives one tag id from the lowercased value).
    let mut tally = vec![
        make_genre("hip-hop", "hip-hop"),
        make_genre("música latina", "música latina"),
    ];
    let server = vec![
        server_genre("h-hiphop", "Hip-Hop", 5),
        server_genre("h-latina", "Música Latina", 3),
    ];

    stamp_tally_genre_ids(&mut tally, &server);

    assert_eq!(tally[0].id, "h-hiphop");
    assert_eq!(tally[1].id, "h-latina", "lowercasing is Unicode-aware");
    assert_eq!(
        tally[0].name, "hip-hop",
        "only the id is stamped; the name stays Harbour's key"
    );
}

#[test]
fn stamp_tally_genre_ids_leaves_a_miss_keyed_by_name() {
    use crate::update::harbour::stamp_tally_genre_ids;

    let mut tally = vec![make_genre("Shoegaze", "Shoegaze")];
    let server = vec![server_genre("h-jazz", "Jazz", 4)];

    stamp_tally_genre_ids(&mut tally, &server);

    assert_eq!(
        tally[0].id, "Shoegaze",
        "an unmatched genre keeps id == name"
    );

    // An empty server list (the genre fetch failed) stamps nothing either.
    stamp_tally_genre_ids(&mut tally, &[]);
    assert_eq!(tally[0].id, "Shoegaze");
}

#[test]
fn pick_random_genre_prefers_the_first_genre_with_songs() {
    use crate::update::harbour::pick_random_genre;

    let genres = vec![
        server_genre("h-a", "A", 0),
        server_genre("h-b", "B", 5),
        server_genre("h-c", "C", 3),
    ];
    assert_eq!(pick_random_genre(&genres).map(|g| g.id), Some("h-b".into()));

    // No counts (the Subsonic enrichment failed): fall back to the first.
    let uncounted = vec![server_genre("h-a", "A", 0), server_genre("h-b", "B", 0)];
    assert_eq!(
        pick_random_genre(&uncounted).map(|g| g.id),
        Some("h-a".into())
    );

    assert!(pick_random_genre(&[]).is_none());
}

#[test]
fn genres_needing_quad_ids_dedups_by_name_and_prefers_the_picks_tag_id() {
    use crate::update::harbour::genres_needing_quad_ids;

    let mut app = test_app();
    // The pick carries a real tag id; its tally twin missed the stamp
    // (id == name). One request per name, and it must use the real id.
    app.harbour.random_genre = Some(make_genre("h-rock", "Rock"));
    let mut resolved = make_genre("h-jazz", "Jazz");
    resolved.artwork_album_ids = vec!["al1".into()];
    app.harbour.most_played_genres = vec![
        make_genre("Rock", "Rock"),
        resolved,
        make_genre("h-ambient", "Ambient"),
    ];

    assert_eq!(
        genres_needing_quad_ids(&app.harbour),
        vec![
            ("Rock".to_string(), "h-rock".to_string()),
            ("Ambient".to_string(), "h-ambient".to_string()),
        ],
        "deduped by name, the pick's id wins, already-resolved Jazz is skipped"
    );
}

#[test]
fn most_played_tracks_shelf_shows_play_count_subtitle() {
    let mut app = expandable_app();
    app.harbour.most_played_songs = vec![played_song("s1", "Techno", 42)];
    app.harbour_page
        .collapsed
        .remove(&HarbourSectionId::MostPlayedTracks);

    let rows = app.harbour_rows();
    assert!(
        rows.iter().any(|r| matches!(
            r,
            HarbourRow::Section {
                id: HarbourSectionId::MostPlayedTracks,
                ..
            }
        )),
        "the Most Played Tracks header renders when populated"
    );
    let sub = rows
        .iter()
        .find_map(|r| match r {
            HarbourRow::Item { subtitle, .. } => Some(subtitle.clone()),
            _ => None,
        })
        .expect("a track item");
    assert!(
        sub.contains("42 plays"),
        "subtitle shows play count, not a recency date (got: {sub})"
    );
}

#[test]
fn most_played_shelf_hidden_when_top_item_has_zero_plays() {
    for expandable in [false, true] {
        let mut app = test_app();
        app.settings.harbour_expandable_shelves = expandable;
        // A fresh/low-play library: the top "most played" track has no plays.
        app.harbour.most_played_songs = vec![played_song("s1", "Techno", 0)];

        let rows = app.harbour_rows();
        assert!(
            !rows.iter().any(|r| matches!(
                r,
                HarbourRow::Section {
                    id: HarbourSectionId::MostPlayedTracks,
                    ..
                } | HarbourRow::ShelfPlay {
                    id: HarbourSectionId::MostPlayedTracks,
                    ..
                }
            )),
            "a zero-play Most Played shelf is hidden so it never shows arbitrary rows \
             (expandable: {expandable})"
        );
    }
}

#[test]
fn most_played_artist_row_keys_thumbnail_on_artist_id() {
    let mut a = search_artist("ar1", "Aphex Twin");
    a.play_count = Some(99);
    let mut app = expandable_app();
    app.harbour.most_played_artists = vec![a];
    app.harbour_page
        .collapsed
        .remove(&HarbourSectionId::MostPlayedArtists);

    let rows = app.harbour_rows();
    let art = rows
        .iter()
        .find_map(|r| match r {
            HarbourRow::Item {
                art_album_id,
                subtitle,
                ..
            } if subtitle == "99 plays" => Some(art_album_id.clone()),
            _ => None,
        })
        .expect("an artist row with a play-count subtitle");
    assert_eq!(
        art,
        Some("ar1".to_string()),
        "artist rows key their thumbnail on the artist id"
    );
}

#[test]
fn shelves_loaded_populates_most_played_shelves() {
    let mut app = test_app();
    let generation = app.harbour.shelves_generation.current();
    let mut data = shelves_with_albums();
    data.most_played_songs = vec![played_song("s1", "Techno", 42)];
    data.most_played_albums = vec![make_album("a2", "Top Album", "Artist")];
    data.most_played_artists = vec![search_artist("ar1", "Top Artist")];
    data.most_played_genres = vec![make_genre("Techno", "Techno")];

    let _ = app.handle_harbour_loader(HarbourLoaderMessage::ShelvesLoaded {
        generation,
        result: Ok(data),
    });

    assert_eq!(app.harbour.most_played_songs.len(), 1);
    assert_eq!(app.harbour.most_played_albums.len(), 1);
    assert_eq!(app.harbour.most_played_artists.len(), 1);
    assert_eq!(app.harbour.most_played_genres.len(), 1);
}

#[test]
fn most_played_genres_hidden_when_tally_is_empty() {
    let mut app = expandable_app();
    // Top tracks have plays, but the genre tally produced nothing (e.g. the top
    // tracks carry no genre tags) — the genre shelf must not render a "(0)"
    // header just because tracks have plays.
    app.harbour.most_played_songs = vec![played_song("s1", "Techno", 42)];
    app.harbour.most_played_genres = Vec::new();

    let rows = app.harbour_rows();
    assert!(
        !rows.iter().any(|r| matches!(
            r,
            HarbourRow::Section {
                id: HarbourSectionId::MostPlayedGenres,
                ..
            }
        )),
        "Most Played Genres hides when the tally is empty, even with played tracks"
    );

    // With a tallied genre present, it renders.
    app.harbour.most_played_genres = vec![make_genre("Techno", "Techno")];
    let rows = app.harbour_rows();
    assert!(
        rows.iter().any(|r| matches!(
            r,
            HarbourRow::Section {
                id: HarbourSectionId::MostPlayedGenres,
                ..
            }
        )),
        "Most Played Genres renders once the tally has a genre"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// Trawl row — the mix-builder door (first slot in shelves mode)
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn trawl_row_is_first_in_shelves_mode() {
    let app = test_app();
    let rows = app.harbour_rows();
    assert!(
        matches!(rows.first(), Some(HarbourRow::Trawl { .. })),
        "the Trawl door leads the shelves index"
    );
}

#[test]
fn trawl_row_absent_in_search_mode() {
    let mut app = test_app();
    app.harbour.search_query = "night".into();
    app.harbour.search_results =
        Some(nokkvi_data::types::library_search::LibrarySearchResults::default());
    let rows = app.harbour_rows();
    assert!(
        !rows.iter().any(|r| matches!(r, HarbourRow::Trawl { .. })),
        "search mode shows results only"
    );
}

#[test]
fn trawl_row_carries_crate_count_and_blend() {
    let mut app = test_app();
    app.trawl.mix.add(nokkvi_data::types::trawl::TrawlSeed::new(
        nokkvi_data::types::batch::BatchItem::Album("al1".into()),
        "A",
        "Artist",
    ));
    app.trawl.mix.blend = nokkvi_data::types::trawl::TrawlBlend::Weighted;
    let rows = app.harbour_rows();
    assert!(
        matches!(
            rows.first(),
            Some(HarbourRow::Trawl {
                seeds: 1,
                blend: nokkvi_data::types::trawl::TrawlBlend::Weighted,
            })
        ),
        "row mirrors the live crate"
    );
}

#[test]
fn trawl_subtitle_copy() {
    use nokkvi_data::types::trawl::TrawlBlend;

    use crate::views::harbour::trawl_row_subtitle;
    assert_eq!(
        trawl_row_subtitle(0, TrawlBlend::Interleave),
        "Build a mix from anything in the library"
    );
    assert_eq!(
        trawl_row_subtitle(1, TrawlBlend::Interleave),
        "1 seed • Interleave"
    );
    assert_eq!(
        trawl_row_subtitle(3, TrawlBlend::ShuffleAll),
        "3 seeds • Shuffle all"
    );
}

#[test]
fn activate_center_on_trawl_row_opens_the_modal() {
    let mut app = test_app();
    let total = app.harbour_rows().len();
    app.harbour_page.common.slot_list.set_selected(0, total);
    assert!(app.trawl.modal.is_none());

    let _ = app.handle_harbour(HarbourMessage::SlotList(
        SlotListPageMessage::ActivateCenter(false),
    ));

    assert!(
        app.trawl.modal.is_some(),
        "activating the Trawl row opens the modal"
    );
    assert_eq!(
        app.harbour_page.collapsed,
        crate::views::harbour::HarbourPage::default().collapsed,
        "no section collapse state was touched"
    );
}

#[test]
fn add_center_to_queue_on_trawl_row_is_noop() {
    let mut app = test_app();
    let total = app.harbour_rows().len();
    app.harbour_page.common.slot_list.set_selected(0, total);

    let _ = app.handle_harbour(HarbourMessage::SlotList(
        SlotListPageMessage::AddCenterToQueue,
    ));

    assert!(app.toast.toasts.is_empty(), "nothing to enqueue, no toast");
    assert!(app.trawl.modal.is_none(), "and no modal either");
}

#[test]
fn expand_center_on_trawl_row_is_noop() {
    let mut app = test_app();
    let total = app.harbour_rows().len();
    app.harbour_page.common.slot_list.set_selected(0, total);
    let collapsed_before = app.harbour_page.collapsed.clone();

    let _ = app.handle_harbour(HarbourMessage::ExpandCenter);

    assert_eq!(
        app.harbour_page.collapsed, collapsed_before,
        "Shift+Enter on the Trawl row toggles nothing"
    );
}

// ============================================================================
// Section-header teasers + glyphs (first-pick teaser rows)
// ============================================================================

/// The section header's teaser fields, cloned out of a fresh row build:
/// `(subtitle, art_album_id, art_album_ids, custom_playlist_id)`. `None` =
/// empty shelf (the header renders its glyph + "Nothing here yet").
#[expect(
    clippy::type_complexity,
    reason = "the four teaser fields as one tuple, named in the doc above"
)]
fn header_teaser(
    app: &crate::Nokkvi,
    id: HarbourSectionId,
) -> Option<(String, Option<String>, Vec<String>, Option<String>)> {
    let rows = app.harbour_rows();
    rows.iter()
        .find_map(|r| match r {
            HarbourRow::Section {
                id: sid, teaser, ..
            } if *sid == id => Some(teaser.as_ref().map(|t| {
                (
                    t.subtitle.clone(),
                    t.art_album_id.clone(),
                    t.art_album_ids.clone(),
                    t.custom_playlist_id.clone(),
                )
            })),
            _ => None,
        })
        .expect("section header present")
}

/// Minimal raw `Album` for search-result fixtures (no `Default` impl; serde
/// fills every `Option` field — mirrors split_view.rs's `similar_song`).
fn search_album(id: &str, name: &str, artist: &str) -> nokkvi_data::types::album::Album {
    serde_json::from_value(serde_json::json!({ "id": id, "name": name, "artist": artist }))
        .expect("minimal Album JSON should deserialize")
}

/// Minimal raw `Playlist` for search-result fixtures.
fn search_playlist(
    id: &str,
    name: &str,
    song_count: u32,
) -> nokkvi_data::types::playlist::Playlist {
    serde_json::from_value(serde_json::json!({ "id": id, "name": name, "songCount": song_count }))
        .expect("minimal Playlist JSON should deserialize")
}

#[test]
fn section_icon_maps_every_section_to_a_shipped_glyph() {
    use crate::views::harbour::section_icon;

    assert_eq!(
        section_icon(HarbourSectionId::RecentlyPlayed),
        "assets/icons/clock.svg"
    );
    assert_eq!(
        section_icon(HarbourSectionId::RecentlyAdded),
        "assets/icons/calendar.svg"
    );
    // Tracks/Songs share the Songs vocabulary glyph (music-2, per nav_bar).
    assert_eq!(
        section_icon(HarbourSectionId::MostPlayedTracks),
        "assets/icons/music-2.svg"
    );
    assert_eq!(
        section_icon(HarbourSectionId::SearchSongs),
        "assets/icons/music-2.svg"
    );
    assert_eq!(
        section_icon(HarbourSectionId::MostPlayedAlbums),
        "assets/icons/disc-3.svg"
    );
    assert_eq!(
        section_icon(HarbourSectionId::SearchAlbums),
        "assets/icons/disc-3.svg"
    );
    assert_eq!(
        section_icon(HarbourSectionId::MostPlayedArtists),
        "assets/icons/mic.svg"
    );
    assert_eq!(
        section_icon(HarbourSectionId::SearchArtists),
        "assets/icons/mic.svg"
    );
    assert_eq!(
        section_icon(HarbourSectionId::MostPlayedGenres),
        "assets/icons/tags.svg"
    );
    assert_eq!(
        section_icon(HarbourSectionId::SearchGenres),
        "assets/icons/tags.svg"
    );
    assert_eq!(
        section_icon(HarbourSectionId::SearchPlaylists),
        "assets/icons/list-music.svg"
    );
}

#[test]
fn random_kind_icons_match_the_nav_and_section_vocabulary() {
    use crate::views::harbour::RandomKind;

    assert_eq!(RandomKind::Albums.icon(), "assets/icons/disc-3.svg");
    assert_eq!(RandomKind::Artists.icon(), "assets/icons/mic.svg");
    assert_eq!(RandomKind::Songs.icon(), "assets/icons/music-2.svg");
    assert_eq!(RandomKind::Genres.icon(), "assets/icons/tags.svg");
    assert_eq!(RandomKind::Playlists.icon(), "assets/icons/list-music.svg");
}

#[test]
fn every_section_header_carries_its_section_icon_glyph() {
    use crate::views::harbour::section_icon;

    let mut app = expandable_app();
    app.harbour.recently_played = vec![make_recent_song("s1", "A", "Artist", "al1")];
    app.harbour.recently_added = vec![make_album("a1", "Added", "Artist")];

    let rows = app.harbour_rows();
    let mut headers = 0;
    for row in &rows {
        if let HarbourRow::Section { id, glyph, .. } = row {
            headers += 1;
            assert_eq!(
                *glyph,
                section_icon(*id),
                "the header glyph routes through section_icon ({id:?})"
            );
        }
    }
    assert!(headers >= 2, "the shelf headers were checked");
}

#[test]
fn recently_played_header_teaser_names_the_first_pick() {
    use nokkvi_data::utils::formatters::format_relative_time;

    let mut app = expandable_app();
    app.harbour.recently_played = vec![make_recent_song("s1", "Karma Police", "Radiohead", "al1")];

    let (subtitle, art_id, art_ids, custom) =
        header_teaser(&app, HarbourSectionId::RecentlyPlayed).expect("populated shelf teases");
    assert_eq!(
        subtitle,
        format!(
            "Karma Police • Radiohead • Played {}",
            format_relative_time("2020-01-01T00:00:00Z")
        ),
        "the teaser reuses the item rows' relative-time formatting"
    );
    assert!(subtitle.ends_with("ago"), "got: {subtitle}");
    assert_eq!(art_id, Some("al1".to_string()));
    assert_eq!(art_ids, vec!["al1".to_string()]);
    assert_eq!(custom, None);
}

#[test]
fn recently_played_teaser_drops_a_missing_play_date() {
    let mut app = expandable_app();
    let mut s = make_recent_song("s1", "Karma Police", "Radiohead", "al1");
    s.play_date = None;
    app.harbour.recently_played = vec![s];

    let (subtitle, ..) =
        header_teaser(&app, HarbourSectionId::RecentlyPlayed).expect("teaser present");
    assert_eq!(
        subtitle, "Karma Police • Radiohead",
        "a missing fact drops — no placeholder"
    );
}

#[test]
fn recently_added_header_teaser_drops_the_year() {
    use nokkvi_data::utils::formatters::format_relative_time;

    let mut app = expandable_app();
    let mut a = make_album("al9", "In Rainbows", "Radiohead");
    a.year = Some(2007);
    a.created_at = Some("2020-01-01T00:00:00Z".to_string());
    app.harbour.recently_added = vec![a];

    let (subtitle, art_id, ..) =
        header_teaser(&app, HarbourSectionId::RecentlyAdded).expect("teaser present");
    assert_eq!(
        subtitle,
        format!(
            "In Rainbows • Radiohead • Added {}",
            format_relative_time("2020-01-01T00:00:00Z")
        )
    );
    assert!(
        !subtitle.contains("2007"),
        "the year is dropped from the teaser — the pick's title occupies the line (got: {subtitle})"
    );
    assert_eq!(art_id, Some("al9".to_string()));
}

#[test]
fn most_played_tracks_header_teaser_shows_plays_not_recency() {
    let mut app = expandable_app();
    // make_recent_song sets play_date — the Most Played teaser must ignore it.
    let mut s = make_recent_song("s1", "Weird Fishes", "Radiohead", "al1");
    s.play_count = Some(87);
    app.harbour.most_played_songs = vec![s];

    let (subtitle, ..) =
        header_teaser(&app, HarbourSectionId::MostPlayedTracks).expect("teaser present");
    assert_eq!(subtitle, "Weird Fishes • Radiohead • 87 plays");
}

#[test]
fn most_played_albums_header_teaser_shows_plays() {
    let mut app = expandable_app();
    let mut a = make_album("al2", "OK Computer", "Radiohead");
    a.play_count = Some(214);
    app.harbour.most_played_albums = vec![a];

    let (subtitle, art_id, ..) =
        header_teaser(&app, HarbourSectionId::MostPlayedAlbums).expect("teaser present");
    assert_eq!(subtitle, "OK Computer • Radiohead • 214 plays");
    assert_eq!(art_id, Some("al2".to_string()));
}

#[test]
fn most_played_artists_header_teaser_keys_art_on_the_artist_id() {
    let mut app = expandable_app();
    let mut ar = search_artist("ar1", "Radiohead");
    ar.play_count = Some(542);
    app.harbour.most_played_artists = vec![ar];

    let (subtitle, art_id, art_ids, ..) =
        header_teaser(&app, HarbourSectionId::MostPlayedArtists).expect("teaser present");
    assert_eq!(subtitle, "Radiohead • 542 plays");
    assert_eq!(
        art_id,
        Some("ar1".to_string()),
        "artist minis live in album_art keyed by artist id"
    );
    assert!(art_ids.is_empty(), "artists have no quad");
}

#[test]
fn most_played_genres_header_teaser_shows_the_top_track_share() {
    let mut app = expandable_app();
    // Gate: the genre shelf rides the tracks pool's has-plays gate.
    app.harbour.most_played_songs = vec![played_song("s1", "Art Rock", 42)];
    let mut g = make_genre("Art Rock", "Art Rock");
    g.song_count = 9;
    app.harbour.most_played_genres = vec![g];

    let (subtitle, ..) =
        header_teaser(&app, HarbourSectionId::MostPlayedGenres).expect("teaser present");
    assert_eq!(subtitle, "Art Rock • 9 of your top tracks");
}

#[test]
fn empty_shelf_headers_have_no_teaser() {
    let app = expandable_app();
    assert!(
        header_teaser(&app, HarbourSectionId::RecentlyPlayed).is_none(),
        "an empty shelf never fakes a pick"
    );
    assert!(header_teaser(&app, HarbourSectionId::RecentlyAdded).is_none());
}

#[test]
fn search_artists_header_teaser_is_the_bare_name() {
    use nokkvi_data::types::library_search::LibrarySearchResults;

    let mut app = test_app();
    app.harbour.search_query = "aphex".into();
    app.harbour.search_results = Some(LibrarySearchResults {
        artists: vec![search_artist("ar1", "Aphex Twin")],
        ..Default::default()
    });

    let (subtitle, art_id, ..) =
        header_teaser(&app, HarbourSectionId::SearchArtists).expect("teaser present");
    assert_eq!(
        subtitle, "Aphex Twin",
        "the redundant 'Artist' fact of the item rows is dropped"
    );
    assert_eq!(art_id, Some("ar1".to_string()));
}

#[test]
fn search_albums_header_teaser_joins_name_and_artist() {
    use nokkvi_data::types::library_search::LibrarySearchResults;

    let mut app = test_app();
    app.harbour.search_query = "amnesiac".into();
    app.harbour.search_results = Some(LibrarySearchResults {
        albums: vec![search_album("al4", "Amnesiac", "Radiohead")],
        ..Default::default()
    });

    let (subtitle, art_id, ..) =
        header_teaser(&app, HarbourSectionId::SearchAlbums).expect("teaser present");
    assert_eq!(subtitle, "Amnesiac • Radiohead");
    assert_eq!(art_id, Some("al4".to_string()));
}

#[test]
fn search_songs_header_teaser_joins_title_and_artist() {
    use nokkvi_data::types::library_search::LibrarySearchResults;

    let mut app = test_app();
    app.harbour.search_query = "night".into();
    app.harbour.search_results = Some(LibrarySearchResults {
        songs: vec![make_recent_song("s1", "Nightingale", "Fever Ray", "al7")],
        ..Default::default()
    });

    let (subtitle, art_id, ..) =
        header_teaser(&app, HarbourSectionId::SearchSongs).expect("teaser present");
    assert_eq!(subtitle, "Nightingale • Fever Ray");
    assert_eq!(art_id, Some("al7".to_string()));
}

#[test]
fn search_genres_header_teaser_reads_quad_ids_from_the_side_map() {
    use nokkvi_data::types::{genre::Genre, library_search::LibrarySearchResults};

    let mut app = test_app();
    app.harbour.search_query = "amb".into();
    app.harbour.search_results = Some(LibrarySearchResults {
        genres: vec![Genre {
            id: "g1".into(),
            name: "Ambient".into(),
            album_count: 12,
            song_count: 0,
        }],
        ..Default::default()
    });
    app.harbour
        .search_genre_album_ids
        .insert("Ambient".into(), vec!["al1".into(), "al2".into()]);

    let (subtitle, art_id, art_ids, ..) =
        header_teaser(&app, HarbourSectionId::SearchGenres).expect("teaser present");
    assert_eq!(subtitle, "Ambient • 12 albums");
    assert_eq!(art_id, Some("al1".to_string()));
    assert_eq!(art_ids, vec!["al1".to_string(), "al2".to_string()]);
}

#[test]
fn search_playlists_header_teaser_carries_the_custom_art_key() {
    use nokkvi_data::types::library_search::LibrarySearchResults;

    let mut app = test_app();
    app.harbour.search_query = "late".into();
    app.harbour.search_results = Some(LibrarySearchResults {
        playlists: vec![search_playlist("p1", "Late Nights", 14)],
        ..Default::default()
    });

    let (subtitle, _art_id, _art_ids, custom) =
        header_teaser(&app, HarbourSectionId::SearchPlaylists).expect("teaser present");
    assert_eq!(subtitle, "Late Nights • 14 songs");
    assert_eq!(custom, Some("p1".to_string()));
}

// --- Header subtitle: collapsed teaser ↔ expanded count swap ---

fn probe_teaser() -> crate::views::harbour::SectionTeaser {
    crate::views::harbour::SectionTeaser {
        subtitle: "Karma Police • Radiohead".to_string(),
        art_album_id: None,
        art_album_ids: Vec::new(),
        custom_playlist_id: None,
    }
}

#[test]
fn header_subtitle_swaps_between_teaser_and_pick_count() {
    use crate::views::harbour::section_header_subtitle;

    let teaser = probe_teaser();
    assert_eq!(
        section_header_subtitle(Some(&teaser), false, 4, false),
        "Karma Police • Radiohead",
        "a collapsed header shows the concrete first-pick line"
    );
    assert_eq!(
        section_header_subtitle(Some(&teaser), true, 4, false),
        "4 picks",
        "an expanded header swaps to the pick count"
    );
    assert_eq!(
        section_header_subtitle(Some(&teaser), true, 1, false),
        "1 pick",
        "singular pick"
    );
}

#[test]
fn search_header_subtitle_counts_matches_with_an_honest_cap() {
    use crate::views::harbour::{SEARCH_PREVIEW_LIMIT, section_header_subtitle};

    let teaser = probe_teaser();
    assert_eq!(
        section_header_subtitle(Some(&teaser), true, 1, true),
        "1 match",
        "singular match"
    );
    assert_eq!(
        section_header_subtitle(Some(&teaser), true, SEARCH_PREVIEW_LIMIT - 1, true),
        format!("{} matches", SEARCH_PREVIEW_LIMIT - 1),
        "below the preview cap the fan-out returned its true total"
    );
    assert_eq!(
        section_header_subtitle(Some(&teaser), true, SEARCH_PREVIEW_LIMIT, true),
        format!("{SEARCH_PREVIEW_LIMIT}+ matches"),
        "at the cap the count is only an honest floor"
    );
}

#[test]
fn empty_header_subtitle_reads_nothing_here_in_both_states() {
    use crate::views::harbour::section_header_subtitle;

    assert_eq!(
        section_header_subtitle(None, false, 0, false),
        "Nothing here yet"
    );
    assert_eq!(
        section_header_subtitle(None, true, 0, false),
        "Nothing here yet"
    );
}

#[test]
fn entering_harbour_refreshes_shelves_even_when_populated() {
    // Stale-data guard: Recently Played must not freeze at the session's
    // first load — every entry into Harbour refetches (the generation +
    // atomic-replace machinery keeps the old shelves rendered meanwhile).
    let mut app = test_app();
    app.harbour.recently_played = vec![make_recent_song("s1", "A", "Artist", "al1")];
    app.harbour.shelves_loading = false;
    let gen_before = app.harbour.shelves_generation.current();

    let _ = app.handle_switch_view(View::Harbour);

    assert!(
        app.harbour.shelves_loading,
        "re-entry must refetch — shelves were stale"
    );
    assert_eq!(
        app.harbour.shelves_generation.current(),
        gen_before.wrapping_add(1),
        "refetch goes through the stale-drop generation"
    );
}

#[test]
fn entering_harbour_does_not_stack_fetches_while_one_is_in_flight() {
    let mut app = test_app();
    app.harbour.recently_played = vec![make_recent_song("s1", "A", "Artist", "al1")];
    app.harbour.shelves_loading = true;
    let gen_before = app.harbour.shelves_generation.current();

    let _ = app.handle_switch_view(View::Harbour);

    assert_eq!(
        app.harbour.shelves_generation.current(),
        gen_before,
        "an in-flight load is not restarted by re-entry"
    );
}

#[test]
fn hover_and_toolbar_reveal_skip_the_row_build_but_still_land() {
    // These return before `build_harbour_rows` (hover arrives on every cursor
    // move), so the bookkeeping must still reach the page state.
    use crate::widgets::HoveredSlot;

    let mut app = test_app();
    app.harbour.recently_played = vec![make_recent_song("s1", "A", "Artist", "al1")];
    let hover = HoveredSlot::Item {
        slot_index: 2,
        item_index: 1,
        items_len: 3,
    };

    let _ = app.handle_harbour(HarbourMessage::SlotList(
        SlotListPageMessage::HoverEnterSlot(hover),
    ));
    assert_eq!(app.harbour_page.common.slot_list.hovered_slot, Some(hover));

    let _ = app.handle_harbour(HarbourMessage::SlotList(
        SlotListPageMessage::HoverExitSlot(hover),
    ));
    assert_eq!(app.harbour_page.common.slot_list.hovered_slot, None);

    let _ = app.handle_harbour(HarbourMessage::SlotList(
        SlotListPageMessage::ToolbarHoverEnter,
    ));
    assert!(app.harbour_page.common.toolbar_hovered);

    let _ = app.handle_harbour(HarbourMessage::SlotList(
        SlotListPageMessage::ToolbarDropdownToggled(true),
    ));
    assert!(app.harbour_page.common.toolbar_dropdown_open);
}

// ============================================================================
// One-press shelves (the default). Settings → General → Expandable Harbour
// Shelves brings the collapsible headers back.
// ============================================================================

use crate::views::harbour::{
    HOT_PICKS_PER_SECTION, PlayTarget, SHELF_SONG_BATCH, ShelfStyle, harbour_item_count,
    has_shelf_pick, rows_item_count, shelf_play_target, shelf_title,
};

/// The six shelves in render order.
const SHELVES: [HarbourSectionId; 6] = [
    HarbourSectionId::RecentlyPlayed,
    HarbourSectionId::RecentlyAdded,
    HarbourSectionId::MostPlayedTracks,
    HarbourSectionId::MostPlayedAlbums,
    HarbourSectionId::MostPlayedArtists,
    HarbourSectionId::MostPlayedGenres,
];

/// Every shelf populated, with plays so the Most Played shelves show. The
/// tracks pool ends in a never-played song, as a small library's does.
fn one_press_app() -> crate::Nokkvi {
    let mut app = test_app();
    app.harbour.recently_played = vec![
        make_recent_song("rp1", "Latest", "Artist A", "al1"),
        make_recent_song("rp2", "Earlier", "Artist B", "al2"),
    ];
    app.harbour.recently_added = vec![
        make_album("ra1", "Newest", "Artist"),
        make_album("ra2", "Older", "Artist"),
    ];
    let mut top = make_recent_song("mp1", "Top Track", "Artist", "al3");
    top.play_count = Some(9);
    let mut second = make_recent_song("mp2", "Second", "Artist", "al4");
    second.play_count = Some(3);
    let mut never = make_recent_song("mp3", "Never", "Artist", "al5");
    never.play_count = Some(0);
    app.harbour.most_played_songs = vec![top, second, never];
    let mut album = make_album("ma1", "Top Album", "Artist");
    album.play_count = Some(7);
    app.harbour.most_played_albums = vec![album, make_album("ma2", "Next", "Artist")];
    let mut artist = search_artist("mar1", "Top Artist");
    artist.play_count = Some(40);
    app.harbour.most_played_artists = vec![artist, search_artist("mar2", "Next Artist")];
    app.harbour.most_played_genres = vec![make_genre("Rock", "Rock"), make_genre("Jazz", "Jazz")];
    app
}

fn center_shelf(app: &mut crate::Nokkvi, id: HarbourSectionId) {
    let rows = app.harbour_rows();
    let idx = rows
        .iter()
        .position(|r| matches!(r, HarbourRow::ShelfPlay { id: i, .. } if *i == id))
        .expect("the one-press shelf row is present");
    app.harbour_page
        .common
        .slot_list
        .set_selected(idx, rows.len());
}

fn shelf_subtitle(app: &crate::Nokkvi, id: HarbourSectionId) -> Option<String> {
    app.harbour_rows().into_iter().find_map(|r| match r {
        HarbourRow::ShelfPlay { id: i, teaser, .. } if i == id => teaser.map(|t| t.subtitle),
        _ => None,
    })
}

fn song_ids(target: Option<PlayTarget>) -> Vec<String> {
    match target {
        Some(PlayTarget::Songs(songs)) => songs.into_iter().map(|s| s.id).collect(),
        other => panic!("expected a song batch, got {other:?}"),
    }
}

#[test]
fn one_press_is_the_default_shelf_style() {
    assert_eq!(test_app().harbour_shelf_style(), ShelfStyle::OnePress);
}

#[test]
fn one_press_shelves_are_single_rows_in_shelf_order() {
    let app = one_press_app();
    let rows = app.harbour_rows();

    let shelves: Vec<HarbourSectionId> = rows
        .iter()
        .filter_map(|r| match r {
            HarbourRow::ShelfPlay { id, .. } => Some(*id),
            _ => None,
        })
        .collect();
    assert_eq!(shelves, SHELVES.to_vec());
    assert!(
        !rows
            .iter()
            .any(|r| matches!(r, HarbourRow::Section { .. } | HarbourRow::Item { .. })),
        "no headers to open and no picks to browse"
    );
    assert!(matches!(rows.first(), Some(HarbourRow::Trawl { .. })));
    assert_eq!(
        rows.iter()
            .filter(|r| matches!(r, HarbourRow::RandomPlay { .. }))
            .count(),
        5,
        "the Random block is unchanged"
    );
}

#[test]
fn expandable_shelves_keep_the_collapsible_headers() {
    let mut app = one_press_app();
    app.settings.harbour_expandable_shelves = true;

    let rows = app.harbour_rows();

    assert_eq!(
        rows.iter()
            .filter(|r| matches!(r, HarbourRow::Section { .. }))
            .count(),
        SHELVES.len()
    );
    assert!(
        !rows
            .iter()
            .any(|r| matches!(r, HarbourRow::ShelfPlay { .. }))
    );
}

#[test]
fn entity_shelves_play_their_top_pick() {
    use nokkvi_data::types::batch::BatchItem;
    let app = one_press_app();
    let h = &app.harbour;

    assert!(matches!(
        shelf_play_target(h, HarbourSectionId::RecentlyAdded),
        Some(PlayTarget::Item(BatchItem::Album(id))) if id == "ra1"
    ));
    assert!(matches!(
        shelf_play_target(h, HarbourSectionId::MostPlayedAlbums),
        Some(PlayTarget::Item(BatchItem::Album(id))) if id == "ma1"
    ));
    assert!(matches!(
        shelf_play_target(h, HarbourSectionId::MostPlayedArtists),
        Some(PlayTarget::Item(BatchItem::Artist(id))) if id == "mar1"
    ));
    // A genre plays a capped random draw, like the Random Genre row.
    assert!(matches!(
        shelf_play_target(h, HarbourSectionId::MostPlayedGenres),
        Some(PlayTarget::GenreRandom(name)) if name == "Rock"
    ));
}

#[test]
fn song_shelves_play_their_songs_in_shelf_order() {
    let app = one_press_app();

    assert_eq!(
        song_ids(shelf_play_target(
            &app.harbour,
            HarbourSectionId::RecentlyPlayed
        )),
        vec!["rp1", "rp2"]
    );
    assert_eq!(
        song_ids(shelf_play_target(
            &app.harbour,
            HarbourSectionId::MostPlayedTracks
        )),
        vec!["mp1", "mp2"],
        "a never-played song is not one of your most played"
    );
}

#[test]
fn song_shelves_cap_their_batch() {
    let mut app = test_app();
    app.harbour.recently_played = (0..SHELF_SONG_BATCH + 50)
        .map(|i| make_recent_song(&format!("s{i}"), "T", "A", "al1"))
        .collect();

    let ids = song_ids(shelf_play_target(
        &app.harbour,
        HarbourSectionId::RecentlyPlayed,
    ));

    assert_eq!(ids.len(), SHELF_SONG_BATCH);
    assert_eq!(ids.first().map(String::as_str), Some("s0"), "newest first");
}

#[test]
fn has_shelf_pick_agrees_with_what_a_press_plays() {
    let full = one_press_app();
    let empty = test_app();
    for id in SHELVES {
        assert!(has_shelf_pick(&full.harbour, id), "{id:?}");
        assert!(shelf_play_target(&full.harbour, id).is_some(), "{id:?}");
        assert!(!has_shelf_pick(&empty.harbour, id), "{id:?}");
        assert!(shelf_play_target(&empty.harbour, id).is_none(), "{id:?}");
    }
}

#[test]
fn one_press_entity_shelves_read_singular() {
    use HarbourSectionId as S;
    let one = |id| shelf_title(id, ShelfStyle::OnePress);
    let exp = |id| shelf_title(id, ShelfStyle::Expandable);

    assert_eq!(one(S::RecentlyPlayed), "Recently Played");
    assert_eq!(one(S::RecentlyAdded), "Recently Added");
    assert_eq!(one(S::MostPlayedTracks), "Most Played Tracks");
    assert_eq!(one(S::MostPlayedAlbums), "Most Played Album");
    assert_eq!(one(S::MostPlayedArtists), "Most Played Artist");
    assert_eq!(one(S::MostPlayedGenres), "Most Played Genre");
    assert_eq!(exp(S::MostPlayedAlbums), "Most Played Albums");
    assert_eq!(exp(S::MostPlayedArtists), "Most Played Artists");
    assert_eq!(exp(S::MostPlayedGenres), "Most Played Genres");
}

#[test]
fn song_shelf_rows_name_how_many_songs_play() {
    let app = one_press_app();

    assert_eq!(
        shelf_subtitle(&app, HarbourSectionId::RecentlyPlayed).as_deref(),
        Some("Latest • Artist A • 2 songs")
    );
    assert_eq!(
        shelf_subtitle(&app, HarbourSectionId::MostPlayedTracks).as_deref(),
        Some("Top Track • Artist • 2 songs")
    );
    // An entity shelf names the one pick it plays, as its header did.
    assert_eq!(
        shelf_subtitle(&app, HarbourSectionId::MostPlayedAlbums).as_deref(),
        Some("Top Album • Artist • 7 plays")
    );
}

#[test]
fn pressing_a_shelf_plays_it() {
    for id in [
        HarbourSectionId::RecentlyAdded,
        HarbourSectionId::RecentlyPlayed,
    ] {
        let mut app = one_press_app();
        seed_radio_playback(&mut app);
        center_shelf(&mut app, id);
        let collapsed_before = app.harbour_page.collapsed.clone();

        let _ = app.handle_harbour(HarbourMessage::SlotList(
            SlotListPageMessage::ActivateCenter(false),
        ));

        assert!(
            matches!(app.active_playback, crate::state::ActivePlayback::Queue),
            "{id:?}: a press plays, running the radio-to-queue guard"
        );
        assert_eq!(app.harbour_page.collapsed, collapsed_before, "{id:?}");
    }
}

#[test]
fn pressing_an_empty_shelf_plays_nothing_and_says_so() {
    let mut app = test_app();
    seed_radio_playback(&mut app);
    center_shelf(&mut app, HarbourSectionId::RecentlyPlayed);

    let _ = app.handle_harbour(HarbourMessage::SlotList(
        SlotListPageMessage::ActivateCenter(false),
    ));

    assert!(
        matches!(app.active_playback, crate::state::ActivePlayback::Radio(_)),
        "nothing to play, so the station keeps playing"
    );
    assert!(!app.toast.toasts.is_empty(), "the user is told why");
}

/// Every shelf up is thirteen rows: Trawl, Instant Mix, the six shelves and the
/// five Random rows. The header said "24 items" over them, the picks behind the
/// shelves.
#[test]
fn the_header_counts_the_rows_on_screen() {
    let mut app = one_press_app();
    app.harbour.recently_played = (0..SHELF_SONG_BATCH)
        .map(|i| make_recent_song(&format!("s{i}"), "Song", "Artist", "al"))
        .collect();

    assert_eq!(app.harbour_rows().len(), 13);
    assert_eq!(harbour_item_count(&app.harbour), 13);
}

#[test]
fn the_header_count_reads_the_same_in_both_styles() {
    let mut app = one_press_app();
    let one_press = rows_item_count(&app.harbour_rows());
    assert_eq!(harbour_item_count(&app.harbour), one_press);
    app.settings.harbour_expandable_shelves = true;
    let closed = rows_item_count(&app.harbour_rows());
    app.harbour_page.collapsed.clear();
    let open = rows_item_count(&app.harbour_rows());

    assert_eq!(one_press, closed);
    assert_eq!(
        one_press, open,
        "opening a shelf adds no item, as an album's"
    );
}

/// The toolbar counts Harbour's items without building the rows, so the two
/// must come to the same number in every state the rows have.
#[test]
fn the_item_count_is_the_rows_total() {
    use nokkvi_data::types::library_search::LibrarySearchResults;

    let same = |what: &str, app: &crate::Nokkvi| {
        let rows = rows_item_count(&app.harbour_rows());
        assert_eq!(harbour_item_count(&app.harbour), rows, "{what}");
        rows
    };

    // The Most Played shelves wait for plays; the other nine rows always draw.
    assert_eq!(same("nothing loaded", &test_app()), 9);

    let mut app = one_press_app();
    let full = same("every shelf", &app);
    app.harbour.recently_played = (0..HOT_PICKS_PER_SECTION + 3)
        .map(|i| make_recent_song(&format!("s{i}"), "Song", "Artist", "al"))
        .collect();
    assert_eq!(same("a shelf past its cap", &app), full);
    app.harbour_page.collapsed.clear();
    app.settings.harbour_expandable_shelves = true;
    same("expanded shelves", &app);

    // Each Most Played gate on its own.
    let mut no_genres = one_press_app();
    no_genres.harbour.most_played_genres.clear();
    same("untagged top tracks", &no_genres);
    let mut unplayed = one_press_app();
    unplayed.harbour.most_played_songs[0].play_count = None;
    assert_eq!(
        same(
            "no track plays: the Tracks and Genres shelves go",
            &unplayed
        ),
        full - 2
    );
    unplayed.harbour.most_played_albums[0].play_count = Some(0);
    same("no album plays", &unplayed);
    unplayed.harbour.most_played_artists[0].play_count = Some(0);
    same("no plays at all", &unplayed);

    // A search: too short, on its way, failed, empty, and with every group.
    app.harbour.search_query = "a".into();
    assert_eq!(same("a query under the minimum", &app), 0);
    app.harbour.search_query = " ambient ".into();
    app.harbour.search_loading = true;
    assert_eq!(same("searching", &app), 0);
    app.harbour.search_loading = false;
    assert_eq!(same("a failed search", &app), 0);
    app.harbour.search_results = Some(LibrarySearchResults::default());
    assert_eq!(same("no matches", &app), 0);
    app.harbour.search_results = Some(LibrarySearchResults {
        artists: vec![search_artist("ar1", "Aphex Twin")],
        songs: vec![
            make_recent_song("s1", "Track", "Artist", "al"),
            make_recent_song("s2", "Other", "Artist", "al"),
        ],
        playlists: vec![search_playlist("p1", "Mix", 10)],
        ..Default::default()
    });
    assert_eq!(same("matches", &app), 4);
}

#[test]
fn switching_styles_keeps_the_list_inside_its_rows() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = one_press_app();
    app.settings.harbour_expandable_shelves = true;
    app.harbour_page.collapsed.clear();
    let expanded_total = app.harbour_rows().len();
    app.harbour_page.common.slot_list.viewport_offset = expanded_total - 1;

    let mut settings = app.settings.clone();
    settings.harbour_expandable_shelves = false;
    let _ = app.handle_player_settings_loaded(settings);

    let total = app.harbour_rows().len();
    assert!(total < expanded_total, "one-press has fewer rows");
    assert!(
        app.harbour_page.common.slot_list.viewport_offset < total,
        "the viewport lands on a row, not past the end"
    );
}

#[test]
fn only_the_shown_song_rows_warm_thumbnails() {
    let mut app = test_app();
    app.harbour.recently_played = (0..SHELF_SONG_BATCH)
        .map(|i| make_recent_song(&format!("s{i}"), "T", "A", &format!("al{i}")))
        .collect();

    let ids = crate::update::harbour::harbour_song_mini_ids(&app.harbour, TrackArtwork::AlbumCover);

    assert_eq!(
        ids.len(),
        crate::views::harbour::HOT_PICKS_PER_SECTION,
        "a deep batch warms only the covers a shelf can show"
    );
}

#[test]
fn centering_a_one_press_artist_shelf_warms_the_artist_large_image() {
    let mut app = one_press_app();

    warm_center_matching(&mut app, |r| {
        matches!(
            r,
            HarbourRow::ShelfPlay {
                id: HarbourSectionId::MostPlayedArtists,
                ..
            }
        )
    });

    assert_eq!(
        app.artwork.loading_large_artwork.as_deref(),
        Some("mar1"),
        "the artist shelf warms its top artist through the artist loader"
    );
}

#[test]
fn centering_a_one_press_genre_shelf_warms_its_top_genres_collage() {
    let mut app = one_press_app();
    seed_most_played_genre(&mut app, vec!["al1".into(), "al2".into()]);

    warm_center_matching(&mut app, |r| {
        matches!(
            r,
            HarbourRow::ShelfPlay {
                id: HarbourSectionId::MostPlayedGenres,
                ..
            }
        )
    });

    assert!(app.artwork.genre.pending.contains("Rock"));
}

#[test]
fn the_most_played_pool_keeps_what_a_press_plays() {
    use crate::update::harbour::shape_most_played;
    let pool: Vec<_> = (0..SHELF_SONG_BATCH + 50)
        .map(|i| played_song(&format!("s{i}"), "Techno", 10))
        .collect();

    let (songs, genres) = shape_most_played(pool, &[]);

    assert_eq!(
        songs.len(),
        SHELF_SONG_BATCH,
        "the shelf keeps a press's batch"
    );
    assert_eq!(
        genres.first().map(|g| g.song_count),
        Some(u32::try_from(SHELF_SONG_BATCH + 50).unwrap_or(u32::MAX)),
        "the genre tally still reads the whole pool"
    );
}

#[test]
fn recently_played_keeps_only_songs_that_were_played() {
    use crate::update::harbour::shape_recently_played;
    let mut never = make_recent_song("rp3", "Never", "Artist", "al9");
    never.play_date = None;
    // The server's play-date sort puts never-played songs last.
    let fetched = vec![
        make_recent_song("rp1", "Latest", "Artist A", "al1"),
        make_recent_song("rp2", "Earlier", "Artist B", "al2"),
        never,
    ];

    let ids: Vec<String> = shape_recently_played(fetched)
        .into_iter()
        .map(|s| s.id)
        .collect();

    assert_eq!(ids, vec!["rp1", "rp2"]);
}

#[test]
fn a_library_with_no_plays_has_nothing_recently_played() {
    use crate::update::harbour::shape_recently_played;
    let mut app = test_app();
    let mut never = make_recent_song("s1", "Never", "Artist", "al1");
    never.play_date = None;
    app.harbour.recently_played = shape_recently_played(vec![never]);

    assert!(!has_shelf_pick(
        &app.harbour,
        HarbourSectionId::RecentlyPlayed
    ));
    assert!(shelf_play_target(&app.harbour, HarbourSectionId::RecentlyPlayed).is_none());
    assert_eq!(
        shelf_subtitle(&app, HarbourSectionId::RecentlyPlayed),
        None,
        "the row reads Nothing here yet"
    );
    assert_eq!(
        crate::views::harbour::section_cover_album_id(
            &app.harbour,
            HarbourSectionId::RecentlyPlayed
        ),
        None,
        "and the panel shows no never-played cover"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// Instant Mix row — the second slot in shelves mode, under the Trawl door
// ─────────────────────────────────────────────────────────────────────────────

/// The Instant Mix row's `(index, from, subtitle)` in a fresh row build.
fn instant_mix_row(app: &crate::Nokkvi) -> Option<(usize, crate::views::harbour::MixFrom, String)> {
    app.harbour_rows()
        .into_iter()
        .enumerate()
        .find_map(|(i, r)| match r {
            HarbourRow::InstantMix { from, subtitle } => Some((i, from, subtitle)),
            _ => None,
        })
}

fn instant_mix_subtitle_of(app: &crate::Nokkvi) -> String {
    instant_mix_row(app)
        .expect("the Instant Mix row is present")
        .2
}

/// Play a queue song: a row under the play cursor, the engine playing, in
/// queue mode. Returns its song id.
fn play_queue_song(app: &mut crate::Nokkvi, title: &str, artist: &str) -> String {
    let row = make_queue_song("q1", title, artist, "Album");
    app.queue_current.entry_id = Some(row.entry_id);
    app.library.queue_songs = vec![row].into();
    app.playback.playing = true;
    app.playback.paused = false;
    app.active_playback = crate::state::ActivePlayback::Queue;
    "q1".to_string()
}

/// `n` seed songs titled Alpha, Beta, Gamma, Delta, Epsilon.
fn mix_seeds(n: usize) -> Vec<nokkvi_data::types::song::Song> {
    ["Alpha", "Beta", "Gamma", "Delta", "Epsilon"]
        .iter()
        .take(n)
        .enumerate()
        .map(|(i, t)| make_recent_song(&format!("seed{i}"), t, "Seed Artist", &format!("sal{i}")))
        .collect()
}

fn center_instant_mix(app: &mut crate::Nokkvi) {
    let (idx, ..) = instant_mix_row(app).expect("the Instant Mix row is present");
    let total = app.harbour_rows().len();
    app.harbour_page.common.slot_list.set_selected(idx, total);
}

fn press_enter(app: &mut crate::Nokkvi) {
    let _ = app.handle_harbour(HarbourMessage::SlotList(
        SlotListPageMessage::ActivateCenter(false),
    ));
}

fn press_shift_a(app: &mut crate::Nokkvi) {
    let _ = app.handle_harbour(HarbourMessage::SlotList(
        SlotListPageMessage::AddCenterToQueue,
    ));
}

fn some_playlist_context() -> crate::state::ActivePlaylistContext {
    crate::state::ActivePlaylistContext::from_playlist(&make_playlist("p1", "Old Playlist"))
}

#[test]
fn instant_mix_row_is_second_in_shelves_mode() {
    for mut app in [test_app(), expandable_app()] {
        app.harbour.recently_played = vec![make_recent_song("s1", "Recent", "Artist", "al1")];
        let rows = app.harbour_rows();
        assert!(matches!(rows.first(), Some(HarbourRow::Trawl { .. })));
        assert!(
            matches!(rows.get(1), Some(HarbourRow::InstantMix { .. })),
            "the Instant Mix row sits right under the Trawl door"
        );
        assert_eq!(
            rows.iter()
                .filter(|r| matches!(r, HarbourRow::InstantMix { .. }))
                .count(),
            1
        );
    }
}

#[test]
fn instant_mix_row_absent_in_search_mode() {
    let mut app = test_app();
    app.harbour.instant_mix_seeds = mix_seeds(2);
    app.harbour.search_query = "night".into();
    app.harbour.search_results =
        Some(nokkvi_data::types::library_search::LibrarySearchResults::default());
    assert!(
        instant_mix_row(&app).is_none(),
        "search mode shows results only"
    );
}

#[test]
fn instant_mix_subtitle_names_the_playing_song() {
    use crate::views::harbour::MixFrom;
    let mut app = test_app();
    // Seeds are drawn too: a playing song wins over them.
    app.harbour.instant_mix_seeds = mix_seeds(3);
    let id = play_queue_song(&mut app, "Night Drive", "Kavinsky");

    let (_, from, subtitle) = instant_mix_row(&app).expect("row");
    assert_eq!(subtitle, "Songs like Night Drive • Kavinsky");
    match from {
        MixFrom::Playing(p) => {
            assert_eq!(p.song_id, id);
            assert_eq!(p.cover.as_deref(), Some("album_q1"));
        }
        other => panic!("a playing queue song is the source, got {other:?}"),
    }
}

#[test]
fn a_paused_stopped_or_radio_song_is_not_the_mix_source() {
    use crate::views::harbour::MixFrom;
    let paused = |app: &mut crate::Nokkvi| {
        app.playback.playing = false;
        app.playback.paused = true;
    };
    let stopped = |app: &mut crate::Nokkvi| {
        app.playback.playing = false;
        app.playback.paused = false;
    };
    let radio = |app: &mut crate::Nokkvi| seed_radio_playback(app);
    let no_row = |app: &mut crate::Nokkvi| app.queue_current.entry_id = None;
    for (what, change) in [
        ("paused", &paused as &dyn Fn(&mut crate::Nokkvi)),
        ("stopped", &stopped),
        ("radio", &radio),
        ("no current row", &no_row),
    ] {
        let mut app = test_app();
        app.harbour.instant_mix_seeds = mix_seeds(2);
        play_queue_song(&mut app, "Night Drive", "Kavinsky");
        change(&mut app);
        let (_, from, subtitle) = instant_mix_row(&app).expect("row");
        assert_eq!(from, MixFrom::Seeds, "{what}: the seeds are the source");
        assert_eq!(subtitle, "Like Alpha and Beta", "{what}");
    }
}

#[test]
fn instant_mix_subtitle_names_the_seeds_for_one_two_and_five() {
    let mut app = test_app();
    app.harbour.instant_mix_seeds = mix_seeds(1);
    assert_eq!(instant_mix_subtitle_of(&app), "Like Alpha • Seed Artist");
    app.harbour.instant_mix_seeds = mix_seeds(2);
    assert_eq!(instant_mix_subtitle_of(&app), "Like Alpha and Beta");
    app.harbour.instant_mix_seeds = mix_seeds(3);
    assert_eq!(instant_mix_subtitle_of(&app), "Like Alpha, Beta and 1 more");
    app.harbour.instant_mix_seeds = mix_seeds(5);
    assert_eq!(instant_mix_subtitle_of(&app), "Like Alpha, Beta and 3 more");
}

#[test]
fn instant_mix_subtitle_without_seeds_says_so() {
    use crate::views::harbour::MixFrom;
    let mut app = test_app();
    app.harbour.shelves_loading = true;
    let (_, from, subtitle) = instant_mix_row(&app).expect("row");
    assert_eq!(from, MixFrom::Nothing);
    assert_eq!(subtitle, "Picking songs to mix from…");

    app.harbour.shelves_loading = false;
    assert_eq!(
        instant_mix_subtitle_of(&app),
        "Nothing to mix from yet — play something or Refresh"
    );
}

#[test]
fn instant_mix_subtitle_reads_building_in_both_cases() {
    let mut app = test_app();
    app.harbour.instant_mix_seeds = mix_seeds(2);
    app.harbour.instant_mix_building = true;
    assert_eq!(instant_mix_subtitle_of(&app), "Building…");
    play_queue_song(&mut app, "Night Drive", "Kavinsky");
    assert_eq!(instant_mix_subtitle_of(&app), "Building…");
}

/// The sticky toast a build shows until its answer lands.
fn building_toast(app: &crate::Nokkvi) -> Option<String> {
    app.toast
        .toasts
        .iter()
        .find(|t| t.key.as_deref() == Some(crate::update::instant_mix::BUILDING_TOAST_KEY))
        .map(|t| t.message.clone())
}

#[test]
fn enter_on_the_seeds_case_starts_a_build_and_touches_nothing_else() {
    let mut app = test_app();
    app.harbour.instant_mix_seeds = mix_seeds(3);
    seed_radio_playback(&mut app);
    app.active_playlist_info = Some(some_playlist_context());
    center_instant_mix(&mut app);

    press_enter(&mut app);

    assert!(app.harbour.instant_mix_building, "the row is busy");
    assert_eq!(
        building_toast(&app).as_deref(),
        Some("Building an Instant Mix like 3 songs…")
    );
    assert!(
        matches!(app.active_playback, crate::state::ActivePlayback::Radio(_)),
        "the station plays on until the mix is ready to replace it"
    );
    assert!(
        app.active_playlist_info.is_some(),
        "the Playing From header stays with the queue it names"
    );
}

#[test]
fn enter_on_the_playing_case_asks_for_the_playing_song() {
    let mut app = test_app();
    play_queue_song(&mut app, "Night Drive", "Kavinsky");
    app.active_playlist_info = Some(some_playlist_context());
    center_instant_mix(&mut app);

    press_enter(&mut app);

    assert!(app.harbour.instant_mix_building, "the row is busy");
    assert_eq!(
        building_toast(&app).as_deref(),
        Some("Building an Instant Mix like 'Night Drive'…")
    );
    assert!(
        app.active_playlist_info.is_some(),
        "nothing is replaced until the mix lands"
    );
}

#[test]
fn the_playing_cases_mix_keeps_the_song_playing() {
    let mut app = test_app();
    let song_id = play_queue_song(&mut app, "Night Drive", "Kavinsky");
    let request = crate::app_message::MixRequest::for_queue_song(song_id, "Night Drive");
    assert!(
        app.mix_ticket(&request).keeps_playing,
        "the landing keeps the playing row and replaces the rest"
    );
}

#[test]
fn a_lone_pick_does_not_lead_the_mix() {
    // One pick is a song the user just heard: the mix is LIKE it, and a
    // pick never plays, however many were drawn.
    let mut app = test_app();
    app.harbour.instant_mix_seeds = mix_seeds(1);
    let request = app
        .harbour_mix_request(crate::views::harbour::MixFrom::Seeds)
        .expect("one pick");
    assert!(!request.lead_with_seed);
    assert_eq!(request.like, "'Alpha'");

    // The playing song is the one the user points at: it keeps playing.
    let song_id = play_queue_song(&mut app, "Night Drive", "Kavinsky");
    let (_, from, _) = instant_mix_row(&app).expect("row");
    let request = app.harbour_mix_request(from).expect("playing");
    assert!(request.lead_with_seed);
    assert!(request.seeds.is_only_song(&song_id));
}

#[test]
fn ctrl_enter_on_instant_mix_is_the_same_press() {
    let mut app = test_app();
    app.harbour.instant_mix_seeds = mix_seeds(2);
    center_instant_mix(&mut app);
    let _ = app.handle_harbour(HarbourMessage::SlotList(
        SlotListPageMessage::ActivateCenter(true),
    ));
    assert!(app.harbour.instant_mix_building);
}

#[test]
fn shift_a_on_instant_mix_starts_an_add_in_both_cases() {
    // Seeds: an add, not a play, so radio keeps streaming.
    let mut app = test_app();
    app.harbour.instant_mix_seeds = mix_seeds(3);
    seed_radio_playback(&mut app);
    app.active_playlist_info = Some(some_playlist_context());
    center_instant_mix(&mut app);
    press_shift_a(&mut app);
    assert!(app.harbour.instant_mix_building, "the row is busy");
    assert!(
        matches!(app.active_playback, crate::state::ActivePlayback::Radio(_)),
        "an add runs no play prologue"
    );
    assert!(app.active_playlist_info.is_some(), "and keeps the header");

    // Playing song.
    let mut app = test_app();
    play_queue_song(&mut app, "Night Drive", "Kavinsky");
    center_instant_mix(&mut app);
    press_shift_a(&mut app);
    assert!(app.harbour.instant_mix_building, "the row is busy");
}

#[test]
fn a_second_press_while_building_does_nothing() {
    for playing in [false, true] {
        let mut app = test_app();
        app.harbour.instant_mix_seeds = mix_seeds(2);
        if playing {
            play_queue_song(&mut app, "Night Drive", "Kavinsky");
        } else {
            seed_radio_playback(&mut app);
        }
        app.harbour.instant_mix_building = true;
        app.active_playlist_info = Some(some_playlist_context());
        center_instant_mix(&mut app);

        press_enter(&mut app);
        press_shift_a(&mut app);

        assert!(app.harbour.instant_mix_building, "still the first build");
        assert!(
            app.active_playlist_info.is_some(),
            "playing={playing}: no second prologue"
        );
        if !playing {
            assert!(
                matches!(app.active_playback, crate::state::ActivePlayback::Radio(_)),
                "no second radio guard"
            );
        }
        assert!(
            app.toast.toasts.is_empty(),
            "playing={playing}: and no toast"
        );
        assert!(!crate::views::harbour::instant_mix_runs(
            &app.harbour,
            &instant_mix_row(&app).expect("row").1
        ));
    }
}

#[test]
fn enter_with_nothing_to_mix_from_toasts_and_plays_nothing() {
    use crate::views::harbour::instant_mix_runs;
    for loading in [true, false] {
        let mut app = test_app();
        app.harbour.shelves_loading = loading;
        seed_radio_playback(&mut app);
        center_instant_mix(&mut app);

        let (_, from, _) = instant_mix_row(&app).expect("row");
        assert!(
            !instant_mix_runs(&app.harbour, &from),
            "the activate-SFX classifier's predicate: activates nothing"
        );

        press_enter(&mut app);
        assert!(!app.harbour.instant_mix_building);
        assert!(
            matches!(app.active_playback, crate::state::ActivePlayback::Radio(_)),
            "no play prologue"
        );
        let msg = app
            .toast
            .toasts
            .front()
            .map(|t| t.message.clone())
            .expect("the user is told why");
        if loading {
            assert!(msg.contains("Still picking"), "{msg}");
        } else {
            assert!(msg.contains("Nothing to mix from"), "{msg}");
        }

        app.toast.toasts.clear();
        press_shift_a(&mut app);
        assert!(!app.harbour.instant_mix_building);
        assert!(!app.toast.toasts.is_empty(), "Shift+A explains itself too");
    }
}

#[test]
fn instant_mix_runs_with_a_source_and_no_build() {
    use crate::views::harbour::instant_mix_runs;
    let mut app = test_app();
    app.harbour.instant_mix_seeds = mix_seeds(1);
    let (_, from, _) = instant_mix_row(&app).expect("row");
    assert!(instant_mix_runs(&app.harbour, &from));
    play_queue_song(&mut app, "Night Drive", "Kavinsky");
    let (_, from, _) = instant_mix_row(&app).expect("row");
    assert!(instant_mix_runs(&app.harbour, &from));
}

#[test]
fn every_settle_clears_the_busy_flag() {
    use nokkvi_data::backend::instant_mix::NOTHING_SIMILAR_ERROR;

    use crate::app_message::{Message, NavigationMessage};

    let outcomes = [
        // The play's success.
        Message::Navigation(NavigationMessage::QueueAfterPlay),
        // The add's success.
        crate::update::harbour::instant_mix_added_message(Ok(12)),
        // A failed play, as `queue_play_task` maps it.
        crate::Nokkvi::queue_play_failure_message(
            &anyhow::anyhow!(NOTHING_SIMILAR_ERROR),
            "Failed to play Instant Mix",
            None,
        ),
        // A rejected session.
        Message::SessionExpired,
    ];
    for outcome in outcomes {
        let label = format!("{outcome:?}");
        let mut app = test_app();
        app.harbour.instant_mix_building = true;
        let _ =
            app.handle_harbour_loader(HarbourLoaderMessage::InstantMixSettled(Box::new(outcome)));
        assert!(!app.harbour.instant_mix_building, "cleared after {label}");
    }
}

#[test]
fn a_failed_mix_clears_the_flag_and_toasts_the_reason() {
    use nokkvi_data::backend::instant_mix::NOTHING_SIMILAR_ERROR;
    let mut app = test_app();
    app.harbour.instant_mix_building = true;
    let failed = crate::Nokkvi::queue_play_failure_message(
        &anyhow::anyhow!(NOTHING_SIMILAR_ERROR),
        "Failed to play Instant Mix",
        None,
    );
    let _ = app.handle_harbour_loader(HarbourLoaderMessage::InstantMixSettled(Box::new(failed)));

    assert!(!app.harbour.instant_mix_building);
    let toast = app.toast.toasts.front().expect("the reason is toasted");
    assert!(
        toast.message.contains(NOTHING_SIMILAR_ERROR),
        "{}",
        toast.message
    );
    assert_eq!(toast.level, nokkvi_data::types::toast::ToastLevel::Error);
}

#[test]
fn instant_mix_added_message_maps_each_outcome() {
    use nokkvi_data::{
        backend::instant_mix::{ALL_QUEUED_ERROR, NOTHING_SIMILAR_ERROR},
        types::{error::NokkviError, toast::ToastLevel},
    };

    use crate::{
        app_message::{Message, ToastMessage},
        update::harbour::instant_mix_added_message,
    };

    match instant_mix_added_message(Ok(3)) {
        Message::Toast(ToastMessage::PushThen(toast, then)) => {
            assert_eq!(toast.message, "Added 3 songs to queue");
            assert_eq!(toast.level, ToastLevel::Success);
            assert!(matches!(*then, Message::LoadQueue), "the queue reloads");
        }
        other => panic!("success toasts the count and reloads: {other:?}"),
    }
    match instant_mix_added_message(Err(anyhow::anyhow!(ALL_QUEUED_ERROR))) {
        Message::Toast(ToastMessage::Push(toast)) => {
            assert_eq!(toast.message, ALL_QUEUED_ERROR);
            assert_eq!(toast.level, ToastLevel::Warning, "a warn, not an error");
        }
        other => panic!("{other:?}"),
    }
    match instant_mix_added_message(Err(anyhow::anyhow!(NOTHING_SIMILAR_ERROR))) {
        Message::Toast(ToastMessage::Push(toast)) => {
            assert!(toast.message.contains(NOTHING_SIMILAR_ERROR));
            assert_eq!(toast.level, ToastLevel::Error);
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        instant_mix_added_message(Err(anyhow::Error::new(NokkviError::Unauthorized))),
        Message::SessionExpired
    ));
}

#[test]
fn shelves_load_redraws_the_seeds_from_recently_played_first() {
    use crate::state::InstantMixPool;
    let mut app = test_app();
    app.harbour.instant_mix_seeds = mix_seeds(5);
    let generation = app.harbour.shelves_generation.current();

    let _ = app.handle_harbour_loader(HarbourLoaderMessage::ShelvesLoaded {
        generation,
        result: Ok(shelves_with_albums()),
    });

    let ids: Vec<&str> = app
        .harbour
        .instant_mix_seeds
        .iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(
        ids,
        vec!["s1"],
        "the stale seeds are replaced from Recently Played"
    );
    assert_eq!(
        app.harbour.instant_mix_pool,
        Some(InstantMixPool::RecentlyPlayed)
    );
}

#[test]
fn seeds_fall_back_to_most_played_then_random_songs() {
    use crate::state::InstantMixPool;

    let load = |data: Box<HarbourShelvesData>| {
        let mut app = test_app();
        let generation = app.harbour.shelves_generation.current();
        let _ = app.handle_harbour_loader(HarbourLoaderMessage::ShelvesLoaded {
            generation,
            result: Ok(data),
        });
        let ids: Vec<String> = app
            .harbour
            .instant_mix_seeds
            .iter()
            .map(|s| s.id.clone())
            .collect();
        (ids, app.harbour.instant_mix_pool)
    };

    let mut played = make_recent_song("mp1", "Played", "Artist", "al2");
    played.play_count = Some(4);
    let mut never = make_recent_song("mp2", "Never", "Other", "al3");
    never.play_count = Some(0);

    let mut data = shelves_with_albums();
    data.recently_played.clear();
    data.most_played_songs = vec![played, never.clone()];
    assert_eq!(
        load(data),
        (vec!["mp1".to_string()], Some(InstantMixPool::MostPlayed)),
        "no recent plays: the played Most Played songs"
    );

    let mut data = shelves_with_albums();
    data.recently_played.clear();
    data.most_played_songs = vec![never];
    assert_eq!(
        load(data),
        (vec!["rs1".to_string()], Some(InstantMixPool::Random)),
        "no plays at all: the Random Songs draw"
    );

    let mut data = shelves_with_albums();
    data.recently_played.clear();
    data.random_songs.clear();
    assert_eq!(
        load(data),
        (Vec::new(), None),
        "an empty library draws none"
    );
}

#[test]
fn reset_for_session_clears_the_seeds_and_the_busy_flag() {
    let mut app = test_app();
    app.harbour.instant_mix_seeds = mix_seeds(3);
    app.harbour.instant_mix_pool = Some(crate::state::InstantMixPool::Random);
    app.harbour.instant_mix_building = true;
    app.harbour.instant_mix_cover_seen = Some("sal0".to_string());

    let _ = app.reset_session_state(crate::update::components::SessionEnd::Ended);

    assert!(app.harbour.instant_mix_seeds.is_empty());
    assert_eq!(app.harbour.instant_mix_pool, None);
    assert!(!app.harbour.instant_mix_building);
    assert_eq!(app.harbour.instant_mix_cover_seen, None);
}

#[test]
fn invalidate_shelves_drops_the_seeds_but_not_a_running_build() {
    let mut app = test_app();
    app.harbour.instant_mix_seeds = mix_seeds(3);
    app.harbour.instant_mix_pool = Some(crate::state::InstantMixPool::Random);
    app.harbour.instant_mix_building = true;

    app.harbour.invalidate_shelves();

    assert!(
        app.harbour.instant_mix_seeds.is_empty(),
        "scope-stale seeds go"
    );
    assert_eq!(app.harbour.instant_mix_pool, None);
    assert!(
        app.harbour.instant_mix_building,
        "the running build's settle still clears it"
    );
}

#[test]
fn centering_instant_mix_warms_the_cover_it_previews() {
    // Seeds: the first seed's cover.
    let mut app = test_app();
    app.harbour.instant_mix_seeds = mix_seeds(3);
    warm_center_matching(&mut app, |r| matches!(r, HarbourRow::InstantMix { .. }));
    assert_eq!(app.artwork.loading_large_artwork.as_deref(), Some("sal0"));

    // Playing: the playing song's cover.
    let mut app = test_app();
    app.harbour.instant_mix_seeds = mix_seeds(3);
    play_queue_song(&mut app, "Night Drive", "Kavinsky");
    warm_center_matching(&mut app, |r| matches!(r, HarbourRow::InstantMix { .. }));
    assert_eq!(
        app.artwork.loading_large_artwork.as_deref(),
        Some("album_q1")
    );
}

#[test]
fn the_focused_row_name_follows_what_shift_a_adds() {
    let mut app = test_app();
    app.current_view = View::Harbour;
    center_instant_mix(&mut app);
    assert!(
        app.center_item().is_none(),
        "nothing to mix from, nothing named"
    );

    app.harbour.instant_mix_seeds = mix_seeds(2);
    assert!(
        matches!(
            app.center_item(),
            Some(crate::update::hotkeys::CenterItem::Named(name)) if name == "Instant Mix"
        ),
        "the row is named once it has seeds"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// Instant Mix row: its panel cover follows the transport under a still centre
// ─────────────────────────────────────────────────────────────────────────────
//
// What the row mixes from follows the transport: the playing queue song, else
// the seeds. A pause, a resume, a song change or a station swaps the cover its
// panel previews while the centre never moves, so no navigation step warms the
// new one. The playback tick does (`Nokkvi::instant_mix_cover_tick`).

/// Harbour on screen, the Instant Mix row centred, three seeds drawn and a
/// queue song playing (`q1`, cover `album_q1`; the first seed's is `sal0`).
fn centred_mix_app() -> crate::Nokkvi {
    let mut app = test_app();
    app.current_view = View::Harbour;
    app.harbour.instant_mix_seeds = mix_seeds(3);
    play_queue_song(&mut app, "Night Drive", "Kavinsky");
    center_instant_mix(&mut app);
    app
}

/// A playback tick for the queue row under the play cursor
/// (`play_queue_song`), with the transport as given.
fn cursor_tick(app: &crate::Nokkvi, playing: bool, paused: bool) -> PlaybackStateUpdate {
    PlaybackStateUpdate {
        playing,
        paused,
        current_index: Some(0),
        current_entry_id: app.queue_current.entry_id,
        song_id: Some("q1".to_string()),
        ..make_playback_update()
    }
}

/// The full-size cover the panel last asked for.
fn large_cover_asked(app: &crate::Nokkvi) -> Option<&str> {
    app.artwork.loading_large_artwork.as_deref()
}

#[test]
fn a_pause_under_the_centred_instant_mix_row_warms_the_first_seeds_cover() {
    let mut app = centred_mix_app();
    let _ = app.handle_playback_state_updated(cursor_tick(&app, true, false));
    assert_eq!(
        large_cover_asked(&app),
        Some("album_q1"),
        "playing: the row previews the playing song"
    );

    let _ = app.handle_playback_state_updated(cursor_tick(&app, false, true));

    assert_eq!(
        large_cover_asked(&app),
        Some("sal0"),
        "paused: the row mixes from the seeds, so its panel needs the first seed's cover"
    );
}

#[test]
fn a_resume_under_the_centred_instant_mix_row_warms_the_playing_songs_cover() {
    let mut app = centred_mix_app();
    app.playback.playing = false;
    app.playback.paused = true;
    let _ = app.handle_playback_state_updated(cursor_tick(&app, false, true));
    assert_eq!(
        large_cover_asked(&app),
        Some("sal0"),
        "paused: the first seed"
    );

    let _ = app.handle_playback_state_updated(cursor_tick(&app, true, false));

    assert_eq!(
        large_cover_asked(&app),
        Some("album_q1"),
        "playing again: the row previews the playing song"
    );
}

#[test]
fn a_song_change_under_the_centred_instant_mix_row_warms_the_new_songs_cover() {
    let mut app = centred_mix_app();
    let next = make_queue_song("q2", "Roller", "Kavinsky", "Other Album");
    let next_entry = next.entry_id;
    app.library.queue_songs.push(next);
    let _ = app.handle_playback_state_updated(cursor_tick(&app, true, false));
    assert_eq!(large_cover_asked(&app), Some("album_q1"));

    let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
        current_index: Some(1),
        current_entry_id: Some(next_entry),
        song_id: Some("q2".to_string()),
        ..cursor_tick(&app, true, false)
    });

    assert_eq!(
        large_cover_asked(&app),
        Some("album_q2"),
        "the next song's cover, full size, not only its thumbnail"
    );
}

#[test]
fn a_station_under_the_centred_instant_mix_row_warms_the_first_seeds_cover() {
    let mut app = centred_mix_app();
    let _ = app.handle_playback_state_updated(cursor_tick(&app, true, false));
    assert_eq!(large_cover_asked(&app), Some("album_q1"));

    app.active_playback = radio_playing("st");
    let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
        song_id: Some("st".to_string()),
        station_id: Some("st".to_string()),
        ..cursor_tick(&app, true, false)
    });

    assert_eq!(
        large_cover_asked(&app),
        Some("sal0"),
        "a station is not a queue song: the row is back on the seeds"
    );
}

#[test]
fn an_unchanged_instant_mix_cover_is_warmed_once() {
    let mut app = centred_mix_app();
    let _ = app.handle_playback_state_updated(cursor_tick(&app, true, false));
    assert_eq!(large_cover_asked(&app), Some("album_q1"));
    app.artwork.loading_large_artwork = None;

    let _ = app.handle_playback_state_updated(cursor_tick(&app, true, false));

    assert_eq!(
        large_cover_asked(&app),
        None,
        "ten ticks a second must not ask ten times for a cover that never lands"
    );
}

#[test]
fn a_step_onto_the_instant_mix_row_leaves_the_tick_nothing_to_warm() {
    let mut app = centred_mix_app();
    warm_center_matching(&mut app, |r| matches!(r, HarbourRow::InstantMix { .. }));
    assert_eq!(large_cover_asked(&app), Some("album_q1"));
    app.artwork.loading_large_artwork = None;

    let _ = app.handle_playback_state_updated(cursor_tick(&app, true, false));

    assert_eq!(
        large_cover_asked(&app),
        None,
        "the step warmed this cover already"
    );
}

#[test]
fn a_pause_with_another_row_centred_warms_nothing() {
    let mut app = centred_mix_app();
    let total = app.harbour_rows().len();
    app.harbour_page.common.slot_list.set_selected(0, total);
    assert!(
        matches!(app.harbour_rows().first(), Some(HarbourRow::Trawl { .. })),
        "the Trawl door is centred"
    );

    let _ = app.handle_playback_state_updated(cursor_tick(&app, true, false));
    let _ = app.handle_playback_state_updated(cursor_tick(&app, false, true));

    assert_eq!(
        large_cover_asked(&app),
        None,
        "the panel shows another row; a step onto the Instant Mix row warms it"
    );
}

#[test]
fn a_pause_behind_another_view_is_warmed_by_the_return_to_harbour() {
    let mut app = centred_mix_app();
    // A view that draws no playing cover: the Queue's own panel does, and
    // the first tick's song change asks for that cover there.
    app.current_view = View::Albums;

    let _ = app.handle_playback_state_updated(cursor_tick(&app, true, false));
    let _ = app.handle_playback_state_updated(cursor_tick(&app, false, true));
    assert_eq!(
        large_cover_asked(&app),
        None,
        "Harbour is not on screen: nothing to warm"
    );

    let _ = app.handle_switch_view(View::Harbour);
    assert_eq!(
        large_cover_asked(&app),
        Some("sal0"),
        "the entry warms the centred row as it is now"
    );
    app.artwork.loading_large_artwork = None;
    let _ = app.handle_playback_state_updated(cursor_tick(&app, false, true));
    assert_eq!(
        large_cover_asked(&app),
        None,
        "and the tick has nothing to add"
    );
}

#[test]
fn the_first_instant_mix_seed_warms_its_thumbnail_with_the_shelves() {
    let mut app = test_app();
    app.harbour.instant_mix_seeds = mix_seeds(3);

    let ids = crate::update::harbour::harbour_song_mini_ids(&app.harbour, TrackArtwork::AlbumCover);

    assert_eq!(
        ids,
        vec![vec!["sal0".to_string()]],
        "the panel previews the first seed only, and needs its thumbnail until the cover lands"
    );
}

/// Each shelf is filled from the list it is named for.
#[test]
fn a_loaded_harbour_fills_each_shelf_from_its_own_list() {
    use crate::Message;

    // One row for each list, named after the order it was asked in.
    let mut session = Session::answering(|request| {
        let order = request.param("_sort")?;
        ["/api/song", "/api/album", "/api/artist"]
            .contains(&request.path.as_str())
            .then(|| {
                let row = serde_json::json!([{
                    "id": order, "name": order, "title": order,
                    "playDate": "2026-12-01T12:00:00Z",
                }]);
                row.to_string()
            })
    });

    session.follow(Message::LoadHarbour);

    let harbour = &session.app.harbour;
    assert!(!harbour.shelves_loading, "the load ended");
    let songs = |shelf: &[nokkvi_data::types::song::Song]| -> Vec<String> {
        shelf.iter().map(|song| song.id.clone()).collect()
    };
    let albums = |shelf: &[nokkvi_data::backend::albums::AlbumUIViewData]| -> Vec<String> {
        shelf.iter().map(|album| album.id.clone()).collect()
    };
    assert_eq!(songs(&harbour.recently_played), ["playDate"]);
    assert_eq!(songs(&harbour.most_played_songs), ["playCount"]);
    assert_eq!(albums(&harbour.recently_added), ["recently_added"]);
    assert_eq!(albums(&harbour.most_played_albums), ["play_count"]);
    let artists: Vec<_> = harbour.most_played_artists.iter().map(|a| &a.id).collect();
    assert_eq!(artists, ["play_count"]);
}

// ============================================================================
// What a press plays and queues (a real backend and its server)
// ============================================================================

/// [`one_press_app`]'s shelves and a drawn batch of random songs, signed in.
fn signed_in_harbour() -> Session {
    let mut session = Session::start();
    session.app.harbour = one_press_app().harbour;
    session.app.harbour.random_songs = vec![
        make_recent_song("rs1", "One", "A", "al1"),
        make_recent_song("rs2", "Two", "B", "al2"),
    ];
    session.app.current_view = View::Harbour;
    session
}

fn press(session: &mut Session, key: SlotListPageMessage) {
    session.run(|app| app.handle_harbour(HarbourMessage::SlotList(key)));
}

/// Enter on a one-press shelf, and on a pick of an opened one.
#[test]
fn enter_on_a_shelf_or_a_pick_plays_it() {
    let mut session = signed_in_harbour();
    center_shelf(&mut session.app, HarbourSectionId::RecentlyPlayed);
    press(&mut session, SlotListPageMessage::ActivateCenter(false));
    assert_eq!(session.streamed(), ["rp1"]);
    assert_eq!(session.queued(), ["rp1", "rp2"]);

    let mut session = signed_in_harbour();
    session.app.settings.harbour_expandable_shelves = true;
    let page = &mut session.app.harbour_page;
    page.collapsed.remove(&HarbourSectionId::RecentlyPlayed);
    let (header, total) = section_row_index(&session.app, HarbourSectionId::RecentlyPlayed);
    let list = &mut session.app.harbour_page.common.slot_list;
    list.set_selected(header + 2, total);
    press(&mut session, SlotListPageMessage::ActivateCenter(false));
    assert_eq!(session.streamed(), ["rp2"]);
}

/// Shift+A on a one-press shelf, and on a Random row.
#[test]
fn shift_a_on_a_shelf_or_a_random_row_queues_it() {
    let mut session = signed_in_harbour();
    center_shelf(&mut session.app, HarbourSectionId::RecentlyPlayed);
    press(&mut session, SlotListPageMessage::AddCenterToQueue);
    assert_eq!(session.queued(), ["rp1", "rp2"], "the shelf");

    center_random_play_row(&mut session.app, crate::views::harbour::RandomKind::Songs);
    press(&mut session, SlotListPageMessage::AddCenterToQueue);
    assert_eq!(session.queued(), ["rp1", "rp2", "rs1", "rs2"]);
    assert_eq!(session.streamed(), Vec::<String>::new(), "only added");
}
