---
paths:
  - "src/views/{queue,playlist_editor}/**"
  - "src/update/{queue,progressive_queue,editor,rules_editor,nsp_import,cross_pane_drag,harbour,ipc}.rs"
  - "src/update/hotkeys/{mod,queue}.rs"
  - "src/state/{playlist_editor,rules_session,autoplay}.rs"
  - "src/update/tests/{queue,editor,rules_editor,autoplay}.rs"
  - "src/update/tests_queue_filter.rs"
---

# Queue & Playlist Editor

The List and Albums layouts: ui-queue-list.md.

## Queue Sort

Physical sort via `QueueManager::sort_queue()`, persists to redb; `apply_queue_sort` also sorts the UI's rows at once (`sort_queue_songs`), and the view takes the backend's rows at its next reload. Both sorts and `queue_is_sorted` key through `QueueSortMode::sort_key`, built once per row (`sort_by_cached_key`); gotchas/queue.md "A queue sort runs twice". Random re-rolls on re-select / order toggle and is dispatched separately. An unchanged `(mode, ascending, len)` signature skips the UI sort.

**"Unsorted" placeholder**: the queue takes its order from whatever populated it, so `QueuePage.queue_sort_mode` is only the *remembered* mode. The sort dropdown shows a grayed "Unsorted" placeholder (`sort_placeholder` on the view header) until `QueuePage.queue_sorted` is true. Only `apply_queue_sort` promotes it; `revalidate_queue_sorted` (`src/main.rs`) demotes — never promotes — by re-verifying the live order against the applied mode (`queue_is_sorted`) and clearing the sort-signature cache. It runs from `handle_queue_loaded` and after every in-place reorder (drag, batch drag, Shift+arrow move).

**Restore Order**: the first sort that moves a row keeps the order before it (`QueuePage::order_before_sort`, `entry_id`s), and the sort menu ends in a "Restore Order" entry while it is there. Later sorts and moves by hand leave it alone, but a sort adds the rows queued since, in the order they came (`keep_queue_order`); a queue holding fewer than two of its rows drops it (`forget_replaced_order`; Continue with an instant mix keeps the playing one), as does a session's end (row ids start over). It names rows by `entry_id`, so everything that moves rows keeps their ids (Play Next: `QueueManager::play_next`). The UI and `QueueManager::arrange_rows` (a shuffled play order stays) both go through `utils::reorder::put_back`.

**Group Albums** (`group_queue_albums`, in the sort menu while Albums is on): brings each album's songs together where its first one is (`utils::reorder::gathered`); with no sort before it, Restore Order undoes it exactly, and each says what it did in a toast (an album left in two parts included). No song from below the playing one lands above it, where it would be skipped: with shuffle off an album on both sides of it stays in two, under shuffle its rows from above join the ones below. **A layout only changes the look**: the toolbar button passes Albums on the way from List to Slots, so picking one never reorders. Albums with scattered albums shows a toast pointing at Group Albums (`hint_at_scattered_albums`), when it is picked (`queue_layout_changed`) and the first time in a run that another queue replaces the one on show (`told_scattered`: Albums is what new installs start with, and every mix is scattered). The view's own sort-menu entries are `ViewHeaderConfig::sort_actions`.

## Queue Drag Reorder

Drags are blocked (and half-captured pick state dropped) while a search filter is active; a past-end / empty-area drop appends (`slot_to_item_index_for_drop(...).unwrap_or(total_items)`).
entry_id rules: see gotchas/queue.md.

**Pointer-motion fast paths**: `DragColumn` publishes `Dragged` on every `CursorMoved`, so per-event work proportional to the queue backs up the event loop (a ~20k-row queue froze the window). The per-cursor-move `HoverEnterSlot` / `HoverExitSlot`, `DragReorder(Dragged)` and `LyricsWheel` return from `handle_queue`'s pointer-motion block before the row list is read; the block lists every other `QueueMessage` variant instead of `_`, so a new message fails to compile until it is placed. Harbour and the playlist editor, whose handlers rebuild rows or re-plan prefetch, return the slot-hover and toolbar-reveal messages first (`SlotListPageMessage::is_hover_or_reveal`). So no hover pass covers an editor buffer change: remove, drag-drop and Remove Duplicates each return the prefetch themselves. Thumbnails for rows the edge auto-scroll brings in come from `tick_within_list_autoscroll`, which returns the viewport prefetch whenever it moved the viewport, for the queue and the playlist editor alike.

## Queue Server Sync

Push / pull (`push_queue_task` / `pull_queue_task`, `update/queue.rs`; also the `queue-push` / `queue-pull` CLI verbs) are offered when `supports_index_based_queue()` (the server advertises the OpenSubsonic indexBasedQueue extension) and radio is inactive; the IPC verbs check both through `guard_queue_sync`. Pull cues without auto-playing: see backend-queue.md, audio-engine-loads.md.

