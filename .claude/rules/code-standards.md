# Code Standards

## Design Philosophy

- **Prefer the most robust, DRY, scalable solution.** Implement comprehensive fixes designed for the long term.
- **Reuse existing patterns.** Check the codebase before building something new.
- **Handle edge cases proactively.** Address race conditions, error states, and boundary cases during initial implementation.

## Rust Conventions

- **Production error handling**: use `?`, `unwrap_or_default()`, or explicit match — **no `.unwrap()`** in production paths. Enforced by the `unwrap_used = "deny"` workspace lint; tests opt out via a crate-root `#![cfg_attr(test, allow(clippy::unwrap_used, clippy::print_stderr, reason = "..."))]`.
- **No `println!` / `dbg!` / `todo!()` / `unimplemented!()` / `mem::forget`**: all `deny` at workspace level. Use `tracing` macros for output; prefer `*_or_else` over `*_or` for non-trivial fallbacks (`or_fun_call = "deny"`); `async fn` without `.await` is rejected (`unused_async = "deny"`); enum matches must enumerate every variant rather than `_ =>` (`match_wildcard_for_single_variants = "deny"`); `assert!(<const expr>)` belongs in a `const _: () = assert!(…)` block (`assertions_on_constants = "deny"`). Don't paper over with broader allows — fix at the call site.
- **No silently dropped outcomes**: `result.ok();` is denied (`unused_result_ok`) and `let _ = <#[must_use] value>` warns (`let_underscore_must_use`, an error under CI's `-D warnings`). Handle the value, log the failure where it is finally handled (a closed channel to a thread that only ends at shutdown is a `debug!`/`trace!`), fold queue effects with `NextTrackResetEffect::and`, or, for a discard that is the design, put `#[expect(clippy::let_underscore_must_use, reason = "...")]` on that statement. Test code is exempt through a crate-root `cfg_attr(test, expect(...))`: handler tests assert state and drop the returned `Task`.
- **Honest signatures and arms** (workspace `warn`, an error under CI's `-D warnings`): take `&` where a `&mut` only reads (`needless_pass_by_ref_mut`); move a value instead of cloning one whose original is never used again (`redundant_clone`); make a method that never reads `self` an associated fn called as `Self::f(..)` (`unused_self`); return a bare value when nothing can fail (`unnecessary_wraps`); give arms with the same body one or-pattern, with a comment between alternatives saying why each is there (`match_same_arms`, so a view's no-op messages share one closing arm). A shape the caller fixes (a serde `deserialize_with`, a closure type, a typed no-op, a one-row-per-case table like `views/sort_api.rs`) takes an `expect` with that reason. Leave `significant_drop_tightening`, `suboptimal_flops`, `redundant_pub_crate` and `use_self` off: the first flags the documented engine lock holds, the second reorders the visualizer's deliberate float sums, the last two are noise.
- **Every lint suppression has a reason** (`allow_attributes_without_reason`): `#[expect(lint, reason = "...")]`, which also fails once the lint stops firing, so a stale suppression shows up. Keep `#[allow(lint, reason = "...")]` for macro-generated items, where some expansions trigger the lint and others don't.
- **Logging**: stderr is quiet by default; the file log at `~/.local/state/nokkvi/nokkvi.log` stays verbose.
- **Counts the user reads go through `Noun`** (`nokkvi_data::utils::noun`): `Noun::SONG.count(n)` gives `1 song` / `3 songs`, `.word(n)` the agreeing word alone for phrases like `100 of 4210 songs`; a noun without a constant takes `Noun::new(one, many)`. A hand-written `format!("{n} songs")` read `1 songs` in a dozen places through v0.32.1. Log lines keep plain plurals.
- **Threading**: theme color reads use `ArcSwap` (lock-free).

## Error Handling

- Backend services return `Result<T, E>` for work that can fail — propagate with `?`. Work that can't fail returns its value bare: callers write `Err` arms against a `Result` that is never `Err` (the queue mutators' once read a toggle's `Err` as "mode off").
- UI handlers run async `AppService` work through `shell_task` / `shell_spawn` (methods on `Nokkvi` in `src/main.rs`). A `shell_task` result arrives as `Message::SessionScoped`, stamped with the session generation of dispatch time; the root drops one from an ended session (gotchas/async-state.md).
- Log at the boundary that finally handles, not at every propagation layer.
- User-facing errors get `toast_error()` / `toast_warn()`. Confirmations get `toast_success()` / `toast_info()`.

## File Organization

- One view per file, one service per file.
- Complex views/services/handlers use directory modules (e.g., `views/settings/mod.rs`, `services/queue/mod.rs`, `update/hotkeys/mod.rs`).
- Handler files in `update/` correspond 1:1 to views, plus specialized handlers for cross-cutting concerns. `ls src/update/` to see them.
- `shell_task` / `shell_spawn` are methods on `Nokkvi` (`src/main.rs`) — they bridge UI handlers to async `AppService` work.
- Shared action/entity/artwork-prefetch helpers live in `update/components/` — `ls` it rather than trusting a list here. For auth/session work: `session_expired_message(&anyhow::Error) -> Option<Message>` collapses the prior inline 401 downcasts, and `Nokkvi::reset_session_state(&mut self, SessionEnd) -> Task<Message>` is the single source for the full logout, session-expired and account-switch teardown (engine, task manager, session-bound state, modals; its exhaustive pattern lists what stays). `SessionEnd` is the one difference between them: `Ended` clears this account's saved tokens, `Parked` keeps them for the switch back.

### File placement & naming

| Convention | Example |
|------------|---------|
| View pages | `{Name}Page`, `{Name}Message`, `{Name}Action`, `{Name}ViewData` |
| Update handlers | `update/{name}.rs` |
| Backend services | `data/src/backend/{name}.rs` |
| API endpoints | `data/src/services/api/{name}.rs` |
| Domain types | `data/src/types/{name}.rs` |
| Slot list widgets | `widgets/slot_list.rs` (rendering + `SlotListRowMetrics`), `slot_list_view.rs` (scroll), `slot_list_page.rs` (page state) |

## Core Requirements

Engine lock discipline, root-widget stability, immediate search, FFT `try_lock()`, `guard_play_action()`, and the radius scale helpers are carried by CLAUDE.md (canonical). Beyond those:

- **Border radii**: player chrome uses the `*_player` variants of the scale helpers. `ui_border_radius()` is the legacy single-radius value kept for back-compat — new code calls the scale helper directly.
- **Single-active overlay menus**: hamburger / kebab / checkbox-dropdown / context menus bubble `Message::SetOpenMenu(...)` to root rather than owning local `is_open` state.

## Dependencies

Discuss before adding new crates. The authoritative dependency list is the three Cargo.tomls (workspace root, data/, nokkvi-ipc/). nokkvi-ipc must stay iced-free — the client path links it before iced exists. `particle-milkdrop` + `particle-audio` (git, pinned; MilkDrop engine + analysis) are root-crate only: data/ and nokkvi-ipc/ stay free of both, and `cargo tree -i naga` / `cargo tree -i wgpu` must each show ONE version (the engine shares iced's wgpu). rfd is pinned to the xdg-portal backend only.

**Nix flake**: `flake.nix` is community-contributed (PR #11) and nobody on the project runs Nix, so keep it in step by hand. A crate that links a system library or needs a native build tool (a `-sys` crate, `pkg-config`, `cmake`) also goes into `flake.nix`: libraries in `runtimeLibs`, tools in `nativeBuildInputs`. Add it there alongside the pacman line in CLAUDE.md and the AUR `PKGBUILD`. Dependencies and version come from `Cargo.lock`/`Cargo.toml` automatically. Code that needs a newer Rust than the nixpkgs pinned in `flake.lock` calls for a `nix flake update`. Verify flake changes in the `nixos/nix` Docker image: `git archive HEAD` into a scratch dir, mount it, enable `nix-command flakes`, and run `nix build path:/src#default`. Always mount the archive rather than the live tree, which would copy `target/` into the store.

## Formatting

- **All code must pass `cargo +nightly fmt --all`**. Config in `rustfmt.toml` (100-char max, crate-level import merging, std/external/crate import grouping). Nightly is required because of the unstable settings.

## Testing & Verification

TDD protocol + the four CI gates: see CLAUDE.md (canonical).
Test placement: `update/tests/` or `update/tests_*.rs` siblings for handler tests; inline `#[cfg(test)] mod tests` for self-contained logic.

- **Timer tests run on tokio's paused clock**: `#[tokio::test(start_paused = true)]`, from tokio's `test-util` feature in the root and `data/` `[dev-dependencies]` (`nokkvi-ipc` has none; add it there before pausing a test). The clock jumps to the next timer whenever every task is idle, so a test waits out the production constant (a budget, a backoff, a bounded wait) in no real time and asserts the elapsed time exactly through `tokio::time::Instant` (`shutdown_all_stops_waiting_at_the_budget`). Start the test paused instead of calling `time::pause()` mid-test, which leaves sub-millisecond offsets. The paused clock drives tokio timers only. Keep a test on the real clock when it measures `std::time::Instant` or `std::thread::sleep`, needs the multi-thread runtime, or awaits a real socket or a plain OS thread (the engine's render thread, a service thread): the idle runtime jumps past that wait, so its `timeout` fires at once. Only `spawn_blocking` holds the clock still, until it finishes. Code that spins (a `yield_now` loop) never lets the runtime idle, so on the paused clock its test hangs instead of failing; the CI Test step's 15-minute timeout ends it.
- **Tests run on empty app dirs, never the runner's**: in a test build every app dir (config, state, data, cache) resolves under `/tmp/nokkvi-test-<pid>/`, one per test process (`utils::paths::TEST_DIRS`: `cfg(test)` in `data/`, and the `hermetic-test-dirs` feature the root crate's dev-dependency turns on, debug builds only; `main` refuses to start a binary that has it). So every test starts from the shipped defaults, as CI does: a test that needs a config value, a theme or a visualizer setting sets it. The suite once read the runner's `config.debug.toml` and wrote it back (it dropped `[views]` and `[hotkeys]` and stripped `[settings]` on every run), opened the real `app.redb`, and two MilkDrop tests failed with their toggles off there. A new place that resolves a per-user dir goes through `paths.rs`, or its tests reach the real one.

## Config & Persistence

Config/persistence routing (config.toml vs theme files vs redb, ConfigKey variants, verbose_config): see backend-services.md, settings-view.md and gotchas/config.md. Adding a user setting goes through the `define_settings!` schema tables (`data/src/services/settings_tables/`) — one row owns dispatch, persistence round-trips, and the UI row; see settings-view.md.

## Release & Versioning

- **`Cargo.toml` version bumps go through `/package` only.** Editing the `version = ` line directly and committing skips the changelog generation, README freshness check, annotated-tag policy, and (on minor/major bumps) the prior-minor archive step. The full procedure lives at `.claude/skills/package/SKILL.md`; defer to it for any version-bump commit.
- **Pre-commit scans for secrets.** nokkvi is a public repo, so `.githooks/pre-commit` runs `gitleaks git --pre-commit --staged --redact` over the staged changes and refuses the commit on a hit. `gitleaks` is an optional dev tool (`pacman -S gitleaks`) and the hook skips the scan when it is absent, so it is a convenience net per machine, not an enforced gate. Never route around a hit with `--no-verify` — clear the credential instead.
- **Pre-commit enforces the archive step.** When a staged `Cargo.toml` shows a minor or major bump, `.githooks/pre-commit` refuses the commit if the previous minor's release blocks still live in `CHANGELOG.md` — they belong in `changelog-archive/CHANGELOG-X.Y.md`. The hook only runs when `core.hooksPath` points at `.githooks`; `/package` step 0 sets that idempotently, so a fresh clone gets the gate once the agent reaches step 0 (worktrees share the main checkout's git config and already have it).
- **CI is the backstop, not the primary gate.** `.github/workflows/release.yml` re-runs the same archive check on tag push, but it fails late (after the tag is on origin). Rely on the pre-commit hook for early-catch; the CI gate is what catches `--no-verify` or out-of-`/package` bump paths.

## Rule Maintenance

When a commit changes **architecture, patterns, or conventions**, check `.claude/rules/` for staleness. Flag stale rules before committing.
