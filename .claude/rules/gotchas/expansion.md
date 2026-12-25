---
paths:
  - "src/views/{expansion,mod}.rs"
  - "src/views/{albums,artists,genres,playlists}/**"
  - "src/update/{pending_expand_resolve,navigation,cross_pane_drag,albums,artists}.rs"
  - "src/state/pending.rs"
  - "src/update/tests/{navigation_macros,discography,cross_pane_drag}.rs"
---

# Gotchas: Inline Expansion

- **Expansion sort state**: with an expansion open, sort/search may target the expansion: check `expansion.is_expanded()`. Shift+Enter on Artists/Genres collapses the outer expansion.
- **One find-and-expand chain at a time**: starting a new chain, or a user view change matching `PendingExpand::host_view()`, supersedes the running one.
- **A children load lands only where an expand asked for it**: `handle_expand_center` notes the parent it asks for (`ExpansionState::await_children`), and `impl_expansion_update!` drops a `*Loaded` whose parent is neither that one nor the open one (`takes_children`; a collapse, a clear or the next expand ends the wait). `set_children` itself is unconditional, so without the gate a slow load re-opened an artist the user had closed, or took the expansion back from the one opened after it. A test that delivers a load without the expand calls `await_children` first.
- **A flattened index never indexes the parent list**: under an expanded parent the slot indices count the child rows too. Albums and Artists override `flat_to_parent` / `parent_to_flat` / `flattened_len` through their expansion, and a new paged view with inline expansion does too. The artwork panel's row resolves through the same mapping (`centred_album_id` / `centred_artist_id`), and so does the cross-pane drag's pressed row: the ghost's label (`Nokkvi::drag_preview_row`) and the drop's `set_selected` bound go through the view's `ExpansionState` (`get_entry_at`, `flattened_len`). Indexed into the parent list it named the wrong row under an expansion.
- **The open parent's place is remembered** (`ExpansionState::open_at`), so `get_entry_at`, `flattened_len` and the rest walk no library: checked against the id on each use, and searched for only when the rows moved. Land a children load with `land_children` (the macro does), which keeps the cursor on its row; `set_children` alone lets it slip when the same rows come again.
