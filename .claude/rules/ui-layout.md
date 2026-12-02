---
paths:
  - "src/layout_view.rs"
  - "src/update/layout.rs"
  - "src/state/layout.rs"
  - "src/update/tests/layout.rs"
  - "src/widgets/press_first.rs"
  - "data/src/types/pane_layout.rs"
  - "src/app_view.rs"
  - "src/update/{navigation,browsing_panel,window}.rs"
---

# Pane Layout (the editable window)

The content area (under the top chrome, above the player bar, right of the side nav) is either one view, as it always was, or an iced `pane_grid` of panels. Chrome (nav bars, strip, player bar) is not part of it. Files: `data/src/types/pane_layout.rs` (the persisted tree, its spec, the presets, the invariants), `src/state/layout.rs` (`LayoutState`: the `pane_grid::State<PanelKind>`, `main_view`, the editor's flags), `src/update/layout.rs` (geometry, visibility, focus, the editor's handlers), `src/layout_view.rs` (the grid, the edit banner, title bars, the empty-pane picker).

## Model

- Leaves are `PanelKind`: `Main` (exactly one; follows the nav tabs; cannot be closed or replaced), `View(PaneView)` (a pinned view, each at most once), `NowPlaying` (at most once), `Empty` (draws a picker, any number). At least one view stays unpinned so Main has one to show. `PaneLayout::sanitized` enforces all of it on anything read from disk, `PaneLayout::can_place` answers for the editor. At most `MAX_PANES`.
- **Each view at most once is what makes this cheap**: every page and library buffer is still one field on `Nokkvi`. A second copy of a view needs per-instance page state, buffers and message ids. Don't add a path that draws a page twice.
- The default layout (Main alone) renders through the old single-view path (`layout_active()` is false): artwork bleed, the lowered player bar, the split view as before. Settings and the playlist editor always fill the content area over the panes, and so does the focused view in a window too small for them (`layout_fits`).
- Saved as ONE string, `settings.pane_layout` (`row(60, main, col(50, now-playing, queue))`, empty for the default), written by `persist_pane_layout` and read by `pane_layout_setting_loaded`. Both measure against `LayoutState::saved_spec` (what the store is known to hold: the last load's value or the last save's), never `settings.pane_layout`, which every settings load replaces wholesale. A load is news when it differs from `saved_spec`; one carrying the value the last save replaced, within `STALE_LOAD_WINDOW` of that save, is a load that was already on its way and is ignored (`superseded`), while the same value later is a hand edit and applies. Ratios are rounded to a tenth of a percent (`round_ratio`) so the spec reads back as itself. The parser refuses splits nested deeper than `MAX_PANES` before it recurses into them (a config.toml line is read at every launch).

## `current_view` is focus; `view_on_screen` is visibility

