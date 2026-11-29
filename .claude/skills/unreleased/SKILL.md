---
description: Refresh the [Unreleased] section of CHANGELOG.md from commits since the last release
argument-hint: [optional hint about scope or framing]
---

Propose entries for the `## [Unreleased]` block of `CHANGELOG.md` from commits made since the last release, show the diff, and apply on confirmation. Does not touch versioning, tags, README, or any release machinery — that's `/package`'s job.

## Steps

1. Find the boundary commit: `last_version_commit=$(git log --oneline --all --grep='bump version' -1 --format='%H')`. List commits since with `git log --no-merges --format='%h %s%n%b%n---' "${last_version_commit}..HEAD"`. Read bodies — subjects alone often miss the user-visible angle. If the range is empty, say so and stop.

2. Read the current `## [Unreleased]` block in `CHANGELOG.md`. Existing bullets are authoritative for **content** — never silently drop or merge away a recorded user-visible change, and keep their order. They are **not** authoritative for **form or truth**: before adding anything, re-measure every existing bullet against the § 1 rubric. Any bullet over the 25-word cap gets split into compliant bullets; any bullet braiding more than one claim gets split; any claim you cannot pin to a `file:line` gets verified, narrowed, or cut. Show these rewrites in the same proposed diff as your additions, each with its old and new word count. Nothing else in this loop ever re-reads a landed bullet, so verbosity and error are one-way unless you break them here.

3. Categorize each commit by conventional-commit type:
   - `feat:` → **Added**
   - `fix:` → **Fixed**
   - `refactor:` / `perf:` / UI-affecting `style:` → **Changed** *only if* the change is user-visible. Otherwise drop.
   - Removed features or `BREAKING CHANGE:` → **Removed**
   - `chore:` / `ci:` / `build:` / `test:` / `docs:` → drop unless the effect is user-visible (e.g. a runtime dep bump users will notice → **Changed**; a docs-only commit → drop, that's the docs site's concern).

4. Apply the canonical changelog style rubric in `.claude/skills/package/SKILL.md` § 1 (full rules + a before/after example live there). Load-bearing summary:
   - **One bullet = one sentence = one user-visible effect, ≤ 25 words (the pre-commit hook counts them).** Lead with what the user perceives now and stop.
   - The mechanism/why lives in the commit body where `git log -1 <sha>` surfaces it, not here. If the effect truly needs two sentences, it's two changes — split them.
   - Skip internal names/paths/PR numbers and CI/dep-bump churn. Collapse per-commit *churn*, never *effects*: a feature spread over several commits gets one bullet per user-visible effect — never one bullet per commit, never all effects braided into one (see § 1: "Where a feature has N perceivable effects, it gets N adjacent bullets").

5. Skip any commit whose user-visible effect is already covered by an existing bullet under `## [Unreleased]`. When in doubt, ask the user rather than duplicate.

6. Show a proposed diff of the `## [Unreleased]` block (existing bullets preserved verbatim + new bullets inserted under the right sub-heading, in commit order oldest→newest within each sub-heading). Wait for approval. Do **not** silently edit `CHANGELOG.md`.

7. On approval, edit `CHANGELOG.md` and stop. Do not stage, commit, bump versions, or touch any other file. The user runs `/commit` next if they want to land it.

## Arguments

If `$ARGUMENTS` is provided, treat it as guidance on framing, scope, or which commits to emphasize or skip. It is a hint, not a literal entry.
