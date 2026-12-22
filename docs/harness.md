# Harnesses

How an agent harness drives saga, with the hooks for Claude Code.

## Recommended setup

saga runs whatever `hooks.review` and `hooks.build` commands the saga config names, starting and supervising them itself but confining none of them and holding no code for any one agent harness, so each user sandboxes and wires up agents as they like.
`docs/setup.md` describes the setup we run on Linux, one section per tool, each saying what it does for saga, how we configure it, and what it does not cover, so a user copies what fits:

- **Agents through `scripts/review` and `scripts/build`:** the saga config naming them, and the limits each agent CLI does and does not enforce on its own.
- **bubblewrap around every agent:** the `bwrap` command that mounts the whole disk read-only and binds writable only the folders a builder may change, its session folder and the agent's own state folder, with the reviewer given no writable project folder; why a writable file is granted as its folder, since an agent saving through a temporary file renames it over the original, and why Codex's own sandbox is turned off inside it.
- **Claude Code:** the hooks below and the `permissions.deny` rules Prevention lists.

Each claim in `docs/setup.md` about what a tool confines says whether it was checked by running it, as `.saga/probe.md` records, naming the versions it was checked with, and marks the rest unverified, such as whether Codex's shell commands and its patch tool stay inside bubblewrap's writable folders, which the probe never saw run.

## Harness points

saga holds no code for any harness, so it defines the points a harness drives it at, each one shell command a harness runs from its own event in the project folder, judged by its exit status alone; any harness that runs a command on these events and reads its exit status wires them.

Session start, run when a session starts, resumes, or comes back from a compaction:

```sh
out=$(saga status 2> /dev/null); case $? in 1|3) printf '%s\n' "$out" ;; esac
```

- While any saga is not complete it prints what `saga status` prints, each started saga's block with its `next:` line, for the harness to put into the agent's context; once every saga is complete, or `saga status` refuses, as when a saga cannot be read, it prints nothing. It exits 0 either way, so a session always starts and a refusal reaches the agent at its first saga command.

Agent stop, run in the background each time the agent stops, `<id>` the harness's own session id, of letters, digits and dashes:

```sh
saga go --session <id>
```

- It drives every started saga as [`saga go`](commands.md#saga-go) states, so a check or review that runs for minutes never holds the stop, and exits 2 with the stop message once a run stops on something the agent answers, or with the press line once an acted press leaves no new stop, for the harness to wake the session with it; it exits 0 after `WAIT_TIMEOUT` having woken nothing, so the session sleeps, and a later stop of the same session replaces it.
- A stop only the user answers never wakes the agent: the driver waits on the user's answer, drives again after an Accept, and wakes the agent with a Reject's reason.
- A harness whose background command has a timeout sets it to at least `WAIT_TIMEOUT`.

The Claude Code hooks below wire these three points into Claude Code, as one example of a harness doing so.

## Seeing a saga through

To have an agent see a saga through:

1. Copy the chapters and sagas you want from the saga-library repository into the project or `~/.config/saga/`, `scripts/check` into the project, filled in for it, and `scripts/review` into `~/.config/saga/scripts/`, setting `hooks.review = "sh scripts/review"` in the global config, so every project runs the same reviewer; a project that needs its own copies `scripts/review` into its tree and sets `hooks.review = "sh scripts/review"` in its `.saga/config.toml`, which overrides the global one.
2. Run `saga start <saga>`, and once the plan is settled press Begin in the window.
3. Set the harness to run `saga go --session <id>` in the background each time the agent stops, waking the agent when it exits 2; in Claude Code the hooks below do this.
4. The agent works the step `saga status` prints and runs `saga go`; the run checks it, goes on through every gate that passes, and stops when the agent or the user has something to answer. The Stop hook carries on from the user's answers while the agent sleeps, and wakes it only with a stop it answers.

## Claude Code hooks

Two hooks in the project's `.claude/settings.json` keep a Claude Code agent on its saga: the first puts the active step back into the agent's context, and the second drives the saga each time the agent stops and wakes the agent only with a stop it answers:

```json
{
  "hooks": {
    "SessionStart": [{
      "hooks": [{ "type": "command", "command": "cd \"$CLAUDE_PROJECT_DIR\" || exit 0; s=$(jq -r .session_id); out=$(saga status --session \"$s\" 2>/dev/null); case $? in 1|3) printf '%s\\n' \"$out\";; esac" }]
    }],
    "Stop": [{
      "hooks": [{ "type": "command", "asyncRewake": true, "timeout": 43200, "command": "cd \"$CLAUDE_PROJECT_DIR\" || exit 0; saga go --session \"$(jq -r .session_id)\" >&2" }]
    }]
  }
}
```

- `SessionStart` runs on startup, resume, and after compaction, and puts the active step of each saga the session owns, or that no session owns, and its `next:` line back into the agent's context, naming any saga another session owns, so a resumed session under a new id sees which to take.
- `Stop` runs in the background with `asyncRewake`, so the agent's stop always goes through: `saga go --session` exits 2 on a stop the agent answers, a Reject among them, or an acted press, which Claude Code turns into a message that wakes the same session with it; `--session` keeps one driver per session however many times the session stops, and its `timeout` matches `WAIT_TIMEOUT`, in seconds, since Claude Code otherwise stops a background hook after its default.
- An agent started in a folder above the project, such as a workspace holding several, finds the project from the session's working directory instead of `$CLAUDE_PROJECT_DIR`; this `Stop` entry in the workspace's `.claude/settings.json` walks up to the nearest folder holding `.saga/state` from the folder the session has worked in most, read from the `cwd` lines of its transcript, so a session that stops once inside another project's repository does not drive that project, and does nothing outside one:

```json
{ "type": "command", "asyncRewake": true, "timeout": 43200, "command": "input=$(cat); s=$(printf %s \"$input\" | jq -r .session_id); t=$(printf %s \"$input\" | jq -r .transcript_path); d=$(grep -o '\"cwd\":\"[^\"]*\"' \"$t\" 2>/dev/null | sort | uniq -c | sort -rn | head -1 | sed 's/.*\"cwd\":\"//; s/\"$//'); [ -n \"$d\" ] || d=$(printf %s \"$input\" | jq -r .cwd); while [ \"$d\" != / ] && [ ! -d \"$d/.saga/state\" ]; do d=$(dirname \"$d\"); done; [ -d \"$d/.saga/state\" ] || exit 0; cd \"$d\" && saga go --session \"$s\" >&2" }
```

- The `SessionStart` hook finds the project the same way, the shared lookup ending in `cd "$d"` before its command; a new session's transcript holds no `cwd` line yet, so it falls back to the folder the session started in and stays silent above the project:

```json
{ "type": "command", "command": "input=$(cat); t=$(printf %s \"$input\" | jq -r .transcript_path); d=$(grep -o '\"cwd\":\"[^\"]*\"' \"$t\" 2>/dev/null | sort | uniq -c | sort -rn | head -1 | sed 's/.*\"cwd\":\"//; s/\"$//'); [ -n \"$d\" ] || d=$(printf %s \"$input\" | jq -r .cwd); while [ \"$d\" != / ] && [ ! -d \"$d/.saga/state\" ]; do d=$(dirname \"$d\"); done; [ -d \"$d/.saga/state\" ] || exit 0; s=$(printf %s \"$input\" | jq -r .session_id); cd \"$d\" || exit 0; out=$(saga status --session \"$s\" 2>/dev/null); case $? in 1|3) printf '%s\\n' \"$out\";; esac" }
```
