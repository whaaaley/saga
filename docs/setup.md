# Recommended setup

saga starts and supervises the `hooks.review` and `hooks.build` commands the saga config names, but confines none of them, so how far an agent can reach is up to the setup around it.
This is the setup we run on Linux, one section per tool, each saying what it does for saga, how we configure it, and what it does not cover.
Copy what fits.

## Agents through scripts/review and scripts/build

We name the reviewer and builder in the global `~/.config/saga/config.toml`, Codex reviewing through the saga-library repository's `scripts/review`, copied into `~/.config/saga/scripts/`:

```toml
[saga]
hooks.review = "sh scripts/review"
hooks.build = "sh scripts/build --conversation <id>"
```

A command set in the global config, top-level or under `[project."<path>"]`, runs its script from `~/.config/saga/`; the same table in a project's `.saga/config.toml` runs it from the project folder instead, as the README's "Where saga finds its config" states.

saga ships no builder script: one who turns the `builder` feature on writes their own `scripts/build` in the folder of the config naming it, as ours hands the brief to `agy -p` with the arguments the saga config gives it, so `--conversation <id>` resumes one conversation.
Each script runs `saga verify-run` first, so an agent started by hand is refused.
`scripts/review` hands the brief to codex through `via`, keeping one codex session per saga run in `SAGA_REVIEW_DIR`, as the README states.

### via for scripts/review

`scripts/review` runs two `via` targets, `codex` to start a session and `codex-resume` to resume one, which a copy of the script needs in the user's `~/.config/via/via.toml`:

```toml
[target.codex]
argv = ["codex", "exec", "--json", "--skip-git-repo-check", "-c", "approval_policy=\"never\""]
output = ["jq", "-n", "--unbuffered", "-r", "-f", "codex.jq"]
flags.p = ["{}"]
flags.model = ["--model", "{}"]
flags.effort = ["-c", "model_reasoning_effort=\"{}\""]
flags.sandbox = ["-c", "sandbox_mode=\"{}\""]

[target.codex-resume]
argv = ["codex", "exec", "resume", "--json", "--skip-git-repo-check", "-c", "approval_policy=\"never\""]
output = ["jq", "-n", "--unbuffered", "-r", "-f", "codex.jq"]
flags.session = ["{}"]
flags.p = ["{}"]
flags.model = ["--model", "{}"]
flags.effort = ["-c", "model_reasoning_effort=\"{}\""]
flags.sandbox = ["-c", "sandbox_mode=\"{}\""]
```

Both read codex's JSON events through `~/.config/via/codex.jq`, which prints `session: <id>` when a session starts, so the script keeps the id, `tool: <command>` as each command starts, the tokens line when codex reported both counts, never a zero standing in for a missing one, and the final answer last, where saga reads the verdict:

```jq
# Turns `codex exec --json` events into saga's agent lines: `tool: <command>` as each command starts, the agent's
# commentary as text, then once the turn ends the tokens line and the final answer last, since saga reads the last
# line as the verdict and codex reports usage only after the answer.
# A new thread prints `session: <id>` first, so a script can resume it.
# Error items (codex config warnings) are dropped.
foreach inputs as $event ({final: null, lines: []};
  .lines = []
  | ($event.item // {}) as $item
  | if $event.type == "thread.started"
    then .lines = ["session: \($event.thread_id)"]
    elif $event.type == "item.started" and $item.type == "command_execution"
    then .lines = ["tool: \($item.command | .[0:200])"]
    elif $event.type == "item.completed" and $item.type == "agent_message" and $item.phase == "final_answer"
    then .final = $item.text
    elif $event.type == "item.completed" and $item.type == "agent_message"
    then .lines = [$item.text]
    elif $event.type == "turn.completed"
    then ($event.usage // {}) as $usage
      | .lines = (if ($usage.input_tokens | type) == "number" and ($usage.cached_input_tokens | type) == "number"
          then [({tokens: {new: ($usage.input_tokens - $usage.cached_input_tokens), cached: $usage.cached_input_tokens}} | tojson)]
          else [] end) + (if .final then [.final] else [] end)
      | .final = null
    else . end;
  .lines[])
```

