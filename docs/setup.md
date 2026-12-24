# Recommended setup

saga starts your reviewer and your builder, but it does not limit what they can do on your machine. That is up to the setup around it.
This page is the setup we run on Linux, one section per tool. Each says what the tool does for saga, how we set it up, and what it does not cover. Copy what fits.

The whole of it, in `~/.config/saga/config.toml`:

```toml
[saga]
hooks.review = "via review-claude"
hooks.build = "via build"
```

- The **reviewer** is an agent that reads a finished step and approves or rejects it.
- The **builder** is an agent that writes the code of an `agent_build` step, so the agent you talk to does not have to. It is optional.
- The **brief** is the text saga hands either of them on standard input, as [Gates](gates.md) states.

## Agents through via

The reviewer and the builder are each a [via](https://github.com/whaaaley/via) target in `~/.config/via/via.toml`, so every project runs the same ones and no script is needed.

### The starter set's reviewer

Start here. `library/via.toml` in this repository holds two targets for [via](https://github.com/whaaaley/via), and no script is needed. Each runs a reviewer who can only read:

- `via review-claude` runs `claude -p --restricted --strict-mcp-config --tools Read,Grep,Glob,Bash`. `--restricted` ignores the settings files that could allow more. A command that is not read-only asks for an approval, and nobody is there to give it, so it is refused.
- `via review-codex` runs `codex exec --sandbox read-only`. Its sandbox mounts the disk read-only for every command.

Checked by running each with Claude Code 2.1.357 and Codex 0.178.0. Each read a file and was refused `touch` on a new one.

### One conversation for each project

via keeps each target's conversation for each project, and resumes it on the next run. So the reviewer remembers its earlier reviews, and the builder remembers what it built, across every step, round and saga.

- A target's `keep.find` reads the conversation's id out of what the agent printed, and `keep.args` hands it back on the next run.
- The ids are in `~/.local/state/via/keep.toml`. Delete a project's line there to start a new conversation.

### The builder

saga ships no builder. Ours is a target beside the reviewer's:

```toml
[target.build]
argv = [
  "claude", "-p", "--output-format", "json", "--strict-mcp-config",
  "--settings", "{\"disableAllHooks\":true}",
  "--tools", "Read,Grep,Glob,Edit,Write,Bash", "--permission-mode", "auto",
]
keep.find = ["jq", "-r", "if type == \"array\" then last else . end | .session_id // empty"]
keep.args = ["--resume", "{}"]
output = ["jq", "-r", "if type == \"array\" then last else . end | .result // empty"]
flags.model = ["--model", "{}"]
flags.effort = ["--effort", "{}"]
```

`disableAllHooks` matters: with the hooks on, the builder would run saga inside the step saga is running.

The builder can edit the project and run commands, held only by Claude Code's auto mode, which is why the next section matters.

Checked by having it write a file and run a command on it, then asking about that file in a second run, which resumed the conversation.
Unverified: whether a builder told to stay inside its folders leaves every other file as it found it.

## bubblewrap around every agent

bubblewrap (`bwrap`) runs a program with its own view of the disk. Everything is read-only except the folders you list, and the kernel enforces it. A write anywhere else fails with `Read-only file system`, whether the agent uses a shell command or its own edit tool.
It needs no root, only unprivileged user namespaces, which Debian enables by default.

Save each command below as a script on your `PATH`, and put its name first in the target's `argv`, as `argv = ["jail-builder", "claude", "-p"]` and so on.

The builder may write the folders it works in, its session folder, and the agent's own state folder, where its login and sessions live:

```sh
#!/bin/sh
exec bwrap --ro-bind / / --dev /dev --proc /proc --tmpfs /tmp \
    --bind "$PWD/src" "$PWD/src" \
    --bind "$PWD/tests" "$PWD/tests" \
    --bind "$SAGA_BUILD_DIR" "$SAGA_BUILD_DIR" \
    --bind "$HOME/.claude" "$HOME/.claude" \
    -- "$@"
```

The reviewer may write no project folder, only its session folder and its agent's state:

```sh
#!/bin/sh
exec bwrap --ro-bind / / --dev /dev --proc /proc --tmpfs /tmp \
    --bind "$SAGA_REVIEW_DIR" "$SAGA_REVIEW_DIR" \
    --bind "$HOME/.codex" "$HOME/.codex" \
    -- "$@"
```

The saga config keeps naming the targets as above. What to know when you write yours:

- **Wrap only the agent, never via.** The reviewer answers by printing its verdict as its reply's last line, which saga reads from via's output, so nothing inside the sandbox writes saga's state. The brief goes in on standard input and the reply comes back on standard output, so no file has to be shared either.
- **The conversation still gets kept.** via runs outside the sandbox and writes the id itself.
- **Grant a file's folder, not the file.** To let the builder change `README.md`, list the folder it is in. Claude Code's Write tool saves to a temporary file beside the target and renames it over it, which fails on a file bound alone.
- **Turn off Codex's own sandbox inside ours.** Codex wraps each shell command in a bubblewrap sandbox, which fails inside another when it cannot set up its files. In a Codex target's `argv`, change `--sandbox read-only` to `--sandbox danger-full-access`, since ours already confines it.

Checked by running it with bubblewrap 0.12.0, Claude Code and Codex. With only `src/` writable, Claude's Write tool and its shell were both refused outside it, and Codex's edit tool was refused outside it.
Unverified: whether Codex's shell commands and its patch tool stay inside the writable folders, since its shell never ran and its patch tool failed on its own error before writing.

## Claude Code

The working agent runs in Claude Code with the hooks [Harnesses](harness.md#claude-code-hooks) lists, which keep it on its step and wake it when the user presses.

We also add these to `permissions.deny` in its settings, so it cannot answer a request itself:

```json
{
  "permissions": {
    "deny": [
      "Bash(saga accept:*)",
      "Bash(saga reject:*)"
    ]
  }
}
```

## countersign for files that matter

An agent may edit any file it can write, its own saga's TOML included, and saga never asks you about it.
For a file whose changes you want to approve, use [countersign](https://github.com/whaaaley/countersign), which remembers the version you approved and fails its check when the file differs.

1. Install countersign and name the files in `countersign.toml` at the project's root. This one guards every saga and the list itself:

   ```toml
   version = 1
   files = [".saga/sagas/**", "countersign.toml"]
   ```

2. Point its requests at saga's folder in `~/.config/countersign/config.toml`, with your own home folder, so each change shows in the saga window with its diff, Accept and Reject:

   ```toml
   version = 1
   requests = "/home/you/.local/state/saga/unlock"
   ```

3. Read `countersign diff`, then approve the files as they are with `countersign accept --id <id>`, using the ids it prints.
4. Run `countersign check` where work must not go on with an unapproved change: a Git `pre-commit` hook, CI, or a hook of your agent's harness. A step of the guarded saga can run it too, but an agent can edit that step out along with the rest.
5. Deny the agent `Bash(countersign accept:*)` and `Bash(countersign reject:*)`, beside the two saga commands above.

Know its limits:

- It doesn't stop the edit. The file changes, and the work is blocked wherever the check runs until you answer.
- It guards files, not commands.
- An agent running under your account could still answer for you, so it catches a shortcut, not an attack.
- Don't guard a saga that adds its own chapters, such as a loop, or you will be asked about each one.