- `current_view` keeps meaning "the view the keyboard steers". With panes up that is the focused pane's view. `layout.main_view` is what the main pane shows (never a pinned view, Settings or the editor); `sync_main_view` keeps it in step and runs wherever `current_view` or the panes change.
- `switch_view_inner(v)`: a pinned `v` only takes the keyboard; any other view opens in the main pane. A press in a pane focuses its view (`LayoutMessage::PaneClicked` → `focus_view`, none of a switch's unmount work). `LayoutMessage::FocusNeighbour` (Ctrl+Arrow) steps to the next pane that shows a view.
- **A press focuses BEFORE the pressed widget's message is handled**: each pane's body sits in `PressFirst` (`widgets/press_first.rs`), which publishes ahead of its child. `mouse_area` and `pane_grid::on_click` publish after, and the row's handler would then read the old `current_view`.
- **Ask `view_on_screen(view)` / `views_on_screen()` for "is it drawn"**, never `current_view == view`: the lyrics surface, MilkDrop, Harbour's scene, auto-follow, `panel_art_steered` (so the centred asks too), the library-scope reload, the stale-cover reload, `split_view_active`. `now_playing_panel_on_screen()` is the panel's twin. Both are false behind Settings; Theater Mode is still the caller's to check.
- **After a play, send `NavigationMessage::QueueAfterPlay`**, not `SwitchView(Queue)`: with the queue in a pane beside the view the play came from, the keyboard stays and the queue reloads.
- What comes on screen must load: `came_on_screen_task(before, skip)` runs `view_entered_task` for every view that was not on screen in `before` (an `on_screen()` snapshot) and warms a Now Playing panel that appeared (full-size cover, lyrics). Its callers are every route that uncovers panes: a layout change (`pane_layout_changed`), a view switch (leaving Settings), a window resize (`layout_fits` flipping), a settings load (the nav layout, the strip and rounded corners resize the content area; the snapshot is taken at the top of `handle_player_settings_loaded`), the browsing panel closing (a zoomed split view), a session start. A new route calls it too.
- What leaves the screen must stop: `stop_work_on_hidden_lists` ends a roulette spin, a find-and-expand chain and its top-pin when their list is no longer on screen. A view switch and `pane_layout_changed` call it; a spin or chain in a pane that stays on screen keeps going, and its artwork prefetch names its own view (`prefetch_view_artwork(view)`, never "the current view's").
- `settle_pane_layout` runs after EVERY root message (beside `resync_slot_counts`) and holds the two invariants no single route can: the browsing panel never sits on a tab whose view has a pane (the panes can come back under a tab picked while they were off screen), and no pane stays carried (`dragging`) once its grid is not drawn.
- The pane-focus keys default to Ctrl+Arrow: `handle_raw_key_event` drops them when a text field captured the chord (a word jump in a search box), and in Theater Mode they pass through to a handler that moves nothing (Ctrl+Arrow did nothing there before it had a binding).

## Geometry

- `LayoutState::regions(size)` is `Node::pane_regions(PANE_SPACING, PANE_MIN_SIZE, size)`, the call the widget lays out with, over `layout_grid_size()` (the content area less the edit banner). Nothing else computes a pane's rectangle.
- A page is sized by `view_box(view)` → `PaneBox { width, height }`. `height` is a VIRTUAL window height (the pane's own height plus the docked chrome), because the slot-list arithmetic subtracts that chrome itself; `library_page_chrome`, `queue_pane_width` / `queue_pane_height` and `resync_slot_counts` all read it, so stored slot counts equal rendered ones. While the editor is open a pane's body is its region less `PANE_TITLE_HEIGHT`.
- The gap between panes (`PANE_SPACING`) is the divider's whole grab strip (`on_resize(0.0, ..)`): leeway would reach into a pane's scrollbar. A drag step resizes at once and is saved by its settle timer (`RESIZE_SETTLE`, `LayoutMessage::ResizeSettled`).
- Window-level layers that hang off a cover stop at the pane: `reflection_spill_floor` reads `over_cover_pane_floor`.

## The browsing panel and the queue's panel

- The Ctrl+E browsing panel splits whatever pane the queue is in, where that pane is at least `SPLIT_IN_PANE_MIN_WIDTH` wide (`queue_pane_fits_split`). In a narrower one the split view takes the whole content area while the queue has the keyboard (`split_zoomed`, a term of `layout_active`), and the panel closes when the keyboard leaves the queue (`close_zoomed_split`), so a later click on the queue's pane shows the panes. `split_view_active` and `queue_pane_width` both read the same test: the queue is sized for sharing only where the split is drawn. Its library tabs leave out a view that is on screen in a pane (`browsing_tab_allowed`), `reconcile_browsing_tab` moves it off one that just got a pane, and a jump lands in it only from the queue and onto a tab it may show (`jump_lands_in_browsing_pane`).
- Only the panel's own tab turns a play into an add: `library_play_adds_to_queue(view)`, `redirect_play_to_queue_in_browsing_panel(view, ..)` and `play_selection_task(view, ..)` take the view the action came from.
- The Now Playing panel is the queue's artwork panel in a pane of its own (`now_playing_panel(false)`, Theater Mode's panel with `true`): while it is on screen the queue draws no artwork column (`QueueChromeInputs::show_artwork`).
- **Cover, Visualizer and Lyrics are Now Playing's layers as panels of their own** (`PanelKind::{Cover, Visualizer, Lyrics}`, `PlayingSurface`): `playing_panel(surface)` is the one builder for Theater Mode, Now Playing and the three, and each layer draws in ONE place. The lyrics go to the Lyrics panel, else Now Playing, else the queue's artwork panel (`lyrics_host`, `playing_lyrics`, `lyrics_yields`); the visualizer to the Visualizer panel first (`over_cover_host`), which also takes a Bars or Lines placed in the bottom band (`visualizer_slots`, read by both render sites and the boat) and draws at the pane's full height. The queue draws no artwork beside a Now Playing or Cover panel (`playing_cover_panel_on_screen`). `surface_cover` picks each surface's picture: the Lyrics panel shows only the frosted cover, and keeps it in MilkDrop mode unless one panel draws both layers (`lyrics_share_the_visualizer`). An empty Visualizer or Lyrics pane says why (`playing_panel_hint`). Each panel has its own menu id (`ContextMenuId::LayoutPanel`).
- **One panel draws the over-cover visualizer**: the visualizer pipeline and the MilkDrop renderer each hold one state, and iced runs every `prepare` before any `render`, so two panels drawing them in one frame overwrite each other's targets. With panes up the host is the Now Playing panel, else the queue, else Radios (`over_cover_host`); the three call `over_cover_overlays_for(host)` and get nothing when another one hosts. `over_cover_pane_floor` follows the same host.
- **Rows drag from a library pane into the queue**: with the queue on screen in a pane, a press on a row of a Songs / Albums / Artists / Genres pane arms the cross-pane drag as the browsing panel's tab does (`hovered_drag_source`, `CrossPaneDragUi::source`, read back through `drag_source()`), and the drop runs that view's `AddCenterToQueue` at the hovered queue slot.

## The editor

Ctrl+L, the app menu's Edit Layout…, `nokkvi layout edit`: `layout.editing` shows the banner (presets, Done) and a title bar on every pane (split right / down, choose another panel, close; the empty stretch drags the pane). The grid keeps one shape open or closed: a banner slot and a zero-high title bar while closed, so toggling rebuilds no pane's widgets. A carried pane draws as a slab (`LayoutState::dragging`): `pane_grid` clips the carried pane to a box anchored at the grab point. Every structural edit goes through `pane_layout_changed` (menus closed, reveal locks cleared, `sync_main_view`, slot counts, save, loads).

## Adding a panel

A new leaf is a `PanelKind` variant (key, label, `from_key`, `repeats`), an icon in `layout_view::panel_icon`, an arm in `panel_content`, and a place in `picker_kinds`. A new pinnable view is a `PaneView` variant plus both directions of `state::layout::{view_of, pane_view_of}`.
