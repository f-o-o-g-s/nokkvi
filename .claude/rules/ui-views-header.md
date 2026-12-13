---
paths:
  - "src/widgets/{view_header,search_bar,tail_row,slot_list_page,sizes,checkbox_dropdown}.rs"
  - "src/theme/ui_mode.rs"
  - "src/update/hotkeys/navigation.rs"
  - "src/update/tests/{autohide_toolbar,window}.rs"
  - "data/src/types/view_columns.rs"
  - "data/src/services/settings_tables/columns.rs"
  - "src/views/song_list_pane.rs"
---

# View Header: Toolbar Styles & Column Visibility

Every view's unmount edges reset the toolbar's reveal locks, and a header control is sized by `header_icon_cell`: ui-views.md "Toolbar reveal locks".

## Auto-hide toolbar

Off by default (Interface → Slot List, `settings.autohide_toolbar`): the view-header toolbar collapses to a thin strip until revealed. Reveal state lives on `SlotListPageState` (`toolbar_hovered`, `toolbar_dropdown_open`, `toolbar_reveal_until` from `reveal_toolbar()`'s 2.5 s hotkey window, `window_focused`), resolved at render time by `toolbar_revealed(autohide)`; `toolbar_collapsed(autohide, column_dropdown_open)` is the one collapse rule. A non-empty search keeps the toolbar open. Every transient reveal (hover, an open dropdown, the hotkey timer, a focused empty search, the columns dropdown) is gated on `window_focused`, because Wayland stops delivering the clearing `on_exit` / blur events to an unfocused surface. Center on Playing (Shift+C) only scrolls: it never calls `reveal_toolbar()`. The `Toolbar*` `SlotListPageMessage` variants land through `set_toolbar_hovered()` / `set_toolbar_dropdown_open()` in both `SlotListPageState::handle()` and `impl_expansion_update!`. Window unfocus also drops search focus where the box unmounts (`clear_all_search_input_focus()`) and closes every dropdown anchored on the header (`OpenMenu::anchor()` is `MenuAnchor::Header`). The collapse animation redraws on `PlaybackMessage::Tick`: keep that tick ungated on playback (`Nokkvi::tick_interval` only slows it, to `TICK_IDLE`).

## Compact toolbar

Interface → Slot List → Toolbar Style (`settings.toolbar_style`, `theme::is_toolbar_compact()`; Full is the default). Every `view_header` is a one-line strip (`view_header::compact_toolbar`) that carries the controls itself: the sort name opens the sort menu, the icons are the buttons, and the stretch before the count is the search field (`search_bar::compact_search_bar`, always mounted, so `/` and a click focus it with nothing to reveal). It is ONE height whatever the pointer, a key or a search does (`view_header_chrome()` and `collapsed_view_header_chrome()` both return the strip's height), so the rows never move. Sideways it gives way only on a narrow strip: a focused or filled search field that would get under `COMPACT_SEARCH_ROOMY_W` leaves the controls out and keeps the count (`TailRow::lead_yields`); a resting field needs only `COMPACT_SEARCH_IDLE_W` for the count to stay (`tail_row::resting_width`: wider, its hover cut the placeholder mid-word); a strip too narrow for the whole count shows the count without its duration (`TailRow::short_tail`). A lead that yields rebuilds its widget tree on that edge, and `/` closes a dropdown hanging from the header (`close_header_menu` in `handle_focus_search`): a sort menu or columns dropdown left open would vanish with its trigger and come back open with the controls. None of the auto-hide machinery applies (Settings hides those rows), and `queue_chrome_inputs` reports `toolbar_collapsed` so the queue builds its playlist identity at the strip's size and never opens the hover detail block, which would change the height. The style is global, Harbour's and Similar's headers included. A test that needs the style on takes `THEME_MODE_LOCK` and puts Full back (`reset_atomics` in `update/tests/window.rs`); prefer testing the pure pieces (`compact_toolbar`, `compact_toolbar_width`, `tail_row::split`).

## Column Visibility

Column toggles use `checkbox_dropdown`, wrapped per view by `view_columns_dropdown` (widgets-overlays.md). Similar and the rules-editor preview have no `View` variant, so they open their own `OpenMenu::CheckboxDropdownSimilar` / `CheckboxDropdownPreview`. The flags live on `ViewColumns` (`data/src/types/view_columns.rs`; its module doc holds the flat wire format). Each `define_view_columns!` entry (`views/mod.rs`) is `Variant("Label"): field = default [=> setter @ settings_field]`; declaration order is the dropdown order and the labels live there, so views pass `column_visibility.dropdown_entries()`, never a hand-written list (`queue_and_songs_dropdown_order_is_pinned`). Stars hide responsively rather than per mode. Playlists' Stars and Love columns show only where the server stars playlists (`playlists_stars_visible` / `playlists_love_visible`, Navidrome 0.64+).

- **Multi-select column** (`{view}_show_select`): a per-row checkbox plus a tri-state select-all bar through `wrap_with_select_column()` / `compose_header_with_select()` (`widgets/slot_list.rs`); the checkbox mirrors `selected_indices` however membership was set.
- **Genre column** (Queue): stacks under the album when both show, and takes the album slot at album-size font when album is hidden. It auto-shows only under an APPLIED Genre sort, as the plays column does under MostPlayed; an unsorted queue's remembered mode never auto-shows either (`genre_column_visible` / `plays_column_visible` take `Option<QueueSortMode>`, `None` when unsorted).
