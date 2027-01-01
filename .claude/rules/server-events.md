---
paths:
  - "data/src/services/navidrome_events.rs"
  - "data/src/services/api/{client,star,rating,scrobble}.rs"
  - "src/services/navidrome_sse.rs"
  - "src/update/library_refresh.rs"
  - "src/update/hotkeys/star_rating.rs"
  - "src/update/components/mod.rs"
---

# Server Events and Annotation Writes

## Server events (SSE)

- `navidrome_events::parse_sse_event` (data crate) parses; the subscription runs in the UI crate (`src/services/navidrome_sse.rs`): one long-lived loop reads the session from a slot that `register` / `clear` set, and gives an open stream up within a second of the slot changing (`SSE_SLOT_GENERATION`), so after an account switch the old account's stream never feeds its events to the new session. It dispatches `Message::LibraryChanged(LibraryChange)` → the ID-anchored reload in `update/library_refresh.rs`.
- `handle_library_changed` returns early off the Home screen: a star, rating or scrobble confirmed after logout replays its refresh (below) with nothing to reload or announce. Each entity branch reloads only when its id list is non-empty or the event is a wildcard; wildcard and `library` events (a library created, updated, deleted or newly granted) also re-fetch the library list (`refreshes_libraries`), mid-gesture too, since an open rules editor checks its library rules against it. The event refreshes no artwork (gotchas/artwork.md "SSE refreshes covers only through the reload"); right-click Refresh Artwork forces a refetch.
- **Own writes don't echo**: every native request, every event-causing `/rest` request (`subsonic_post`, the scrobble GETs in `services/api/scrobble.rs`) and the SSE connection carry `X-ND-Client-Unique-Id` through `client::with_client_unique_id`, so the `refreshResource` nokkvi's own star / setRating / scrobble causes skips nokkvi's stream and reaches only the same user's other sessions (untagged, it went to every user on the server). The UI replays it once the write is confirmed: `star_result_message` / `rating_result_message` (and love's 5-star write) send `LibraryChange::for_annotation`; `handle_scrobble_submission_result` runs `ScrobbledSong::library_change()` (song + album + artist). A new event-causing write follows the same pattern.

## Star, rating, love

- Optimistic UI + revert on failure, both through `starred_flag_message`, which only sets the flag. A refused star or rating also toasts the error, chained behind the optimistic toast (`ToastMessage::PushThen`) by `star_result_message` / `rating_result_message`.
- A song's love rates five stars only once the server has taken the star: the Ok arm sends `SongLoved`, whose handler rates locally (`handle_song_rating_updated`) and on the server, so a refused love or unstar never rates. Albums, artists and playlists have no love path.
- Each of these writes is counted while it is on its way (`counting_change`), so the keys that ask the server first wait for it (ui-stats.md).
- **Playlists are starred and rated only where the server does that** (`ServerCaps::playlist_annotations`, Navidrome 0.64+: the native `/api/playlist` row carries `starred` / `rating` and sorts by `starred_at` / `rating`). `PlaylistsPage::annotations` (set on `ServerVersionFetched`, cleared at logout) gates the heart, the stars, the Stars / Love column toggles, the star and rating keys and the Favorited / Rating sorts (`sort_api::playlist_sort_modes`); a Favorited or Rating sort kept from a newer server goes back to Name. A confirmed playlist star or rating sends `PlaylistAnnotated` instead of the replayed event, and `handle_playlist_annotated` reloads the list only under Favorited or Rating: reading `/api/playlist` re-evaluates smart playlists and stamps them updated, so a reload under Updated At reshuffled the rows under the one just rated.
