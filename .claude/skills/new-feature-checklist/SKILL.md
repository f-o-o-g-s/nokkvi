---
description: End-to-end wiring checklist for adding or extending any nokkvi feature — a new view, setting, hotkey, context-menu entry, playback/queue behavior, visualizer option, or API-backed capability. Invoke BEFORE writing code whenever a task adds or changes user-visible functionality, and re-check it before committing (its Verification section lists the CI gates).
---

# New Feature Checklist

Adding a new slot-list **view**? Follow [new-view.md](new-view.md) (ordered wiring steps) alongside this checklist.

## Data Layer
- [ ] Domain types in `data/src/types/` (iced-free)
- [ ] API endpoints in `data/src/services/api/`
- [ ] Service methods in `data/src/backend/`
- [ ] Persistence: redb (structured state) or TOML (user-editable config)
- [ ] **Saved state that belongs to one account** (several accounts are saved, and switching between them is one click): put it in the queue slot (`data/src/services/queue/slots.rs`) or give it an owner-checked writer beside the session's (`data/src/accounts.rs`); a new session-bound `Nokkvi` field is placed in `reset_session_state`'s pattern. State under a fixed key with no owner shows up in the next account
- [ ] Batch-aware actions: `BatchPayload` / `BatchItem` from `data/src/types/batch.rs`

## UI Layer
- [ ] State / Message / Action enums (TEA pattern)
- [ ] Update handler in `update/{name}.rs`, dispatch wired in `update/mod.rs`
- [ ] Async work bridged through `Nokkvi::shell_task` / `shell_spawn` (defined on the root impl in `src/main.rs`)
- [ ] Paginated loads route through `Nokkvi::load_paged::<T>` (`update/loader_target.rs`), which owns the `needs_fetch` gate and the `set_loading(true)` invariant; new paged entity types implement `LoaderTarget` there. `PaginatedFetch::from_common()` only bundles view/sort/search/filter params
- [ ] Artwork prefetch dispatched from `update/window.rs` if the view shows art
- [ ] Slot list wrapped in `wrap_with_scroll_indicator()`
- [ ] Multi-selection: `handle_slot_click()` + `evaluate_context_menu()` for batch resolution. For new slot-list views, wire the optional checkbox column via `wrap_with_select_column()` / `compose_header_with_select()` and add a `{view}_show_select` toggle

