---
paths:
  - "src/views/harbour.rs"
  - "src/update/harbour.rs"
  - "src/state/harbour.rs"
  - "src/update/tests/harbour.rs"
---

# Harbour (Home View)

Harbour (`HarbourPage`, `View::Harbour`) is the whole-library home view (shelves plus whole-library search) and the default start view. Its widgets: widgets-harbour.md.

- **Two shelf styles** (`ShelfStyle`, from `settings.harbour_expandable_shelves`, off by default): one-press `HarbourRow::ShelfPlay` rows that play what they show (`shelf_play_target`: an entity shelf's top pick, a song shelf's batch of up to `SHELF_SONG_BATCH`), or collapsible `Section` headers over their picks. Every handler builds rows through `Nokkvi::harbour_rows()`, the view's own builder and style, and a style flip settles the list (`harbour_shelf_style_changed`). The header's "N items" (`harbour_item_count`) is the landing list's rows in both styles, an open shelf's picks left out; a search counts its matches.
- **The Instant Mix row** (with the Trawl door, the two action rows that open the shelves; both absent during search): its `MixFrom` is resolved once in `build_harbour_rows` (`MixFrom::resolve`) from `Nokkvi::instant_mix_playing()` (a queue song playing: not paused, stopped or radio) or `HarbourState::instant_mix_seeds` (re-drawn on every shelves load by `draw_instant_mix_seeds`), and its subtitle, panel, Enter and Shift+A all read that value. It follows the transport, so the panel's cover changes under a centre that never moves: `instant_mix_cover_tick`, at the end of every playback tick, warms the centred row again when the cover it previews differs from `HarbourState::instant_mix_cover_seen`, once per change, and the first seed's thumbnail warms with the shelves (`harbour_song_mini_ids`) for the panel to draw until the full cover lands.
- **Its presses**: Enter asks through `Nokkvi::start_instant_mix` (ui-row-menus.md "Instant Mix"); Shift+A resolves and appends in one `shell_task`. Both set `instant_mix_building`, which `HarbourLoaderMessage::InstantMixSettled` (or a landing that plays nothing) clears on every outcome. `instant_mix_runs` is the one predicate for the activate SFX, the IPC row name and both presses' gate.
