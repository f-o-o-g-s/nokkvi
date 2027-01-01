---
paths:
  - "src/widgets/trawl_modal.rs"
  - "src/update/trawl_modal.rs"
  - "src/state/trawl.rs"
  - "src/update/tests/{trawl_modal,trawl_menu}.rs"
---

# Trawl (mix builder)

A whole-library seed search over the persistent `TrawlCrate` on `Nokkvi.trawl.mix` (`widgets/trawl_modal.rs`, `update/trawl_modal.rs`, `state/trawl.rs`; modal state on `Nokkvi.trawl.modal`), a root modal (ui-window.md). Opened by `t` (never over Settings), the Harbour door or the Queue header; the menus' "Add to Mix" only adds seeds.

- **One row builder** (`build_trawl_rows`) for render/activation parity. Every surface that adds seeds (search rows, library/queue/Similar menus) builds them with `TrawlSeed::from_{song,album,artist,genre,playlist}`, which own each kind's chip label.
- **Play and Add have the picked songs' loves and ratings read after** (`reading_marks`): a song seed is its row's copy, old from the History and older with every day in the crate.
- **The search's stale-drop generation lives beside the modal, not in it** (`trawl.search_generation`), so a close and reopen can't re-mint captured generations.
- **Keys**: Enter toggles the centered seed; Ctrl+Enter maps to Play Mix in its slot-list intercept. Shift+Tab / Shift+Backspace step `TrawlModalState.tray_cursor` around a ring of None + `TrawlTrayControl::ALL`, and the horizontal arrows (BOTH the bare seek pair and the Shift sort pair) cycle the focused control's value through its const `ALL` array via the existing `Set*` write path; `/` and typing clear the ring. Those arrows reach the tray first through `horizontal_arrow_context` (ui-window.md "Arrows over modals and edits"). The key gate admits them only for Trawl, through `TRAWL_TRAY_ACTIONS` (`update/modals.rs`), the one list the Trawl arm of `ActiveModal::takes_action`, the gate's Captured double-handle check and the IPC `key_gate_instead` all read (`trawl_verbs_follow_the_key_gate`).
