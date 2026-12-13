---
paths:
  - "src/views/{expansion,mod}.rs"
  - "src/views/{albums,artists,genres,playlists}/**"
  - "src/update/{pending_expand_resolve,navigation}.rs"
  - "src/state/pending.rs"
  - "src/update/tests/{navigation_macros,discography}.rs"
---

# Inline Expansion & Find-and-Expand

Albums, Artists, Genres and Playlists expand a parent row in place. Their gotchas: gotchas/expansion.md.

## Inline Expansion

Generic `ExpansionState<C>` + `SlotListEntry<P, C>`; center-entry resolution lives in `views/expansion.rs`. A view draws `build_flattened_list` → `Vec<FlatRow>`, every row borrowed: `view()` runs at the display's rate while a song plays, and a clone per loaded row was 55% of the Albums view's UI thread. A row renderer draws from the borrowed row. A child need not be an entity: Artists' child is `DiscographyRow` (an album, or a release-type section header that is a real slot, ui-artists.md), so a reader of an expansion's children matches on what the row is.

## Find-and-expand

An inline album/artist/genre link, or Shift+C from Songs, starts a chain on `Nokkvi.pending_expand` (`PendingExpandState`: the `target`, the `center_only` flag, the post-load `top_pin`). Each view's `try_resolve_pending_expand_*` consumes the target once it appears in the library buffer, paging until it does; `PendingTopPin` re-pins the highlight after the matching `set_children` lands, and `for_browsing_pane` routes the final `FocusAndExpand` into the browsing-panel tab. The `Song` target is only Center on Playing's fallback in Songs: clear the search, page until the playing track appears, center on it without expanding. `PendingExpand::host_view()` drives the cancel-on-navigation check in `handle_switch_view`. `NavigationMessage::Expand` starts a chain; `ExpandTimeout` toasts "Finding {entity}…" after 2 s.
