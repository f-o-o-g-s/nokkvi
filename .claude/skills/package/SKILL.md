---
description: Bump version, build, commit, push, and tag a release
disable-model-invocation: true
---

# Release a new version

The release workflow (`.github/workflows/release.yml`) does the binary build and tarball packaging on tag push. This procedure is what gets you to that tag.

## 0. Bootstrap git hooks

Run this once per clone or worktree. It is idempotent — safe to re-run every release:

```bash
git config --local core.hooksPath .githooks
```

The pre-commit hook (`.githooks/pre-commit`) scans the staged changes for secrets with `gitleaks` (when installed), refuses changelog bullets over 25 words, auto-updates Navidrome/PipeWire pins in `README.md`, and refuses a minor/major `Cargo.toml` bump if the previous minor's entries are still in `CHANGELOG.md`. Without `core.hooksPath` set, all four checks silently no-op and the bump can land unchecked — the CI gate in step 6 is the backstop, but it fails late (after the tag push). Bootstrap once and the hook catches the mistake locally instead. The CI gate is also what catches a `--no-verify` commit or a bump made outside `/package`.

## 1. Generate changelog from git history

Review commits since the last version bump:

```bash
last_version_commit=$(git log --oneline --all --grep='bump version' -1 --format='%H')
git log --oneline "${last_version_commit}..HEAD" --no-merges
```

Promote the existing `## [Unreleased]` section in `CHANGELOG.md` to `## vX.Y.Z — YYYY-MM-DD` and seed a fresh empty `## [Unreleased]` block above it (with empty `### Added` / `### Changed` / `### Fixed` / `### Removed` sub-headings ready to fill in).

**Style rubric** — the canonical changelog style for the repo; `/commit` and `/unreleased` keep a short summary and defer here. The reader is someone deciding whether to upgrade, or checking whether a bug they hit is fixed.

What gets a bullet:

- **The notice test.** A change earns a bullet when a returning user would notice it without being told, or would go looking for it: a new feature, a new setting, a bug they ran into. That a user *could* perceive it is not enough. These go in the commit body, and on the docs site when someone might look them up: sizes and width steps, fades and animations, edge cases and which setting wins, which menu or Settings row lists a thing, the CLI value that comes with a feature, a reworded description.
- **A feature gets one to three bullets**: what it is, where to find it when that isn't obvious, and a limit that would surprise someone. Importance buys a better first bullet, never more of them. Where one project ships several features a user would name separately (the layout editor, saved layouts), each counts as its own.
- **Fixes: one bullet per bug someone could realistically have hit** in the last release. Fixes in one area share a bullet: v0.36.0's four bullets on Enter under Append & Play are one, *Under Append & Play, Enter adds and plays tracks, albums, ticked rows and Harbour items.* A bug that came and went since the last tag gets none.
- **Update before you add.** Work on a feature that is still under `## [Unreleased]` rewrites that feature's bullets to describe it as it now is. It adds one only when it passes the notice test on its own.
- **About 20 bullets per release.** More usually means the notice test was skipped: run it again over the whole block and cut the weakest first. It is a target, not a gate, so a release with 30 changes people would notice lists 30. (v0.34.0 shipped 174 and v0.36.0 104, under a rule that gave every perceivable effect its own bullet.)
- **A MilkDrop preset gets one bullet per life event**: one when it is added, one when it is rebuilt into something a returning user would recognise as different, one when it is removed; presets removed together share a bullet. It names what the preset shows. Tuning, reactions and fixes to its look leave `CHANGELOG.md` untouched.
- **Drop internal-only churn**: CI, workflow, lockfile, dep bumps with no runtime effect, refactors with no behavior change. If a refactor produces an effect people would notice (memory, startup time, fewer crashes), record the effect, not the refactor.

How a bullet reads:

