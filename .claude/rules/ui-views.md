---
paths:
  - "src/views/{albums,artists,genres,playlists,queue,songs,playlist_editor}/**"
  - "src/views/{mod,expansion,harbour,radios,similar,song_list_pane,sort_api,browsing_panel,row_menu}.rs"
  - "src/update/{mod,chrome,loader_target,slot_list,navigation,pending_expand_resolve,menus,window}.rs"
  - "src/update/{albums,artists,genres,playlists,songs,queue,radios,harbour,similar,editor}.rs"
  - "src/update/{browsing_panel,cross_pane_drag,library_refresh,library_filter}.rs"
  - "src/update/components/**"
  - "src/update/tests/{navigation,navigation_macros,components,row_menus,slot_list,enter_route}.rs"
  - "src/update/tests/{split_view,cross_pane_drag,page_loader,library,library_refresh,background_reload,focused_row,menus}.rs"
  - "src/widgets/slot_list_page.rs"
  - "src/state/{pending,panes}.rs"
---

# UI Views & Update Handlers

Slot-list views and the handler plumbing they share. Split off by area: `ui-views-header.md`, `ui-views-expansion.md`, `ui-library-lists.md`, `ui-row-menus.md`, `ui-harbour.md`, `ui-albums.md`, `ui-songs.md`, `ui-roulette.md`, `ui-accounts.md`, `gotchas/paged-loads.md`.

## ViewPage Trait

Every slot-list view implements `ViewPage` (`views/mod.rs`):
- `synth_set_offset_message(offset)`: the view's `SlotList(SetOffset(..))`, which `handle_seek_settled` sends after a scrollbar seek to prefetch artwork. It is a click, so the settle puts back the rows ticked before the drag (`ticked_rows` / `restore_ticked_rows`), as a keyboard scroll keeps them.
- `reload_message()`: the view's reload from the server (`r`, Escape on an empty search); `None` for views without server backing.
- `slot_list_message(msg)`: wraps a `SlotListPageMessage` in the view's carrier, so cross-view dispatch (slot_list.rs, roulette, center-on-playing) never matches on `View`.

Similar has no `View` variant: it renders only inside the browsing panel.

## SlotListPageState

Shared by every slot-list view: search query, scroll position, focus, multi-selection. The visible slot count follows the window height (always odd, at most `MAX_SLOT_COUNT`). A page's stored `slot_count` comes from the same chrome function its `view()` feeds to `with_dynamic_slots`, each input derived once on `Nokkvi` and handed to both (library pages: `library_page_chrome(LibraryPage)` → `SlotListChrome`; the queue: `queue_chrome_inputs()`; the editor: `editor_chrome_height`), because the drag mappers, the find-and-expand landing, the scrollbar thumb and `get_center_item_index` all read the stored count. A new input that changes the chrome's height goes into that function, never into `view()` alone. `resync_slot_counts()` runs after every root `update` message and at the top of `handle_queue`. Prefetch radius = `slot_count + MIN_PREFETCH_BUFFER`.

**Multi-selection** (Ctrl/Shift+click, the checkbox column, select-all): `selected_indices` is a `BTreeSet`, so a batch plays and queues in display order; `anchor_index` anchors a range. A plain click leaves the clicked row in the set as a one-row selection that is the focus marker (`selected_offset`), and `activation_batch()` treats exactly that as no selection. `clear_multi_selection()` keeps the marker; `clear_selection_for_refresh()` drops all three. Selection gotchas: gotchas/slot-lists.md.

**Toolbar reveal locks**: the auto-hide flags on `SlotListPageState` are cleared by `on_exit` / `on_close`, which never fire once the header unmounts, so every unmount edge runs `reset_reveal_locks()` (`clear_all_toolbar_reveal_locks()`): a view switch, a layout change, the browsing panel closing, Theater entry, session reset, window unfocus. A new unmount edge does too. A view-header control is sized by its `ToolbarRoom` (ui-views-header.md "Toolbar data and rooms").

## Navigation & Interaction

### Root-level SlotListMessage (keyboard + scrollbar)

