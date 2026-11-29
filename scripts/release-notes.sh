#!/usr/bin/env bash
# Prints the notes for a release as Markdown: one line for every change since
# the release before it, taken from the commit subjects, oldest first.
#
#   scripts/release-notes.sh v0.2.0            # a tagged release
#   scripts/release-notes.sh HEAD              # what the next release would say
#
# The second argument, or GITHUB_REPOSITORY, is the repository as owner/name.
# With it the notes end with a link to the full comparison.
#
# A commit subject is the changelog line, so it should say what changed for
# someone using the app. Merge commits are left out, as are commits that only
# mark a release ("Release 0.2.0"); ", and release 0.2.0" is cut from the end
# of a subject that did something else as well.
set -euo pipefail

TAG="${1:?usage: release-notes.sh <tag or commit> [owner/name]}"
REPO="${2:-${GITHUB_REPOSITORY:-}}"

# The release before this one: the nearest version tag behind it.
PREVIOUS="$(git describe --tags --abbrev=0 --match 'v[0-9]*' "${TAG}^" 2>/dev/null || true)"
RANGE="${PREVIOUS:+${PREVIOUS}..}${TAG}"

CHANGES="$(
  git log --no-merges --reverse --pretty='%s' "$RANGE" |
    sed -E 's/,? and release [0-9]+\.[0-9]+\.[0-9]+$//' |
    grep -v -E '^Release [0-9]+\.[0-9]+\.[0-9]+$' || true
)"

echo "## What's changed"
echo
if [ -z "$CHANGES" ]; then
  echo "Nothing changed in the app itself."
else
  printf '%s\n' "$CHANGES" | sed 's/^/- /'
fi

if [ -n "$REPO" ]; then
  echo
  if [ -n "$PREVIOUS" ]; then
    echo "**Full changelog**: https://github.com/${REPO}/compare/${PREVIOUS}...${TAG}"
  else
    echo "**Full changelog**: https://github.com/${REPO}/commits/${TAG}"
  fi
fi
