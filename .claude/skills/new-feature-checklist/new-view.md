# Add a New View

Steps to add a new slot-list-based view, in order. Supporting file of the `new-feature-checklist` skill — run the checklist's Cross-Cutting and Verification sections too.

1. Create `src/views/{name}.rs` (or `src/views/{name}/mod.rs` for complex views) with:
   - `{Name}Page` struct with `common: SlotListPageState`
   - `{Name}Message` enum (slot-list navigation variants)
   - `{Name}Action` enum with `None` at minimum
   - `update()` returning `(Task<{Name}Message>, {Name}Action)`
   - `view()` taking the ViewData struct by value — it is itself a struct of `&'a` borrows: `pub fn view<'a>(&'a self, data: {Name}ViewData<'a>) -> Element<'a, {Name}Message>`

2. Add to `src/views/mod.rs`:
   - Module declaration + re-exports
   - Search ID constant `{NAME}_SEARCH_ID`

   And in the view's own module file (the trait lives in `src/views/mod.rs`; the impls live with each view):
   - Explicit `impl super::ViewPage for {Name}Page` (pattern: `src/views/albums/mod.rs`)
   - `Common(crate::views::CommonViewAction)` and `Row(crate::views::RowAction)` variants on the Action enum if the view searches, sorts or has row menus; the root handler gives each one arm (`handle_common_view_action`, `handle_row_action`). `impl_expansion_update!` builds them from its `common:` and `row:` carriers

