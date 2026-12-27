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
- **`dead_code` is blind to most of the UI crate**: `pub struct Nokkvi` (with `Message`, `View`, `Screen`) at the binary's root counts as exported API, so every type its `pub` fields and their `pub` methods reach counts as used, each enum variant included. To find what nothing builds, make those four root items `pub(crate)` in a scratch tree and read only `cargo check`'s "never constructed" / "never used" warnings (the `unreachable_pub` ones are noise).
- **Logging**: stderr is quiet by default; the file log at `~/.local/state/nokkvi/nokkvi.log` stays verbose.
- **Counts the user reads go through `Noun`** (`nokkvi_data::utils::noun`): `Noun::SONG.count(n)` gives `1 song` / `3 songs`, `.word(n)` the agreeing word alone for phrases like `100 of 4210 songs`; a noun without a constant takes `Noun::new(one, many)`. Log lines keep plain plurals.
- **Threading**: theme color reads use `ArcSwap` (lock-free).

## Error Handling

- Backend services return `Result<T, E>` for work that can fail — propagate with `?`. Work that can't fail returns its value bare: callers write `Err` arms against a `Result` that is never `Err` (the queue mutators' once read a toggle's `Err` as "mode off").
- UI handlers run async `AppService` work through `shell_task` / `shell_spawn` (methods on `Nokkvi` in `src/main.rs`). A `shell_task` result arrives as `Message::SessionScoped`, stamped with the session generation of dispatch time; the root drops one from an ended session (gotchas/async-state.md).
- Log at the boundary that finally handles, not at every propagation layer.
- User-facing errors get `toast_error()` / `toast_warn()`. Confirmations get `toast_success()` / `toast_info()`.

## File Organization

- One view per file, one service per file.
- Complex views/services/handlers use directory modules (e.g., `views/settings/mod.rs`, `services/queue/mod.rs`, `update/hotkeys/mod.rs`).
- Handler files in `update/` correspond 1:1 to views, plus specialized handlers for cross-cutting concerns.
- Shared action/entity/artwork-prefetch helpers live in `update/components/` — `ls` it rather than trusting a list here. For auth/session work: `session_expired_message(&anyhow::Error) -> Option<Message>` collapses the prior inline 401 downcasts, and `Nokkvi::reset_session_state(&mut self, SessionEnd) -> Task<Message>` is the single source for the full logout, session-expired and account-switch teardown (engine, task manager, session-bound state, modals; its exhaustive pattern lists what stays). `SessionEnd` is the one difference between them: `Ended` clears this account's saved tokens, `Parked` keeps them for the switch back.

## Core Requirements

Beyond those in CLAUDE.md:

- **Border radii**: player chrome uses the `*_player` variants of the scale helpers. `ui_border_radius()` is the legacy single-radius value kept for back-compat — new code calls the scale helper directly.
- **Single-active overlay menus**: hamburger / kebab / checkbox-dropdown / context menus bubble `Message::SetOpenMenu(...)` to root rather than owning local `is_open` state.

## Testing & Verification

What a handler test asserts, the red step, test placement and the CI gates: CLAUDE.md.

- **Give every slot of an example its own value**: a round trip with every switch on can't see two switches swapped.
- **A golden or source-scanning test that fails on an intended change is doing its job**: update its list or copy, and leave the check as strict as it was.
- **Saved names are frozen**: a renamed one reads as "nothing saved", so users lose keys, sorts, layouts, the queue or their login without an error. A new hotkey action, sort mode, panel or rule operator adds its line to `data/src/services/testdata/saved_names.toml`; to change a name, see backend-persistence.md "Frozen names".
- **The look is each test's own**: a test build keeps the theme and its flags per thread (`per_thread!`, `src/per_thread.rs`), so a test sets the look it needs with no lock and nothing to put back. `THEME_MODE_LOCK` is per thread too and keeps nobody apart: leave it out of new tests. A new static that drawing reads goes in `per_thread!`.
- **config.toml is one file for the whole test process**: a UI test that writes it calls `ConfigFile::hold()` first, or it panics saying so: another test would read its half-done save. `test_app_with_shell` holds it for you; `Session` does while it starts, then saves to a file of its own (tests-handlers.md "Locks").
- **A test build reaches this machine only**: every HTTP client starts in `data/src/utils/http.rs`, which refuses other hosts (a live test sets `NOKKVI_LIVE_NETWORK=1`), and file dialogs and "open in browser / file manager" do nothing. Clippy and a scan refuse the ways around.
- **Tests run on empty app dirs, never the runner's**: in a test build every app dir resolves under `/tmp/nokkvi-test-<pid>/` (`utils::paths::TEST_DIRS`), so every test starts from the shipped defaults. A new per-user dir goes through `paths.rs`, or its tests reach the real one. **Run tests without `--release`**: there the UI tests use the runner's real dirs and the real network.
- **Timer tests run on tokio's paused clock** (`#[tokio::test(start_paused = true)]`): it jumps to the next timer whenever every task is idle, so a test waits out the real constant in no time and asserts it exactly with `tokio::time::Instant`. Start paused: `time::pause()` mid-test leaves offsets. Keep the real clock for `std::time::Instant`, `std::thread::sleep`, the multi-thread runtime, a real socket or a plain OS thread: the jump fires the test's `timeout` at once (only `spawn_blocking` holds the clock). A `yield_now` loop never idles, so there it hangs.

## Config & Persistence

Which file a write goes to: CLAUDE.md and gotchas/config.md. Adding a user setting goes through the `define_settings!` schema tables (`data/src/services/settings_tables/`) — one row owns dispatch, persistence round-trips, and the UI row; see settings-view.md.

## Release & Versioning

- **`Cargo.toml` version bumps go through `/package` only.** Editing the `version = ` line directly and committing skips the changelog generation, README freshness check, annotated-tag policy, and (on minor/major bumps) the prior-minor archive step. The full procedure lives at `.claude/skills/package/SKILL.md`; defer to it for any version-bump commit.
- **Never route around a `gitleaks` pre-commit hit with `--no-verify`**: clear the credential instead.

## Rule Maintenance

When a commit changes **architecture, patterns, or conventions**, check `.claude/rules/` for staleness. Flag stale rules before committing.
