#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."

# Cuts a release once the checks pass, counting the patch up within the release series.
# Edit the series line to bump the minor when a feature ships.
# Tags are never moved or reused, since a module proxy or registry caches each version for good.
series=v0.2
[ -n "${GITHUB_SHA:-}" ] || { echo "GITHUB_SHA is not set" >&2; exit 1; }

prev=$(git describe --tags --match 'v*' --abbrev=0 2>/dev/null || true)
last=$(git tag -l "$series.*" --sort=-version:refname | awk -v prefix="$series." '
  !found && substr($0, length(prefix) + 1) ~ /^(0|[1-9][0-9]*)$/ { print; found = 1 }
')
patch=0
[ -z "$last" ] || patch=$(( ${last#"$series."} + 1 ))
tag="$series.$patch"

# A previous tag already at HEAD on a back-to-back deploy leaves an empty range, so the body still carries the head commit.
notes=$(git log "${prev:+$prev..}HEAD" --oneline)
notes=${notes:-$(git log -1 HEAD --oneline)}

# The tag goes on the commit the checks ran on, since without --target gh tags the default branch's newest commit.
gh release create "$tag" --target "$GITHUB_SHA" --title "Release $tag" --notes "$notes"
[ -z "${GITHUB_OUTPUT:-}" ] || echo "tag=$tag" >> "$GITHUB_OUTPUT"
