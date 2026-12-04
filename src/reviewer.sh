#!/bin/sh
# The default reviewer `saga review` starts: it hands the brief to a reviewer agent in a read-only sandbox, then presents
# the unlock id with the agent's answer, so the agent never holds the id or writes the saga's state.
set -eu

brief=$(mktemp)
last=$(mktemp)
trap 'rm -f "$brief" "$last"' EXIT

input=$(cat)
id=$(printf '%s\n' "$input" | sed -n 's/^unlock id: //p')
{
  printf '%s\n' "$input" | grep -v '^unlock id: '
  echo
  echo "Do not edit scripts/review or the saga files."
  echo "End your reply with your answer: a line holding only approve when nothing is wrong, a line holding only reject followed by your numbered findings, or a line holding only escalate followed by the reason only the user can decide."
} >"$brief"

# SAGA_REVIEWER is any command reading the brief on standard input and printing its reply, such as `claude -p`.
case "${SAGA_REVIEWER:-codex}" in
  codex) codex exec --sandbox read-only --skip-git-repo-check --ephemeral -o "$last" - <"$brief" >/dev/null 2>&1 ;;
  *) sh -c "$SAGA_REVIEWER" <"$brief" >"$last" ;;
esac

# The answer is the last line holding only approve, reject or escalate, and the lines after it are its text.
answer=$(awk '/^(approve|reject|escalate)$/ { start = NR } { line[NR] = $0 } END { if (start) for (i = start; i <= NR; i++) print line[i] }' "$last")
kind=$(printf '%s\n' "$answer" | head -n 1)
text=$(printf '%s\n' "$answer" | tail -n +2)
case "$kind" in
  approve) exec saga unlock "$id" approve ;;
  reject | escalate) exec saga unlock "$id" "$kind" "$text" ;;
  *) exec saga unlock "$id" escalate "the reviewer gave no answer" ;;
esac
