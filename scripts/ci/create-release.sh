#!/bin/bash
set -euo pipefail

# Cuts a release once the checks pass, numbered by the workflow run.
# GitHub sets GITHUB_RUN_NUMBER on every run, so the tag and the run share one number.
# The tag is semver, v0.1.<run>, and is never moved or reused, since a module proxy or registry caches each version for good.

if [ -z "${GITHUB_RUN_NUMBER:-}" ] || [ -z "${GITHUB_SHA:-}" ]; then
  echo "GITHUB_RUN_NUMBER and GITHUB_SHA must be set"
  exit 1
fi

PREV_TAG=$(git describe --tags --match 'v*' --abbrev=0 2>/dev/null || true)
RANGE="${PREV_TAG:+$PREV_TAG..HEAD}"
NOTES=$(git log ${RANGE:-HEAD} --oneline)

# A previous tag already at HEAD on a back-to-back deploy leaves an empty range, so the body still carries the head commit.
NOTES=${NOTES:-$(git log -1 HEAD --oneline)}

# The tag goes on the commit the checks ran on, since without --target gh tags the default branch's newest commit.
# saga update checks the downloaded archive against this digest before installing it.
sha256sum saga-linux-x86_64.tar.gz > saga-linux-x86_64.tar.gz.sha256

gh release create "v0.1.$GITHUB_RUN_NUMBER" --target "$GITHUB_SHA" --title "Release v0.1.$GITHUB_RUN_NUMBER" --notes "$NOTES" saga-linux-x86_64.tar.gz saga-linux-x86_64.tar.gz.sha256
