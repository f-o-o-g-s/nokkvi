---
paths:
  - "src/state/{seek,scrobble}.rs"
  - "src/update/{playback,scrobbling}.rs"
  - "data/src/backend/playback_controller.rs"
  - "src/update/tests/playback.rs"
---

# Gotchas: Seeking (UI side)

- **One seek in flight, the rest merged**: every seek producer (the seek bars, MPRIS, Previous's rewind, the IPC verb, the seek keys) goes through `Nokkvi::dispatch_seek` → `SeekState` (`src/state/seek.rs`): a relative onto a relative adds, an absolute replaces, a relative shifts a queued absolute. The relative arithmetic lives in `PlaybackController::seek_relative` under ONE engine-lock acquisition, because the UI's whole-second `playback.position` freezes while a seek holds that lock and `position + delta` would land a burst of repeats as one jump. On a stream that seeks by reopening at an offset the settle lives in the engine too (audio-streams.md "Relative seek"), so the UI keeps no settle state of its own.
- **The seek epoch drops a pre-seek tick**: `PlaybackStateUpdate.seek_epoch`, captured synchronously in `handle_tick`, gates exactly THREE position-derived effects in `handle_playback_state_updated`: the player-bar clock (`playback.position`; the lyric clock is deliberately ungated), `track_listening_time`, and the MPRIS position push. Never widen it to the whole update: a held seek key bumps the epoch ~25x/s against 10 Hz ticks, which would freeze the title, duration, gapless prep and queue highlight on the old track while the key is held. `SeekApplied` carries its dispatch epoch too, so a result from a session cleared mid-flight never clears a live seek's in-flight flag.
- **No listening credit while a seek is in flight**: `track_listening_time` resyncs `last_position` and credits nothing, since a relative seek cannot write its target ahead of time the way `handle_seek` does, and a tick can land between the engine finishing a seek and `SeekApplied` arriving.
