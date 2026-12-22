#!/usr/bin/env bash
set -euo pipefail
code='*.rs'; others='' # this project's files, then any projects to compare as name|files|repository|tag, split by spaces
check=; [ "${1:-}" != --check ] || { check=1; shift; }
out=$(cd "${1:-$(dirname "$0")/..}" && pwd)
cd "$(dirname "$0")/.."

# Writes results-size.svg into the folder given, the repository root by default: lines of code, tests included, without blanks, comments, generated files or fixtures.
# With --check it writes nothing and clones nothing, and fails when the chart there shows another count for this project.
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

# Counts the tracked files matching $2 in the repository at $1.
count() {
  git -C "$1" ls-files -z -- "$2" >"$scratch/tracked"
  (cd "$1" && perl -0 -lne 'print unless m{(^|/)(vendor|third_party|testdata|fixtures|grammars)/} || !-e' "$scratch/tracked" | LC_ALL=C xargs -0r awk '
    function finish() { if (!generated) total += lines; lines = block = generated = 0 }
    FNR == 1 { finish() }
    { gsub(/^[ \t\r]+|[ \t\r]+$/, "") }
    (block || /^(\/\/|\/\*)/) && /Code generated|@generated/ { generated = 1 }
    block { if (at = index($0, "*/")) { block = 0; if (substr($0, at + 2) ~ /[^ \t]/) lines++ } next }
    $0 == "" || /^\/\// { next }
    /^\/\*/ { block = !index($0, "*/"); next }
    { lines++ }
    END { finish(); print total + 0 }') | awk '{ total += $1 } END { print total + 0 }'
}

own=$(count . "$code")
[ "$own" -gt 0 ] || { echo "loc: no lines of code in $code" >&2; exit 1; }
if [ -n "$check" ]; then
  shown=$(sed -n 's/.*aria-label="Lines of code: [^ ]* \([0-9]*\).*/\1/p' "$out/results-size.svg")
  [ "$shown" = "$own" ] || { echo "results-size.svg shows ${shown:-no} lines, but the tracked files hold $own: run scripts/loc.sh" >&2; exit 1; }
  exit 0
fi
# Named by the repository it was cloned from, so a clone in another folder draws the same chart, or by the folder when it has no origin.
name=$(basename -s .git "$(git remote get-url origin 2>/dev/null || pwd)")
printf '%s|%s\n' "$name" "$own" >"$scratch/rows"
read -ra compared <<<"$others"
for other in ${compared[@]+"${compared[@]}"}; do
  read -r name files repository tag <<<"${other//|/ }"
  git clone --quiet --depth 1 --branch "$tag" "$repository" "$scratch/$name" 2>"$scratch/error" || { cat "$scratch/error" >&2; exit 1; }
  lines=$(count "$scratch/$name" "$files")
  [ "$lines" -gt 0 ] || { echo "loc: no lines of code in $name's $files" >&2; exit 1; }
  printf '%s %s|%s\n' "$name" "$tag" "$lines" >>"$scratch/rows"
done

awk -F'|' '
  { name[NR] = $1; lines[NR] = $2; if ($2 > most) most = $2; label = label (NR > 1 ? ", " : "") $1 " " $2 }
  END {
    printf "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 720 %d\" role=\"img\" aria-label=\"Lines of code: %s\">\n", 28 + 22 * NR, label
    print "<style>.label, .value, .title { font: 13px ui-sans-serif, system-ui, sans-serif; fill: #6e7781 } .title { font-size: 14px; font-weight: 600 } .value { font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; font-size: 12px } .theirs { fill: #8c959f; fill-opacity: 0.6 } .ours { fill: #2f81f7 }</style>"
    print "<text x=\"0\" y=\"16\" class=\"title\">Lines of code, tests included, without blanks, comments or generated code</text>"
    for (i = 1; i <= NR; i++) {
      y = 22 + 22 * i
      printf "<text x=\"0\" y=\"%d\" class=\"label\">%s</text>\n", y, name[i]
      printf "<rect x=\"130\" y=\"%d\" width=\"%.1f\" height=\"14\" rx=\"3\" class=\"%s\"/>\n", y - 11, 480 * lines[i] / most, i == 1 ? "ours" : "theirs"
      printf "<text x=\"720\" y=\"%d\" text-anchor=\"end\" class=\"value\">%d lines</text>\n", y, lines[i]
    }
    print "</svg>"
  }' "$scratch/rows" >"$scratch/chart.svg"
mv "$scratch/chart.svg" "$out/results-size.svg"
sed 's/|/: /' "$scratch/rows"
