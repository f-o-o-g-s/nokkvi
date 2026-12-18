---
paths:
  - "data/src/audio/{range_http_reader,engine,renderer}.rs"
---

# Audio Engine: Network Resilience (issue #9)

Layered subsystems keep finite HTTP streams playing on shallow networks:

- **Background read-ahead** (`range_http_reader.rs`): `prefetch_loop` keeps a sliding window of `PREFETCH_WINDOW_CHUNKS` chunks ahead of the read cursor, topping up when the lead drops to `PREFETCH_LOW_WATERMARK_CHUNKS`. Spawned lazily by `maybe_spawn_prefetch()` on the first forward-sequential read (current chunk == previous + 1), so the FLAC init-probe's binary-search seeks never spawn a task chasing a bouncing cursor. A const assert (`1 + PREFETCH_WINDOW_CHUNKS + EXPECTED_BEHIND_CHUNKS <= MAX_CACHED_CHUNKS`) guarantees the LRU can never evict the live window — keep it satisfied when resizing any of the three. The synchronous seek-time prefetch is a separate, unchanged path.
- **Decode cushion** (`engine.rs`): the decode loop buffers `CUSHION_MS` ahead (TIME-based, scaled by frame rate, grown for long crossfades); backpressure releases at `CUSHION_MS / BACKPRESSURE_RELEASE_DIVISOR`.
- **Pause-and-rebuffer** (`renderer.rs`): pure state machine `rebuffer_action(RebufferInputs, &mut RebufferLatch)` → `RebufferAction` driven from `render_tick`. Watermarks are TIME-based (enter below `REBUFFER_ENTER_MS`, resume at `REBUFFER_RESUME_MS`), converted to samples per-format via `frame_rate`. Fixed-SAMPLE budgets once deadlocked hi-res playback: at 96k/192k they shrank in time until rebuffer entry sat above the decode backpressure-release point, freezing the ring. Compile-time interlocks encode the ordering (`REBUFFER_ENTER_MS * BACKPRESSURE_RELEASE_DIVISOR < CUSHION_MS`, `REBUFFER_RESUME_MS < CUSHION_MS`, `REBUFFER_ENTER_MS < REBUFFER_RESUME_MS`) — keep all three satisfied when changing any of these constants. Finite streams only (sized or unsized): never radio, never mid-crossfade. `MAX_REBUFFER_TICKS` is the dead-socket safety valve.
- **Latch discipline**: `reset_rebuffer_latch()` resets the `RebufferLatch` (`rebuffering` / `primed` / `ticks`) on every fresh-ring transition — start, stop, seek, and `finalize_crossfade` (carrying a stale `rebuffer.primed` across a sample-rate change is the one path that re-creates the deadlock; test `finalize_crossfade_resets_rebuffer_latch`). `pause()` deliberately clears only `rebuffering`. The latch primes once the ring first reaches the resume target, so a cold track start cannot false-pause at 0:00.
