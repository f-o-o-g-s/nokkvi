---
paths:
  - "data/src/backend/{playback_controller,queue,app_service}.rs"
  - "data/src/services/playback.rs"
  - "data/src/services/queue/**"
---

# Gotchas: Queue Transitions

- **A play moves the cursor under the engine lock it loads under**: `play_entry_from_queue` and `play_songs_from_index` take the engine lock BEFORE they reposition or replace the queue and hand that guard to `load_play_and_set_current`. A track-change completion waits for the same lock, so it runs before the cursor moves or after the load, where `completion_stands` drops it (audio-engine.md GaplessSlot); between the two it would advance the queue past the clicked song (`a_click_that_overtakes_a_gapless_join_keeps_the_queue_on_the_clicked_song`). The removal aftermath and the pulled-queue cue still move the cursor first (open, local/TODO.md).
- **A completion follows or loads, by its kind**: `decide_transition` takes the engine's `TrackCompletion`. `Advanced` never loads or plays (a gapless join that lands while paused stays paused: `a_gapless_join_while_paused_stays_paused`); only `Ended` takes the prepared-or-fresh load paths.
- **A song that starts again says so**: a lap (decided in `decide_transition`, `Landing { lap }`) and a start by hand (`PlaybackController::signal_started_again`) are signalled to the UI's scrobbler, which sees no song change in either (gotchas/scrobbling.md "A lap is read from the queue"). A new path that starts a queue song names it through `stage_and_name` or `name_started_song`.
- **Gapless re-peek on mutation**: a queue mutation between gapless prep and the completion callback's `decide_transition` (`services/playback.rs`) calls `clear_queued()`. The transition path always re-peeks (`peek_next_song()` recomputes a cleared `queued`), so the mutation can't strand it.
- **Track-completion lock**: the navigator releases its lock across engine I/O during track completion; never hold it there.
- **Repeat track replay**: `decide_transition` replays repeat-track by re-loading the same row (`TrackTransitionPlan::LoadFresh` or `PlayPrepared`, not a seek to start), except under Consume, where Consume wins and the queue drains (as under Repeat Queue). Code that asks whether the queue loops reads `Queue::repeat_in_effect()` (UI: `PlaybackModes::repeat_in_effect()`, ui-queue.md "Autoplay (UI)"), never `repeat` alone, or it waits under Consume + Repeat for a loop that never comes (`autoplay_top_up_under_consume_is_wanted_whatever_repeat_says`). Manual skip (next / prev) bypasses repeat-track (`get_next_song` in `services/queue/navigation.rs`).
