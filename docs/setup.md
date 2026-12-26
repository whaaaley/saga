# Recommended setup

Saga starts your reviewer and your builder, but it does not limit what they can do on your machine. That is up to the setup around it.
`saga` runs on Linux, on a Mac with an Apple processor, and on Windows inside WSL.
`saga-window` runs on Linux, on a Mac with an Apple processor, and on Windows itself, where it uses the `saga` inside WSL.
This page is the setup we run on Linux, one section per tool.
Inside WSL it is the same.
On a Mac all of it works but bubblewrap, which is a Linux program.
Each says what the tool does for saga, how we set it up, and what it does not cover.
Copy what fits.

The whole of it, in `~/.config/saga/config.toml`:

```toml
[saga]
hooks.read = "via claude --read-only"
hooks.write = "via codex --write"
```

- The **reviewer** is an agent that reads a finished step and approves or rejects it.
  Saga runs the same command once more to judge the findings it called only `likely`, as [Asking the reviewer again](gates.md#asking-the-reviewer-again) states.
  That run gets a `SAGA_REVIEW_DIR` of its own, but `via` keeps one session for each project, so the reviewer answers in the same conversation.
- The **builder** is an agent that writes the code of an `agent_build` step, so the agent you talk to does not have to. It is optional.
- The **brief** is the text saga hands either of them on standard input, as [Gates](gates.md) states.

## Agents through via

The reviewer and the builder are each an agent run through [via](https://github.com/whaaaley/via), set up in `~/.config/via/via.toml`, so every project runs the same ones.

### The starter set's agents

Start here. `library/via.toml` in this repository maps `agy`, `claude` and `codex` to one set of flags, and no script is needed. The hook picks the agent and says what it may do:

- `via claude --read-only` runs `claude -p --restricted --strict-mcp-config --tools Read,Grep,Glob,Bash`. `--restricted` ignores the settings files that could allow more. A command that is not read-only asks for an approval, and nobody is there to give it, so it is refused.
- `via codex --read-only` runs `codex exec` with its sandbox set to `read-only`, which mounts the disk read-only for every command.
- `via agy --read-only` runs `agy` with rules that deny every command, write, web page and MCP tool. Each refusal gives its reason, and the review goes on. It still reads any file your account can, and searches the web.

Checked by running each with Claude Code 2.1.357, Codex 0.178.0 and, on 2026-12-25, Antigravity's `agy` 1.6.4. Each read a file and was refused `touch` on a new one.

Don't hold `agy` with its plan mode, `--mode plan`:

- It lets `agy` write a file with its own tool.
- A command that needs an approval ends the run with no answer at all, so the review has no verdict.

### One conversation for each project

Via keeps each agent's conversation for each project, and resumes it on the next run. So the reviewer remembers its earlier reviews, and the builder remembers what it built, across every step, round and saga.

- A target's `keep.find` reads the conversation's id out of what the agent printed, and `keep.args` hands it back on the next run.
- The ids are in `~/.local/state/via/keep.toml`. Delete a project's line there to start a new conversation.

### The builder

The builder is `via codex --write`. Its sandbox lets a command write only in the project and the temporary folders.

`via claude --write` works too, with two things to know:

- Give the reviewer another agent, or the two share one conversation.
- Claude Code's auto mode alone holds its commands, which is why the next section matters. The target turns Claude Code's hooks off with `disableAllHooks`, or the builder would run saga inside the step saga is running.

Checked by having each write a file, then asking about that file in a second run, which resumed the conversation.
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

The reviewer may write no project folder, only its agent's state, `~/.codex` in place of `~/.claude` for Codex:

```sh
#!/bin/sh
exec bwrap --ro-bind / / --dev /dev --proc /proc --tmpfs /tmp \
    --bind "$HOME/.claude" "$HOME/.claude" \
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
      "Bash(saga resume:*)",
      "Bash(saga reject:*)"
    ]
  }
}
```

## Countersign for files that matter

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
