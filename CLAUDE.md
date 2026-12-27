# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project

Nokkvi is a native Rust/Iced desktop client for Navidrome music servers. **Linux-only** (built/tested on Arch + Wayland/Hyprland with PipeWire). The codebase is AI-generated and AI-maintained — the human owner directs and tests but does not write code.

A community macOS fork ([snusxd/nokkvi-macos](https://github.com/snusxd/nokkvi-macos)) builds on this tree. The `cfg(target_os = ...)` gates and the non-Linux branches behind them (the MPRIS, tray and notification startup in `src/main.rs`, `opener_command`, the state-dir fallback in `data/src/utils/paths.rs`, `src/process_liveness.rs`, the PipeWire-only sink parameters) are there to keep its diff small (PR #16). Nothing here builds or tests them: keep them through cleanups and refactors, and send macOS-only features to the fork.

## Common commands

```bash
cargo build                                  # debug build
cargo build --release                        # release build → target/release/nokkvi
cargo test --workspace                       # all tests (bare `cargo test` runs only the root crate)
cargo test -p nokkvi <name_substring>        # single test in UI crate
cargo test -p nokkvi-data <name_substring>   # single test in data crate
cargo test --bin nokkvi -- embedded_svg      # icon-registration test (silently fails otherwise — see "Gotchas")
cargo clippy --workspace --all-targets -- -D warnings    # lint with CI strictness (zero warnings allowed)
cargo +nightly fmt --all                     # format (NIGHTLY rustfmt required — see rustfmt.toml)
cargo +nightly fmt --all -- --check          # format check
```

CI runs all four checks (fmt-check / clippy `-D warnings` / test / release build) on the latest unpinned stable + nightly, so a stale local toolchain can pass here and fail there (`/package` runs `rustup update stable nightly`). All must pass before merging. CI compiles the tests without debug info; `test-order.yml` runs them weekly in a random order (red there: a test leans on another; its seed repeats the order). Neither had run on GitHub by 2026-12-26. `rustfmt.toml` uses unstable features (`imports_granularity = "Crate"`, `group_imports = "StdExternalCrate"`), which is why nightly is required. A separate Security audit workflow (`.github/workflows/audit.yml`) runs `cargo audit` against `Cargo.lock` when a Cargo manifest or the lockfile changes, daily, and ahead of every release build. It fails only on RustSec vulnerabilities and matches only crates.io packages, so the lockfile's `git+` sources (iced, ojodrop, the patched `wgpu-core` and the other git pins) go unaudited.

System dependencies (Arch): `pacman -S pipewire alsa-lib fontconfig pkgconf cmake clang`. The audio engine links against `libpipewire-0.3` at build time; `clang` provides the libclang that `bindgen` loads to generate the `pipewire-sys` / `libspa-sys` bindings (build-only); `cmake` is used to compile the bundled libopus shipped with `symphonia-adapter-libopus` (Symphonia 0.6 ships no native Opus decoder — see GH#3).

Per-user data follows the XDG Base Directory Specification, split across four roots: `~/.config/nokkvi/` for editable configuration (`config.toml`, `themes/`, `sfx/`, `milkdrop/`), `~/.local/state/nokkvi/` for runtime state (`app.redb`, `nokkvi.log`), `~/.local/share/nokkvi/lyrics/` for the lyrics store, and `~/.cache/nokkvi/` for MPRIS cover art, the Waveform seek bar's per-song envelopes (`waveforms/`) and the AutoEq headphone list + downloaded profiles (`autoeq/`, written only once the user opens the EQ's AutoEq search). The log file is truncated on every launch. A one-time migration (`migrate_to_state_dir()`, run from `main()`) moves the legacy in-config `app.redb` to the state dir on first run. Test builds (without `--release`) keep all four roots under a per-process temp dir instead (`paths::TEST_DIRS`, code-standards.md "Tests run on empty app dirs"), so `cargo test` never reads or writes any of it.

## Workspace layout

Three crates:

| Crate | Path | Role |
|-------|------|------|
| `nokkvi` | `src/` | Iced UI: views, widgets, update handlers, subscriptions, theme. Depends on `nokkvi-data` + `nokkvi-ipc`. |
| `nokkvi-data` | `data/` | **Iced-free** backend: domain types, audio engine, Subsonic/Navidrome API client, persistence, services. |
| `nokkvi-ipc` | `nokkvi-ipc/` | **Iced-free** wire layer for the `nokkvi <verb>` CLI control path (unix socket, per-PID paths). Linked by the fork-before-iced client and the UI's iced subscription. |

Entry points: `src/main.rs` (Iced app + `Nokkvi` root state), `src/app_message.rs` (root `Message` + `OpenMenu` enums), `src/update/mod.rs` (central dispatcher), `data/src/backend/app_service.rs` (`AppService` backend orchestrator). Saved accounts and switching between them: `data/src/accounts.rs` (the store) and `src/update/accounts.rs` (a switch is the session teardown with the tokens parked, then the resume a launch runs). The pane layout (the content area as a grid of panels: the main view plus views pinned around it): `data/src/types/pane_layout.rs`, `src/update/layout.rs`, `src/layout_view.rs`.

`reference-*/` directories are external repos cloned for reference (iced, symphonia, feishin, rmpc, navidrome, lucide icons, pipewire, rodio, etc.). They are **not** project code — do not edit them, but read freely. `target/`, `.venv/`, `tmp/`, `local/` are also non-project.

## Architecture: The Elm Architecture (TEA)

Every view follows this pattern — do not deviate:

```rust
pub struct AlbumsPage { common: SlotListPageState, /* ... */ }
pub enum AlbumsMessage { SlotList(SlotListPageMessage), /* ... */ }
pub enum AlbumsAction { PlayAlbum(String, bool), None }  // (album_id, force_shuffle)
fn update(&mut self, msg: AlbumsMessage) -> (Task<AlbumsMessage>, AlbumsAction);
fn view<'a>(&'a self, data: AlbumsViewData<'a>) -> Element<'a, AlbumsMessage>;  // pure
```

`view()` is pure and receives a `{Name}ViewData` struct that **borrows** app state (`&'a` references, not clones). The root `Nokkvi::update` dispatches `Message::Albums(msg)` to the page, then handles the returned `AlbumsAction` for side effects (toasts, AppService calls, navigation).

Key shared infrastructure:
- `ViewPage` trait (`views/mod.rs`) — explicit `impl` per view, no macro. `Nokkvi` exposes pane-aware `current_view_page{,_mut}()` (delegates to browsing panel in split-view) and direct `view_page{,_mut}(View)` (`update/hotkeys/mod.rs`).
- `XAction::Common(CommonViewAction)` (search, sort, refresh, Center on Playing, link jumps) and `XAction::Row(RowAction)` (every row-menu entry and Shift+A, `views/row_menu.rs`) — carried by each library view's action enum, run centrally by `handle_common_view_action()` / `handle_row_action()` in `update/components/`.
- `impl_expansion_update!` macro — owns the expansion views' shared `update()` arms (every `SlotList` message, sort/search, expand/collapse), with per-view closures.
- `SlotListPageState` — shared state for every slot-list view (search, scroll, focus, multi-selection set).
- Helpers: `shell_task` / `shell_spawn` are defined on `Nokkvi` in `src/main.rs` (run async work against `AppService`; a `shell_task` result arrives as `Message::SessionScoped`, stamped with the session generation, and the root drops one from an ended session; `shell_stream` is its twin for work that answers more than once, each item stamped the same way); `guard_play_action` (pre-play hook: transition radio playback back to queue mode; never blocks), `set_item_rating_task`, `radio_mutation_task`, and `handle_common_view_action` live in `update/components/mod.rs`.

Root `Message` is namespaced via sub-enums (`PlaybackMessage`, `NavigationMessage`, `HotkeyMessage`, …) plus per-domain backend loader carriers (`{Name}LoaderMessage`); flat variants remain only for cross-cutting concerns. The authoritative list is `src/app_message.rs` — don't trust any doc's enumeration of it.

## Backend (`data/`) architecture

```
AppService (orchestrator)
├── PlaybackController       — audio engine + queue navigator + transport + mode toggles
│                              (random/repeat/consume) + reset_next_track()
├── Domain Services          — Albums, Artists, Songs, Queue, Settings, Auth
│                              (Albums/Artists/Songs lazy-init their API client via LazyAuthedService)
├── API factory methods      — songs_api(), albums_api(), artists_api(), tags_api() (native)
│                              + artist_info_api(), genres_api(), libraries_api(), playlists_api(),
│                              radios_api(), random_api(), similar_api(), lyrics_api(), play_queue_api()
│                              (Subsonic). Construct *ApiService instances on demand; not
│                              stored on AppService. `ls data/src/services/api/` is canonical.
└── TaskManager              — centralized spawn tracking + status channel for UI notifications
```

The Navidrome SSE subscriber lives in the **UI crate** (`src/services/navidrome_sse.rs`) and parses events with `data/src/services/navidrome_events.rs::parse_sse_event()`; it is not part of `AppService`. There is no backend `ArtworkPrefetch` component — artwork prefetching is dispatched via Iced `Task::perform` from the shared task builders in `src/update/components/artwork_prefetch.rs`; it does not go through `TaskManager`.

- **`PagedBuffer<T>`** (`data/src/types/paged_buffer.rs`) replaces `Vec<T>` for all library data. `Deref<Target = [T]>` makes it drop-in. Load state via `set_loading()` / `set_loading_quiet()` / `needs_fetch()`. Always mark the buffer loading before dispatching a fetch — otherwise rapid scroll triggers duplicate fetches: `set_loading(true)` for a load the user waits on (the view draws "Loading..."), `set_loading_quiet()` for a background reload or a next page (the rows stay on screen). `Nokkvi::load_paged` does this for paged views.
- **Persistence**: `redb` (`app.redb`) for queue/session/structured state via `services/state_storage.rs` (the saved accounts and one saved session per account: `data/src/accounts.rs`, where every session write names its owner and runs in one transaction); TOML (`config.toml`) for user-editable config via `services/toml_settings_io.rs` and `src/config_writer.rs`. **Routing matters**: the `ConfigKey` variant picks the writer: `AppScalar` → `update_config_value()` → `config.toml`; `Theme` / `ThemeArrayEntry` → `update_theme_value()` → the active theme file in `~/.config/nokkvi/themes/`. Misrouting silently overwrites the wrong file.
- **Queue serialization** is bincode (`Encode`/`Decode`) via `StateStorage::save_binary()` / `load_binary()` — no JSON fallback path.
- **Domain types are iced-free.** Anything in `data/src/types/` must not import `iced`.

## Audio engine (`data/src/audio/`)

Native PipeWire output via a shared `rodio::Mixer`:

```
CustomAudioEngine
├── AudioDecoder (Symphonia) — Standard: HTTP w/ RangeHttpReader (256KB chunks, 16-chunk LRU, prefetch)
│                              Radio: AsyncNetworkBuffer (tokio→bounded mpsc→sync Read) + auto-reconnect
│                              Unsized: a length-less transcode, one GET, finite; seeks by reopening at timeOffset (asked-for transcode + transcodeOffset)
├── AudioRenderer → RodioOutput (shared Mixer) → ActiveStream per track
│   └── decoder → ActiveStream ring → StreamingSource (EQ · volume · fade · norm gain; visualizer tap) → AGC/limiter → Mixer → PipeWire
├── CrossfadePhase: Idle → Active → OutgoingFinished
└── EqState — shared lock-free band list (graphic sliders or parametric bands), biquad chain per stream
```

Critical invariants:
- **Track changes and the engine lock**: transition decoders are built and initialized with **no** engine lock held, then installed under a brief lock: gapless prep (`prepare_next_for_gapless`) and the skip/click crossfade build (`complete_skip_fade`). A new path that builds a decoder follows that pattern. Hard loads are the one exception: `load_track_with_rg` + `play()` run under the caller's engine lock, and `play()` opens the decoder (`decoder.open_at`, the body of `init`: an HTTP HEAD, then the stream's first GET for the format probe; a requested transcode skips the HEAD) inside it, so a slow server stalls the UI tick, MPRIS and mode toggles for the length of the probe. Moving that open out of the lock (a252f910) was reverted in 3737ed09 because the now-playing UI stopped matching the playing track, so redoing it needs a design that keeps the two in step. A seek that reopens a transcode at `timeOffset` follows the pattern: `begin_seek` takes a ticket under the lock, the stream opens with the lock released (bounded by `REOPEN_ANSWER_TIMEOUT`), and `finish_seek` lands it under a brief lock if the same track is still playing (audio-streams.md "Seek by offset").
- **Visualizer FFT thread uses `try_lock()` only**; only the main render thread may use `lock()`.
- **`SourceGeneration`** (typed newtype around `AtomicU64`, `audio/generation.rs`) — engine bumps via `bump_for_user_action()` on user-driven source changes (and `bump_for_gapless()` at the decode loop's inline gapless swap / `accept_internal_swap()` on completion-driven swaps). Renderer snapshots `current()` before releasing the engine lock and discards stale callbacks. Prevents consume+shuffle from replaying the just-consumed track.
- **Crossfade trigger must be synchronous**: `render_tick` swaps `crossfade_state` from `Armed` to `Active` via `mem::replace` in the same tick as the position check, then signals the engine async. Otherwise EOF fires first → hard cut.
- **Mode toggles** (shuffle/repeat/consume) mutate the queue, which returns a `#[must_use]` `NextTrackResetEffect`; discharging it runs `reset_next_track()` to clear the prepared decoder and disarm crossfade.
- **Visualizer samples are pre-volume**, scaled to S16 range — FFT is volume-independent.

## Conventions and required rules

- **Logging**: structured `tracing` macros — `error!` (failures), `warn!` (recoverable), `info!` (milestones), `debug!` (flow), `trace!` (per-frame/per-packet/startup enumeration).
- **Cloning**: prefer references / `Cow<>` over `.clone()`. Search filter helpers return `Cow::Borrowed` when no query is active (zero-cost).
- **Threading**: prefer `Arc` + atomics over `Mutex<T>` for simple shared state.
- **Search**: always immediate — never debounce.
- **Dependencies**: rely on the existing workspace crates; discuss before adding new ones.
- **Render output**: keep a view's root widget type stable across renders (e.g., always `Column`) — changing it destroys `text_input` focus. Use `base_slot_list_empty_state` for empty/loaded parity.
- **Border radii**: use the role-appropriate scale helpers `ui_radius_xs/sm/md/lg/pill` (`src/theme/radius.rs`, mode-gated via `UI_MODE.rounded_mode`), not hardcoded values. Iced clips background to border radius even when the border is transparent — leave radius unset on flush-to-edge bars.
- **Manual UI verification (overrides default Claude Code guidance)**: nokkvi is a native Rust/Iced desktop app — there is no browser, no dev server, no `npm run dev`. Ignore any default instruction to "start the dev server" or "test in a browser". When the human owner asks for a UI change, deliver code that compiles cleanly (`cargo build`), passes tests/clippy/fmt, then build the release binary (`cargo build --release`) before handing off. The owner launches `target/release/nokkvi` (their desktop keybind and autostart run it) and tests the running window themselves; their feedback is the verification loop. In the owner's main checkout a local Stop hook (`.claude/settings.local.json` → `local/hooks/release-build.sh`) runs that release build at the end of every turn and hands a failed build back to you to fix. If a change has UI implications you cannot validate from code alone (visual layout, focus, marquee timing, etc.), say so explicitly in the handoff so the owner knows what to look at.

## Red-Green TDD for handlers

When fixing a bug or adding a new update handler:

1. **Red** — write tests in `src/update/tests/` (per-area files: `queue.rs`, `playback.rs`, `navigation.rs`, etc.) using the `test_app()` helper from `src/test_helpers.rs`. Assert **what the handler sends on or asks the backend for**, as well as the state it changes: `ready(task)` lists the messages, `Session` shows the server requests, songs played and settings saved (`src/test_session.rs`). A test that drops the returned `Task` passes on a handler that changes the label and does nothing else. Run, confirm fail.
2. **Green** — minimal implementation to pass.
3. **Verify** — `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo +nightly fmt --all`.

**See every new or repaired test fail once, on the break it is named for.** One written with a bug fix: undo the fix, see red, put it back.

If structural plumbing (new fields, message variants) is needed, complete it first so the tests compile, but make no behavioral changes until the tests are red.

Test placement: `update/tests/` for handler tests; inline `#[cfg(test)] mod tests` for self-contained logic (data types, pure functions) and for what a click on a widget sends (`Hand`).

## Gotchas (the silent ones)

- **Embedded SVG icons fall back silently to play.svg.** `build.rs` walks `assets/icons/` + `assets/icons-phosphor/` at compile time and emits the `lookup()` table behind `get_svg()` + the `KNOWN_PATHS` array; a new icon needs the Lucide file, its Phosphor counterpart, and a `NAME_MAP` row in `src/embedded_svg.rs` (test-enforced — full mechanics in `widgets-icons.md`). The silent fallback still bites when code references a path that doesn't exist on disk; `cargo test --bin nokkvi -- embedded_svg` runs `all_svg_paths_in_source_are_registered`, which scans every `.rs` file for `assets/icons/*.svg` string literals and asserts each one ships.
- **Artwork**: use `iced::widget::image::Handle::from_bytes(data)` for refreshable artwork — `Handle::from_path` keys on path and produces stale GPU textures when the file is overwritten. All artwork LRUs are `SnapshottedLru<K, V>` newtypes (`src/state/snapshotted_lru.rs`); never pair a bare `lru::LruCache` with a manual `HashMap` snapshot.
- **Queue artwork URLs**: queue song mini thumbnails MUST request 80px under the song's cover key (`SongCover::cover_key`: its `album_id`, or its own `mf-` cover under Track Artwork; gotchas/artwork.md) to hit the prefetch cache; large artwork fallback MUST use the user's `artwork_resolution` setting (`ArtworkResolution::to_size()` → 1000/1500/2000 or `None` for Original) — never reuse the 80px URL.
- **`current_view` is the view the keyboard steers, not the only one on screen**: the pane layout can draw several views at once (each at most once), so "is it drawn" is `view_on_screen(view)`. A check written as `current_view == View::Queue` to mean "the queue is visible" goes blind when the queue sits in a pane beside the focused one (ui-layout.md).
- **Filtered queue indices**: when a search is active, slot-list indices are relative to the `filter_queue_songs()` result. Always map through the filtered view before doing queue mutations.
- **Queue navigation**: use `peek_next_song()` → `PeekedQueue::transition()` for transitions. Use `reposition_to_index()` ONLY for non-transition updates like play-from-here.
- **`HoverOverlay`**: canonical pattern is `mouse_area(HoverOverlay::new(container(...))).on_press(msg)` for clickable cells. Wrapping a native `button` also works (`HoverOverlay::update` requests a redraw), but reach for the canonical `mouse_area + container` pattern first.
- **`guard_play_action()` runs before every play** — it transitions radio playback back to queue mode so the upcoming queue play leaves the app in queue mode. Every queue-replacing play goes through `queue_play_task` / `queue_play_task_with` / `queue_play_task_settled` (the batch and entity builders included), which run it plus `enter_new_playback_context()` and hand radio mode back when the play fails while the station still streams; `the_play_prologue_is_not_copied` fails on a hand copy. Enter on a library row goes through `activate_row_task` (ui-views.md "Enter on a row"), whose Append & Play runs `queue_append_play_task` (the guard and the radio hand-back, no `enter_new_playback_context`: the queue stays); a handler that plays through anything else calls the guard before it plays.
- **Config-watcher feedback loops**: the file watcher suppresses its own write reflections via a `(path, content-hash)` registry (`was_internal_write` in `data/src/utils/paths.rs`), so a GUI write applies its own change in-process: theme writes call `theme::reload_theme()` after writing; `visualizer.*` writes update memory first and persist only on success.
- **One open handle on app.redb per run**: redb holds an exclusive lock, so the launch opens the file once (`credentials::open_session_storage`; `startup_settings` opens and closes it before that when config.toml's `[settings]` doesn't read whole), keeps the handle on `Nokkvi.cached_storage`, and every `AppService` is built with `AppService::new_with_storage()`, which takes its own `session_view()` of it. A session's teardown stops the engine, drains the `TaskManager`, settles the session's saved tokens and then `retire()`s that view, so nothing the session left running can save over the next account's queue or settings. Code that must write after its session ended takes its own `session_view()`; the saved accounts go through the launch's handle.
- **`CenterOnPlaying` (Shift+C)**: call `handle_centre_offset()` directly (`handle_set_offset()` only brings a scrolled list's row into sight). Dispatching `SlotListMessage::SetOffset` routes through the click-to-highlight path instead.

The full rule set lives in `.claude/rules/` and **auto-injects**: `code-standards.md` loads in every session; the rest are path-scoped and inject once per session, on the first Read/Edit/Write (or single-file `cat`/`head`) of a file matching their `paths:` globs, and again after /compact only once a matching file is touched. One area per file, named by family (`ls .claude/rules`): `audio-*` (engine core, opening and seeking, crossfade, output, EQ); `backend-*` (`AppService` and its services, queue, persistence, settings, API reads, lyrics, waveform) with `server-events.md` and `scrobbling-private.md`; `ui-views*` (slot-list core, header and columns, expansion), `ui-list.md` and `ui-library-lists.md` (views drawn as a scrolling list), and one `ui-*` file per view or surface (`ui-window.md`: the modal registry and tray); `ui-layout*` (the pane layout: model and focus, geometry, bars, the One Strip line, panels, editor); `widgets*` (iced widget API, icons, overlays, chrome, nav, slot list, Harbour); `visualizer*` (FFT and modes, shaders, MilkDrop); `settings-*`; `theme.md`; `tests-*` (the test helpers); `dependencies.md` (crate constraints, the one-wgpu check, `flake.nix` upkeep); `gotchas/*.md` (the subtle pitfalls, one file per area). `check_rules.py` (the `sync-rules` skill) prints each file's size and what the rules cost the recent commits. Subagents get the same injection on their own reads, but the built-in Explore and Plan agents skip CLAUDE.md and `code-standards.md`: restate what they need in the prompt, or have them Read the rule files.

Building or extending a feature (new view, setting, hotkey, menu entry, playback behavior)? Read `.claude/skills/new-feature-checklist/SKILL.md` before writing code and re-check it before committing (also auto-invocable as the `new-feature-checklist` skill; its `new-view.md` covers adding a slot-list view).

Procedures live as skills in `.claude/skills/`: `/commit`, `/unreleased`, `/sync-rules`, and `/package` (user-invoked only; it also holds the canonical changelog style rubric in § 1).

## Branching

Where work happens depends on its kind. This section overrides Claude Code's default of creating a branch before committing on the default branch.

- **Bug fixes, docs, rules, tests and small chores: work directly on `main`** in the main checkout. It keeps the warm `target/` and lets the owner `cargo run` the fix straight away. Confirm `git branch --show-current` prints `main` right before each commit, because the owner sometimes runs parallel sessions in this tree. Stage your own files by name (`/commit` does this) and leave every other modified file as you found it.
- **New features and large multi-commit refactors: one local feature branch in one git worktree** (`git worktree add ~/nokkvi-<slug> -b feat/<slug> main`). Every commit lands there with the four gates green, and the branch stays local. At wrap-up, fast-forward `main` to it, then remove the worktree and delete the branch.
- **Push `main` once the owner has checked the change in the running app.** Commit, hand over what to look at, and push when they confirm.
- A task counts as a bug fix when it restores intended behavior and adds no new user-facing surface. When the kind is unclear, ask once at the start.

## Commit conventions

Conventional Commits: `type(scope): description` (lowercase, imperative, no trailing period). Types: `feat`, `fix`, `refactor`, `perf`, `style`, `chore`, `docs`, `test`, `ci`. Common scopes: `audio`, `queue`, `ui`, `api`, `settings`, `theme`, `visualizer`, `playback`, `scrobble`, `widgets`, `views`, `hotkeys`, `mpris`, `artwork`, `deps`. Breaking changes use `type(scope)!: ...`. The `.githooks/pre-commit` script auto-updates the Navidrome/PipeWire version pins in `README.md` and scans the staged changes for secrets with `gitleaks` (optional dev tool, `pacman -S gitleaks`; the scan silently no-ops when it isn't installed). Commits carry no AI attribution: the `attribution` setting in `.claude/settings.json` turns off Claude Code's trailer, and `.githooks/commit-msg` strips a Claude `Co-Authored-By` line an agent types by hand.
