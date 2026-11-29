---
description: Commit your authored files this session, refreshing the changelog in the same commit
argument-hint: [optional hint about commit message focus]
---

Commit only the files you (Claude) changed yourself in this conversation, whether with Edit, Write, or a shell command (sed, a heredoc, a script that rewrites a file), and fold any needed `## [Unreleased]` changelog update into that same commit. Leave everything else alone — pre-existing modifications, files the user changed, files from other agents, untracked files you didn't create.

## Steps

1. Run `git status` and `git diff` in parallel to see all working-tree changes.
2. Build a list of files you touched in this session by scanning your own prior `Edit` and `Write` calls and the Bash commands you ran that wrote to files. That exact set is what you stage. New files you created belong on the list; files modified by anyone else stay off it.
3. If your set is empty, say so and stop — leave the working tree alone. (`CHANGELOG.md` edited below counts as authored this session, so it joins the set.)
4. If your set touches Rust code or Cargo files, confirm the four CI gates (`CLAUDE.md` → Common commands) are green for the code you're committing; run them now if you haven't since your last edit. `cargo +nightly fmt --all` may reformat your files — re-stage them by name. Docs/config-only commits skip this step.
5. Match this repo's existing commit style: run `git log --oneline -10` and follow whatever convention you see (e.g. Conventional Commits `type(scope): description`, lowercase, imperative, no trailing period; breaking changes add `!` after the scope). For nokkvi the allowed types and scopes are listed in `CLAUDE.md`. Draft the message focused on **why**, not what — the diff is the what. One subject line + a short body if non-obvious.
6. **Refresh the changelog in the same commit.** Update `## [Unreleased]` in `CHANGELOG.md` so it covers every user-visible effect since the last release, including the change you're about to commit. Apply your wording directly — no approval gate, no separate confirmation.
   - The change being committed isn't a commit yet, so describe it from the diff and the message you just drafted, not from `git log`. Also fold in any prior commit since the last release whose user-visible effect isn't yet reflected — find the boundary with `last_version_commit=$(git log --oneline --all --grep='bump version' -1 --format='%H')` and read `git log --no-merges --format='%h %s%n%b%n---' "${last_version_commit}..HEAD"`.
   - Existing bullets are authoritative for **content** — preserve every recorded user-visible change, keep their order, don't merge them away. They are **not** authoritative for **form or truth**: any existing `[Unreleased]` bullet over the § 1 cap of 25 words gets split before you add yours, any bullet braiding more than one claim gets split, and any claim you can't pin to a `file:line` gets narrowed or cut. Then *add* what's missing, under the right sub-heading (`feat`→**Added**, `fix`→**Fixed**, user-visible `refactor`/`perf`/`style`→**Changed**, removals/breaking→**Removed**), in oldest→newest order within each sub-heading. Skip any effect already covered by an existing bullet.
   - Apply the canonical changelog style rubric in `.claude/skills/package/SKILL.md` § 1 (full rules + a before/after example live there). Load-bearing summary: **one bullet = one sentence = one user-visible effect, ≤ 25 words (the pre-commit hook counts them)**; the mechanism/why goes in the commit body, not here; skip file paths, type/function names, PR numbers, and CI/dep-bump churn.
   - If the change has no user-visible effect (pure refactor, internal-only, test/CI/docs), leave `CHANGELOG.md` untouched — there's simply nothing to add and it won't join the staged set.
7. Stage your authored set plus `CHANGELOG.md` (if you edited it) explicitly with `git add <file1> <file2> ...` — always name each file.
8. If dirty or untracked files exist outside your set, list them in your response under "**Not staged (not authored this session):**" so the user knows they were skipped on purpose.
9. Run `git branch --show-current` first: on main-line work it must print `main` (parallel sessions share this tree). Commit with the drafted message via HEREDOC. Stop after `git commit` — pushing is the user's call. Use plain `git commit -m`; leave `--no-verify`, `--amend`, and other rewrite flags out. The pre-commit hook (`.githooks/pre-commit`) runs during the commit: it scans the staged changes for secrets with `gitleaks` (when installed), rejects an `[Unreleased]` or newest-release bullet over 25 words, refreshes the Navidrome/PipeWire pins in `README.md` and self-stages that file, and it rejects a minor/major `Cargo.toml` bump while `CHANGELOG.md` still holds the previous minor's entries. A secret hit is a real finding — report it to the user and clear the credential rather than retrying with `--no-verify`.
10. After committing, run `git show --stat HEAD` and confirm the commit hash + landed files (including `CHANGELOG.md` or a hook-staged `README.md`) in your response.

## Arguments

If the user passed `$ARGUMENTS`, treat it as a hint to steer the commit message and changelog framing (e.g. emphasis, scope choice). It is guidance, not a literal message.
