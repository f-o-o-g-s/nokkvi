---
description: Refresh the [Unreleased] section of CHANGELOG.md from commits since the last release
argument-hint: [optional hint about scope or framing]
---

Propose entries for the `## [Unreleased]` block of `CHANGELOG.md` from commits made since the last release, show the diff, and apply on confirmation. Does not touch versioning, tags, README, or any release machinery — that's `/package`'s job.

## Steps

1. Find the boundary commit: `last_version_commit=$(git log --oneline --all --grep='bump version' -1 --format='%H')`. List commits since with `git log --no-merges --format='%h %s%n%b%n---' "${last_version_commit}..HEAD"`. Read bodies — subjects alone often miss the user-visible angle. If the range is empty, say so and stop.

2. Read the current `## [Unreleased]` block in `CHANGELOG.md`. Before adding anything, re-read every existing bullet against the § 1 rubric: cut the ones that fail the notice test, merge the ones about one feature or one area, and verify, narrow or cut any claim you cannot pin to a `file:line`. Show every cut and merge in the same proposed diff as your additions, so the user sees what goes. Bullets land one commit at a time, so the block only grows unless you trim it here.

3. Categorize each commit by conventional-commit type:
   - `feat:` → **Added**
   - `fix:` → **Fixed**
   - `refactor:` / `perf:` / UI-affecting `style:` → **Changed** *only if* it passes the notice test. Otherwise drop.
   - Removed features or `BREAKING CHANGE:` → **Removed**
   - `chore:` / `ci:` / `build:` / `test:` / `docs:` → drop unless the effect is user-visible (e.g. a runtime dep bump users will notice → **Changed**; a docs-only commit → drop, that's the docs site's concern).

4. Apply the canonical changelog style rubric in `.claude/skills/package/SKILL.md` § 1 (full rules live there). Load-bearing summary:
   - **The notice test**: a bullet is for something a returning user would notice without being told, or would go looking for. Sizes, animations, edge cases and menu placement stay in the commit body.
   - **A whole feature gets one to three bullets, fixes in one area share one, and a release aims for about 20.**
   - **One sentence, ≤ 25 words (the pre-commit hook counts them).** Lead with what the user gets and stop.
   - The mechanism/why lives in the commit body where `git log -1 <sha>` surfaces it, not here.
   - Skip internal names/paths/PR numbers and CI/dep-bump churn. A feature spread over several commits is still one feature.

5. Skip any commit already covered by an existing bullet under `## [Unreleased]`; when it changes that feature, update the bullet instead of adding one.

6. Show a proposed diff of the `## [Unreleased]` block (cuts, merges and new bullets, each under the right sub-heading, in commit order oldest→newest). Wait for approval. Do **not** silently edit `CHANGELOG.md`.

7. On approval, edit `CHANGELOG.md` and stop. Do not stage, commit, bump versions, or touch any other file. The user runs `/commit` next if they want to land it.

## Arguments

If `$ARGUMENTS` is provided, treat it as guidance on framing, scope, or which commits to emphasize or skip. It is a hint, not a literal entry.
