#!/usr/bin/env bash
# Vercel "Ignored Build Step" — executed in the project root directory (site/).
#   exit 0  -> skip the build (nothing under site/ changed)
#   exit !0 -> run the build
#
# Why not just `git diff --quiet HEAD^ HEAD -- .`? That compares only the
# tip commit with its parent, so a multi-commit push (e.g. a release that
# ships rust + site commits) with site changes in a non-tip commit would be
# wrongly skipped. Prefer the range Vercel gives us via
# VERCEL_GIT_PREVIOUS_SHA..VERCEL_GIT_COMMIT_SHA when it is available and
# resolvable, and fall back to the parent comparison otherwise.
set -u

commit="${VERCEL_GIT_COMMIT_SHA:-HEAD}"
previous="${VERCEL_GIT_PREVIOUS_SHA:-}"

# Manual redeploy / branch sync of the same commit: build.
[ -n "$previous" ] && [ "$previous" = "$commit" ] && exit 1

if [ -n "$previous" ] && git cat-file -e "${previous}^{commit}" 2>/dev/null; then
  git diff --quiet "$previous" "$commit" -- .
  exit $?
fi

# First deployment on this branch or rewritten history: compare the tip with
# its parent. On a root commit this errors (exit !0), which builds — safe.
git diff --quiet HEAD^ HEAD -- .
exit $?
