---
paths:
  - "data/src/backend/queue*.rs"
  - "data/src/backend/app_service.rs"
  - "data/src/backend/playback_controller.rs"
  - "data/src/services/queue/**"
  - "data/src/services/playback.rs"
  - "data/src/utils/dedupe.rs"
  - "src/update/{queue,progressive_queue,playback,instant_mix}.rs"
  - "src/update/{albums,artists,genres,harbour,playlists,songs,similar,roulette,trawl_modal,rules_editor,radios}.rs"
  - "src/update/components/**"
  - "src/update/hotkeys/queue.rs"
  - "src/update/tests/{queue,components}.rs"
  - "src/state/{library,playback}.rs"
---

# Gotchas: Queue Playback (Cursor, Replacement)

Track transitions (completions, laps, Repeat): gotchas/queue-transitions.md.

## Cursor & Replacement

- **Three sources of truth for "what's playing"**: the queue cursor (`current_order`), `QueueNavigator.current_song_id`, and the engine's active source. The remove path keeps all three in sync through `decide_removal_aftermath` (pure) → `PlaybackController::apply_removal_aftermath`; never bypass it except as below. Remove appends no history (the song was deleted, not skipped past).
  - `RemovalTransport::from_engine` takes the UI's active station URL (the engine's own `stream_is_infinite` lags a station start) AND the engine's live source: a station owns the engine only while the engine's source IS its stream, because `ActivePlayback::Radio` is cleared only by `guard_play_action` and so outlives the stream when a cold-start Play or a dropped station moves playback into the queue. Under `StreamingRadio` the plan is always `RetargetNavigator` (the navigator follows the cursor's song; the engine's source and transport stay), so a removal never swaps a queue song in under the station's name or stops the stream.
  - Clear Queue follows the same rule: `AppService::clear_queue` classifies under the engine lock it stops under and skips the stop + source clear under `StreamingRadio`. The UI clears the visualizer only on `ClearQueueOutcome::EngineStopped` (`handle_queue_cleared`), never ahead of the verdict.
  - The hand-back after a failed play (CLAUDE.md `guard_play_action`) restores radio mode only for the play whose own guard left the station (`PlaybackState::station_left_for_play`, `play_attempt`) and only if no newer play started. So guard inside the branch that plays, never ahead of a builder: an earlier guard makes the builder's play look like it didn't leave the station.
- **Remove Duplicates is decided in the backend, from the live cursor**: `AppService::remove_queue_duplicates` → `QueueManager::remove_duplicates` picks the rows under the queue lock (`utils::dedupe::duplicate_entry_ids`) and keeps the cursor row as its song's copy, so playback never follows; it skips `decide_removal_aftermath` (that plan keys on the navigator's song, which can differ from the cursor's) and only resets the gapless prep. The UI mirrors the dropped entry_ids from `QueueLoaderMessage::DuplicatesRemoved` (`queue_current.entry_id` lags a track change). Every batch removal bottoms out at `remove_entries_by_ids`: one pass, one save.
- **Play Next leaves the cursor row where it is** (`QueueManager::play_next`, decided under the queue lock; the UI drops the playing row from its toast's count): an album's header names the playing song among the rest, and taken out with them it left the cursor on the row after it while the engine played on.
- **An Instant Mix plays only once it is resolved**: the ask (`Nokkvi::start_instant_mix`) runs no play prologue; the landing does, through `queue_play_task_settled`. Resolved inside the play, the app sat "in a play" for the seconds a similarity agent takes (a station's UI in queue mode while it still streamed; a play started meanwhile replaced by the mix). A new play that needs seconds of lookups before it has songs resolves first too.
- **Continue with an instant mix keeps the cursor row the same way**: `QueueManager::keep_current_and_append` (behind `AppService::continue_with_mix`, which takes an already resolved mix) keeps whatever row is under the cursor BY THEN, drops every other row and appends the mix (minus that row's song) under one queue lock. The kept row is never removed, so it skips `decide_removal_aftermath` and only resets the gapless prep. With no cursor row it writes nothing and hands the songs back (`KeepCurrentAppend::NoCurrentRow`) to play as a fresh queue: that branch is a queue-replacing play.
- **Autoplay asks from the tick, never from a mutation** (ui-queue.md "Autoplay (UI)"): a new queue mutation needs no Autoplay hook, and a new user play or stop path drops a pending resume (`forget_autoplay_resume`, already in `guard_play_action`).
- **Progressive queue generation**: `ProgressiveQueueAppendPage` chains check `progressive_queue_generation` before each page AND inside the page task after the fetch, so a page in flight when the queue is replaced is dropped, not appended. Every queue replacement bumps it: `cancel_progressive_queue_load()` from `enter_new_playback_context()` and clear queue, and the server pull from `AppService::pull_queue`'s `before_replace` hook (only when the server returned entries). The header's "X of Y" reads `LibraryData::queue_loading_total()`, which hides a target whose chain is no longer current, so an async bump needs no follow-up message. Logout carries the counter forward. An in-queue play (`QueueAction::PlaySong`, Queue-view roulette) leaves the chain running.
- **A Play from stopped is one rule on every control**: every play control reaches `start_from_stopped` past its pause / resume branches; `start_plan` picks a stopped station (`start_station`), else what the engine holds (`PlaybackState::engine_loaded`: the stopped or a cued song), else the highlighted row (before anything played this session). Nothing shows "playing" before the tick. Tests: `tests/command_needs.rs`.
- **After the queue ended the engine still holds the last song but no row is current**: `row_after_the_end` turns that Play into a play of the held song's row (the first row if it left the queue). Started on the engine alone it played as "Not Playing", unscrobbled, and stopped after it. **An empty queue leaves nothing in the engine** (`stop_and_unload`: Clear Queue, a removal of every row, Consume taking the last one), or a held song would pick a later copy of itself out of what is queued next.
- **The highlighted row** (`cold_start_entry_id`): the Queue's focused shown row (`get_center_item_index` over `filter_queue_songs()`, as Enter), by `entry_id`; with no shown row the queue's first song, never `track_number - 1`.
- **One play-a-queued-row body**: `PlaybackController::play_entry_from_queue` records history, moves the cursor (re-anchoring the shuffle unless the engine is Playing, `should_reanchor_for_play`) and loads. Append & Play plays the `entry_id` its append handed out (`QueueService::enqueue_songs`), never an index: the append can land ahead of pending Autoplay rows. A new path that plays a queued row goes through it, never a copy.