What Antigravity enforces on its own:

- Antigravity limits no paths or commands before acting, so the builder can edit anything in the project and run any command.

Checked by running it with the Antigravity CLI as saga's builder, resuming its own conversation.
Unverified: whether a builder told to stay inside its folders leaves every other file as it found it.

## bubblewrap around every agent

bubblewrap (`bwrap`) runs a program in its own view of the file system, which the kernel enforces: the whole disk is mounted read-only and only the folders listed are writable, so a write anywhere else fails with `Read-only file system` whichever tool the agent uses, a shell command or its own edit tool alike.
It needs no root, only unprivileged user namespaces, which Debian enables by default.

We wrap only the agent, never the whole script, since `saga verify-run` reads saga's state outside the sandbox.
The reviewer answers by printing its verdict as its reply's last line, which saga reads from the script's output, so nothing inside the sandbox writes saga's state.
`scripts/review` keeps the session id codex prints in `$SAGA_REVIEW_DIR/session`, which the reviewer's sandbox leaves writable.
In the project's own copy of each script we define a `jail` function and put it in front of each agent command, calling it directly, as `jail agy -p "$(cat)" "$@"`, since `exec` runs only a program on the PATH and never a shell function.
`saga verify-run` stays outside it.

The builder's copy lets the agent write only the folders it works in, its session folder and the agent's own state folder, where its login and sessions live:

```sh
jail() {
  bwrap --ro-bind / / --dev /dev --proc /proc --tmpfs /tmp \
    --bind "$PWD/src" "$PWD/src" \
    --bind "$PWD/tests" "$PWD/tests" \
    --bind "$SAGA_BUILD_DIR" "$SAGA_BUILD_DIR" \
    --bind "$HOME/.gemini" "$HOME/.gemini" \
    -- "$@"
}
```

The reviewer's copy gives the agent no writable project folder, only its session folder and its agent's state:

```sh
jail() {
  bwrap --ro-bind / / --dev /dev --proc /proc --tmpfs /tmp \
    --bind "$SAGA_REVIEW_DIR" "$SAGA_REVIEW_DIR" \
    --bind "$HOME/.codex" "$HOME/.codex" \
    -- "$@"
}
```

The saga config keeps naming the scripts as above.

Neither script hands its agent a file of its own: the brief goes in on standard input and the reply comes back on standard output, so nothing needs a folder both sides of the sandbox see.

A file the builder may change, such as `README.md`, is granted as its folder rather than as the file alone.
Claude Code's Write tool saves to a temporary file beside the target and renames it over it, and a file bound on its own cannot be replaced that way, so the save fails.

Codex wraps each shell command in a bubblewrap sandbox of its own, which fails inside ours when it cannot set up its files.
In the reviewer's copy we change `--sandbox read-only`, the flag `scripts/review` passes `via`, to `--sandbox danger-full-access`, since ours already confines it.
The builder runs `agy`, which has no sandbox of its own to turn off.

Checked by running it with bubblewrap 0.12.0, Claude Code and Codex: with only `src/` writable, Claude's Write tool and its shell were both refused outside it, and Codex's edit tool was refused outside it.
Unverified: whether Codex's shell commands and its patch tool stay inside the writable folders, since its shell never ran and its patch tool failed on its own error before writing.

## Claude Code

The working agent runs in Claude Code with the hooks the README's Claude Code hooks section lists, which keep it on its step and wake it when the user presses.

We also add these to `permissions.deny` in its settings, so it cannot read a sign-off key or answer a request itself:

```json
{
  "permissions": {
    "deny": [
      "Read(~/.local/state/saga/unlock/**/*.key)",
      "Bash(saga decide:*)",
      "Bash(parity decide:*)"
    ]
  }
}
```