`SlotListMessage` (`app_message.rs`) carries the hotkeys' and scrollbar timers' slot-list actions; `handle_slot_list_message` (`update/slot_list.rs`) fans each out to the target view's `SlotList(SlotListPageMessage::..)`, so the per-view handler always does the mutation. Scrollbar timers carry the target `View` so seek messages route between panes. `dispatch_view_with_seek!` (`update/mod.rs`) appends the `scrollbar_fade_timer` + `seek_settled_timer` tasks after a `ScrollSeek` for every library view but Queue (its fast path arms both itself) and Similar.

### Per-view SlotList(SlotListPageMessage) carrier

Every view message enum carries `SlotList(SlotListPageMessage)` (`widgets/slot_list_page.rs`, variants doc-commented there). `ActivateCenter(true)` forces a one-shot Shuffle Play; `false` honors `enter_shuffle`. The slot-hover variants land on `SlotListView::hovered_slot`, so cross-pane drag resolves the slot under the cursor structurally, not from chrome math.

**Non-expansion views** call `self.common.handle(msg, total)` → `SlotListPageAction` and map it to their `*Action`.

**Expansion views** (Albums, Artists, Genres, Playlists) hand every `SlotList(msg)` to `impl_expansion_update!` (`views/mod.rs`), with per-view differences as closure arguments (`children_loaded`, `on_center`, `activate`, `batch`). Its `SlotList` arm matches every `SlotListPageMessage` variant, and the view's own match names the variants the macro handled in one closing no-op arm instead of `_ =>`, so a new variant of either is a compile error.

**Enter on a row: one route** (`update/components/row_activation.rs`). Every library row kind's Enter (and a legacy click) ends in `Nokkvi::activate_row_task(view, items, force, replace)`; Harbour's Instant Mix and Trawl rows and Similar (whose Enter plays nothing) are outside it. `row_play(view)` makes the three-way choice once: from the split view's library pane an add (`library_play_adds_to_queue(view)`, honouring a pending drop position and an edit session's buffer); else by Enter / Click Behavior, Append & Play (`queue_append_play_task`: the queue stays) or the row kind's own queue-replacing play (`replace`). `RowItems` is the row itself (a track under an album is that track, a Harbour genre its capped random draw). Ctrl+Enter's one-shot shuffle applies to every branch. A new row kind builds its `RowItems` and its replace and calls `activate_row_task`, never the choice by hand: `enter_takes_one_route_for_every_row_kind` (`update/tests/enter_route.rs`) walks every row kind × behaviour × split view × Ctrl.

**Enter on a multi-selection** (`activation_batch()` is `Some`) acts on the selection in every library view: the page emits `PlaySelection(payload, force)` and the root calls `play_selection_task(view, ..)`, the row route with the selection as the item (`*_enter_with_selection_plays_the_selection`, the `multi_select_enter_*` tests).

- **Stable viewport** (default): a non-center click → `SetOffset` (highlight in place), a center click → `ActivateCenter`. Legacy mode: a non-center click → `ClickPlay`.
- Clickable text links (`settings.slot_text_links`, off by default because they are easy to hit by accident) start find-and-expand; with the split view up they target the browsing pane.

## Context Menus & Toasts

- **Every row menu is a list of groups** joined by `context_menu::join_groups`, which skips an empty group, so no menu starts or ends with a divider or shows two in a row (`every_menu_divider_separates_two_groups`, `update/tests/mix_menu.rs`, walks every builder). One order everywhere: what plays now, what adds, what opens a panel, what is about the row, then a destructive entry alone at the end. A new entry joins a group; a new menu is built with `join_groups`.
- **One path for every row-menu entry** (`views/row_menu.rs`): the view says what a row is (`MenuRow`) and which rows a click acts on (`SlotListPageState::menu_targets`: the selection, read once and cleared, only for an entry whose `takes_selection` holds; a single-row entry keeps the ticks); `row_action(entry, row, targets)` says what the entry does; the view hands up `XAction::Row(RowAction)` for `Nokkvi::handle_row_action` (`update/components/row_menu.rs`). Shift+A is `RowAction::AddToQueue` too. A new entry is a `LibraryContextEntry` variant, an arm in `row_action` and one in `handle_row_action`, and its place in the groups. Menu details and Instant Mix: ui-row-menus.md.

