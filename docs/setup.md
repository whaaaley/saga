# Recommended setup

saga starts and supervises the `agent_review` and `agent_build` commands `tools.config.json` names, but confines none of them, so how far an agent can reach is up to the setup around it.
This is the setup we run on Linux, one section per tool, each saying what it does for saga, how we configure it, and what it does not cover.
Copy what fits.

## Agents through scripts/review and scripts/build

We name this repository's two scripts in `tools.config.json`, Codex reviewing and Claude Code building:

```json
{
  "saga": {
    "agent_review": "sh scripts/review <session id>",
    "agent_build": "sh scripts/build <session id>"
  }
}
```

Each script resumes the Codex session id the tools config passes it, and runs `saga verify-run` first, so an agent started by hand is refused.

What Codex enforces on its own:

- Codex in its `workspace-write` sandbox can write anywhere in the project, and in `read-only` it writes nothing.

Checked by running it with codex-cli 0.156.1.
Unverified: whether Codex keeps a resumed session's sandbox when the session started under another.

## bubblewrap around every agent

bubblewrap (`bwrap`) runs a program in its own view of the file system, which the kernel enforces: the whole disk is mounted read-only and only the folders listed are writable, so a write anywhere else fails with `Read-only file system` whichever tool the agent uses, a shell command or its own edit tool alike.
It needs no root, only unprivileged user namespaces, which Debian enables by default.

We wrap only the agent, never the whole script, since `scripts/review` settles the verdict with `saga unlock`, which must write saga's state outside the sandbox.
In the project's own copy of each script we define a `jail` function and put it in front of each agent command, as `exec jail codex exec resume "$1" -c 'sandbox_mode="read-only"' -`, leaving `saga verify-run` and `saga unlock` outside it.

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
