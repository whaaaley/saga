# Harnesses

A harness is the program that runs your agent, such as Claude Code. This page says how to connect one to saga, so the agent keeps going until its saga is done.

For Claude Code, [two hooks](#claude-code-hooks) do it. For any other harness that can run a command on its events, two commands do:

| When | Run |
| --- | --- |
| a session starts | `saga status`, and give the agent what it prints |
| the agent stops | `saga go --session <id>` in the background, and wake the agent when it exits 2 |

## Seeing a saga through

To have an agent see a saga through:

1. Copy [the starter set](sagas.md#the-starter-set) into `~/.config/saga/`.
2. Copy `~/.config/saga/scripts/check` into the project as `scripts/check`, and fill it in for the project.
3. Set `hooks.review = "sh scripts/review <agent>"` in the global config, so every project runs the same reviewer. A project that needs its own copies `scripts/review` into its tree and sets `hooks.review` in its `.saga/config.toml`, which overrides the global one.
4. Connect the harness, as the sections below state.
5. Run `saga start <saga>`, and once the plan is settled press Begin in the window.

The agent then works the step `saga status` prints and runs `saga go`. The run checks the step, goes on through every gate that passes, and stops when the agent or the user has something to answer.
While the agent sleeps, the `saga go --session` started at its stop keeps the saga moving as the user answers. It wakes the agent only when a stop needs the agent's work.

## Harness points

saga holds no code for any harness. It defines the points a harness drives it at, each one shell command run in the project folder and judged by its exit status alone.

### Session start

Run when a session starts, resumes, or comes back from a compaction:

```sh
out=$(saga status 2> /dev/null); case $? in 1|3) printf '%s\n' "$out" ;; esac
```

- While any saga is not complete it prints what `saga status` prints, each started saga's block with its `next:` line, for the harness to put into the agent's context.
- Once every saga is complete, or `saga status` refuses, as when a saga cannot be read, it prints nothing.
- It exits 0 either way, so a session always starts, and a refusal reaches the agent at its first saga command.

### Agent stop

Run in the background each time the agent stops, `<id>` being the harness's own session id, of letters, digits and dashes:

```sh
saga go --session <id>
```

This background process is called the driver. It drives every started saga the session owns, as [`saga go`](commands.md#saga-go) states, so a check or review that runs for minutes never holds the stop.

| It ends with | When | The harness |
| --- | --- | --- |
| exit 2 and the stop message | a run stopped on something the agent answers | wakes the session with it |
| exit 2 and a line naming the user's answer | the user pressed Accept or Reject, saga acted on it, and no new stop followed | wakes the session with it |
| exit 0 | 12 hours, saga's own `WAIT_TIMEOUT`, passed with nothing to wake it for | lets the session sleep |

- A stop only the user answers never wakes the agent. The driver waits on the user's answer, drives again after an Accept, and wakes the agent with a Reject's reason.
- A later stop of the same session replaces the driver of the one before.
- A harness whose background command has a timeout sets it to at least `WAIT_TIMEOUT`.

## Claude Code hooks

Put these two hooks in the project's `.claude/settings.json`. The first puts the active step back into the agent's context, and the second drives the saga each time the agent stops:

```json
{
  "hooks": {
    "SessionStart": [{
      "hooks": [{ "type": "command", "command": "cd \"$CLAUDE_PROJECT_DIR\" || exit 0; s=$(jq -r .session_id); out=$(saga status --session \"$s\" 2>/dev/null); case $? in 1|3) printf '%s\\n' \"$out\";; esac" }]
    }],
    "Stop": [{
      "hooks": [{ "type": "command", "asyncRewake": true, "timeout": 43200, "command": "cd \"$CLAUDE_PROJECT_DIR\" || exit 0; saga go --session \"$(jq -r .session_id)\"" }]
    }]
  }
}
```

A session owns a saga once its `saga go --session <id>` has driven it, or when it started it with `saga start --session <id>`, as [Session-owned sagas](commands.md#session-owned-sagas) states.

`SessionStart` runs on startup, resume, and after compaction:

- It prints the active step of each saga the session owns, or that no session owns, with its `next:` line.
- It names any saga another session owns, so a resumed session under a new id sees which to take.

`Stop` runs in the background with `asyncRewake`, so the agent's stop always goes through:

- `saga go --session` exits 2 on a stop the agent answers, a Reject among them, or once saga acted on the user's Accept. What it wakes the session with is on stderr, which Claude Code hands to the agent. `waiting for the user` and the `passed step` lines are on stdout.
- `--session` keeps one driver per session however many times the session stops.
- Its `timeout` matches `WAIT_TIMEOUT`, in seconds, since Claude Code otherwise stops a background hook after its default.

### An agent started above the project

In a workspace holding several projects, `$CLAUDE_PROJECT_DIR` is the workspace, so the hooks have to find the project themselves. Put these in the workspace's `.claude/settings.json` instead. This is the `Stop` entry:

```json
{ "type": "command", "asyncRewake": true, "timeout": 43200, "command": "input=$(cat); s=$(printf %s \"$input\" | jq -r .session_id); t=$(printf %s \"$input\" | jq -r .transcript_path); d=$(grep -o '\"cwd\":\"[^\"]*\"' \"$t\" 2>/dev/null | sort | uniq -c | sort -rn | head -1 | sed 's/.*\"cwd\":\"//; s/\"$//'); [ -n \"$d\" ] || d=$(printf %s \"$input\" | jq -r .cwd); while [ \"$d\" != / ] && [ ! -d \"$d/.saga/state\" ]; do d=$(dirname \"$d\"); done; [ -d \"$d/.saga/state\" ] || exit 0; cd \"$d\" && saga go --session \"$s\"" }
```

- It walks up to the nearest folder holding `.saga/state`, from the folder the session has worked in most, read from the `cwd` lines of its transcript.
- So a session that stops once inside another project's repository does not drive that project.
- Outside any project it does nothing.

The `SessionStart` entry finds the project the same way, the shared lookup ending in `cd "$d"` before its command:

```json
{ "type": "command", "command": "input=$(cat); t=$(printf %s \"$input\" | jq -r .transcript_path); d=$(grep -o '\"cwd\":\"[^\"]*\"' \"$t\" 2>/dev/null | sort | uniq -c | sort -rn | head -1 | sed 's/.*\"cwd\":\"//; s/\"$//'); [ -n \"$d\" ] || d=$(printf %s \"$input\" | jq -r .cwd); while [ \"$d\" != / ] && [ ! -d \"$d/.saga/state\" ]; do d=$(dirname \"$d\"); done; [ -d \"$d/.saga/state\" ] || exit 0; s=$(printf %s \"$input\" | jq -r .session_id); cd \"$d\" || exit 0; out=$(saga status --session \"$s\" 2>/dev/null); case $? in 1|3) printf '%s\\n' \"$out\";; esac" }
```

- A new session's transcript holds no `cwd` line yet, so it falls back to the folder the session started in, and stays silent above the project.

## Recommended setup

saga runs whatever `hooks.review` and `hooks.build` commands the saga config names. It starts and supervises them, but confines none of them, so you sandbox and connect agents as you like.
[Recommended setup](setup.md) has the one we run on Linux, to copy from: the scripts that run each agent, bubblewrap around them, and the rules that keep Claude Code from answering for you.

Each claim there about what a tool confines says whether it was checked by running it, as `.saga/probe.md` records, naming the versions it was checked with. The rest is marked unverified, such as whether Codex's shell commands and its patch tool stay inside bubblewrap's writable folders, which the probe never saw run.
