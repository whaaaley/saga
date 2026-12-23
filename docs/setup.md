# Recommended setup

saga starts your reviewer and your builder, but it does not limit what they can do on your machine. That is up to the setup around it.
This page is the setup we run on Linux, one section per tool. Each says what the tool does for saga, how we set it up, and what it does not cover. Copy what fits.

The whole of it, in `~/.config/saga/config.toml`:

```toml
[saga]
hooks.review = "sh scripts/review"
hooks.build = "sh scripts/build --conversation <id>"
```

- The **reviewer** is an agent that reads a finished step and approves or rejects it.
- The **builder** is an agent that writes the code of an `agent_build` step, so the agent you talk to does not have to. It is optional.
- The **brief** is the text saga hands either of them on standard input, as [Gates](gates.md) states.

## Agents through scripts/review and scripts/build

Both commands name a script of our own, in `~/.config/saga/scripts/`. A command set in a project's `.saga/config.toml` runs its script from the project folder instead, as [Where saga finds its config](config.md#where-saga-finds-its-config) states.

### The starter set's reviewer

Start here. `library/scripts/review` in this repository is a short script that runs Claude Code or Codex as a reviewer who can only read:

- `review claude` runs `claude -p --restricted --strict-mcp-config --tools Read,Grep,Glob,Bash`. `--restricted` ignores the settings files that could allow more. A command that is not read-only asks for an approval, and nobody is there to give it, so it is refused.
- `review codex` runs `codex exec --sandbox read-only`. Its sandbox mounts the disk read-only for every command.

The script keeps one conversation per saga run, with its id in `$SAGA_REVIEW_DIR/<agent>`. Claude Code starts one with `--session-id` and goes on with `--resume`, and Codex goes on with `codex exec resume`.
With `--new`, as `review claude --new`, each review gets a conversation of its own, for a reader who must come to the page new. The kept one is left alone.

Checked by running it with Claude Code 2.1.355 and Codex 0.178.0. Each read the tree and ran `git status` and `git diff`, and was refused `touch` on a new file and `git diff --output`. Each answered a second review from the first one's conversation.

### via for scripts/review

Our own `scripts/review` does more: it prints each command as the reviewer starts it, and counts the tokens each review cost.
It hands the brief to `codex exec`, read-only, through [via](https://github.com/whaaaley/via), a separate tool that runs another command line tool and filters what it prints. It also needs `jq`.

- It keeps one Codex session per saga run. When `$SAGA_REVIEW_DIR/session` is missing it starts a session and writes the id there. Otherwise it resumes that session.
- It passes its own arguments on to `via` last, so `--model` or `--effort` overrides its default.
- Codex prints token totals for the whole session, not for one review. So the script saves the totals in `$SAGA_REVIEW_DIR/tokens`, and prints the new totals less the saved ones as this review's cost. A session's first review prints its totals whole. When the saved totals are missing or larger than the new ones, it prints no tokens at all.

To use a script like it, add the two `via` targets it runs to `~/.config/via/via.toml`, `codex` to start a session and `codex-resume` to resume one:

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

Both read Codex's JSON events through `~/.config/via/codex.jq`, which prints:

- `session: <id>` when a session starts, so the script can keep the id;
- `tool: <command>` as each command starts;
- the tokens, when Codex reported both counts, never a zero standing in for a missing one;
- the final answer last, where saga reads the verdict.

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

### The builder, Antigravity

saga ships no builder script. If you use a builder, write your own `scripts/build` in the folder of the config that names it.

Ours hands the brief to `agy -p`, the Antigravity CLI, along with the arguments the saga config gives it, so `--conversation <id>` resumes one conversation.

Antigravity limits no paths or commands before acting. The builder can edit anything in the project and run any command, which is why the next section matters.

Checked by running it with the Antigravity CLI as saga's builder, resuming its own conversation.
Unverified: whether a builder told to stay inside its folders leaves every other file as it found it.

## bubblewrap around every agent

bubblewrap (`bwrap`) runs a program with its own view of the disk. Everything is read-only except the folders you list, and the kernel enforces it. A write anywhere else fails with `Read-only file system`, whether the agent uses a shell command or its own edit tool.
It needs no root, only unprivileged user namespaces, which Debian enables by default.

In the project's own copy of each script we define a `jail` function and put it in front of the agent command, as `jail agy -p "$(cat)" "$@"`. Call it directly: `exec` runs only a program on the PATH, never a shell function.

The builder may write the folders it works in, its session folder, and the agent's own state folder, where its login and sessions live:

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

The reviewer may write no project folder, only its session folder and its agent's state:

```sh
jail() {
  bwrap --ro-bind / / --dev /dev --proc /proc --tmpfs /tmp \
    --bind "$SAGA_REVIEW_DIR" "$SAGA_REVIEW_DIR" \
    --bind "$HOME/.codex" "$HOME/.codex" \
    -- "$@"
}
```

The saga config keeps naming the scripts as above. What to know when you write yours:

- **Wrap only the agent, never the whole script.** The reviewer answers by printing its verdict as its reply's last line, which saga reads from the script's output, so nothing inside the sandbox writes saga's state. The brief goes in on standard input and the reply comes back on standard output, so no file has to be shared either.
- **The session id still gets kept.** `scripts/review` writes it to `$SAGA_REVIEW_DIR/session`, a folder the reviewer's sandbox leaves writable.
- **Grant a file's folder, not the file.** To let the builder change `README.md`, list the folder it is in. Claude Code's Write tool saves to a temporary file beside the target and renames it over it, which fails on a file bound alone.
- **Turn off Codex's own sandbox inside ours.** Codex wraps each shell command in a bubblewrap sandbox, which fails inside another when it cannot set up its files. In the reviewer's copy we change `--sandbox read-only`, the flag `scripts/review` passes `via`, to `--sandbox danger-full-access`, since ours already confines it. `agy` has no sandbox of its own to turn off.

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
