---
paths:
  - "src/views/albums/**"
  - "src/update/albums.rs"
  - "src/state/album_info.rs"
  - "src/update/tests/album_info.rs"
---

# Albums View

## Album Notes (Albums)

Navidrome fetches an album's notes and page from its agents only when a client calls `getAlbumInfo2` (backend-api.md "Album info"), so the Albums view asks about the centred album as Artists asks about the centred artist (ui-artists.md "Artist Biography (Artists)"). The centred album is `Nokkvi::centred_album_id()`, the pill's row: a track row of an expanded album resolves to that album. Every centring path (the `LoadLargeArtwork` arm, `ExpandAlbum`, the post-load centre in `AlbumsTarget`, `center_large_artwork_load_task`) calls `Nokkvi::album_info_settle_task` beside its large-art load, and the timer's `InfoSettled` asks only if no other album was centred since. Answers live on `Nokkvi.album_info` (`CentredFetch<AlbumInfo>`): one ask per id while cached, an empty answer cached too (most albums have a page and no notes), a failure logged, never toasted, and asked again at the next centring.

- **One gate, `Nokkvi::album_notes_wanted()`**, read by the settle task and the settle handler: the Albums panel shows text (Text Overlay On Artwork) and `centred_ask_allowed(View::Albums)` holds, the half shared with Artists' `artist_info_wanted()`: the list is on screen (not behind Theater Mode), its artwork panel has a place to draw (`view_artwork_shown`, ui-layout-panels-covers.md), no roulette spin is sweeping it and no find-and-expand chain is paging through it. Both centre rows in passing, and the reload an answer's broadcast triggers would feed a spin its next row or throw away the pages a chain has loaded. A new reason to hold these asks back goes into `centred_ask_allowed`.
- **The root `update` watches both gates turn true** (`centred_asks_wanted` before the message, `newly_wanted_asks_task` after) and centres the album or artist then, so a view or tab switch, Theater Mode ending, a spin or chain finishing and the overlay switched on all ask without a hook of their own.
- **The pill** takes the native row's `notes` / `external_url` field by field and falls back to the fetched answer (`AlbumUIViewData::notes_and_link`; http(s) links only, since the link goes to `xdg-open`), drawn by `metadata_pill::agent_text_block`. A page without notes draws nothing.
- **Get Info** fills an album's `External URL` and `Notes` from the session's answer at `Open` (`with_fetched_album_info`), and through `refresh_open_album_info` when the answer lands under an open modal; it reopens the modal only when `InfoModalItem::fill_album_info` filled a field, since the rows' relative dates change with the clock.
- **The cost of a first ask**: Navidrome broadcasts an album `refreshResource` for the fill, again for the refresh it queues behind it (about 5 s later), and once more for an ask past the 7-day time-to-live. Each reaches every client and reloads the Albums list in the background like any album event; an album asked about inside its time-to-live broadcasts nothing.