## Browsing Panel (Split-View)

Ctrl+E from Queue opens it. It reuses the library page structs, so with the pane layout up it shows only the tabs whose view has no pane (`browsing_tab_allowed`). `PaneFocus` starts on Queue, flips to Browser only when Similar results open, and resets to Queue on panel open/close and edit-mode edges. A key that acts on "the list" resolves it through `current_target_view()` (`None` = Similar) or `current_view_page()`, never `current_view`, which still says Queue with the browser focused; Ctrl+D is the one key that means the queue on purpose (`queue_removal_row`), or the edited playlist while the editor has the keyboard (`handle_editor_remove_focused`; the `remove-from-queue` verb stays the queue's). Cross-pane drag state is `Nokkvi.cross_pane_drag` (`CrossPaneDragUi`, whose manual `Default` keeps `selection_count` at 1); its gotchas are in gotchas/slot-lists.md.

## Update Handler Pattern

Root dispatch in `update/mod.rs`; `ls src/update/` for handler files.

**`update/chrome.rs`**: every `handle_*` starts with `dispatch_view_chrome(handler, msg, view)`, which intercepts `SetOpenMenu`, `Roulette` and the artwork-pane drags (per-frame events, handled synchronously; the caller returns) and plays the nav/expand SFX for everything else. Each view message type gets one `impl_view_chrome!` invocation with its axes (`roulette`, `expand`, `drag`); `yes` names the variant, so a wrong flag is a compile error (`playlists` is for a menu with a message of its own: assert the message the menu sends). A new view-message enum gets an invocation, not a hand-written impl.

**`update/components/`** (`ls` it) holds the shared action helpers:
- `add_or_insert_to_queue_task` (`row_activation.rs`) is the row route's add body, shared with every batch add (Shift+A, Add to Queue).
- The play builders: CLAUDE.md "guard_play_action". `queue_play_task_with` sets something after the prologue and before the play (the Playing From header, which `enter_new_playback_context` clears); `queue_play_task_settled` hears back on every outcome, failures included.
- `playing()` / `queue_song()` / `playing_text()` (`playing.rs`): what plays, and the title the bar shows. A feature that names the playing item reads these, never the scrobble tracker (gotchas/scrobbling.md).
- `handle_common_view_action`: runs a view's `XAction::Common(CommonViewAction)` from the one `Common` arm of each root handler (`CommonViewAction::reloads` ends a find-and-expand chain). Carried rather than classified: a macro's catch-all once dropped a common variant left off its list. Each root handler's `match action` names its no-op variants in one closing arm instead of `_ => {}`, so a new view action without a root arm is a compile error.
- `reset_session_state(SessionEnd)` (code-standards.md): its first statement is an exhaustive `let crate::Nokkvi { .. } = self` that sorts every root field into "reset below" or "kept", so a new field fails to compile until it is placed (and, when session-bound, reset). A group that keeps part of itself owns `reset_for_session()`; a group that goes entirely and holds no stale-drop counter is replaced with `Default::default()`. Stale-drop counters are carried forward, never zeroed (gotchas/async-state.md "UI stale-drop counters"). Callers add only their own tail (toast, dialog, the resume a switch chains); a new way to end a session is a new `SessionEnd` variant, never a copy of the body.

**`update/loader_target.rs`**: a paged view implements `LoaderTarget` and loads through `Nokkvi::load_paged::<T>(..)`, never a copy of its body (gotchas/paged-loads.md).

## View Data Refresh

- **Manual**: `r` → the view's `reload_message()`; the header Refresh button → `RefreshViewData` → `handle_common_view_action`'s `reload_msg`. Both bust the cache and refetch.
- **Automatic**: a Navidrome SSE event → `update/library_refresh.rs` → a background reload (gotchas/paged-loads.md). Playlists reload whole and keep their row, skipped under Random like the paged views; Genres reload whole: a list keeps its place (`reload_genres_in_background`), the slots go back to the top. `suppress_library_refresh_toasts` silences its toast.
