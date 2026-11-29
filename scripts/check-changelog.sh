#!/usr/bin/env bash
# Fails when a changelog bullet runs over 25 words (the style rubric in
# .claude/skills/package/SKILL.md step 1). Reads CHANGELOG.md text on stdin and
# checks `## [Unreleased]` plus the newest release block, so a bullet promoted
# by /package is still covered and older releases are left alone.
#
#   scripts/check-changelog.sh < CHANGELOG.md
#
# A word is a whitespace-separated token with a letter or digit in it, so the
# arrows in "Settings → Interface" don't count. Indented lines belong to the
# bullet above them.

set -euo pipefail

awk -v cap=25 '
    function flush(    i, n, words, tok) {
        if (bullet == "") return
        n = split(bullet, tok, /[ \t]+/)
        words = 0
        for (i = 1; i <= n; i++) if (tok[i] ~ /[[:alnum:]]/) words++
        if (words > cap) {
            printf "  CHANGELOG.md:%d (%d words): %s\n", start, words, bullet
            over++
        }
        bullet = ""
    }
    /^## / {
        flush()
        if ($2 == "[Unreleased]") inside = 1
        else if ($2 ~ /^v[0-9]/ && !seen) { inside = 1; seen = 1 }
        else inside = 0
        next
    }
    !inside { next }
    /^[-*] / { flush(); start = NR; bullet = substr($0, 3); next }
    /^[ \t]+[^ \t]/ && bullet != "" { sub(/^[ \t]+/, ""); bullet = bullet " " $0; next }
    { flush() }
    END {
        flush()
        if (over) {
            printf "ERROR: %d changelog bullet(s) over %d words. Split each into shorter bullets, one claim each.\n", over, cap
            exit 1
        }
    }
' >&2
