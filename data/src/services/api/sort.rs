//! Per-domain sort-parameter and default-order tables for Navidrome API calls.
//!
//! Centralizes the per-entity match arms that previously lived inside each
//! `*ApiService`, so adding a new sort mode is one table edit. Drift between
//! domains (e.g. `mostPlayed` maps to `"playCount"` for Songs but `"play_count"`
//! for Albums/Artists) is documented per-arm rather than silently distributed
//! across files.
#![expect(
    clippy::match_same_arms,
    reason = "one explicit arm per sort mode per domain, so drift between domains stays visible"
)]

use rand::seq::SliceRandom;

/// Identifies which per-entity sort table to consult.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum SortDomain {
    Albums,
    Artists,
    Songs,
    Genres,
    Playlists,
}

/// Map a UI-facing sort mode to the `_sort` query parameter for the given domain.
///
/// Returns `&'static str` — every per-arm value is a static literal, so no
/// allocation is needed at the call site.
pub(crate) fn map_sort_mode(domain: SortDomain, sort_mode: &str) -> &'static str {
    match domain {
        SortDomain::Albums => map_albums(sort_mode),
        SortDomain::Artists => map_artists(sort_mode),
        SortDomain::Songs => map_songs(sort_mode),
        SortDomain::Genres => map_genres(sort_mode),
        SortDomain::Playlists => map_playlists(sort_mode),
    }
}

/// Get the default `_order` (ASC / DESC) for a given sort mode in the given
/// domain. Used when the caller did not provide an explicit order.
pub(crate) fn default_order(domain: SortDomain, sort_mode: &str) -> &'static str {
    match domain {
        SortDomain::Albums => default_order_albums(sort_mode),
        SortDomain::Artists => default_order_artists(sort_mode),
        SortDomain::Songs => default_order_songs(sort_mode),
        SortDomain::Genres => default_order_genres(sort_mode),
        SortDomain::Playlists => default_order_playlists(sort_mode),
    }
}

/// Resolve the effective `_order` param: an explicit caller-provided order
/// wins; an empty string falls back to the per-mode [`default_order`] for
/// the domain. Folds the `if sort_order.is_empty() { default } else { .. }`
/// idiom previously transcribed into every browse loader.
pub(crate) fn resolve_order<'a>(
    domain: SortDomain,
    sort_mode: &str,
    sort_order: &'a str,
) -> &'a str {
    if sort_order.is_empty() {
        default_order(domain, sort_mode)
    } else {
        sort_order
    }
}

/// Resolve the client-side-random sort convention shared by the artists,
/// genres, and playlists loaders.
///
/// Navidrome does not support `_sort=random` for those domains, so they request
/// `name` from the server and shuffle the result client-side (see
/// [`apply_random_shuffle`]). Returns `(is_random, actual_sort_mode)`: when
/// `sort_mode` is `"random"` the loader loads by `"name"` and shuffles;
/// otherwise `sort_mode` passes through unchanged. Albums and songs deliberately
/// do NOT use this — their `random` is server-supported via `_sort=random`.
pub(crate) fn resolve_random_sort_mode(sort_mode: &str) -> (bool, &str) {
    if sort_mode == "random" {
        (true, "name")
    } else {
        (false, sort_mode)
    }
}

/// Shuffle a vector of entities in-place (client-side random sort).
///
/// Navidrome does not support `_sort=random` for artists, genres, or playlists,
/// so those domains load by name and shuffle here.
pub(crate) fn apply_random_shuffle<T>(items: &mut [T]) {
    let mut rng = rand::rng();
    items.shuffle(&mut rng);
}

// =============================================================================
// Albums
// =============================================================================

fn map_albums(sort_mode: &str) -> &'static str {
    match sort_mode {
        "recentlyAdded" => "recently_added",
        "recentlyPlayed" => "play_date",
        "mostPlayed" => "play_count",
        "favorited" => "starred_at",
        "random" => "random",
        "name" => "name",
        "albumArtist" => "album_artist",
        "artist" => "artist",
        "year" => "max_year",
        "songCount" => "songCount",
        "duration" => "duration",
        "rating" => "rating",
        "genre" => "genre",
        "all" => "name",
        _ => "recently_added",
    }
}