**One place decides where the toolbar offers each command**: `views/queue/playlist_menu.rs::command_places`, per frame, for Save Queue as Playlist (left out for a smart playlist), Edit Playlist and push / pull, so none loses its only place or shows twice (its tests walk every case). On the Compact toolbar with a playlist playing, the whole identity cell (cover, name, chevron) is one button whose `action_menu` (`OpenMenu::QueuePlaylist`, hung from its left edge) holds all of them; it stays the button where the name has no room, or resizing would swap the icons for a name and back. With no playlist, and on the Full toolbar, the playlist's commands are icon cells beside the identity and push / pull hang from the sync button (`OpenMenu::QueueSync`). A play that takes the playlist away closes its open menu (`settle_open_menu`).
- **What gives way on the Compact toolbar** (`compact_name_fit`, fitted beside a RESTING search): the name down to `PLAYLIST_NAME_FLOOR_W` (a shorter name needs only its own width), then the count's duration, then the count, then the name, leaving the cover alone; on a shared line it first leaves the room's open stretch (`ToolbarRoom::open_stretch`). A search in use cuts it further (`searching_name_fit`) so the tools keep their places. The name's tooltip shows only for a cut or hidden name, under the cell (above, it covered the tabs), none while the menu is open.

## Playlist Editing

`PlaylistEditState` for dirty detection. `View::PlaylistEditor` hosts two session kinds (`EditorSessionKind::{Tracks, Rules}`, `src/state/playlist_editor.rs`):
- **Tracks** — the ordered-track editor. Save via `handle_save_playlist_edits()`. Browsing panel cannot close during edit. Remove Duplicates (the edit-bar button and the row menu entry under Remove from Playlist, both `EditorMessage::RemoveDuplicates`) filters the WHOLE buffer through `nokkvi_data::utils::dedupe::duplicate_entry_ids` (first copy of each song id stays; an active search, the clicked row and the multi-selection never narrow it) and is staged like every edit until Save.
- **Rules** — the smart-playlist rules editor (`views/playlist_editor/rules_view.rs`; handlers `update/rules_editor.rs` + `.nsp` import `update/nsp_import.rs`; root msgs `Message::RulesEditor(RulesEditorMessage)` + `NspImportPicked`). The header import uploads without opening the editor, so it runs the editor's `refresh_delay_diagnostic` on the file first: an Error refuses the file, a Warning (server older than 0.64) toasts and imports. No browsing panel. The preview pane owns its own columns dropdown (`OpenMenu::CheckboxDropdownPreview`: no `View` variant, parallel to Similar). Editing-mode keys route through `rules_session_key_intercept` (see gotchas/hotkeys.md "Bare modifier/lock keydowns are dropped"). **Gate placement**: `handle_raw_key_event` runs it only with no root modal open and outside theater, and before any resolved action dispatches, so no SFX or toolbar arm fires first. A free-text `Refresh` row (per-playlist refresh delay) sits under `Limit` and renders when `caps.per_playlist_refresh_delay` or the rules already carry a delay; preview-draft bodies go through `SmartRules::to_preview_value` (via `RulesSessionUi::draft_preview_body`), which strips the delay, while Save keeps `to_value`. Save's conflict check compares `RulesBaseline` (name, comment, public, rules: what the PUT overwrites), never `updatedAt`: reading a smart playlist's tracks stamps it, and a public flip does not.

## Autoplay (UI)

The mode's backend is backend-queue.md "Autoplay"; the UI owns when to ask (`update/playback.rs`, state `Nokkvi.autoplay: state::AutoplayState`).

- **Level-triggered from the tick**: `PlaybackStateUpdate` carries `autoplay_runway` (`QueueManager::runway`) and `queue_ran_out_epoch`; `autoplay_tick` runs at the end of every `handle_playback_state_updated`, and the pure `AutoplayState::ask(&AutoplayGate, now)` decides (Repeat in effect is `PlaybackModes::repeat_in_effect`: off, or overridden by Consume). No queue mutation hooks it.
- **Outcomes** (`handle_autoplay_filled`, `now` a parameter): `Added` reloads the queue, no toast; `NothingFound` and a failure count toward `AUTOPLAY_MAX_RETRIES` and wait `AUTOPLAY_RETRY_SECS` (`NothingFound` toasts once per song); `NotNeeded` waits 2 s, counts nothing; a song change resets all three. A rejected session goes to `SessionExpired`.
- **Run-out resume**: the first ran-out count of a session is only adopted (the backend restarts it at 0 per login); a move with the mode on, queue mode and no Repeat in effect sets `resume_pending` and asks `autoplay_top_up(true)` at once unless a fill is in flight. A fill asked before the queue ended can answer before that tick: `Added` carries the count too (`ran_out`), so its batch plays and the tick asks for no second one (`takes_resume`; the count only moves up, a tick can be older than the batch). The next `Added` plays its `first_entry_id` through `resume_into_autoplay` (no `guard_play_action`: queue mode only, nothing to leave). A playing tick, `handle_stop` / `handle_play` / `handle_toggle_play`, `guard_play_action`, mode off and logout drop it (`forget_autoplay_resume`).
- **The row mark**: rows with `QueueSongUIViewData::autoplay` lead their artist line with `AUTOPLAY_ROW_MARK` (`slot_list_text_column_marked`); the playlist editor's rows always carry `false`.
- **Going off is one function**, `autoplay_went_off(persist)`: the toggle (bar, kebab, `a`, `nokkvi autoplay`) and the Settings row (`finish_general_setting`, keyed by `settings_row_turns_autoplay_off`) both call it; it resets the state (keeping a fill in flight) and runs `clear_pending_autoplay`, whose count supersedes the "Autoplay: Off" toast (`ToastState::supersede`). A batch landing after the off clears again. A config.toml hand edit does not run it.