3. Add `{name}_page: views::{Name}Page` to `Nokkvi` in `src/main.rs`. If the view is a top-level destination, also add a `View` variant, an arm in `View::ordinal` and its place in `View::ALL` (the arm finds the view there as the code compiles, so a view left out of the list stops the build), then decide its start-view eligibility in `View::start_view_option()` — the exhaustive match forces the call. Eligible views additionally need their name added to the `general.start_view` options in `data/src/services/settings_tables/general.rs` (iced-free, can't see `View`); the `view_metadata_tests` drift guard in `src/main.rs` pins the two lists together. Also opt the variant in or out of the IPC `switch-view` verb via `ipc_switchable` in `src/update/ipc.rs` — the wire-name parser, its error listing and the `--help` row all derive from `View::ALL` (via `switchable_view_names()`), so a `view_name` entry plus the opt-in is all it takes. The remaining `match`es over `View` (get-info / star-rating hotkeys, seek-settled artwork dispatch, roulette settle, view_page lookup) are exhaustive on purpose: the compiler walks you through each placement decision — keep them wildcard-free.

4. Add `Message::{Name}({Name}Message)` to `src/app_message.rs`.

5. Wire root dispatch in `src/update/mod.rs`:
   - Route `Message::{Name}(msg)` through the `dispatch_view_with_seek!` macro to a `handle_{name}` method (pattern: the `Message::Albums` arm), naming the view's `SlotList(ScrollSeek)` variant
   - Register the message type with `impl_view_chrome!({Name}Message { ... })` in `src/update/chrome.rs` and start `handle_{name}` with the mandatory prologue `dispatch_view_chrome(self, &msg, View::{Name})` (see `src/update/albums.rs::handle_albums`). This prologue carries the shared SetOpenMenu/roulette/SFX/artwork-drag handling — skipping it compiles fine but silently drops that chrome for the new view
   - In `handle_{name}`, map the `{Name}Action` returned by the page's `update()` to side effects

6. If the view has a paginated/async loader, add a typed loader inbox (see Albums/Songs/Artists/Genres/Playlists/Queue):
   - Define `{Name}LoaderMessage` in `src/app_message.rs` with `Loaded { ... }` / `PageLoaded(result, total_count)` variants for each loader result shape
   - Add `Message::{Name}Loader({Name}LoaderMessage)` to the root `Message`
   - Route in `src/update/mod.rs`: `Message::{Name}Loader(msg) => self.dispatch_{name}_loader(msg)`
   - Implement `dispatch_{name}_loader(msg)` in `src/update/{name}.rs`. Loader closures inside `shell_task(...)` construct `Message::{Name}Loader({Name}LoaderMessage::Loaded { ... })` instead of view-side variants, keeping the page's `{Name}Message` enum focused on user-driven UI events.
   - For the actual paged-fetch dispatch, implement `LoaderTarget` for a `{Name}Target` in `src/update/loader_target.rs` (`page_common`, `sort_mode_to_api`, buffer/artwork accessors) and call `self.load_paged::<{Name}Target>(...)` from your page handler — the page-fetch closure is passed at the call site, deliberately not threaded through the trait. Avoid hand-writing a `set_loading(true)` + defensive-gate + `shell_task` body — the shared `load_paged` body owns that invariant.

7. Render the page in `src/app_view.rs`, and size its stored slot count from the chrome it renders:
   - Add a `LibraryPage` variant and list it in `LibraryPage::ALL` and in `all_slot_list_commons_mut` (`src/update/navigation.rs`). `library_pages_and_the_queue_cover_every_pooled_page` pins the two lists together, and the exhaustive matches in `library_page_common{,_mut}`, `library_page_in_browsing_pane`, and `library_page_chrome` walk you through the page's pane, header menus, and select flag.
   - Give `{Name}ViewData` a `chrome: SlotListChrome` built from `self.library_page_chrome(LibraryPage::{Name})`, with `window_width` / `window_height` taken from its pane size. The view reads `data.chrome` for the header's `collapsed`, the select-all bar, `slot_list_chrome` (`chrome.height()`), and `with_dynamic_slots(data.window_height, data.chrome.effective())`. `resync_slot_counts` sizes the stored count from the same call, which keeps drags, find-and-expand, and the scrollbar thumb on the rendered rows.

8. Create the data/action handler at `src/update/{name}.rs`. For paginated loads always go through `load_paged` (step 6): `PaginatedFetch::from_common()` (`src/update/components/mod.rs`) only bundles view/sort/search/filter params — the needs_fetch duplicate-dispatch gate and the `set_loading(true)` invariant live in `Nokkvi::load_paged` (`src/update/loader_target.rs`).

9. If the view shows artwork, add an arm to the per-view match in `prefetch_view_artwork(view)` (`src/update/window.rs`, centralized) using the shared task builders in `src/update/components/artwork_prefetch.rs`.

10. Wrap the slot list in `wrap_with_scroll_indicator()` (`widgets/scroll_indicator.rs`).

11. Context menu: wrap rows in `context_menu()` with `LibraryContextEntry` entries. In `update`, map the clicked row to a `views::row_menu::MenuRow`, read the targets with `SlotListPageState::menu_targets(clicked, entry)` and hand `row_action(entry, row, &targets)` up as `XAction::Row` (`src/views/songs/update.rs` is the shortest example); only an entry no other view offers gets an action of its own. Add the view to the fixtures in `update/tests/row_menus.rs`.

12. Multi-selection: route clicks through `handle_slot_click()`; clear the selection before dispatching a batch (`clear_selection_indices_only()` ahead of `play_selection_task`, as `AlbumsAction::PlaySelection` in `src/update/albums.rs` does; `menu_targets()` clears as it resolves a row menu's batch). Add an opt-in checkbox column via `wrap_with_select_column()` + `compose_header_with_select()` (`widgets/slot_list.rs`) and a `{view}_show_select` flag in `ViewColumns` (`data/src/types/view_columns.rs` — shared by `LivePlayerSettings` / `PersistedPlayerSettings` / `TomlSettings` via their `view_columns` member) so the columns dropdown can toggle it. Every new `ViewColumns` field also gets declared in the `view_columns:` fields list of the consolidated `define_settings!` invocation in `data/src/services/settings_tables/columns.rs` — its exhaustive destructure turns an omission into a compile error (settings system: `.claude/rules/settings-view.md`; the per-view `define_view_columns!` dropdown side: `.claude/rules/ui-views-header.md`).

13. Toasts: `toast_success()` / `toast_error()` / `toast_warn()` / `toast_info()`.

14. Browsing panel: add a `BrowsingView` variant in `views/browsing_panel.rs` if the view should appear in split-view; wire lazy data load.

15. Icons: adding one is a three-part change — the Lucide SVG in `assets/icons/` (the path code references; build.rs registers both icon dirs automatically), its Phosphor counterpart in `assets/icons-phosphor/`, and a `NAME_MAP` row in `src/embedded_svg.rs` mapping the Lucide stem to the Phosphor file. The `icon_name_map_*` tests enforce all three (Phosphor is the default set). Details: `.claude/rules/widgets-icons.md`.

16. Verify:
    - `cargo +nightly fmt --all -- --check`
    - `cargo clippy --workspace --all-targets -- -D warnings`
    - `cargo test --workspace` (bare `cargo test` runs only the root crate and would skip the data-crate tests touched in step 12)
    - Slot navigation (↑/↓, focus, center activation)
    - Search filtering (immediate, no debounce)
    - Context menu (every entry functional)
    - Multi-selection (Ctrl+click, Shift+click range, batch actions)
    - Scroll indicator on long lists

17. The pane layout (`.claude/rules/ui-layout.md`): a view that may be pinned to a pane gets a `PaneView` variant (`data/src/types/pane_layout.rs`, with its `ordinal` arm and place in `PaneView::ALL`), a place in `MAIN_VIEW_FALLBACKS` and both directions of `view_of` / `pane_view_of` (`src/state/layout.rs`), an arm in `Nokkvi::page_content` and `view_entered_task`, and an icon in `layout_view::panel_icon`. Size the page from `view_box(view)` (through `library_page_chrome`), never the window, and ask `view_on_screen(view)` where you mean "is it drawn".
18. The scrolling list (`.claude/rules/ui-list.md`, `ui-library-lists.md`): a view that can also be drawn as a list gets a `LibraryList` entry (`data/src/types/library_lists.rs`: its badge under Show as a List), columns of its own (`define_list_columns!`, `data/src/types/list_columns.rs`), an `impl ListTarget` beside its handlers with an arm in `with_list_target!` and a place in `LISTS` (`src/update/list_target.rs`), and the layout button and columns menu from `ViewData.list` (`src/views/list_menu.rs`). Its rows go in a module beside the slots': `src/views/albums/list.rs` for rows that open, `src/views/radios_list.rs` for rows that don't. A new install starts with it as a list (`library_lists` ships with every entry); for whoever has a config.toml it stays slots, as its name is not in their list.