fn default_order_albums(sort_mode: &str) -> &'static str {
    match sort_mode {
        "recentlyAdded" | "recentlyPlayed" | "mostPlayed" | "favorited" | "year" | "songCount"
        | "duration" | "rating" => "DESC",
        _ => "ASC",
    }
}

// =============================================================================
// Artists
// =============================================================================

fn map_artists(sort_mode: &str) -> &'static str {
    match sort_mode {
        "name" => "name",
        "favorited" => "starred_at",
        "mostPlayed" => "play_count",
        "albumCount" => "album_count",
        "songCount" => "song_count",
        "random" => "name", // Random is handled client-side
        _ => "name",
    }
}

fn default_order_artists(sort_mode: &str) -> &'static str {
    match sort_mode {
        "favorited" | "mostPlayed" | "albumCount" | "songCount" => "DESC",
        _ => "ASC",
    }
}

// =============================================================================
// Songs
// =============================================================================
//
// Note: Songs maps `mostPlayed` to `"playCount"` (camelCase) where Albums/Artists
// use `"play_count"` (snake_case). This drift is preserved as current Navidrome
// server behavior; harmonizing it is out of scope.

fn map_songs(sort_mode: &str) -> &'static str {
    match sort_mode {
        "recentlyAdded" => "createdAt",
        "recentlyPlayed" => "playDate",
        "mostPlayed" => "playCount", // camelCase quirk — see module note
        "favorited" => "starred_at",
        "random" => "random",
        "title" => "title",
        "album" => "album",
        "artist" => "artist",
        "albumArtist" => "order_album_artist_name",
        "year" => "year",
        "duration" => "duration",
        "bpm" => "bpm",
        "channels" => "channels",
        "genre" => "genre",
        "rating" => "rating",
        "comment" => "comment",
        _ => "createdAt",
    }
}

fn default_order_songs(sort_mode: &str) -> &'static str {
    match sort_mode {
        "recentlyAdded" | "recentlyPlayed" | "mostPlayed" | "favorited" | "year" | "duration"
        | "bpm" | "channels" | "rating" => "DESC",
        _ => "ASC",
    }
}

// =============================================================================
// Genres
// =============================================================================
//
// Note: `mostPlayed` is intentionally absent — falls through to the wildcard
// arm and maps to `"name"`. Preserved as current behavior.

fn map_genres(sort_mode: &str) -> &'static str {
    match sort_mode {
        "name" => "name",
        "albumCount" => "album_count",
        "songCount" => "song_count",
        "random" => "name", // Random is handled client-side
        _ => "name",
    }
}

fn default_order_genres(sort_mode: &str) -> &'static str {
    match sort_mode {
        "albumCount" | "songCount" => "DESC",
        _ => "ASC",
    }
}

// =============================================================================
// Playlists
// =============================================================================
//
// Note: `mostPlayed` is intentionally absent — falls through to the wildcard
// arm and maps to `"name"`. Preserved as current behavior.

fn map_playlists(sort_mode: &str) -> &'static str {
    match sort_mode {
        "name" => "name",
        "songCount" => "song_count",
        "duration" => "duration",
        "updatedAt" => "updated_at",
        // Navidrome 0.64+: the playlist query joins the user's annotations,
        // so their columns sort like an album's. An older server has no
        // such columns; the UI offers neither mode there
        // (`ServerCaps::playlist_annotations`).
        "favorited" => "starred_at",
        "rating" => "rating",
        "random" => "name", // Random is handled client-side
        _ => "name",
    }
}

