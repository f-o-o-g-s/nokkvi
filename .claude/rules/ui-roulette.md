---
paths:
  - "src/update/roulette.rs"
  - "src/state/roulette.rs"
  - "src/update/tests/roulette.rs"
---

# Roulette (slot-machine random pick)

Every slot-list view except Similar and Harbour (no `Roulette` message variant, ui-views.md "Update Handler Pattern") offers Roulette through the sort dropdown or the `Roulette` hotkey (Ctrl+R). `Nokkvi.roulette: Option<RouletteState>` is snapshotted at start, so page loads, search edits and queue mutations cannot drift the math. Two phases: the cruise runs at constant velocity until **Enter** (intercepted in `handle_slot_list_message` as `RouletteMessage::Stop`) rolls the landing target and arms `state.decel`. The tick handlers derive the offset purely from elapsed time: the cruise loops; the decel walks the pre-rolled keyframes (cubic-distributed holds plus a fake-out wobble) anchored at `stop_time`. Escape or a view change cancels; Enter during the decel is swallowed, since the spin is committed once Stop fires.