- **Categories**: **Added** / **Changed** / **Fixed** / **Removed**. Omit any with no entries.
- **≤ 25 words, one sentence, full stop.** The pre-commit hook counts them (`scripts/check-changelog.sh`). Lead with what the user gets and stop. When it runs over, cut detail before you split it.
- **Frame by user-visible effect**, not internal mechanism. Skip internal type names, file paths, function names, PR numbers.
- **Cut clauses that EXPLAIN; keep clauses that BOUND.** Read the bullet with the clause removed. If it now promises more than the user will perceive, the clause was a bound: keep it, or claim less. The bound is usually one word or a short phrase (an *invisible* black hole, a small cover *where there's room*).
- **Accuracy gate — every claim in every bullet, before saving.** Name the `file:line` that makes each claim true, one claim at a time: a bullet that joins two facts is where a true one hides a false one (*"the moon (and its day sun) now rests as a plain disc"* was true of the moon only). Check the claim's *shape*, not just its gist: **motion** needs a phase term; **"at night"** needs a `!day` gate on the thing described; a **count** needs the user to resolve that count; **"the same as X"** needs X to do it in every mode; **"now"** needs a before-state in the last tag.
- **Version-header format**: use `## vX.Y.Z — YYYY-MM-DD` — `.github/workflows/release.yml`'s awk extractor keys on the exact `## vX.Y.Z` prefix at line start (followed by a space); the em-dash date suffix is repo convention.

**The final cut.** Bullets collect one commit at a time, so before promoting the block read it top to bottom as that reader would: apply the notice test to each bullet, merge the ones about one feature or one area, and check every claim that is left against the code and the last tag. Show the user what you cut.

The release workflow extracts the section matching the pushed tag verbatim into the GitHub Release body.

**Archive boundary**: only the current minor series (e.g. `0.4.x`) plus `## [Unreleased]` lives in `CHANGELOG.md`. Older minors are archived under `changelog-archive/CHANGELOG-X.Y.md` (e.g. `changelog-archive/CHANGELOG-0.3.md`). When promoting `## [Unreleased]` to a release, you only ever touch `CHANGELOG.md`; do not edit archive files. When a new minor opens (e.g. `0.4.x` → `0.5.x`), close out the old minor by moving its block into a new `changelog-archive/CHANGELOG-0.4.md` and refresh the "Older releases" footer link in `CHANGELOG.md`.

## 2. Update README.md

Read `README.md` and verify the feature list, dependencies, and build instructions match the current codebase. Update any stale sections. Don't touch screenshots or media.

Keep the README a landing page. Highlights holds about nine bullets, each one short line: the features that set nokkvi apart from peer clients, then one trailing "Plus the essentials" bullet. A new feature joins an existing bullet or the essentials as a few words, and its detail (modes, effects, options, version gates) goes on the docs site. When a bullet grows past one line or the list past ten, trim it in the same release (1e8358eb shows the pattern).

**Logo assets:** if the logo artwork changed this release, regenerate the committed derived assets from the canonical master before tagging: `sh scripts/gen-logo-assets.sh <new-art.svg>` rebuilds `assets/logo/nokkvi_master.svg` and re-derives `assets/nokkvi_logo.svg`, `assets/nokkvi_logo_readme.svg`, `assets/org.nokkvi.nokkvi.svg`, and `assets/org.nokkvi.nokkvi.png` (pinned scour 0.38.2 / rsvg-convert 2.62.x). Stage the master plus all four derived outputs in the same commit, and run `sh scripts/gen-logo-assets.sh --check` to confirm they are in sync. The tarball and AUR builds consume these committed assets and never regenerate them (no rasterizer in their deps).

## 3. Bump version

**Default to a patch bump** regardless of whether the changes are fixes or features (e.g. `0.3.7` → `0.3.8`). Patch numbers are allowed to grow arbitrarily — `0.3.99`, `0.3.128` are all fine. Early-iteration honesty over semver purity.

Bump the **minor** (`0.3.x` → `0.4.0`) or **major** (`0.x.x` → `1.0.0`) **only when the user has explicitly authorized it in this conversation.** If you think the changeset warrants a minor bump, ask first — do not assume.

Update `version = "X.Y.Z"` in `Cargo.toml` (root, first occurrence under `[package]`).

## 4. Run the CI gate locally

**Refresh the toolchains first.** CI does not pin a version — it installs the
*latest* upstream release every run: `dtolnay/rust-toolchain@nightly` for the
format check and `@stable` for clippy/test/build (`.github/workflows/ci.yml`),
plus `@stable` again for the release build (`.github/workflows/release.yml`).
A stale local toolchain is the classic green-local/red-CI trap — rustfmt's
default style evolves between nightlies, and each stable adds lints and
future-incompat warnings that CI's `-D warnings` promotes to errors. Rustup is
a per-user install under `~/.rustup` and `~/.cargo`, so this needs **no root**:

```bash
rustup update stable nightly
```

It is a fast no-op when both channels are current (prints `unchanged`), so run
it every release. If the newer rustfmt does want changes, apply them with
`cargo +nightly fmt --all` and let that diff ride in the release commit — CI
would have demanded it anyway. One caveat when a second session is working the
same tree: a toolchain bump plus `cargo fmt` can fold a repo-wide reformat into
whatever that session is about to commit, so land the reformat on its own or
wait for a clean tree.

Then run the four gates, in CI's order:

```bash
cargo +nightly fmt --all -- --check
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
cargo test --workspace
```

```bash
cargo build --release
```

Fix anything that fails before continuing.

## 5. Commit and push

Confirm `git branch --show-current` prints the release branch, then stage by name (parallel sessions share the tree, so never `git add -A`):

```bash
git add Cargo.toml Cargo.lock CHANGELOG.md README.md   # + changelog-archive/CHANGELOG-X.Y.md on a minor bump, + logo assets if regenerated
git commit -m "chore: bump version to X.Y.Z, update changelog and readme"
```

```bash
git push
```

## 6. Tag and trigger the release workflow

**Wait for the security audit first.** The step-5 push changed `Cargo.toml` and `Cargo.lock`, which starts the Security audit workflow (`.github/workflows/audit.yml`, `cargo audit` against the RustSec advisory database) on that commit. The release workflow runs the same audit and refuses to build on a vulnerability, but by then the tag is already on origin, so check it here:

```bash
sha=$(git rev-parse HEAD)
for attempt in 1 2 3 4 5 6; do
  run_id=$(gh run list --workflow=audit.yml --commit "$sha" --limit 1 --json databaseId -q '.[0].databaseId')
  [ -n "$run_id" ] && break
  sleep 5   # the push's run takes a few seconds to register
done
if [ -n "$run_id" ]; then
  gh run watch "$run_id" --exit-status
else
  echo "No audit.yml run for $sha. Did the step-5 push land, and is HEAD still the release commit?"
  false
fi
```

If it fails, its log names each advisory and the first patched version. Clear them with semver-compatible `cargo update -p <crate>` bumps, rerun the step 4 gates, commit and push, then repeat this wait for the new HEAD before you tag. If an advisory has no fixed version yet (the log says "No fixed upgrade is available!") or a dependent crate's version requirement blocks the bump, stop and ask the user. If they accept the risk, add its ID to `[advisories] ignore = [...]` in `.cargo/audit.toml` with a comment giving the reason, and push that rather than loosening the workflows. Unmaintained, unsound and yanked crates only warn and don't block.

**Patch bump (default):** lightweight tag is fine.

```bash
git tag "vX.Y.Z" && git push origin "vX.Y.Z"
```

**Minor or major bump (only with explicit user authorization):** the tag must be annotated and the body must contain `allow-minor-bump: <reason>` or `allow-major-bump: <reason>`. The release workflow has a hard gate that fails the build otherwise.

```bash
# minor
git tag -a "vX.Y.Z" -m "allow-minor-bump: <reason from user>" && git push origin "vX.Y.Z"

# major
git tag -a "vX.Y.Z" -m "allow-major-bump: <reason from user>" && git push origin "vX.Y.Z"
```

If you pushed a non-conforming tag and the gate fails, recover with:

```bash
git push --delete origin "vX.Y.Z" && git tag -d "vX.Y.Z"
# then re-tag annotated and push again
```

The tag push fires `.github/workflows/release.yml`, which runs the security audit, validates the bump policy, builds the x86_64 Linux binary, packages it into `nokkvi-vX.Y.Z-x86_64-unknown-linux-gnu.tar.gz` with a `.sha256` companion, and creates a **draft** GitHub Release with the matching CHANGELOG section as the body.

## 7. Watch the workflow and publish the draft

Watch the run until it succeeds:

```bash
sha=$(git rev-parse HEAD)
for attempt in 1 2 3 4 5 6; do
  run_id=$(gh run list --workflow=release.yml --commit "$sha" --limit 1 --json databaseId -q '.[0].databaseId')
  [ -n "$run_id" ] && break
  sleep 5   # the tag's run takes a few seconds to register
done
if [ -n "$run_id" ]; then
  gh run watch "$run_id" --exit-status   # bare `gh run watch` needs an interactive terminal
else
  echo "No release.yml run for $sha. Did the tag push land?"
  false
fi
```

Open the draft release and review:

```bash
gh release view "vX.Y.Z" --web
```

Confirm the tarball + sha256 are attached and the release notes match the CHANGELOG section. When everything looks right, publish:

```bash
gh release edit "vX.Y.Z" --draft=false
```

## 8. Sync AUR packages

After the GitHub release is published, propagate the new version to both AUR packages.

**`nokkvi-bin`** — bump `pkgver`, refresh sha256sums (`updpkgsums` hashes the just-published tarball), regenerate `.SRCINFO`, push:

```bash
if [ -d ~/aur/nokkvi-bin/.git ]; then
    cd ~/aur/nokkvi-bin
    current=$(grep -oP '(?<=^pkgver=)\S+' PKGBUILD)
    if [ "$current" = "X.Y.Z" ]; then
        echo "nokkvi-bin already at vX.Y.Z; skipping (would otherwise regress pkgrel)"
    else
        sed -i "s/^pkgver=.*/pkgver=X.Y.Z/" PKGBUILD
        sed -i "s/^pkgrel=.*/pkgrel=1/" PKGBUILD
        updpkgsums                          # auto-fetches sha256 from the source URL
        makepkg --printsrcinfo > .SRCINFO
        git add PKGBUILD .SRCINFO
        git commit -m "Update to vX.Y.Z"
        git push
    fi
fi
```

The same-version guard matters because `pkgrel` is reset to `1` on every fresh `pkgver`. If Step 8 ran twice for the same release, the second run would push `pkgrel=1` over an already-incremented `pkgrel=N>1` (e.g. a packaging-only fix between releases), regressing the AUR's view of that release. The guard makes the step idempotent.

**`nokkvi-git`** — no `pkgver` bump needed (it's auto-derived from `git describe` at install time). Refresh `.SRCINFO` so the AUR's "Last Updated" timestamp reflects the new release:

**Before running this block:** if this release introduced a new `-sys` / build-script crate that pulls in a system build tool (`cmake`, `autoconf`, `pkg-config`, etc.), add it to `nokkvi-git/PKGBUILD`'s `makedepends` list manually first. `makepkg -od` skips the build stage, so this step won't catch a stale `makedepends` list on its own.

```bash
if [ -d ~/aur/nokkvi-git/.git ]; then
    cd ~/aur/nokkvi-git
    makepkg -od --noconfirm                 # download + extract + run pkgver() against new HEAD
    makepkg --printsrcinfo > .SRCINFO
    if ! git diff --quiet PKGBUILD .SRCINFO; then
        git add PKGBUILD .SRCINFO
        git commit -m "Sync with vX.Y.Z release"
        git push
    fi
fi
```

**Recovery — `makepkg -od` fails with `unable to find all commit-graph files` → `fatal: bad object refs/heads/main`:** the cause is a stale split commit-graph in makepkg's local cache, not the AUR or GitHub repo (`git fsck` on the mirror passes clean). Clean the bare mirror, disable graph writes there, drop the cached working copy, then re-run the block:

```bash
cd ~/aur/nokkvi-git/nokkvi                    # makepkg's bare mirror
rm -rf objects/info/commit-graphs objects/info/commit-graph
git config core.commitGraph false
git config fetch.writeCommitGraph false
git config gc.writeCommitGraph false
cd ~/aur/nokkvi-git && rm -rf src pkg         # force a fresh re-clone from the mirror
```

Both blocks are guarded — they no-op cleanly if the AUR repos aren't cloned locally (e.g. for contributors running `/package` who don't maintain AUR packages).

If either push fails due to remote-ahead (someone else pushed first), recover with `git pull --rebase && git push`.

## 9. Report

Print the GitHub release URL (`gh release view vX.Y.Z --json url -q .url`), the published artifact filenames, and the AUR package URLs (`https://aur.archlinux.org/packages/nokkvi-bin`, `https://aur.archlinux.org/packages/nokkvi-git`).
