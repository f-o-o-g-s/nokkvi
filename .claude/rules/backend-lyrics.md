---
paths:
  - "data/src/services/lyrics_source.rs"
  - "data/src/services/api/lyrics.rs"
  - "data/src/types/lyrics.rs"
---

# Backend: Lyrics Store and Lookup

The lyrics store (`~/.local/share/nokkvi/lyrics/`, `utils/paths.rs::get_lyrics_dir`) is its own XDG root (the data dir, apart from config, state and cache): a `.lrc` corpus matched to tracks by internal tags (`types/lyrics.rs`: the index and the Tier-1/2 matcher).

- `build_index` tags each entry with a `LyricsOrigin`: `Cache` for the store root's own `.cache/` child (where `cache_to_store()` writes LRCLIB downloads) and everything under it, `User` for the rest, kept in separate tier maps (`find_user` / `find_cached`). **Tier-1 supremacy stays corpus-wide**: a strict key the OTHER origin holds ends a lookup at `None`, rather than letting this origin's Tier-2 (which strips `(Live)`-style qualifiers) outrank an exact sheet the other origin owns.
- `resolve_from` asks four lazy channels in order, the winner reported as a `LyricsChannel`: the user's own files, the server's `getLyricsBySongId`, cached LRCLIB downloads, the LRCLIB network fetch. Only the last is gated on Online Fetch. `fetch_lrclib` asks `/api/get` under the song's album, then once without it when nothing synced is filed there (its tests pin which answer wins). Only a synced hit carries raw text for `cache_to_store` (`LrclibHit`), so a plain sheet lives in the session cache alone and both disk channels stay synced-only.
- Each channel returns a `LyricsLookup`: `Hit`, `Miss` (an indexed file deleted since boot included), or `Failed` (a timeout, a transport or server error, an LRCLIB status other than 404, a failed Subsonic envelope, an unreadable file; a busy 503 / 429 is first asked again after its `Retry-After`, at least 1 s, unless that ends past `LRCLIB_BUDGET`). With no hit, the chain is `Failed` if any channel it asked failed. `session_verdict` remembers a hit, a miss only when the chain was complete, and a failure never (the next play retries).
- The session verdicts (`LyricsSessionCache`, `AppService::lyrics_cache()`) are dropped **only** on a wildcard `LibraryChanged`: every song-scoped `refreshResource` is an annotation write (scrobble / star / rating) that can't change lyrics, and dropping those ids would re-run the whole chain, LRCLIB request included, per keypress. Each drop bumps a generation that `put_if_current` checks, so a resolve in flight can't write its stale verdict back.