fn default_order_playlists(sort_mode: &str) -> &'static str {
    match sort_mode {
        "songCount" | "duration" | "updatedAt" | "favorited" | "rating" => "DESC",
        _ => "ASC",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // =========================================================================
    // `resolve_order` — explicit order wins; empty falls back per-mode.
    // =========================================================================

    #[test]
    fn resolve_order_prefers_explicit_caller_order() {
        // recentlyAdded defaults DESC, but an explicit ASC wins.
        assert_eq!(
            resolve_order(SortDomain::Albums, "recentlyAdded", "ASC"),
            "ASC"
        );
    }

    #[test]
    fn resolve_order_falls_back_to_per_mode_default_when_empty() {
        assert_eq!(
            resolve_order(SortDomain::Albums, "recentlyAdded", ""),
            "DESC"
        );
        assert_eq!(resolve_order(SortDomain::Albums, "name", ""), "ASC");
        assert_eq!(resolve_order(SortDomain::Artists, "mostPlayed", ""), "DESC");
    }

    /// Every sort a view offers, with the name Navidrome sorts by. An
    /// unknown name is no error there: the rows arrive in another order.
    #[test]
    fn every_sort_is_sent_under_the_servers_name() {
        use SortDomain::{Albums, Artists, Genres, Playlists, Songs};
        let table = [
            (Albums, "recentlyAdded", "recently_added"),
            (Albums, "recentlyPlayed", "play_date"),
            (Albums, "mostPlayed", "play_count"),
            (Albums, "favorited", "starred_at"),
            (Albums, "random", "random"),
            (Albums, "name", "name"),
            (Albums, "albumArtist", "album_artist"),
            (Albums, "artist", "artist"),
            (Albums, "year", "max_year"),
            (Albums, "songCount", "songCount"),
            (Albums, "duration", "duration"),
            (Albums, "rating", "rating"),
            (Albums, "genre", "genre"),
            (Artists, "name", "name"),
            (Artists, "favorited", "starred_at"),
            (Artists, "mostPlayed", "play_count"),
            (Artists, "albumCount", "album_count"),
            (Artists, "songCount", "song_count"),
            (Songs, "recentlyAdded", "createdAt"),
            (Songs, "recentlyPlayed", "playDate"),
            (Songs, "mostPlayed", "playCount"),
            (Songs, "favorited", "starred_at"),
            (Songs, "random", "random"),
            (Songs, "title", "title"),
            (Songs, "album", "album"),
            (Songs, "artist", "artist"),
            (Songs, "albumArtist", "order_album_artist_name"),
            (Songs, "year", "year"),
            (Songs, "duration", "duration"),
            (Songs, "bpm", "bpm"),
            (Songs, "channels", "channels"),
            (Songs, "genre", "genre"),
            (Songs, "rating", "rating"),
            (Songs, "comment", "comment"),
            (Genres, "name", "name"),
            (Genres, "albumCount", "album_count"),
            (Genres, "songCount", "song_count"),
            (Playlists, "name", "name"),
            (Playlists, "songCount", "song_count"),
            (Playlists, "duration", "duration"),
            (Playlists, "updatedAt", "updated_at"),
            (Playlists, "favorited", "starred_at"),
            (Playlists, "rating", "rating"),
        ];
        for (domain, mode, server_name) in table {
            assert_eq!(
                map_sort_mode(domain, mode),
                server_name,
                "{domain:?} by {mode}"
            );
        }
    }

    // =========================================================================
    // `mostPlayed` mapping — pins per-domain behavior including preserved drift.
    // =========================================================================

    #[test]
    fn albums_most_played_maps_to_play_count_snake_case() {
        assert_eq!(
            map_sort_mode(SortDomain::Albums, "mostPlayed"),
            "play_count"
        );
    }

    #[test]
    fn artists_most_played_maps_to_play_count_snake_case() {
        assert_eq!(
            map_sort_mode(SortDomain::Artists, "mostPlayed"),
            "play_count"
        );
    }

    /// Songs uses `"playCount"` (camelCase) where Albums/Artists use snake_case.
    /// This is current Navidrome server behavior — DO NOT "fix" without
    /// coordinating a server-API behavior change across the codebase.
    #[test]
    fn songs_most_played_maps_to_play_count_camel_case() {
        assert_eq!(map_sort_mode(SortDomain::Songs, "mostPlayed"), "playCount");
    }

    /// Playlists sort by the user's star date and rating (Navidrome 0.64+),
    /// newest / highest first by default, like albums.
    #[test]
    fn playlists_sort_by_star_date_and_rating() {
        assert_eq!(
            map_sort_mode(SortDomain::Playlists, "favorited"),
            "starred_at"
        );
        assert_eq!(map_sort_mode(SortDomain::Playlists, "rating"), "rating");
        assert_eq!(default_order(SortDomain::Playlists, "favorited"), "DESC");
        assert_eq!(default_order(SortDomain::Playlists, "rating"), "DESC");
    }

    // =========================================================================
    // `mostPlayed` default order — explicit DESC for the three domains that
    // have an arm (genres and playlists have none, so theirs is the unknown
    // sort's, below).
    // =========================================================================

    #[test]
    fn albums_most_played_default_order_is_desc() {
        assert_eq!(default_order(SortDomain::Albums, "mostPlayed"), "DESC");
    }

    #[test]
    fn artists_most_played_default_order_is_desc() {
        assert_eq!(default_order(SortDomain::Artists, "mostPlayed"), "DESC");
    }

    #[test]
    fn songs_most_played_default_order_is_desc() {
        assert_eq!(default_order(SortDomain::Songs, "mostPlayed"), "DESC");
    }

    // =========================================================================
    // Wildcard fallbacks — pin per-domain behavior so future drift breaks a test.
    // =========================================================================

    /// Albums wildcard fallback is `"recently_added"` (NOT `"name"`).
    #[test]
    fn albums_unknown_sort_falls_back_to_recently_added() {
        assert_eq!(
            map_sort_mode(SortDomain::Albums, "definitely-not-a-sort"),
            "recently_added"
        );
    }

    #[test]
    fn artists_unknown_sort_falls_back_to_name() {
        assert_eq!(
            map_sort_mode(SortDomain::Artists, "definitely-not-a-sort"),
            "name"
        );
    }

    /// Songs wildcard fallback is `"createdAt"` (camelCase), NOT `"recently_added"`.
    /// Distinct from Albums by design.
    #[test]
    fn songs_unknown_sort_falls_back_to_created_at_camel_case() {
        assert_eq!(
            map_sort_mode(SortDomain::Songs, "definitely-not-a-sort"),
            "createdAt"
        );
    }

    #[test]
    fn genres_unknown_sort_falls_back_to_name() {
        assert_eq!(
            map_sort_mode(SortDomain::Genres, "definitely-not-a-sort"),
            "name"
        );
    }

    #[test]
    fn playlists_unknown_sort_falls_back_to_name() {
        assert_eq!(
            map_sort_mode(SortDomain::Playlists, "definitely-not-a-sort"),
            "name"
        );
    }

    /// All wildcard default-order paths converge on ASC.
    #[test]
    fn unknown_sort_default_order_is_asc_in_every_domain() {
        for domain in [
            SortDomain::Albums,
            SortDomain::Artists,
            SortDomain::Songs,
            SortDomain::Genres,
            SortDomain::Playlists,
        ] {
            assert_eq!(
                default_order(domain, "definitely-not-a-sort"),
                "ASC",
                "{domain:?} unknown-sort default order must be ASC"
            );
        }
    }

    // =========================================================================
    // `resolve_random_sort_mode` — the shared client-side-random preamble used
    // by the artists/genres/playlists loaders.
    // =========================================================================

    #[test]
    fn resolve_random_maps_random_to_name_and_flags_it() {
        assert_eq!(resolve_random_sort_mode("random"), (true, "name"));
    }

    #[test]
    fn resolve_random_passes_non_random_modes_through_unchanged() {
        assert_eq!(resolve_random_sort_mode("favorited"), (false, "favorited"));
        assert_eq!(resolve_random_sort_mode("name"), (false, "name"));
        // The empty string is not "random", so it passes through (the loader's
        // own empty-order fallback handles ordering downstream).
        assert_eq!(resolve_random_sort_mode(""), (false, ""));
    }

    // =========================================================================
    // Random shuffle — the helper permutes: another order, the same items.
    // =========================================================================

    #[test]
    fn apply_random_shuffle_reorders_and_keeps_every_element() {
        // 200 items: the odds of drawing the order they came in are 1 in 200!.
        let mut items: Vec<u32> = (0..200).collect();
        let original: Vec<u32> = items.clone();
        apply_random_shuffle(&mut items);

        assert_ne!(items, original, "the order must change");

        let mut sorted_items = items.clone();
        sorted_items.sort_unstable();
        let mut sorted_original = original;
        sorted_original.sort_unstable();
        assert_eq!(
            sorted_items, sorted_original,
            "shuffle must be a permutation"
        );
    }

    #[test]
    fn apply_random_shuffle_on_empty_is_noop() {
        let mut items: Vec<u32> = Vec::new();
        apply_random_shuffle(&mut items);
        assert!(items.is_empty());
    }
}
