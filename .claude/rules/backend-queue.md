---
paths:
  - "data/src/services/queue/**"
  - "data/src/services/playback.rs"
  - "data/src/backend/{queue,queue_orchestrator,playback_controller,app_service,instant_mix}.rs"
  - "data/src/types/{queue,next_track_reset,song_pool,one_shot_shuffle,autoplay,instant_mix}.rs"
---

# Backend: Queue

Queue index gotchas: gotchas/queue.md. Cursor and replacement gotchas: gotchas/queue-playback.md. Transition gotchas: gotchas/queue-transitions.md.

## Queue model

`SongPool` (HashMap) + `Queue` (`rows: Vec<QueueRow { song_id, entry_id }>`, `order: PlayOrder`, `current_order`), in `services/queue/`.

- **`QueueRow`** carries the song id and the runtime-only `entry_id` in one `Vec`, so rows and ids cannot desync. `entry_id`s reseed `0..len` on every load; the monotonic `QueueManager.next_entry_id` hands out the rest.
- **`PlayOrder`** (`types/queue.rs`) wraps a PRIVATE `Vec<usize>`: every constructor and mutator keeps it a permutation of `0..len`; reads go through `Deref<Target=[usize]>`, with no `DerefMut`. The one unvalidated constructor is the bincode decode, so `reconcile_loaded_queue` validates and repairs on load before any consumer. `remove_rows` is the O(n) batch twin of `remove_row`: `QueueManager::remove_entries_by_ids` removes any number of rows under one write guard with one commit.
- **The playhead is DERIVED**: `Queue::current_index()` returns `order[current_order]`; there is no stored index, so the two can't disagree. Move it with `set_cursor_to_row(row)` / `rebuild_order_and_set_cursor(row)` / a direct `current_order` write to an order slot.
- Shuffle off: identity order. Shuffle on: Fisher-Yates with the current song anchored at slot 0. Shuffle + Repeat Queue reshuffles when the queue wraps to the start.
- **The wire format is frozen** (8 slots; slot #1 is song ids only, slot #2 the derived index, written for backward compat and discarded on decode). `queue_bincode_golden_bytes` (+ its asymmetric-flags companion) and `pre_refactor_queue_blob_still_loads` lock it; their GOLDEN constants came from the pre-refactor encoder and are NEVER regenerated: a diff there is a wire break to fix in code.
- **Navigation typestate** (`navigation.rs`): `peek_next_song()` returns a `PeekedQueue<'_>` guard whose only public consumer is `transition()`; the crate-internal `transition_to_queued_internal` is the mutator, so nothing advances the queue without peeking first.

## Mutations

- **Every queue write goes through `QueueWriteGuard`** (`write_guard.rs`), which makes the caller pick a commit at the end: `commit_save_all` (order and pool), `commit_save_order`, or `commit_no_save`. Dropping it uncommitted still runs `clear_queued()`, so `?` or a panic between `write()` and the commit can't leave a prepared next song keyed to the old order. A commit hands back its `NextTrackResetEffect` whatever the save does, because the rows already changed in memory and every caller acts on the in-memory queue: the mutators, the `QueueService` wrappers and the AppService verbs that only mutate return the bare effect, never a `Result`. `Result` stays where real I/O can fail (`QueueManager::new`, a prefs persist, a play).
- **`NextTrackResetEffect`** (`types/next_track_reset.rs`, `#[must_use]`) makes resetting the engine's gapless prep a compile-time obligation on every reorder path. An operation that runs two mutators folds their effects with `.and()` and applies once. A mutator that can prove the next track unchanged narrows its effect with `only_if(false)`: `add_songs` does for an append behind the next song (no shuffle, cursor not on the last row), so a large play's page-by-page append keeps the prepared next track. `apply_to(&Mutex)` locks the engine itself; `apply_locked(&mut Engine)` is for callers already holding the engine lock (the completion's consume path, `play_next` / `play_previous`).
- **The Queue view's rows are built only when the UI loads them** (`QueueService::rows`, from `handle_load_queue` and the random shuffle): a mutation, a skip or a completion changes the queue and nothing else, and a completion only signals the UI to load.

## Saving (`services/queue/saver.rs`)

- **One writer saves the queue.** A change only marks it (`QueueManager::mark_unsaved(Unsaved::{Order, All})`: the commits, the navigator's cursor moves, the controller's repositions, the rating / love / play-count writers); one tracked task per session (`QueueService::start_saver`) saves everything marked `SAVE_DELAY` after the first mark: the encode under the queue lock, the write outside it, inside the write slot that keeps saves in order. `Unsaved::All` writes order and pool in one transaction (an order naming songs the saved pool lacks loses those rows at the next load). A crash loses the last `SAVE_DELAY` plus one write; a SIGTERM is a crash (nokkvi handles none).
- **Whatever reads the saved blobs or ends their session flushes first**: the claim holds every write from its flush to its reload (`QueueService::hold_writes`: a save landing after `slots::claim` would put this queue over the claimed one); the session teardown flushes first thing (before the draft's DELETE and the engine stop, either of which can wait while a quit ends the process) and again before `retire()`; quit's `request_shutdown` flushes before it takes the engine lock (a hard load holds it past the 750 ms quit budget) and after the drain. A new reader of the live queue keys flushes too; a new path that changes the queue marks it, never writes it (a direct write outside the slot can land under an older save).
- The writer holds the queue weakly and ends when it is dropped, so a session dropped without its teardown releases its storage. A failed write puts its mark back (logged through `services::queue::warn_if_unsaved`). Test hooks: `StateStorage::fail_writes_for_test` (every write) and `fail_these_writes_for_test` (one of several), `writes_to_for_test`, `save_unsaved_now`.

## The saved queue belongs to one session (`services/queue/slots.rs`)

- The live `queue_order` / `queue_songs` keys carry a `queue_owner` stamp (`QueueOwner`: the resolved server URL through `slots::server_key`, which also names the waveform cache's per-server directory, plus the username through `user_key`; never the user id, which a resumed JWT can lack).
- Both login paths call `AppService::claim_queue_for_session` after authenticating and before `LoginSuccess`: the same owner keeps the live queue; another owner's queue is parked under `queue_slot` keys (with its "Playing From" record, which lives in the user settings) and the incoming owner's slot, or an empty queue, moves in, all in one `StateStorage::write_batch`; then `QueueManager::reload` + `resync_navigator_with_queue` + `set_active_playlist`. A pre-stamp queue is kept only when one of its sampled songs exists on the server (`SongsApiService::song_exists`); none found drops it, a failed lookup leaves it unstamped for the next login.
- A new piece of per-session saved state belongs in the slot.

## Server queue sync

`play_queue_api` uses OpenSubsonic's index-based `savePlayQueueByIndex` / `getPlayQueueByIndex`, NOT the legacy `savePlayQueue`. `AppService::push_queue` uploads the queue + playhead; `pull_queue` replaces the model with the server's and CUES it (`PlaybackController::cue_pulled_queue`, audio-engine-loads.md), never `play()`.

## Autoplay

The UI decides when to ask (ui-queue.md "Autoplay (UI)"); the backend fills (`types/autoplay.rs` pure rules, AppService verbs).

- `AppService::autoplay_top_up(after_run_out)` snapshots under the queue lock (the Repeat in effect, `Queue::repeat_in_effect`, which Consume overrides; `QueueManager::runway`; the trail, play history then play order from the cursor; the exclude set, every queued or history song id; `queue_ran_out_epoch`), resolves the `AUTOPLAY` mix plan with no lock, then re-checks under the lock (the setting still on; the same rule, or no current row with Repeat off and the ran-out epoch moved since the snapshot) before it appends through `append_autoplay_songs`. Each seed's kept songs are shuffled before the merge (`MixPlan::sample`), because a similarity agent answers a seed with the same list every time.
- **It never plays**: with no current row the batch goes at the end of the play order in sequence (under shuffle too), and `resume_into_autoplay(entry_id)` plays it through the one play-a-queued-row body without the shuffle re-anchor, only while no row is current and the engine is stopped.
- Seeds: the last 3 distinct non-one-star trail songs, tail first (the fixed seed rule, whatever Skip Low-Rated Songs says: a queue of songs at the cutoff must still seed a batch); when all three are Autoplay's own, the oldest gives way to the last user-chosen song. `queue_ran_out_epoch` (`PlaybackController`, bumped by the navigator under the queue lock) counts `decide_transition`'s queue-ran-out branch and a Next that drains the queue under Consume (`NextOutcome::Drained`), since quick skips can outrun a fill.
- **Autoplay marks** (`QueueManager::autoplay_entries`): the `entry_id`s of rows Autoplay added; runtime only (never in the wire format), cleared with the play history (`set_queue`, `reload`); projected as `QueueSongUIViewData::autoplay`. `clear_pending_autoplay` drops the marked rows after the cursor (the Remove Duplicates rule: no `decide_removal_aftermath`).
- **User appends go ahead of pending Autoplay rows**: `QueueService::add_songs` (every `enqueue`, Append & Play, progressive pages) runs `QueueManager::enqueue_songs`, which inserts at the start of the trailing run of marked rows after the cursor row when shuffle is off, else appends; `append_autoplay_songs` never does.

## Instant mix

Songs LIKE the seeds, never a seed. `backend/instant_mix.rs`'s module docs give the per-seed fallback ladder and the two plans; `types/instant_mix.rs` holds the pure sizing, filters and seed picker.

- **Skip Low-Rated Songs** (`general.skip_low_rated`, `SkipLowRated`: one star by default, two or three stars and below) decides what every rung may ADD, the random fallbacks included: `MixGate` filters by `MixPlan::skip_low_rated`, which comes from `SettingsService::skip_low_rated()`, read by each of the three AppService verbs at the start of a resolve, so a change counts from the next batch or mix. Unrated (and a cleared `Some(0)`) passes. Seeds and the rows a user picks are never filtered by it; seed picks keep the fixed one-star rule (`INSTANT_MIX_REJECTED_RATING`).
- One resolver, `resolve_mix(MixPlan)`, returns an empty mix as `Ok`; `resolve_instant_mix` wraps it with the instant mix's empty-mix errors. The network sits behind `MixSource` (`ServerMixSource` live, an in-memory fake in tests); a failed request is an empty rung, a rejected session ends the mix.
- AppService verbs: `resolve_instant_mix(Vec<BatchItem>)` resolves a mix like the picked rows and touches nothing (`resolve_picked_mix`: a row listed twice counts once; past `INSTANT_MIX_SEEDS` rows it asks about that many drawn at random, in picked order, and keeps every picked song out), for the UI to play once it lands (`play_songs`, or `continue_with_mix` behind a playing seed: gotchas/queue-playback.md); `add_instant_mix_to_queue` resolves and appends in one go, skipping queued songs.
- An empty mix names its cause: no seeds, nothing similar, everything already queued (the add only), or `requests_failed_error(n)` when requests failed, since a failed request reads as an empty rung and a server that was down would otherwise read "No similar songs found".
- The UI draws seeds through `draw_instant_mix_seeds` (a thread rng: the UI crate does not link `rand`) and turns the playing queue row into its `Song` with `AppService::queue_song` (the UI holds only projected rows).
