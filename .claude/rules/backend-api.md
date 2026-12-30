---
paths:
  - "data/src/services/api/**"
  - "data/src/services/{listenbrainz_similar,deezer_similar,autoeq}.rs"
  - "data/src/backend/{albums,artists,genres,songs,playlists,library_orchestrator}.rs"
  - "data/src/types/{album,artist,artist_recs}.rs"
  - "data/src/utils/html.rs"
---

# Backend: Navidrome API and Outside Services

The credential, the session check and redirect policy: gotchas/credentials.md. Random draws, genre identity and `getSimilarSongs`: gotchas/server-api.md. Event-causing writes and the SSE echo: server-events.md.

## Reads

- **Wire structs keep default serde** (no `deny_unknown_fields`), so an additive Navidrome field stays a no-op. `services/api/subsonic.rs` owns the shared Subsonic plumbing, `deserialize_one_or_many` (the single-object-vs-array quirk) included.
- **A Subsonic read uses `subsonic_get_envelope_checked`**, which runs `check_subsonic_response_status` first, because an empty answer gets acted on as fact (a playlist played or edited as empty, a library selection pruned to nothing). The lenient `subsonic_get_envelope` ignores the HTTP status and a `status: "failed"` envelope, so a failure reads as an empty list; it stays only for the public `getOpenSubsonicExtensions` probe, where empty is fail-safe.
- The check also guards the Subsonic writes (`subsonic_post_ok`) and the scrobble GETs (`send_scrobble`, typed `ScrobbleError`: `SessionRejected` drops to login, `Refused` is not sent again for that play, `Failed` retries). It maps HTTP 401 and a failed envelope with code 40 (a rejected token arrives as HTTP 200 + 40), 41 (token auth off), 42 (the mechanism off) or 44 (an invalid or revoked API key) to `NokkviError::Unauthorized`, so the UI drops to login, where a fresh login sets up a working credential; every other failed envelope (43 included) is a plain error. Code 40 means a dead session only when the credential is well-formed: `subsonic_token_credential` (`services/auth.rs`) form-encodes the username, and `resume_session` re-encodes a credential stored raw before that fix.
- **Native list reads fail loudly**: `load_genres_with_libraries` / `load_playlists_with_libraries` error like the paged album / artist / song loaders (a failed request, a 401 as `NokkviError::Unauthorized`, an unparseable body). The views' `handle_loaded_with` drops a 401 to login and toasts anything else with the rows kept; the Save Queue and Add to Playlist pickers map a failure through `playlists_fetch_failed_message`. Only the Subsonic genre-count enrichment stays lenient (blank counts). `parse_json_or_default` is for reads where empty is fail-safe (collage lists, the orphan sweep's raw playlist list), never for a list a view shows.
- **A song's place in a playlist on show is not the position the server removes by**: `getPlaylist` leaves out songs whose file is missing, the stored positions count them. Remove through `remove_shown_playlist_song`, which reads the row natively first (`missing=false`).
- **An artist's songs** (`ArtistsService::load_artist_songs`) are the album list, then the albums' songs `ALBUMS_PER_REQUEST` to a request with `album_id` repeated (`SongsApiService::load_songs_of_albums`); a failed request fails the load. It keeps guest appearances: Navidrome merges every track's artists into the album's, so `/api/album?artist_id=` lists the albums the artist only guests on, where `/api/song?artists_id=` would keep only the artist's own tracks.
- Playlist writes go through Navidrome's native REST, not Subsonic.

## Covers

Server-only, no persistent client cache. `AlbumsService::artwork_client` is a bare reqwest client, with in-flight fetches capped at 16 by a `Semaphore`. `fetch_artwork_by_url_with_retry` is the one retry (3 attempts, 100 / 200 ms backoff) in front of Navidrome's `getCoverArt` throttle. An empty body is an error, so a retry can recover instead of caching a blank handle.

## Info calls

- **Artist info**: `artist_info_api()` → `getArtistInfo2` (checked reader, `count=0`) → `ArtistInfo` (`types/artist.rs`; empty strings read as `None`). The call is what makes Navidrome run its agents for an artist, and it refreshes info past its 24 h time-to-live in the background.
- **Album info**: `album_info_api()` → `getAlbumInfo2` (checked reader) → `AlbumInfo` (`types/album.rs`; empty strings read as `None`); most albums come back with a page and no notes. The call makes Navidrome run its agents for the album and fill the native row's `description` / `externalUrl`; info past its 7-day time-to-live refreshes in the background. Notes are plain text on both wires through `types::album::plain_notes` (`utils::html::strip_html_tags`, shared with Get Info's biography). It runs on every album row a list loads, so it must never panic: offsets come from the string they index or an ASCII-lowercased copy, never from `to_lowercase`, which changes byte lengths.

## Services outside Navidrome

- **Similar artists** (`services/listenbrainz_similar.rs`, `services/deezer_similar.rs`, `types/artist_recs.rs`; module docs give each source's contract): `AppService::similar_artists` asks the sources `RecSources` turns on concurrently and keeps the other's list when one fails (it fails only when every source asked failed). Deezer goes by the caller's library-row name, else the name read by id (`own_artist_name`: a 404 leaves Deezer out, any other failure fails Deezer's half). The blend is then looked up on the server, a few names at a time, matching on the MusicBrainz id first and the exact name second (`match_library`): a candidate whose id differs from the row's is another artist, so a stale or merged id reads as lacking rather than linking the wrong band; a Deezer row matches on the name alone. A failed lookup leaves that row `LibraryMatch::Unknown`; a rejected session fails the call.
- **ListenBrainz history** (`services/listenbrainz_history.rs`; module docs give the API's paging facts): read-only, loaded for what is on show, one request a second through the shared `Pace`, never a walk through the whole history (their docs ask for both). Page on with the time of the last play got: a full page leaves out the second it was cut in, so shared seconds neither skip nor repeat. `ListensError` stays apart from `NokkviError`: its texts must never read as an ended Navidrome session. `ListenMatcher` (one per session) finds the library songs by recording id, then by folded name (`types/history_match.rs`), asking `/api/song` only for what it doesn't hold: `mbz_recording_id` takes a list on every version, `title` only since Navidrome 0.66 (older ones answer 500, so `search_songs_by_texts` falls back to one at a time).
- **AutoEq** (`services/autoeq.rs`, ported from Pawse, MIT; module docs give the request contract): nokkvi's only contact with GitHub, and only on the user's ask in the EQ modal's AutoEq panel (ui-eq-modal.md): plain GETs with `User-Agent: nokkvi/<version>`, no cookies or query, a redirect off the host refused, bodies capped while streaming, a URL outside the results base refused before sending. The cache lives under `paths::get_autoeq_dir`: the index is reused for 7 days (an older one still serves when the refresh fails); a profile is kept only when it parsed and its name passes the character allow-list + 200-byte cap, because the index is network input: never build a path from it unchecked. `search` is pure.
