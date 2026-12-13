---
paths:
  - "data/src/services/api/**"
  - "data/src/backend/{albums,artists,genres,songs,library_orchestrator,instant_mix,app_service}.rs"
  - "data/src/types/{genre,filter,batch,song_source,song,library_query,trawl,instant_mix}.rs"
  - "data/src/audio/crossfade_policy.rs"
  - "src/services/collage_artwork.rs"
  - "src/update/{genres,harbour,trawl_modal,pending_expand_resolve,artwork,roulette,library_refresh}.rs"
  - "src/widgets/trawl_modal.rs"
  - "src/views/genres/**"
  - "src/views/harbour.rs"
  - "src/state/{pending,harbour,trawl}.rs"
---

# Gotchas: Navidrome Library Semantics

The credential, the session check and redirects: gotchas/credentials.md.

- **A one-off random draw must never use `_sort=random`**: Navidrome re-seeds its per-`(table, user)` seeded-random ordering for every query it maps to `Sort: "random"` arriving at `Offset == 0` (`resetSeededRandom`, `persistence/sql_base_repository.go`), so a background draw silently re-permutes an in-progress Albums/Songs **Random**-sort pagination in the browse views (rows already scrolled past reappear, others are skipped). An explicit `seed` does not help (that branch calls `SetSeed` on the same shared key), and Subsonic `getAlbumList{,2}&type=random` takes the same path. The two safe draws: **songs** → Subsonic `getRandomSongs` (`services/api/random.rs`; `ORDER BY random()` over rowids, no shared seed), **albums / artists** → `pagination::draw_random_row` (a count probe + a random offset over the stable `RANDOM_DRAW_SORT`). Genres and playlists shuffle client-side, so their `"random"` is a no-op on the wire. Invisible to CI and to a single-view smoke test: it shows only when one view paginates Random while another draws.
- **Genre identity — name vs tag id**: a server genre's `Genre::id` (from `/api/genre`) is a **tag id** (a hash of the lowercased value), NOT the name, and each wire key takes exactly one of the two.
  - **`genre_id` carries the tag id**: on `/api/album` and `/api/song` it is an indexed `tag_id = ?` join since Navidrome 0.64 (`genreFilter`, `persistence/sql_tags.go`), so a name there returns HTTP 200 with zero rows and no error. `LibraryFilter::GenreId`, `GenreUIViewData::songs_filter()`, `load_genre_albums{,_full}` and `load_songs_by_genre` take the id. Avoid the bare `genre=<name>` key on `/api/song`: an unindexed, exact-case `json_tree` match that misses the other casings a Genres row counts.
  - Plays, queue adds and Trawl seeds carry a `GenreRef { id, name }` (`BatchItem::Genre` / `SongSource::Genre`), built only from an `/api/genre` row (`GenreUIViewData::genre_ref()`, `GenreRef::from(&Genre)`): they fetch by the id and label with the name; the Trawl crate keys a genre seed on the id.
  - **Subsonic `getRandomSongs?genre=` carries the name**, matched with SQL `LIKE`: a name containing `%` / `_` over-matches, and only ASCII letters fold case (SQLite's default `LIKE`; Navidrome registers no ICU or custom LIKE). Never case-normalize a genre name client-side; send the server's name verbatim.
  - Everywhere else the client identity is the NAME: `PlayTarget::GenreRandom`, `PendingExpand::Genre { genre_name }` (the click sites hold only the row's genre text), Harbour's fan-out results and collage / side-map keys. Harbour's quad fan-out takes `(name, tag id)` pairs, requests by id and keys the reply by name. Its Most Played genres are tallied from song `genre` strings, so `stamp_tally_genre_ids` stamps their tag id from the `/api/genre` list (exact name, then a lowercased match); a miss keeps `id == name` and that quad stays blank on 0.64+.
  - The one id-keyed cache is the Genres view's collage pipeline (`handle_load_genre_collage` → `LoadCollage` → cache + `library.genres` row match), self-consistent end to end: keep it whole or convert it whole, never mix keys within a surface.
- **A Subsonic `Child` has no `compilation` field**: `getRandomSongs` / `getSimilarSongs2` / `getTopSongs` return `Child` objects (only albums expose `isCompilation`), which spell the album artist `displayAlbumArtist` (aliased onto `Song::album_artist`, which keeps the crossfade album-continuity policy's Various-Artists escape alive). A policy reading `Song.compilation` degrades silently on those paths: check `crossfade_policy.rs` before adding one.
- **`getSimilarSongs{,2}` takes any entity id since Navidrome 0.64.0** (a song, album, artist, playlist or genre tag id; `core/external/provider_similarsongs.go`): a playlist or genre mixes from up to 5 sampled seed tracks and falls back to them, so its answer is never empty, and a short answer is topped up instead of coming back short. Before 0.64 a playlist or genre id answers an error, so the instant mix ladder samples a non-song seed's own tracks itself when the server's mix answers nothing (`backend/instant_mix.rs` module docs).