## Cross-Cutting
- [ ] **Cross-view sync**: star/rating/play-count changes propagate across views
- [ ] **Context menu**: `LibraryContextEntry` / `QueueContextEntry` / `StripContextEntry`. A library row-menu entry is one variant (its label in `library_entry_view`, whether it `takes_selection`), one arm in `views/row_menu.rs::row_action` and one in `handle_row_action`, for every view at once (ui-views.md "Context Menus & Toasts"); `update/tests/row_menus.rs` fails on an offered entry that does nothing. Menus are groups joined by `join_groups`: put the entry in the group it belongs to (plays now / adds / opens a panel / about the row / destructive last), and give it a per-lane test like `update/tests/mix_menu.rs`
- [ ] **Toasts**: `toast_success()` / `toast_error()` / `toast_warn()` / `toast_info()`
- [ ] **Hotkeys**: add a variant to the `define_hotkey_actions!` table in `data/src/types/hotkey_config/action.rs` (it emits the enum, `ALL` / `RESERVED` slices, default-binding, and TOML wire string from one declaration), and its saved name to `data/src/services/testdata/saved_names.toml`
- [ ] **MPRIS**: update `services/mpris.rs` for playback-related changes
- [ ] **CLI / IPC**: an externally-triggerable action gets a verb in the `define_commands!` macro (`src/update/ipc.rs` — emits `KNOWN_COMMANDS` + `CLI_ARGS`, re-exported as `IPC_*` from `update/mod.rs`) plus a row in the enforced verb-list test (`src/update/tests/ipc.rs`); the wire layer lives in `nokkvi-ipc/` and must stay iced-free
- [ ] **Scrobbling**: check `update/scrobbling.rs` for track-lifecycle hooks
- [ ] **Sort/Search**: extend `SortMode` (or `QueueSortMode`) and add its saved name to `data/src/services/testdata/saved_names.toml`; search is immediate (no debounce)
- [ ] **Settings**: every General / Interface / Playback / Visualizer knob is one `define_settings!` entry in `data/src/services/settings_tables/` — the schema row emits the dispatch arm, the persistence round-trips, and (via `ui_meta`) the UI row, which resets to the shipped value with no default written in the row (details in `.claude/rules/settings-view.md`). A field taken OUT of `TomlSettings`, `TomlViewPreferences`, `VisualizerConfig` or the hotkey table gets a `config_format::KEY_CHANGES` row in the same commit, or it stays in every config.toml that has it; a default that CHANGES moves in the schema row only, never in `TomlSettings::default()`, or it changes for everyone who never touched the setting (gotchas/config.md). Theme / Hotkey items and the visualizer color sections still build by hand in `views/settings/items_*.rs` using `SettingMeta::new(key, label, category).with_subtitle(...)` (subtitle is optional). New settings rows get curated search synonyms in `data/src/utils/setting_keywords.rs::keywords_for` so the fuzzy settings search finds them by alias terms — this is **enforced** by `every_settings_row_has_search_keywords` in `src/views/settings/search_coverage_tests.rs`, which fails the build on an unkeyworded row (a ToggleSet's synonyms go on the PARENT sentinel key, since search never sees the inner field keys). Keep `category` a short section name and put prose in `.with_subtitle(...)` — `category` is never rendered, only searched
- [ ] **Numeric settings get one range constant**: an `Int` / `Float` knob declares its `_MIN` / `_MAX` once (`data/src/types/player_settings/`), and the setter clamp, the slider's `min` / `max`, and `PersistedPlayerSettings::validate` (which clamps hand-edited config.toml values on load) all read it. `every_numeric_setting_is_clamped_on_load` fails until the new `[settings]` key is listed in its `ranges()` and clamped in `validate`.
- [ ] **Config write routing**: settings → `ConfigKey::AppScalar` / `Theme` / `ThemeArrayEntry` (typed dispatch in `config_writer.rs`). Sentinel pseudo-keys (logout, restore-defaults, the ListenBrainz/Last.fm credential actions) route through `SentinelKind` in `views/settings/sentinel.rs`
- [ ] **Pre-play hook**: a queue-replacing play goes through `queue_play_task` (or `play_batch_task` / `play_batch_in_place_task`), which run `guard_play_action()` + `enter_new_playback_context()` and hand radio mode back on failure; Enter on a new kind of library row goes through `activate_row_task` (it owns the add / Append & Play / replace choice; ui-views.md "Enter on a row"); any other play calls `guard_play_action()` itself (it transitions radio playback → queue mode; never blocks). Never both: a second guard call makes the builder's play look like it didn't leave the station
- [ ] **Common actions**: a library view's action enum carries `Common(CommonViewAction)` (search, sort, refresh, Center on Playing, link jumps) and `Row(RowAction)` (row menus, Shift+A); its root handler runs each in one arm
- [ ] **Pane layout**: a view can be on screen in a pane while another has the keyboard. Ask `view_on_screen(view)` for "is it drawn" and keep `current_view` for "which list do the keys steer"; after a queue-replacing play send `NavigationMessage::QueueAfterPlay`. The player bar, the top nav and the sidebar can be docked on another window edge or on a pane: anything placed relative to them asks `chrome_rect` / `bottom_chrome_span` / `bottom_chrome_reserve` / `side_nav_inset` + `side_nav_right_inset`, never "the bar is at the bottom" or "the sidebar is on the left" (`.claude/rules/ui-layout.md`, `ui-layout-bars.md`)
- [ ] **Root modal**: a new overlay modal is an `ActiveModal` variant (`update/modals.rs`) with a place in `ActiveModal::STACK` (top to bottom; the order is a UX decision) and in `stack_order_is_pinned`. The exhaustive matches then ask for its open state, overlay, Close, logout discard, keys and list routing — anything else that needs to know which modal is open reads `top_modal()` / `modal_is_open()`
- [ ] **Single-active overlay menu**: hamburger / kebab / dropdown / context menus bubble `Message::SetOpenMenu(Some(OpenMenu::…))` instead of owning local `is_open` state
- [ ] **Icons**: a three-part change — the Lucide SVG in `assets/icons/` (the path code references; `build.rs` registers both icon dirs, no manual `const`/match edits), its Phosphor counterpart in `assets/icons-phosphor/` (Phosphor is the default set), and a `NAME_MAP` row in `src/embedded_svg.rs` mapping the Lucide stem to the Phosphor file; the `icon_name_map_*` tests enforce all three. A path referenced in code but missing on disk falls back to `play.svg` — `cargo test --bin nokkvi -- embedded_svg` catches it

## Verification
- [ ] **TDD**: write the tests *before* the handler (`update/tests/{area}.rs` or the per-area `tests_*.rs` siblings) and see each fail once. They check what the handler sends on or asks the backend for as well as its state (`.claude/rules/tests-handlers.md`); a new control gets a click test of the message it sends (`.claude/rules/tests-widgets.md`)
- [ ] **All four CI gates clean** (CI fails any of them): `cargo +nightly fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo build --release`
- [ ] **Changelog**: one to three bullets for the whole feature under `## [Unreleased]` in `CHANGELOG.md`, only what a user would notice (`package` skill § 1; the `/commit` skill refreshes it in the same commit; `docs-changelog-sync.yml` rebuilds the docs site on CHANGELOG changes)
- [ ] Manual: happy path + edge cases + stable widget tree (root widget type unchanged across renders)
