---
paths:
  - "data/src/services/radio_scrobble/**"
  - "data/src/services/api/scrobble.rs"
  - "src/update/{scrobbling,private_mode}.rs"
  - "src/state/private_mode.rs"
  - "src/update/tests/private_mode.rs"
---

# Radio Scrobbling and Private Mode

Queue-song scrobbling (the tracker, laps, late answers): gotchas/scrobbling.md. nokkvi's own play record, which Private Mode also masks: play-record.md.

## Radio scrobbling (`services/radio_scrobble/`)

- Internet-radio plays go straight to ListenBrainz and Last.fm, because a radio track has no Navidrome id, so the Subsonic `/rest/scrobble` relay can't carry it. Iced-free; driven per playback-state update by the UI's `handle_radio_scrobble_tick` through its own `RadioScrobbleState` (wall-clock listen time: a stream has no duration). The UI splits the ICY `Artist - Title` (`ScrobbleTrack::from_icy`); `parse.rs::clean` strips its NUL padding.
- Credentials resolve env var → `config.toml [radio_scrobble]` → legacy redb (`source.rs`); the Last.fm session key + username stay in redb. A Last.fm session works only with the API key that minted it: `set_lastfm_credentials` clears it when the effective key changes, and `dispatch_radio` clears it on error 9 (`lastfm::is_invalid_session`) and sets `RadioSubmitOutcome::lastfm_session_dropped`, the one radio-scrobble failure the UI toasts.

## Private Mode (`state/private_mode.rs`, `update/private_mode.rs`)

- In memory only: off at every launch, kept across logout and account switches. It masks the scrobbling, radio scrobbling, Discord, rating-reminder and song-change-notification settings without editing them.
- **A play heard with it on stays hidden to its end**, so reporting resumes with the next song or radio track. A queue song carries that as `ScrobbleState::private`, beside the `listening_time` it covers (cleared only by `reset_for_new_song`, so a radio detour keeps both). A radio track is held in `PrivateMode` by station + cleaned artist and title, through promos and empty titles, until another track or station plays. `observe_private_play` marks and lets go once per tick; the toggle marks both ways.
- **Every sender of a play asks it** (`every_sender_of_a_play_asks_private_mode` fails on one without its gate). Scrobbles and radio sends ask twice, where they are decided and where they are sent (`reports_song`, `hides_radio_track`), because a queued message or a retry can wait across the toggle; Discord, the rating reminder and the song change notification ask once, where they act. `nokkvi now-playing` does not ask: the user did. Lookups (the stream, lyrics, similar songs, covers, artist and album info) are not hidden: they carry the user's credential but report no play.
- Turning it on withdraws the server's now-playing entry: `send_stopped` (`GET /rest/reportPlayback`, `state=stopped`, `ignoreScrobble=true`, the same client unique id), only for a song this session announced (`ScrobbleState::now_playing_song`) and only with the `playbackReport` extension. Left alone, Navidrome keeps the entry for the song's length past the last heartbeat (nokkvi sends no position).
