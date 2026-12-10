# Recommended setup

saga starts and supervises the `agent_review` and `agent_build` commands `tools.config.json` names, but confines none of them, so how far an agent can reach is up to the setup around it.
This is the setup we run on Linux, one section per tool, each saying what it does for saga, how we configure it, and what it does not cover.
Copy what fits.

## Agents through scripts/review and scripts/build

We name this repository's two scripts in `tools.config.json`, Codex reviewing and Claude Code building:

```json
{
  "saga": {
    "agent_review": "sh scripts/review --agent codex",
    "agent_build": "sh scripts/build --agent claude"
  }
}
```

Each script keeps its agent's session in `SAGA_REVIEW_DIR` or `SAGA_BUILD_DIR`, so each run reads the ones before it, and runs `saga verify-run` first, so an agent started by hand is refused.

What each agent CLI enforces on its own differs:

- Claude Code refuses a tool outside the list `scripts/build` passes before it runs, so it edits only each crate's `src/` and `tests/` and `README.md`.
- Codex in its `workspace-write` sandbox can write anywhere in the project, and in `read-only` it writes nothing.
- Antigravity limits no paths or commands before acting.

Checked by running it with Claude Code 2.1.340 and codex-cli 0.156.1.
Unverified: Antigravity's limits, which we have not run under saga.

## bubblewrap around every agent

bubblewrap (`bwrap`) runs a program in its own view of the file system, which the kernel enforces: the whole disk is mounted read-only and only the folders listed are writable, so a write anywhere else fails with `Read-only file system` whichever tool the agent uses, a shell command or its own edit tool alike.
It needs no root, only unprivileged user namespaces, which Debian enables by default.

We wrap only the agent, never the whole script, since `scripts/review` settles the verdict with `saga unlock`, which must write saga's state outside the sandbox.
In the project's own copy of each script we define a `jail` function and put it in front of each agent command, as `jail claude -p --resume "$id" "$@" <"$brief"`, leaving `saga verify-run` and `saga unlock` outside it.

The builder's copy lets the agent write only the folders it works in, its session folder and the agent's own state folder, where its login and sessions live:

```sh
jail() {
  bwrap --ro-bind / / --dev /dev --proc /proc --tmpfs /tmp \
    --bind "$PWD/src" "$PWD/src" \
    --bind "$PWD/tests" "$PWD/tests" \
    --bind "$SAGA_BUILD_DIR" "$SAGA_BUILD_DIR" \
    --bind "$HOME/.claude" "$HOME/.claude" \
    --bind "$HOME/.claude.json" "$HOME/.claude.json" \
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

`tools.config.json` keeps naming the scripts as above.

Each script hands files to its agent through `mktemp`, such as the file Codex writes its last reply to with `-o`, and the sandbox's own `/tmp` hides those from the script, so the copy sets `TMPDIR` to its session folder, `SAGA_REVIEW_DIR` or `SAGA_BUILD_DIR`, before its first `mktemp`, where both sides see them.

A file the builder may change, such as `README.md`, is granted as its folder rather than as the file alone.
Claude Code's Write tool saves to a temporary file beside the target and renames it over it, and a file bound on its own cannot be replaced that way, so the save fails.

Codex wraps each shell command in a bubblewrap sandbox of its own, which fails inside ours when it cannot write the files it sets up in the project.
In the copy we change the `sandbox_mode` the script passes Codex, `workspace-write` in `scripts/build` and `read-only` in `scripts/review`, to `danger-full-access`, since ours already confines it.

Checked by running it with bubblewrap 0.12.0, Claude Code through claude-agent-acp 0.95.0 and Codex through codex-acp 2.13.0: with only `src/` writable, Claude's Write tool and its shell were both refused outside it, and Codex's edit tool was refused outside it.
Unverified: whether Codex's shell commands and its patch tool stay inside the writable folders, since its shell never ran and its patch tool failed on its own error before writing.

## acpx as a runner

acpx 0.22.0 runs many agent CLIs through the Agent Client Protocol behind one command, so one config line can name any of them.
It reads the brief on standard input with `-f -` and passes the agent's reply through with `--format text`, so the `verdict <id>: <word>` line reaches saga as the agent printed it.

Its permission flags, `--deny-all` and `--allowed-tools`, confine no agent: Claude and Codex both wrote outside the allowed folder without sending a permission request, so the flags never saw the write.
We run acpx inside bubblewrap when we use it, never in place of it.

acpx keeps sessions under `~/.acpx/`, never in `SAGA_REVIEW_DIR`, so a command that resumes a named session stores the name it chose in the review folder, which saga clears whenever the saga starts over.

Checked by running it with acpx 0.22.0, claude-agent-acp 0.95.0 and codex-acp 2.13.0.
acpx's own pinned Codex adapter, 1.13.1, refused our configured model, so we pointed `--agent` at codex-acp 2.13.0.
Unverified: every agent acpx supports other than Claude and Codex.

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
