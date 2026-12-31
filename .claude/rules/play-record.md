---
paths:
  - "data/src/types/play_record.rs"
  - "data/src/services/play_record_store.rs"
  - "data/src/backend/play_record.rs"
  - "src/state/play_recorder.rs"
  - "src/update/play_record.rs"
  - "src/update/tests/play_record.rs"
---

# nokkvi's Own Play Record

One row per play in app.redb's `play_record` table, keyed by account and start: how long it was heard, where it was left, how it ended (Settings: Keep Listening Time). It never leaves the PC and can't be fetched again.

- **It counts the scrobbler's seconds and changes nothing there**: `record_song_step` runs where `track_listening_time` credits a step, whether scrobbling is on or not. A station has no such clock: `station_tick` counts how far the ENGINE's position moved, which counts only samples that sounded. Wall-clock time counted the silence of a station that is gone: the engine goes on "playing" it while it tries to reach it again, about 45 s. The position reads 0 while a stream fills up, which is no step back.
- **How a play ended is one rule** (`PlayRecorder::end_song`), first match wins: it ended by itself (`went_on_epoch` rose since it began, or the backend told a lap) and was not cut short → `Finished`; left at 90 % or later of a known length → `Finished`; cut short, stopped or taken over by a station and not heard since, nothing follows, or the same song by hand → `Stopped`; else `Skipped`. A new way to leave a song reaches it through `track_new_play`, with nothing of its own.
- **"Cut short" rides with the end it is about**: the decode loop judges where the sound will end (`ended_early`, just before the swap or `decoder_eof`), `TrackCompletion::cut_short` carries it, and `last_cut_end` is that end's number in `went_on_epoch`, moved under the same queue lock (a lap: `StartedAgain::cut_short`). A flag the tick takes, like `stream_lost`, can land on the next song or be cleared by its load. It covers every stream quality, shows no toast and changes nothing about playback; `stream_lost` is the toast's alone.
- **A row begins at the first second heard**, not when the song is cued, and under 2 s leaves none. It is written after every 60 s heard, at a pause and at a stop with `ended` missing (reads as stopped), and closed at the end: a crash loses a minute at most.
- **Writes are noted on the UI thread and done in that order** (`PlayRecordService::note`, then `flush`). Straight to disk from a task, a write already on its way brought a row back after a Clear. A failed write stays queued; a failed Clear is never retried on its own, and is reported to whoever asked through `flush_clear`, also when a tick's flush got to it first.
- **The page reads it again when it was written** (`PlayRecorder::written`, counted in `take_writes`), so a pause, a station's end and each minute show. Reading writes down the play that runs: `settle_stats_record` takes the count after it, or it would ask for good. After a Clear the record is empty, not gone, so its part of the page stays.
- **It holds a `session_view()` of its own**, since the last row is written while the session's view retires. Quit and `reset_session_state` call `end_recorded_plays()` first, and their async half flushes. Remove Account deletes the rows, logout keeps them.
- **Private Mode**: a song played with it on loses its row, also what was heard before the switch and the rows Keep Listening Time closed when it was switched off during the song (`switch_off`); a station's sitting ends with what was heard before. Whatever calls `heard_song` or `station_tick` asks `hides_song` / `hides_current_play` first (`every_heard_second_asks_private_mode`).
- **Its hours are "heard"; hours from the server's log are "estimated"** (plays times song length). The two are never added up.
