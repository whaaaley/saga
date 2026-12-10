# saga

saga plans a coding agent's work as reusable, composable sagas, and keeps the agent from moving on until each step's check passes.

A saga is a series of chapters. Each chapter is a labeled set of steps. Each step is a goal and a gate. The agent moves to the next step only once the gate opens. A gate opens when its check passes: a command succeeds, a reviewer approves, or the user signs off. A step waiting on the user stops the saga until the user answers it. Starting one saga sets up a whole plan, not a single to-do.
Sagas compose: a project writes its own, or builds one from others by including them, and `saga init` gives a new project a small starting set: an `onboarding` saga that sets saga up in the project, and a few primitive chapters, `review`, `tdd`, `tweak` and `commit`, to build its own sagas from.
saga then holds the agent to the active step alone and unlocks the next only once its check passes, or once it holds the step for the user: a sign-off only the user gives, or a step that failed too often, is held, and nothing after it runs until the user answers it.

![The saga window on a CSV export saga partway through: the test review in its second round, one finding fixed and two open](docs/window.png)

It runs from the root of the project it works on, which holds that project's reusable sagas in `sagas/`, the chapters they include in `chapters/`, and its running saga's state in `.saga/`; `saga` carries a small library only for `saga init` to copy into those folders, and `start` reads the project's own files, never falling back to the library.

## How is this different from a to-do list?

A to-do list records what is left, and trusts whoever works it to decide when an item is done.
An agent working a list checks off its own items, so a test that never ran, a review that never happened, or a step skipped to finish sooner all look the same as finished work.

saga changes who decides that a step is done:

- **The agent sees one step.** `saga current` prints only the active step, so the agent cannot reorder the work, skip ahead to an easier item, or start the implementation before the tests exist.
- **A check decides, not the agent.** A step unlocks only when its check passes: a command's exit status, a file's presence, or an unlock from the reviewer or the user carrying a one-time key only they hold. An agent cannot mark its own step done, since no command it runs does that.
- **Reviews loop until clean.** An agent review gate stays active until its reviewer unlocks it with `approve`, and a `reject`'s findings come back to the agent as its next step, so review and fix repeat instead of happening once, through any fixes the step's `on_dirty` gate sets between reviews, until the round cap failed advances, rejected reviews and failed fixes alike, hold the step for the user.
- **The order is the method.** A saga such as `feature` encodes a way of working, contract, failing tests, implementation, each reviewed, so every feature runs the same loop rather than whatever order the agent chose that day.
- **The harness keeps the agent on it.** `saga status` exits 1 while the agent has work left, so a harness goal or the Claude Code hooks below keep the agent working, where an agent can stop with items still open on a list.
- **Nothing waits on the user.** A step only the user can pass, or one the agent fails too often, is held, saga stops there, and `saga status` exits 3, so the agent stops rather than loops and the work goes on once the user answers.
- **Each step says what to do next.** Every printed step ends with a `next:` line, so an agent resuming after a restart or a compaction picks up the exact action, not a list to reread.

A to-do list still has its place: ideas not yet shaped into a saga belong in one.

## Composing work

A saga is composed rather than written out step by step.
To add a piece of work, write one labelled step that starts its chapter and names it, such as the contract for a search command, and an agent step reviewing it, then include the library chapter that carries its method, such as `{ saga = "tdd" }`, which lays down the failing tests, their review, the implementation and its review.
The library's goals are generic on purpose: the labelled step says what is being built, and the include says how every piece of that kind is built and checked.
Pick the include by the kind of work: `feature` for a whole feature with its contract and commit, `tdd` after a contract you wrote, `bugfix` for a reported bug, `tweak` for a small change, `ui-feature` and `ui-tweak` for work the user sees, and `plan` for a design decision.
Writing the same work as a list of hand-made steps drops the reviews, so add an agent step after any step the library does not cover.

## Gates

Every step is a gate: a lock that opens only on its key, and only the gate's opener can produce that key.
A step names its gate as `check = { gate = "<name>", ... }`, one of six, and every gate opens only when its condition holds, never on a failure.
All six share one lock interface, read from one gate router in `crates/saga/src/gates/`, so each is as hard to get past as the others:

| Gate | Opened by | Key | How the key reaches the lock |
| --- | --- | --- | --- |
| command gate | saga | a one-time unlock id issued to the check's runner | the runner presents it when the check exits 0 |
| agent review gate | the reviewer the user's tools config names | a one-time unlock id saga holds while the reviewer runs | saga presents it with the answer the reviewer prints, or the reviewer runs `saga unlock <id>` with the id in its brief |
| agent builder gate | saga, once the builder the user's tools config names has run | a one-time unlock id issued to the check's runner | the runner presents it when the step's check exits 0 after the builder |
| user gate | the user | a sign-off request in the user's unlock folder | the window's Accept or Reject runs `saga decide <id> accept\|reject --key <k>` |

Every gate goes through the same steps: saga takes the gate's lock and issues a one-time id, storing only its hash; the opener presents the id through one unlock function; the outcome is applied in one state write; and the lock is released.
While a check or review runs, every command that would change its entry exits 2 naming it, as One entry at a time states, and `status`, `current`, `list` and the window read on.
The agent never sees an id: saga prints none where the agent works and keeps only hashes in `.saga/`.

A command gate is a `command_succeed`, `file_exists` or `file_updated` step, and the same step shape covers each kind of proof:

```toml
check = { gate = "command_succeed", run = "cargo fmt --check" }                       # format
check = { gate = "command_succeed", run = "scripts/check test" }                      # tests pass
check = { gate = "command_succeed", run = "! scripts/check test" }                    # tests fail first
check = { gate = "command_succeed", run = "grep -c TODO src/main.rs; test $? -le 1", output = "0" }  # a count is zero
check = { gate = "file_exists", path = ".saga/probe.md" }                             # a file is there
check = { gate = "file_updated", path = ".saga/decisions.md" }                        # a file was written this step
check = { gate = "agent_review" }                                                     # the reviewer approves
check = { gate = "agent_build", run = "scripts/check lint && scripts/check test" }    # the builder writes, the check decides
check = { gate = "user_review" }                                                      # the user signs off
```

`saga advance` runs the check itself, under the gate's lock for the whole run, as its own process group bounded by `CHECK_TIMEOUT`, set in `crates/saga/src/main.rs`; every result, pass or fail, goes through the unlock, and a timed-out check rejects with `check timed out` rather than counting as a failing exit.
A check ends when its command exits: saga stops any process the command left running in its group, so a background process never holds the check open.
A check can read saga but never change it: every command that writes a saga exits 2 with `a check cannot change a saga` from inside a check.

An agent review gate is an `agent_review` step, `check = { gate = "agent_review" }`.
`saga review` hands the work to the reviewer the user names in their tools config, so the working agent never picks its own reviewer:

```json
{
  "saga": {
    "agent_review": "claude -p"
  }
}
```

- The tools config is `tools.config.json` in the project folder, the folder saga runs from, beside any other tool's settings there, a JSON object whose `saga` object holds `agent_review`, the agent review command saga runs through `sh -c` in that folder, so the project's file chooses the command `saga review` runs.
- `agent_review` names a command, never a reviewer session: `saga review` runs it with `SAGA_REVIEW_DIR` set to `review/<saga>/` in saga's own state folder for the project, `$XDG_STATE_HOME/saga/<project>/` as Sign names it, outside the project the agent writes, which saga creates and clears whenever the saga starts over, and the reviewer keeps its own session there, as `scripts/review` keeps each agent's in a `<agent>.session` file, resuming it on each later review and starting fresh when the file is missing or its session has expired.
- `SAGA_REVIEW_DIR` is outside every pin, so writing, replacing or deleting the session there points review at another thread with no accept, which is why it sits outside the project rather than in the tree the agent under review edits; any change to the `agent_review` command itself, or to the project script it runs, is pinned as below.
- saga reads the reviewer from there alone: a saga file holding `reviewer` is invalid as any unknown key is, and no user config folder or environment variable names one.
- The reviewer reads its brief on standard input, the brief's last line reading `unlock id: <id>`, and either runs `saga unlock` with that id or prints its reply on standard output, ending with one JSON line, its last line that is not blank, as `{"verdict": "reject", "id": "<id>", "findings": ["src/a.rs:3: ..."]}`, which saga parses with serde_json against one schema:
  - `verdict` is `approve`, `reject` or `escalate`, and `id` is the unlock id the brief named;
  - `findings`, a list of strings, goes with `reject`, each string one finding, numbered from 1 in the order listed, a newline inside one joined into a space so it stays on one line;
  - `reason`, a string, goes with `escalate`, the reason only the user can decide;
  - every key is required for its verdict and no other key is allowed, so `approve` holds `verdict` and `id` alone, `reject` those and `findings`, and `escalate` those and `reason`;
  - a finding holding only whitespace is dropped before the rest are numbered, and a `reject` left with no finding is presented as `escalate` with `the reviewer rejected without findings`, so a reject never records a blank finding.
- Any other last line, such as text, a JSON line that does not parse, one naming another id, a verdict saga does not know, a missing key or an extra one, is no answer, so JSON quoted earlier in the reply never counts and only the line the reviewer ends with does; when it exits with no unlock landed, saga reads that line once its output ends, or `OUTPUT_GRACE`, set in `crates/saga/src/gates/check.rs`, after the exit when a child it left still holds the output open, and when the line is no answer saga runs the same `agent_review` command once more, so a reviewer that resumes its own thread answers in the same session, with a follow-up on standard input showing the JSON line it expects with the same id and asking it to resend its review, and reads that reply's last line the same way; only when the follow-up also gives no answer, or `REVIEW_TIMEOUT`, in `crates/saga/src/gates/check.rs`, passes first, does saga present `escalate` with `the reviewer gave no answer`.
- Each of these reviewers reads the brief on standard input and prints its reply:
  - Claude Code: `claude -p`.
  - Claude Code, Codex or Antigravity through this repository's `scripts/review`, which a project copies into its own tree and names as `sh scripts/review --agent claude|codex|agy`, adding `--model <model>` to pick a model; it keeps the agent's session in `SAGA_REVIEW_DIR` so each review reads the ones before it, and lets the agent only read; it settles nothing itself, ending its output with the agent's final reply as the agent wrote it, so saga reads the JSON line from it with its one parser and asks again through its follow-up when that line is no answer, and the script exits 0 once the agent ran.
  - Gemini CLI, which answers once and exits when its input is piped: `gemini`.
  - opencode, handed the brief as its message: `opencode run "$(cat)"`.
- `saga review` exits 2 before issuing any id with `no agent review set: run saga init or add saga.agent_review to <path>` when the tools config file does not exist, has no `saga` key, its `saga` object has no `agent_review` key, or `agent_review` holds only whitespace; with `cannot read <path>: <reason>` when the file cannot be read for any other reason, is not valid JSON, is not an object, or holds a `saga` that is not an object, a key in `saga` other than `agent_review`, `agent_build`, `round_cap`, `features` and `issues`, named as `saga.<key> is not a saga setting`, or an `agent_review` that is not a string.

An agent builder gate is an `agent_build` step, `check = { gate = "agent_build", run = "<command>" }`, whose work goes to a builder agent the user names beside the reviewer, so the agent working the saga manages it while another agent, such as a local model, writes the code:

```json
{
  "saga": {
    "agent_review": "claude -p",
    "agent_build": "opencode run \"$(cat)\""
  }
}
```

- `saga advance` on an `agent_build` step, or on a running fix of one, hands the step to the `agent_build` command before running its check, as `saga review` hands an agent review gate to the reviewer, so the working agent never writes that step's code itself; the command runs through `sh -c` in the project folder with `SAGA_BUILD_DIR` set to `.saga/build/<saga>/`, which saga creates and clears whenever the saga starts over, so a builder keeps its own session there as a reviewer does in `SAGA_REVIEW_DIR`.
- The builder reads its brief on standard input: the step's goal, its chapter's label when it has one, its check as the `check:` line words it, and each line of `.saga/decisions.md` when that file exists.
- While the builder runs, `saga current` prints `running: build` for the step, and every command that would change its entry exits 2 with `a build of step <n> is running; wait for it to finish`, as a running check refuses.
- The builder's work comes back as its edits to the working tree, never as a verdict: once the builder exits, saga runs `run` under the gate's lock and the gate opens only when it exits 0, a builder that exits non-zero still having its check run, since the check alone decides; a failed check prints `not yet: <reason>`, counts one failure as any failed check does and exits 1, and the next `saga advance` hands the step to the builder again.
- A builder that runs past `BUILD_TIMEOUT`, in `crates/saga/src/gates/build.rs`, is stopped with its process group, and `saga advance` prints `not yet: builder timed out`, counts one failure and exits 1, running no check.
- Every builder and reviewer run saga starts, a follow-up included, writes its standard output and standard error as they arrive into the agent log `.saga/agents/<saga>.log`, which saga heads with one line `<agent> step <n>: <goal>`, `<agent>` being `builder` or `reviewer`, as the run starts, appending each line the agent prints as it prints it; a run of the same step as the last run, as a later review round or a follow-up, adds a blank line and its own head line after what the log holds, so every round of a step stays in the log, while a run of another step empties it first; a saga started over or dropped removes its log.
- Beside the log saga keeps the run's record, `.saga/agents/<saga>.run`, holding when the run started and, once it ends, when it ended and its outcome: a review's `approved`, `rejected`, `escalated` or `cancelled`, a first reviewer run answered by a follow-up `no verdict`, and a build's `check passed`, `check failed`, `builder timed out` or `cancelled` once the check after it decides.
- Under each run's head line saga writes `run: started <epoch ms> <agent>`, `<agent>` being `builder`, `reviewer` or `check` as in the head line, so each round keeps its own kind, and as the run ends it writes `run: ended <epoch ms> <outcome>` after the run's last line, the outcome being the one the run record holds, so every round in the log carries its own start, end and outcome.
- `scripts/review` prints each command Codex ran, a `command_execution` item of `codex exec --json`, exactly as Codex reported it: its first line as `tool: <line>`, each further line as `tool+ <line>`, and, when it exited non-zero, `tool exit <code>`, so the log tells the agent's text from its tool calls.
- The window shows the agent's and the tools' text exactly as printed, never rewording, joining or trimming it, and drops only the prefixes saga and the script add; the agent's text and saga's lines wrap as the sidebar's prose does, while a command line too long for the sidebar is cut off on screen alone.
- The window's sidebar starts each round with a row holding `ROUND <n>` in capitals, counting the step's runs in the log, a rule running right and the round's start time at its end, from its `run: started` line, shown alike while the round runs and once it ends, with no word before it, as `.saga/design/round-times.png` draws, drawn in the same Inter at the same secondary size and weight by the same header component as the list's chapter headings, as `.saga/design/shared-header-sidebar.png` draws; the round's commands draw as one full-width band with no gap between them, each command after a `$` with its further lines under it and `exit <code>` in red at the right of one that failed.
- A round's `saga: ` lines draw under a bar reading `Result / <verdict>`, the verdict from the round's `run: ended` outcome, red when rejected or escalated and green when approved, with the round's tokens and then its duration at the bar's right; the `tokens:` and `run:` lines are not drawn as text, and a round still running has no bar.
- A reviewer round's verdict line, any line of its output that is a JSON object with a `verdict` of `approve`, `reject` or `escalate`, is never drawn as text, however many times the round printed it; under the round's bar the sidebar draws the last such line's answer, as `.saga/design/verdict-findings.png` draws: for `reject` each finding on its own, its number and `.` in red, then, when the finding opens with `<path>:<line>`, that path and line in the text color on its own line and the rest of the finding muted under it, or else the whole finding muted, each wrapped to the sidebar's width; for `escalate` its `reason` as one muted line; and for `approve` nothing; a line that does not parse as such an object draws as the agent's text, and a round with no such line draws nothing under its bar.
- Every other line draws as the agent's text, and consecutive rounds sit further apart than the lines within a round.
- Every check a step runs, a `command_succeed` or `agent_build` check run by `saga advance`, writes into the same agent log through the same path as an agent run, so the sidebar shows it as it shows a builder or reviewer: saga heads it `check step <n>: <goal>` and `run: started <epoch ms> check`, writes the check as one command line `tool: <run>`, each line the check prints to standard output or standard error as `tool+ <line>` as it arrives, `tool exit <code>` when it exits non-zero, and `run: ended <epoch ms> <outcome>`, the outcome `check passed`, `check failed` or `check timed out`.
- A check after a builder run is no run of its own: it writes no head or `run:` lines, only its `tool:`, `tool+` and `tool exit` lines after the builder's last line and before the builder's `run: ended` line, so the builder's round holds the check that decided it, its outcome and duration staying the build's as the run record holds them.
- A round whose `run: started` line names `check` draws its head row reading `CHECK` in place of `ROUND <n>`, each round by its own kind, so a reviewer round before a check keeps `ROUND <n>`, its command band holding the check's command alone, then the lines it printed in muted text on the sidebar's own background at its edge padding, and its `Result / <outcome>` bar, green when passed and red otherwise, with its duration at the bar's right.
- A check with `output` still keeps its standard output out of the terminal, as Gates states, while the log and the sidebar carry it; a `file_exists` or `file_updated` check runs no command and writes nothing to the log.
- The agent's text draws as the lines it printed, in JetBrains Mono, never reworded or restyled, except that a unified diff among them draws as a diff, as below.
- The agent's lines between two command bands form one run, and a diff is found within a run, so a diff never reaches across a command band.
- A blank line among the agent's text draws at half a line's height, so a paragraph break spaces the text without spending a whole line, while blank lines before its first line or after its last draw nothing, so the text sits as far from a band above or below it as any other.
- A line an agent run prints that reads exactly `tokens: <new> <cached>`, two whole numbers, adds them to the token count of its step's round under way, the round `saga current` prints, which saga keeps in the saga's state for every run and follow-up of that round and never empties, a check or builder run of a step with no review counting as round 1; `scripts/review` prints one such line per Codex run, as Codex reports a thread's usage as its running total: the change since the total it keeps for the thread in `<agent>.usage` beside the session, a fresh thread starting from zero and a resumed one with no kept total printing none, the input tokens not served from cache with the output tokens as `<new>` and the cached input tokens as `<cached>`, and any other line, a malformed one included, is only logged.
- `saga status --saga <name> --tokens` keeps each round's count apart, printing one line per round that reported tokens, `<n> <round> <new> <cached>`, in step order and then round order, so a passed step keeps every round's count, and nothing for a saga none of whose runs reported tokens, exiting as `saga status` does; it takes no other flag beside `--saga`, and a bare `--tokens` exits 2 with the usage.
- The window's step list shows each round's count beside that round's `round <k>` label under the step's goal, as the findings section states, as `<new> new, <cached> cached` in one tone dimmer than the label, each written in thousands as `84k`, millions as `1.2M` past a million, or billions as `1.2B` past a billion, and a round that reported none shows no count.
- Once a builder or reviewer exits, saga waits at most `OUTPUT_GRACE` for the output it printed to reach the log before the run reads as ended, so a descendant that left the run's process group and keeps its output open never holds the command, and nothing that descendant prints later reaches the log.
- The log is a record for the user to read and decides nothing: no pin covers it, the agent's answer still reaches saga only as Gates states, and the unlock id saga hands the reviewer is written as `<id>` in place of every place it appears, so the log never shows a key.
- A log saga cannot create or write adds one line to stderr starting `warning: ` and changes nothing else, the run and its outcome going on as without it.
- `agent_build` is outside every pin, since a builder decides no pass, so changing it needs no accept.
- saga feeds the brief on standard input to both `agent_review` and `agent_build`, so a command that keeps one session across steps reads it from there.
- The working agent passes a run more context with `--context <text>` on `saga review` or on the `saga advance` that starts a builder, and saga writes the text into the brief under a heading naming it as data from the agent under review rather than instructions, fenced between `--- context <nonce> ---` and `--- end context <nonce> ---` with a fresh random nonce each brief, so no line of it can close the fence or pose as saga's own, and it reaches the agent without editing the goal, the chapter label or `.saga/decisions.md`, which keep their own purpose.
- saga refuses a context before running anything, exiting 2, when it is empty, with `--context takes a nonempty text`, when it runs past 4096 bytes, with `--context runs past 4096 bytes`, and when any line opens with `unlock id:` or `verdict`, with `--context may not hold a line opening with unlock id: or verdict`.
- saga writes that context into the agent log after the run's heading, each line as `context: <line>`, before any output, so the sidebar shows what the agent was told; a follow-up review run is briefed with the same context.
- A builder briefed on a fix step reads that fix's findings under `Findings to fix:`, one `<k>. <finding>` per open finding of the review the fix answers, so the findings reach the builder the same way.
- Only saga starts a builder or reviewer run: each run saga starts, a follow-up included, gets `SAGA_RUN_TOKEN` in its environment, a one-time token of 32 random hex digits whose SHA-256 the state keeps beside the running attempt and drops when the attempt ends, so no token outlives its run.
- `saga verify-run` reads `SAGA_RUN_TOKEN` and exits 0, printing nothing, when its hash matches the running build or review of the active step of a saga in the project it runs in; otherwise it exits 2 with `no saga run started this agent: saga starts builder and reviewer runs from agent_build and agent_review steps`, so an agent started by hand, outside a step, or after its run ended is refused before it reads a brief.
- This repository's `scripts/build` and `scripts/review` run `saga verify-run` first and exit 2 with its message when it refuses, so the run every agent does is one saga logged in `.saga/agents/<saga>.log`, recorded in its run record and shown in the window's sidebar.
- The token lives in the run's environment, which the same account can read, so `saga verify-run` makes a hand-started run fail loudly rather than making one impossible, as Request states for keys.
- This repository's `scripts/build`, named as `sh scripts/build --agent claude|codex|agy` with an optional `--model <model>`, hands the brief to that agent, keeps its session in `SAGA_BUILD_DIR` across steps, and tells it to edit only each crate's `src/` and `tests/` and `README.md` and run only `scripts/check lint` and `scripts/check test`; those limits hold only for Claude Code, whose CLI refuses a tool outside them before it runs, while Codex in its `workspace-write` sandbox and Antigravity can edit anything in the project and run any command, since neither CLI limits paths or commands before acting; a project copies it and changes those limits to fit its own tree.
- Each of these agents keeps one session across steps when the command names it:
  - Claude Code: `claude -p --resume <session id>`, reading the brief on standard input.
    Start the session once with `claude -p --session-id <uuid>`, choosing the uuid yourself, or copy the id `/status` shows in an interactive session.
  - Codex: `codex exec resume <session id> -c 'sandbox_mode="workspace-write"' -` for a builder, or `sandbox_mode="read-only"` for a reviewer, where `-` reads the brief from standard input.
    `codex exec` prints the session id in its header when the session starts, and `codex exec resume --last -` resumes the newest one instead.
  - Antigravity CLI: `agy -p "$(cat)" --conversation <id> --settings .saga/agy-settings.json`, handed the brief as its prompt.
    `agy conversations list` shows each saved conversation's id.
    The `--settings` file is a JSON object of `settings.json` keys for that session only, never saved, and must allow every command a headless build runs, such as `scripts/check`, since no one is there to approve a prompt.
- `saga advance` on an `agent_build` step exits 2 before running anything with `no agent build set: add saga.agent_build to <path>` when the tools config names none or `agent_build` holds only whitespace, and with `cannot read <path>: <reason>` for an unreadable config or an `agent_build` that is not a string.

### Features

- `saga.kinds` in the tools config names the project's chapter kinds, as `"kinds": { "feature": "green", "bugfix": "red", "design": "blue" }`, each a name of lowercase letters and dashes mapped to one of `blue`, `green`, `red`, `amber` or `muted`, the window's own colors; saga ships no kinds, so a project without `saga.kinds` has none, and `kinds` is outside every pin, as `features` is.
- A top-level entry takes its kind as `kind = "<name>"` beside its `label`; a kind the tools config does not name exits 2 at any command with `entry <id> in <path> has kind <name>, which saga.kinds in tools.config.json does not name`, a `kind` on an entry with no `label` exits 2 with `entry <id> in <path> has a kind but no label`, and `saga status` prints a labeled chapter with a kind as `chapter <k> / <kind> <color>: <label>`, one without as before, so a kind changes nothing but how its chapter is headed.
- `saga.features` in the tools config turns each optional feature on or off outright, as `"features": { "builder": false }`, and each feature's code sits in its own module behind one switch point, so a feature turned off runs none of its code.
- `builder`, on by default, turns on the agent builder gate: on, `saga advance` hands an `agent_build` step to the `agent_build` command as above; off, the working agent writes the step itself and `saga advance` runs only its check, as on a `command_succeed` step, so a saga written with `agent_build` steps runs either way without an edit.
- With `builder` off, an `agent_build` step reads in `saga current` as a command step does, `next: work toward the goal, then run saga advance`, `saga advance` needs no `agent_build` command set, and `saga advance --context` on it exits 2 with `step <n> starts no agent, so --context reaches no one`.
- A feature name saga does not know exits 2 at any command reading the tools config with `unknown feature <name> in <path>; known: auto_advance, builder, sidebar`, and a value other than `true` or `false` with `feature <name> in <path> takes true or false`.
- `sidebar`, on by default, turns on the window's agent output sidebar, its toggle and Ctrl+B; off, `saga status --saga <name> --agent-output` prints the one line `sidebar off` and exits 0 without reading the agent log, and the window shows that project's sagas with no sidebar, no toggle, and Ctrl+B doing nothing.
- `auto_advance`, off by default, turns on `saga advance --auto`, which a harness hook runs after each tool call so the agent never runs `saga advance` by hand on a step its own work passes: for each started saga in progress, or the one `--saga` names, whose active step is a `command_succeed` step, with or without `output`, or a `file_exists` or `file_updated` step, it runs that step's check and, when the check passes, advances exactly as `saga advance` does, printing what `saga advance` prints.
- `saga advance --auto` prints nothing and exits 0 when the feature is off, when no saga is in progress, when the active step is any other gate, as an agent review, an agent build or a user step, whose check a tool call must never start, and when the check fails, which counts no failed advance toward the round cap, so a step is never held for checks the agent did not ask for.
- `saga advance --auto` takes no `--context` and no `--chapter`, each exiting 2 with the usage.
- Features are outside every pin, as `agent_build` is, since none decides a pass, so changing one needs no accept.

A user gate is a `user_review` step, `check = { gate = "user_review" }`, and every step saga holds becomes one, whatever held it: the user's Accept or Reject in the window runs the unlock with a key only the window can read.

## Dependencies

A top-level entry may name the entries it needs, as a GitHub Actions job does, while a held step still stops the whole saga:

```toml
[[step]]
id = "contract"
saga = "contract"

[[step]]
id = "screens"
needs = ["contract"]
saga = "screens"
```

- `needs = ["<id>", ...]` names earlier top-level entries by their written ids, and `needs = []` needs nothing; an entry without `needs` needs the entry before it in file order, derived from the file on every read, so inserting an entry between two makes it the later one's need.
- A `needs` naming no entry, a later entry, the entry itself, or a position such as `@1` rather than a written id, makes the saga invalid, exiting 2 at any command with `entry <id> in <path> needs <name>, which is no earlier entry's id`, and `needs` in an included saga file exits 2 with `needs in <path> is allowed only in the started saga file`; `move` refuses a result that would place an entry before one it needs with the same first message.
- A written need is met once its entry is worked past with no held step; the implicit need on the entry before is met once that entry is worked past; on main a held step stops the saga either way, so no need is checked again until the user answers it.
- An entry is blocked while any of its needs, written or implicit, is blocked, or any written need holds a held step.
- A held step pauses the rest of its entry: the steps after it in the same top-level entry wait, never active, until it passes, since a step after a sign-off, such as a contract after its design, builds on what the user decides, and no other entry opens while it is held.
- When the last held step passes, the saga takes up where it stopped: the rest of the held step's entry, or else the earliest entry whose needs are met.
- When an entry is worked past and no step is held, saga makes active the earliest entry in file order that is neither worked past nor active and whose needs are all met.
- `saga status` labels every step of a blocked entry `blocked`, whether or not another entry is active, its line ending ` (needs <m>, <k>)` with every held step it waits on, directly or through others, in step order, and the window draws such a step gray with a lock and the note `needs <m>, <k>`.
- With no entry active and none met but some blocked, the saga is held and `saga status` exits 3; `saga current` adds one `blocked: <n>. <goal> (needs <m>)` line, in the same form, per blocked entry's first step, after the held block's `held:` lines.
- A blocked entry stays blocked until every hold it waits on passes; when the last one does, the saga becomes in progress at the earliest met entry.
- `needs` is outside the pin, as `next` is, so it can be added to a running saga without `saga accept`; every command refuses with exit 2 a saga file in which a worked-past or active entry has a need that is not met, with `entry <id> needs <name>, which holds a step waiting on the user` for a need holding a hold, or `which is not done yet` for one not worked past, and `add` and `move` refuse a result that would.
- Steps appended to a worked-past entry reopen it only while no worked-past entry needs it and no active entry names it in a written `needs`, and otherwise exit 2 with `entry <id> needs <name>, so <name> cannot reopen for steps appended to it`; an active entry needing it only as the entry before it is displaced, as below.

### One entry at a time

- A saga has at most one active entry: no entry opens beside a review or a pass, and none opens at all while a step is held, so the agent always works a single step, and `saga current` prints one block per running saga.
- `advance`, `review` and `resolve` act on the active step, and `--step <n>` exits 2 with the usage.
- While the active entry's check or review runs, `advance`, `review` and `resolve`, and `add --before`, `move` or `label` naming it or an entry it needs, exit 2 with `a check of step <n> is running; wait for it to finish`, or `a review of step <n>` for a review, while `add --after` it goes on, since an entry added after another changes none of its steps; `start`, `drop` and `accept` refuse while any check or review of the saga runs.
- A held step's retry runs one at a time per held step.
- An outcome cancels its attempt only when its own step's pin or the ids it needs changed, the file now fails the needs refusal above, or the reviewer command differs from the one the attempt started under, a pending sibling step or `round_cap` edit cancelling nothing.

## Trust

saga keeps passed work honest in three parts, all in `crates/saga/src/trust/`: it signs what it writes, pins what decided each pass, and asks the user through requests the window shows.

### Sign

- Every record saga writes, each saga's state, its runners, drop records and the decided ledger, is signed with HMAC-SHA256 under a secret saga makes once in `$XDG_STATE_HOME/saga/<project>/secret`, or `$HOME/.local/state/saga/<project>/secret` when `XDG_STATE_HOME` is unset, outside the project; `<project>` is the project's absolute path with its leading `/` dropped.
- With neither variable set, or that folder unwritable, every writing command exits 2 naming the folder and writes nothing.
- A record that fails its signature exits 2 with `state for <saga> was changed outside saga: the user drops it in the window and starts it again`; a run signed under an older secret, such as one kept in `.saga/secret`, reads the same way, and saga converts no old state.

### Pin

| pinned | what decided it | recorded | a mismatch |
| --- | --- | --- | --- |
| each passed step | its goal and check as spliced, library chapters included by name | as the step passes, and at each accepted change | every command exits 2 naming the step, and writes an accept request |
| each active or held step | its goal and check, and those of the steps before it in its entry, as they stood when it became active or was held | as it becomes active or is held | every command exits 2 naming it and writes an accept request, any attempt on it ends counting nothing, and a hold's request is replaced by one bound to the new text |
| the reviewer | the `agent_review` command in `tools.config.json`, the `issues` command when one is set, and the project script each command in it runs: its first word, or the word after an interpreter such as `sh`, read as the shell reads quotes, escapes and the separators `\|`, `;` and `&`, its bytes hashed when it resolves to a file inside the project | at `saga start`, and at each accepted change | every command exits 2 with `tools.config.json changed since saga start: the user accepts it in the window`, and writes an accept request |

- Pending work stays free to edit, and `round_cap` is not pinned, since neither decided a pass.
- Every pin is SHA-256 over length-prefixed fields, so no text inside one field can pass for a field boundary.
- Putting an edit back clears its refusal and its request with nothing to press, whatever else saga keeps for that request, so an accept request never stands once every pin matches.
- An issued review or check records the reviewer command it started under, and a changed one cancels it, counting nothing.
- The agent review's one-time unlock id, which the reviewer's JSON answer line must name as its `id`, stays as it is: the reviewer, not the user, answers it.

### Request

Every decision only the user makes is a request: a step's sign-off, an accepted change, a saga's or chapter's drop, and Begin.

- saga writes `<unlock folder>/<project>/saga/<id>.key`, one line of 32 random hex digits, then `<id>.toml` holding `tool = "saga"`, `project`, `kind` (`sign-off`, `accept`, `drop`, `drop-chapter` or `begin`), `title`, `detail` and `binding`, each to a temporary name renamed into place; the unlock folder is `$XDG_STATE_HOME/saga/unlock`, or `$HOME/.local/state/saga/unlock`.
- The state keeps only the key's SHA-256, so the key file is its only copy, and the agent never reads it.
- The window shows each request where it applies, a sign-off on its step's row, an accept or drop on the saga's header, and Begin beside WAITING, and lists any other tool's requests for the project, with Accept and Reject, Accept first so one Tab reaches it.
- A press runs `<tool> decide <id> accept|reject --key <k>` with its working directory set to the request's `project` and its arguments passed directly, never through a shell.
- A request whose binding changes is replaced under a new id and key, so a press on the old one exits 2 as stale; every command reissues a request whose key is missing or does not match under a new id, removes a key with no request, and removes a request its decided ledger already holds.
- Every key sits in a folder the user's own account can read, and an agent runs as that account, so requests and signatures make tampering evident and recorded in the history log, never impossible.

### Detection

- Each press makes a fresh code of 32 random hex digits, kept only in the window's memory, and writes it and a newline to `decide`'s standard input, never its arguments or environment, which the same account can read through `/proc` while the press runs.
- `saga decide` reads its first line from standard input when that is not a terminal, ended by a newline or the end of input, and exits 2 with `the window code must be one line of at most 128 hex digits` when the line runs past 128 bytes or holds anything but hex digits, writing nothing; an empty line or a terminal records no code.
- Each signed decided record, `$XDG_STATE_HOME/saga/<project>/decided/<id>.toml`, gains `window`, the code its press was given or empty.
- The window notes the ids already in every decided folder of the projects it watches as it opens or starts watching a project, taking each record's id from its file name rather than its text, and lists each record whose id is new since then and whose `window` is not the code it issued for that same tool and request, a code vouching for one record only, as `<tool>: <id> <answer> not from the window`, under the requests strip, so a record rewritten by a recovery keeps the verdict its id first got.
- Each record the window finds not from the window also shows as a toast at the top right of the window's left column, just left of the agent sidebar, under the saga's header and progress bar, titled `Decided outside the window` with `<tool>, <project>: <answer> on <id> was written without a window press`, stacked newest at the top; the window raises no desktop notification.
- A failed press shows a red toast titled `<label> failed` with `<tool>, <project>: <error>`.
- A saga on any tab but the shown one raises a toast when a step waits for the user (`Step waiting for you`), when a chapter is done (`Chapter done`) and when the saga completes (`Saga complete`), each naming the saga and project, and a step passing raises none.
- The window judges these toasts against what it saw at its own last successful poll of that saga: the first poll of a saga, after the window opens or a new run starts, only notes what it finds and raises nothing, and a poll that fails keeps the last one seen.
- Several chapters done between two polls raise one `Chapter done` toast naming the last; a saga that completes in that poll raises `Saga complete` alone.
- A click on a `Step waiting for you` toast shows the tab of the saga it names, opening it again when it was closed, and glides the list to that saga's first held step, as Ctrl+G glides it, so the step's Accept and Reject are in view; the toast closes on that click, and a hovered toast lights its surface to show it takes the click, while the other toasts take no click but their close button.
- Every toast fades on its own `TOAST_FADE`, in `crates/saga_window/src/toasts.rs`, after it shows, the window waking for it even while nothing else changes, and its close button takes it down sooner.

### Other tools

saga never chooses a tool for the user: the binary runs no outside program it picked itself, as it would by calling `curl` rather than whatever the user prefers, so every outside program it runs is one the user named.

- The agents come from the tools config, `agent_review` and `agent_build`, and each check comes from its saga file's `run`, all run through `sh -c` in the project folder.
- Beyond `sh`, the CLI runs only itself, to finish a cut-off decision, and the `saga-window` installed beside it, so a test pins every program it spawns.
- saga names no other tool, reads no other tool's state, requests or decided records, and assumes nothing else is installed.

### Prevention

saga writes no agent settings, so the user installs these in each agent harness, such as a `permissions.deny` list in its settings:

- `Read` of `~/.local/state/saga/unlock/**/*.key`, or `$XDG_STATE_HOME/saga/unlock/**/*.key` where it is set.
- `Bash(saga decide:*)`.

## Background

saga is a Rust CLI in `crates/saga/`, with an optional window, `saga-window`, in `crates/saga_window/`, two crates of one Cargo workspace whose `ARCHITECTURE.md` says how they fit.
It holds no code for any one agent harness: it keeps its own state, runs each check itself, and reports through its exit codes, so any harness that can wait on a command drives it.

## Install

You need a Rust toolchain with Cargo.

1. Run `cargo install --path crates/saga` from a clone's root for the CLI alone.
2. Run `cargo install --path crates/saga_window` as well to add `saga-window`, which builds on Linux only, links libxcb, libxcb-xkb, libxkbcommon and libxkbcommon-x11, and runs in a Wayland or X11 session.

## Usage

Run each from the project's root.

Every command exits 0 on success, 1 for a check or saga not yet passed, 3 from `status` once only held steps are left, and 2 for bad usage, a bad saga file, no saga started, or a refused command.

### Rules every command shares

- A project runs any number of sagas at once, each known by its name, the file stem of `start`'s argument, such as `plan` for `sagas/plan.toml`, which `--saga`, `list`, `drop`, the state's path, the sort order and the window's tabs all use, and `start` exits 2 on a stem holding whitespace.
- A saga or chapter file may declare `version = 1`, the saga format it is written for, set by `SAGA_VERSION` in `crates/saga_format/src/version.rs`; a file declaring another version exits 2 at any command with `<path> declares saga version <n>, but this saga reads version <m>: update the file first`, and the window draws no steps of a saga whose file declares no version or another one, or that saga refuses to read, showing its tab with only the refusal and the buttons of any request waiting on it, so changed work awaiting Accept or a drop is always pressable in the window. Every library file declares it.
- The saga file's TOML `name` stays the heading: `sagas/plan.toml` holding `name = "Planning work"` is `plan` to `--saga`, `list` and the tabs, and prints `Planning work: step 1 of 2` in `current`, `Planning work` atop `status`, and `Planning work` as the window's header.
- A saga is started once `start` writes its state, `.saga/state/<name>.toml`, and stays started until dropped; a started saga waits to begin from `start` until the user's Begin, then is in progress while it has an active step, held once it has none but some step is held, as below, and complete once it has neither, and only an in-progress saga is running.
- `current`, `advance` and `review` take `--saga <name>`, naming any started saga, and exit 2 when no saga of that name is started.
- Without `--saga`, `advance` and `review` act on the one running saga, and exit 2 listing the running names when several run; with none running but some started, `advance` prints `complete` and exits 0 when every started saga is complete, else prints each held saga's held block and each waiting saga's `<Name>: waits for the user to begin it` line and exits 0, and `review` exits 2; a bare `current` prints a waiting saga's line among the other sagas' blocks, and a waiting saga never counts as running, so beside one running saga the bare commands act on that one.
- A complete saga stays in `list`, `status` and the window's tabs until dropped, so finished work stays visible.
- `start`, `current` and `advance` end every step they print with one `next:` line telling the agent what to do, and print none with `complete`:
  - for a `command_succeed`, `file_exists` or `file_updated` check, `next: work toward the goal, then run saga advance`, and for an `agent_build` check, `next: run saga advance, which hands this step to the builder and runs its check`;
  - for an agent review gate, `next: run saga review, which hands the work to your reviewer and waits for its unlock`, or on a user gate `next: run saga advance now, which holds this step and puts Accept and Reject on its row in the window, then show the user the work and stop`;
  - for an agent review gate after a `reject`, `next: fix each open finding, then run saga resolve <k> for it`, and once every finding is resolved and any fixes ran, the agent review gate's line again;
  - a step's own `next` replaces the line for a command, `agent_build` or `user_review` step or fix, and `next_review` and `next_dirty` replace it for an agent review gate awaiting review and one rejected, a step's own key winning over its saga file's top-level default of the same name, and an included step taking only its own file's defaults; the held block's `next:` line never changes; `next` on an `agent` step, a `next_*` key on any other, and a text holding a newline exit 2 at any command;
  - whenever more than one saga is started, each `saga advance`, `saga review` and `saga resolve` in a `next:` line reads `saga advance --saga <name>`, `saga review --saga <name>` and `saga resolve --saga <name>`, so the command it gives never refuses, and one a written text already follows with `--saga ` is left as written.
- Every command but `window`, `list` and `status`, whose output the window and hooks read, ends its output with a hint block, except output that is only `complete`, which stays that one line, after one blank line, for the agent reading it: one `hint: <text>` line saying what to know or read for the step ahead, then `skill: read saga's SKILL.md before acting on this output`, then one `don't: <text>` line for each mistake that step invites, then the `next:` line where the output has one, so an agent reading from the bottom meets the next step first.
- A bare `current` or `advance` printing several sagas' blocks gives each block its own hint block, directly above its `next:` line.
- The hint block follows the state the output leaves, refusals and failures included:
  - a command step or fix, `agent_build` included: `hint: saga advance runs this check itself, so the step passes only once its check holds: <check>`, `<check>` as the `check:` line words it,, and `don't: edit the saga file or its check to make it pass`;
  - a user gate: `hint: this step waits on the user's own sign-off, given with the window's buttons`;
  - an agent review gate awaiting review: `hint: saga review hands the work to your reviewer, asking it to number each finding and open it with the path:line it concerns; the reviewer answers with its own key, and the step waits until it does`;
  - an agent review gate with open findings: `hint: each finding is a subtask; fix it, then mark it with saga resolve <k>, and once all are resolved run saga review again`, and `don't: resolve a finding you have not fixed`;
  - an agent review gate whose findings are all resolved and fixes done: the awaiting-review hint;
  - a held saga: `hint: held steps wait on the user's sign-off, given with the window's buttons, which hold the only key`;
  - a saga a command leaves complete, in output that is not only `complete`: `hint: the saga is complete; saga list shows every started saga and saga drop <name> clears a finished one`;
  - a refusal, exit 2: after the reason, `hint: run saga status to see every started saga and its steps`, and `don't: edit the state under .saga/state to get past a refusal`;
  - `init`: `hint: saga start <name> begins one of the sagas in sagas/`; `drop`: `hint: saga current prints the active step's goal and next step`; `add` and `move`: `hint: saga status shows the new order and numbers`, and `don't: add or move an entry to get past a failing step`; `label`: that hint alone; `resolve`: the hint block of the step it leaves; `accept`: `hint: accept is the user's sign-off: show the user the change, and the window's Accept records it`.
- Whenever more than one saga is started, each `saga advance`, `saga review`, `saga resolve` and `saga accept` a `hint:` or `don't:` line names reads `--saga <name>` after the command, as the `next:` line's do, naming the saga of the block it ends.

### `saga init`

- `saga init` writes the library built into `saga` under the current directory, creating each folder when it is missing: the chapters `commit`, `review`, `tdd` and `tweak` into `chapters/`, and the saga `onboarding` into `sagas/`, and the project owns and edits the copies from then on; every other saga a project runs, the project writes itself.
- `saga init` never overwrites: a file already at `chapters/<name>.toml` or `sagas/<name>.toml` is left as it is, whatever it holds, so running it again, or after editing a copy, changes nothing the project wrote.
- `saga init` prints one line per library file, the chapters in name order and then the sagas in name order, `wrote <folder>/<name>.toml` for each it wrote and `kept <folder>/<name>.toml` for each already there, and exits 0; it needs no started saga and touches no state.
- After the library, `saga init` asks for the agent review command when `tools.config.json` names none: it prints `agent review command (the reviewer saga review runs, such as sh scripts/review --agent codex, which prints its progress for the window):` and reads one line from standard input.
  - A non-empty answer is written as `saga.agent_review` into `tools.config.json`, created when missing, keeping every other key the file holds, and `saga init` prints `wrote tools.config.json`.
  - An empty answer, or standard input at its end, as when an agent runs `saga init` with nothing piped in, writes nothing and prints `hint: add saga.agent_review to tools.config.json before saga review`.
  - When `saga.agent_review` holds a command with anything but whitespace, `saga init` asks nothing and prints `kept tools.config.json`; one holding only whitespace counts as unset, is asked for, and is replaced by a non-empty answer.
  - A `tools.config.json` that `saga review` would refuse as unreadable, by the same reasons, exits 2 with the same `cannot read tools.config.json: <reason>` after the library is written, changing nothing in it: a file that is not valid JSON or not an object, a `saga` that is not an object or holding another key, or an `agent_review` that is not a string.
- `saga init` given any argument exits 2 with the usage, and a folder or file it cannot create or write exits 2 naming the path, keeping every file it wrote before the failure.

### `saga start`

- `saga start [--force] <saga>` begins a saga, an argument holding no `/` and not ending in `.toml` resolving to `sagas/<name>.toml` under the current directory, or to `.saga/sagas/<name>.toml` when only that exists, and anything else read as a path, and leaves the new run waiting to begin: no step is active, and it prints `<Name>: waits for the user to begin it` with the hint `the user begins it with the window's Begin, which holds the only key`.
- While a run waits to begin, `saga current` prints the same line and hint and exits 0, `advance`, `review` and `resolve` exit 2 with `<name> waits for the user to begin it`, and edits to its saga file need no `saga accept`, since nothing has been worked; `add`, `move` and `label` go on.
- A waiting run writes a begin request, bound to the project, the run id, the saga path, the pins of the whole saga as its file stands, and the reviewer command; every command that takes the lock replaces it whenever that binding changes, as every request is replaced.
- The window's Begin runs `saga decide <id> accept --key <k>` on the begin request, which makes the first step active and records the pins the request was bound to, then holds every user step it reaches as any command reaching one does, consecutive ones included, exiting 0 and printing `begun <name>` and the resulting active step or held block; a request whose binding no longer matches exits 2 as stale and the window shows the fresh one. `--key` on any command but `decide` exits 2 with the usage.
- Without `--force`, `saga start` exits 2 while a saga of that name is running or held, one reopened by an appended step included, and while a saga of that name, running or complete, was started from another path, so `sagas/plan.toml` and `other/plan.toml` never share a state by accident; it replaces a complete saga's state started from the same path.
- `.saga/sagas/` holds one-off sagas, written for a single task and kept out of git with the rest of `.saga/`, so `sagas/` holds only the project's reusable sagas; a name found in both folders exits 2 with `<name> is in both sagas/ and .saga/sagas/: rename one`, starting neither, and a name in neither exits 2 with `no saga <name>: neither sagas/<name>.toml nor .saga/sagas/<name>.toml exists`; `saga lint` resolves a name the same way.
- Every `start`, with `--force` or without, first reads the saga it is given, so a missing or invalid saga file exits 2 before any state changes.
- With `--force`, `saga start` replaces that name's state in every case, running or complete, same path or another, and touches no other saga's state; the new run waits to begin like any other.
- A `start`, with `--force` or without, that would replace a state whose signature fails or whose pins differ from the saga file exits 2 with `<name> changed outside saga: the user drops it in the window first`, writing a drop request, so starting again is never a way around an Accept; once the user's Drop removes it, `start` begins anew.

### `saga current`

- `saga current --saga <name>` prints that saga's name, the active step's place as `step <n> of <total>`, followed by `, fix <k> of <m>` while a fix runs, a `running: check` or `running: review` line while that step's check or review runs, naming no id, a `round: <k>` line once past the first round, the goal and check of the step or its running step, its check, and a rejected review's open findings, or `complete` once every step has passed; on a held saga it prints `<name>: held`, one `held: <n>. <goal> (<reason>)` line per held step, and `next: tell the user these steps wait on them, then stop`, exiting 0.
- Bare `saga current` prints each running saga's step block, then each held saga's held block, sorted by name within each and one blank line between, and `complete` only when every started saga is complete.

### `saga advance`

- `saga advance` runs the active step's check, and on a pass unlocks the next step and prints it, or prints `complete` after the last step, exiting 0.
- `saga advance` on a failed check prints why and exits 1; on an agent review gate it runs nothing, prints `not yet: run saga review` and exits 1, counting nothing; once the saga is complete it prints `complete` and exits 0.
- `saga advance --context <text>` briefs the builder of an `agent_build` step with `<text>` as the agent builder gate section states; on any other step it exits 2 with `step <n> starts no agent, so --context reaches no one`, running nothing, and a context saga refuses exits 2 as that section states.
- `saga advance` runs its check under the gate's lock, so nothing can change that step's entry between its start and its outcome, and exits 2 naming the running gate when a check or review of that step's entry already runs.
- A `user_review` step holds itself the moment it becomes active, in the same write as the `start`, pass or hold that reached it, so its Accept and Reject show at once and the agent only shows the user the work; the command that reached it prints `held step <n>: by user` after its own outcome, and the saga stops there, so the next `user` step is held only once the user answers this one.
- `saga advance` on a `user_review` step it finds active holds it at once and stops there, counting nothing, since only the user's press passes a user step.
- A step's failure count rises by one on each failed check attempt, a fix's included, and on each review `reject`, and on nothing else, so a refusal such as open findings or `advance` on an agent review gate counts nothing; it clears only when the step unlocks or the saga starts over, and the outcome that brings it to the round cap holds the step instead of failing.
- The round cap is the tools config's `saga.round_cap`, a whole number of at least 1, or `DEFAULT_ROUND_CAP`, set in `crates/saga/src/main.rs`, when the file or the key is missing; any other value makes the outcome exit 2 with `cannot read tools.config.json: saga.round_cap is not a whole number of at least 1`.
- Every held step, a `user_review` step or one held after its failures, keeps the steps after it in its top-level entry locked until it passes, so the rest of a chapter never runs ahead of its sign-off, and no other entry becomes active until the user answers it.
- Holding a step clears the count, writes the held step its sign-off request, and prints `held step <n>: <reason>`, the reason `by user` or the last failure's, above the next step or the held block, exiting 0.
- A saga whose last hold clears becomes complete only when it has no active step.
- An `agent_review` step may hold `on_dirty = "<saga>"`, resolved as an include is, whose steps become that step's fixes; each fix must be a `command_succeed`, `file_exists`, `file_updated` or `agent_build` check, and the named saga may hold no `on_dirty` of its own, each otherwise exiting 2 at any command.
- A review `reject` below the round cap starts the step's first fix in the same write that records it, when the step has `on_dirty`, and `saga review` prints that fix; a reject reaching the round cap holds the step and starts no fix; a step without `on_dirty` has no fix, and `saga review` prints the step with its findings and its `next:` line.
- `saga advance` on a fix runs the fix's check, on a pass moving to the next fix and after the last back to the review, the `next:` line asking for review again, exiting 0, and on a failure printing `not yet: <reason>`, adding one to the failure count and exiting 1.
- No review runs during the fixes, since `saga review` refuses until the last fix passes and every finding is resolved.
- An `agent_review` step's round starts at 1 and rises by one on each rejected review that does not hold the step, with or without `on_dirty`, stays when the step returns to its review, and clears when the step passes, is held, the saga starts over, or appended steps displace its entry, passing and holding first recording a round above 1 as the step's round count.

### `saga review`

- `saga review [--saga <name>]` on an active agent review gate issues its one-time id, starts the reviewer the tools config names with the id in its brief on standard input, and waits for its unlock or its printed answer, never printing the id.
- It prints the outcome once the unlock lands: `approve` passes the step and exits 0; a `reject` below the round cap prints the findings, and the first fix when the step has one, and exits 1; a reject reaching the round cap or an `escalate` prints `held step <n>: <reason>` and exits 0; a cancelled review, after the saga file changed during it, prints why and exits 1.
- A review with no unlock within `REVIEW_TIMEOUT`, set in `crates/saga/src/main.rs`, is rejected with `review timed out` and its reviewer stopped; one whose `saga review` died is rejected with `review interrupted` by the next command that takes the lock.
- A check whose `saga advance` died is rejected with `check interrupted` by the next command that takes the lock, counting one failure as any failed check does.
- That recovery stops the dead attempt's process group only while its runner is still alive, matched by pid, start time and boot id; once the runner has exited, its group id may belong to another process, so processes it left behind are not stopped.
- It exits 2 when the active step is not an agent review gate, a gate of that step's entry already runs, or its findings are open.
- `saga review --context <text>` briefs the reviewer with `<text>` as the agent builder gate section states, refused as that section states.

### `saga unlock`

- `saga unlock <id> approve`, `saga unlock <id> reject <findings>` and `saga unlock <id> escalate <reason>` present an agent review gate's key, run by the reviewer; a user gate is answered only through its sign-off request and `saga decide`, and `saga unlock` with a held step's id exits 2 with `a held step takes the window's Accept`.
- An unlock whose id matches a pending gate applies its outcome, leaves a receipt, and exits 0; one matching no pending gate exits 2 changing nothing, except an id whose receipt remains, which prints the outcome it recorded and applies nothing again.
- A receipt stays until its waiter acknowledges it, matching the run, attempt number and key, or the saga starts over or is dropped, never because its waiter died.
- An agent review gate's `reject` counts one failed advance and starts its fixes, and `escalate` holds the step for the user at once; a held step is answered by `saga decide` on its sign-off request: accept passes a held user step, or for a held command gate runs its check again, passing only on the result it expects, and reject keeps the hold and writes a fresh request, counting nothing.
- `saga decide <id> send-back` answers only a check held by its failures: it removes the step's request, takes back the hold and the record that counted the step worked past, and reopens it as active with a fresh count, printing `sent back step <n>` with the step's next lines, so the agent works it again and its next advance runs the check; on a held user step or any other gate it exits 2, changing nothing.
- An unlock whose gate's work changed meanwhile, its steps or ids, or whose reviewer command differs from the one the attempt started under, cancels the attempt, counting nothing, leaves a cancellation receipt, prints why and exits 2, while the waiting `saga review` prints the cancellation and exits 1, so an edit made mid-review never passes unreviewed; a change only to `next` texts is no change to the work and cancels nothing.
- A held step's sign-off request and key live in the unlock folder as the Request section states, readable by the user alone, written before the state that names them; every command that takes the lock reissues a request whose key is missing, unreadable or mismatched.
- Signing comes first: when the signing folder fails, the command writes nothing, as Sign states. When signing works but the request folder cannot be created, written or kept private, the signed hold is kept, the command exits 2 with `no folder for requests: <folder>`, and every later command retries the request and only warns when it fails, so other work goes on; nothing passes that hold until its request exists.
- A held check's retry that fails, times out, is interrupted or is cancelled keeps the hold with its reason, counts nothing, and writes a fresh sign-off request.

### `saga resolve`

- A `reject` given by `saga unlock <id> reject <findings>` splits its findings, one per line starting `<k>. ` with `k` counting up from 1, the text before the first such line kept on none, or the whole reason as finding 1 when no line starts `1. `, each finding's lines joined with spaces so it stays on one line, each open until the worker runs `saga resolve [--saga <name>] <k>`, which marks finding `k` resolved, prints `resolved finding <k>` and exits 0, or exits 2 when the active step holds no finding `k` or it is already resolved.
- `saga decline [--saga <name>] <k> <reason>` marks open finding `k` declined, for a finding the agent will not fix because a settled decision or a later step already answers it, prints `declined finding <k>` and exits 0; it exits 2 as `saga resolve` does when the active step holds no open finding `k`, and with `a decline needs its reason` when the reason is blank and `a decline reason must be one line with no control characters` when it holds a newline or other control character, since it prints on the finding's one line. A declined finding counts as closed wherever a resolved one does, `saga current` labels it `(declined: <reason>)`, and `saga status` labels it `declined` with `: <reason>` after the finding, in the live round and in kept rounds alike; the window draws a declined finding with a muted circle-slash icon, its text muted, and `: <reason>` after it, so it reads as closed without reading as fixed.
- Every review brief carries what the working agent claims is settled, worded as its claims for the reviewer to check, never as rulings: each line of `.saga/decisions.md`, when that file exists, under `Decisions the working agent copied from PLAN.md, which you check against PLAN.md before relying on them:`, and each finding of the step declined in an earlier round, under `Findings the working agent declined with its reason, which you weigh, raising one again when its reason does not hold:`, as `<k>. <finding> (declined: <reason>)`; a `.saga/decisions.md` that exists but cannot be read makes `saga review` exit 2 with `cannot read .saga/decisions.md: <reason>` before issuing any id, counting nothing, so no reviewer runs without the decisions it was promised.
- While any finding is open and no fix runs, `saga advance` runs no check, prints `not yet: <n> findings open` and exits 1, counting nothing, so a step with findings reads as work in progress rather than a failing review, its `next:` line reading `next: fix each open finding, then run saga resolve <k> for it`; once every finding is resolved and any fixes have run, the `next:` line asks for review again, and the next review's outcome ends the round.
- Findings sit beside `on_dirty` fixes rather than replacing them: the fixes run as before, and the step returns to its review only once its last fix passes and its last finding is resolved.
- `saga current` prints one `finding: <k>. <text> (open)` or `(resolved)` line per finding after the check, and `saga status` lists them under the active step after any fix lines, each indented four spaces, labeled `open` or `fixed` padded to seven characters, then a space, `<k>. ` and the finding.
- Findings are kept by round: the findings a rejected review splits off belong to that review's round, so the first rejection's findings are round 1's while `saga current` already prints `round: 2`; only a review `reject` makes live findings, never a user gate's Reject. When the next review ends the round, or the step passes or is held, that set, each finding open or fixed as it stood, stays with the step in the state, cleared only when the saga starts over or an append restarts the step's entry, and no pin covers it, since it records work done.
- Kept rounds are a record and never change: `saga resolve`, the open-findings refusal of `saga advance`, `saga current`'s `finding:` lines and the window's band read only the live findings of the round under way, so a finding left open in a kept round never blocks the step or takes a resolve.
- `saga status` lists a step's kept rounds under it, then on the active step its live findings, each set headed by a line `    round <k>` indented four spaces, the heading printed even when a step has one round, and nothing printed for a step with no findings. On the first rejection of step 9 it prints:

  ```text
    active  9. Review the tests (round 2)
      round 1
      open    1. src/window.rs:3748 asserts only the command
  ```

  and once a later review is clean and the step passes:

  ```text
    passed  9. Review the tests (2 rounds)
      round 1
      fixed   1. src/window.rs:3748 asserts only the command
  ```
- The window shows the findings indented under their step, the active one and every passed or held one alike, each with its own state icon, an open circle for an open finding and a check for a resolved one, each round's under a muted `round <k>` label in the same checklist, always shown, with that round's tokens beside the label and the row's right column holding only its gate, as `.saga/design/stacked-meta.png` draws, so a review with findings reads as issues being resolved, and a passed step shows how it got through review.

### `saga status`

- `saga status --saga <name>` lists that saga's steps as passed, held, active or locked, `held` outranking every other label, an agent step's line ending ` (round <k>)` while it is active past its first round and ` (<k> rounds)` once passed or held after more than one, and any step whose goal itself ends like one of these always ending with one, ` (round 1)` or ` (1 rounds)` included, so a reader taking off one suffix keeps the whole goal, and under the active step while a fix runs one line per fix, indented four spaces, labeled `done`, `active` or `locked`, padded to seven characters, then a space and the fix's goal, each labeled chapter headed by a line `chapter <k>: <label>`, `<k>` its chapter number, and followed, when its entry writes a nonempty `needs`, by a line `    needs <m>, <j>` indented four spaces naming each needed entry in the order written, by the number of the chapter it sits in, or by `id:` and its written id when it sits before any labeled chapter, as `needs 3, id:setup`, and by no line for an entry with no written `needs` or `needs = []`, and each milestone's chapters preceded by a line `milestone <k>: <label>`, `<k>` its number among the saga's milestones, and exits 0 once it is complete, 1 while it is in progress and 3 while it is held or waits to begin, a waiting saga's listing headed by `<Name>: waits for the user to begin it` with every step locked.
- Under a held step the user rejected, `saga status` prints `    rejected <reason>` with the user's reason, and under a command or file check held by its failures, `    failed  <n> times: <reason>` with the count of failed advances that held it and the last failure; a review held by its rejections shows its last round instead, which already lists what held it.
- `saga status [--saga <name>] --marks` prints, in place of the usual listing, one line per step of every saga it covers, the saga's name, a space, the step's number, a space, and its gate: its gate's name, `command_succeed`, `file_exists`, `file_updated`, `agent_review`, `agent_build` or `user_review`, each step's own gate whether or not it is held, and exits as `saga status` does.
- Bare `saga status` prints every started saga in that format, sorted by name with one blank line between, and exits 1 while any saga is in progress, else 3 while any is held or waits to begin, else 0, and 2 with no saga started.

### `saga issues`

- `saga.issues` in the tools config names a command that prints the project's backlog, run through `sh -c` in the project folder as `agent_review` is, so the project chooses its tracker, as `tk query` piped through a `jq` filter, or `gh issue list --json` through one; saga names no tracker and reads no tracker's files.
- `saga issues` runs that command and prints each issue it printed, one JSON object per line, for the window's issue sidebar, and exits 0; it takes no argument, any argument exiting 2 with the usage.
- Each line the command prints holds one JSON object with these keys and no other:
  - `id`, a nonempty string, the tracker's own id, as `nw-5c46` or `#123`;
  - `title`, a nonempty string;
  - `status`, `open`, `in_progress` or `closed`;
  - `priority`, optional, a whole number from 0, the highest, to 4;
  - `labels`, optional, a list of nonempty strings;
  - `deps`, optional, a list of the ids this issue waits on;
  - `link`, optional, a nonempty string, a file path or URL the window opens.
- Every string holds no newline or other control character, so each issue prints on one line; a blank line is skipped.
- `saga issues` prints each object with its keys in the order above, an optional key it lacks left out, so the window reads one shape whatever the tracker printed.
- With no `saga.issues` set, `saga issues` prints the one line `issues off` and exits 0, running nothing, so a project without a backlog shows no issue sidebar; an `issues` that is not a string, or holds only whitespace, exits 2 with `cannot read <path>: saga.issues is not a command`.
- A command that exits non-zero exits 2 with `saga.issues exited <code>: <first line of its stderr>`, output that is not UTF-8 exits 2 with `saga.issues printed text that is not UTF-8`, a line that is not such an object exits 2 with `saga.issues line <n> is not an issue: <reason>`, `<n>` counting from 1, and a command still running after `ISSUES_TIMEOUT`, in `crates/saga/src/commands/issues.rs`, is stopped with its process group and exits 2 with `saga.issues timed out`; each prints no issue, so the window keeps the backlog it last read.
- `saga.issues` is pinned with the reviewer, since the window runs it outside any agent's sandbox: once set, a changed command needs the user's Accept as a changed `agent_review` does, and `saga issues` exits 2 with `tools.config.json changed since saga start: the user accepts it in the window`, running nothing, while any started saga holds a pin the tools config no longer matches; with no saga started it prints `issues off` and runs nothing, since no pin yet records the user's choice.

### `saga list`

- `saga list` prints one line per started saga, sorted by name, its name, a space, `waiting`, `in progress`, `held` or `complete`, a space, and `run <id>`, the number `start` gives each run, new at every start, and exits 0, printing nothing with no saga started.
- `saga list` leaves out a started saga whose file is gone or declares no `version` or another one, so only sagas this saga can run are listed; a saga whose work changed outside saga is listed by its stored state, and one whose state cannot be read, such as a broken seal, is left out, so no one saga stops the listing of the rest.

### `saga drop`

- `saga drop --reason <text> <name>` drops a complete saga whose work and config pins match at once, prints `dropped <name>` and exits 0; it exits 2 when no saga of that name is started, without `--reason`, and with a reason holding a newline or other control character, since the reason is shown on one line. This drops a whole saga; `--chapter` below drops one chapter of it.
- Dropping any other saga, running, held, complete with changed work or config, or broken, is the user's decision: `saga drop --reason <text> <name>` writes a drop request, prints `drop of <name> waits for the user` and exits 3, and the window shows DROP REQUESTED with the reason and Drop and Keep buttons on the saga's row, the request showing even for a saga the window otherwise hides as broken.
- The drop request is bound to the project, saga, run, the reason and the work and config pins the drop discards, or a broken state's byte digest; Drop runs `saga decide <id> accept --key <k>`, which prints `dropped <name>` and exits 0, or exits 2 as stale when any of those changed since the request was written; a later request for the same saga replaces it, so a press on the old one exits 2 as stale.
- `saga drop` exits 2 with `a check of step <n> is running; wait for it to finish` or `a review of step <n> is running; wait for it to finish` while a check or review of the saga runs.
- Only once the drop's key is taken, or its keyless check passed, and before anything is removed, a drop writes `.saga/dropped/<op>.toml`, so a request waiting on the user writes no record any later command could carry out, sealed, holding the operation id, saga, run (`unknown` for a broken state), reason, time and `done = false`; a drop whose record cannot be written exits 2 and removes nothing. Once the run is kept and its keys and runners are gone it rewrites the record with `done = true`.
- Every command that takes the lock first finishes any record still `done = false`, ignoring one that fails its seal, and only while the saga's state is absent or is the one the record names; it never touches another run.
- Keep runs `saga decide <id> reject --key <k>`, which removes the drop request, prints `kept <name>` and exits 0, leaving the saga as it was.
- A drop, keyed or keyless, keeps the run rather than deleting it: it moves the saga's state and history into `.saga/completed/<name>-<run>/` as `state.toml` and `history.log`, copies the saga file it was started from as `saga.toml` and each chapter it includes, through nested includes, under `includes/` at the path the loader read it from, as `includes/chapters/step.toml` for `saga = "step"`, with a leading `/` written `@root/`, each `..` written `@up` and a folder or file of its own starting with `@` given one more `@`, so two includes never share a copy; a history log that exists but cannot be read exits 2 and leaves the run where it was, and writes `kept.toml` holding `saga`, `run`, `ended`, `reason`, `time` and `missing`, where `ended` is `completed` for a complete saga whose work and config matched and `dropped` for any other; every kept file is made read-only.
- A drop builds the kept folder first as `.saga/completed/.<name>-<run>.partial/` and renames it into place only once every file is written, so `.saga/completed/<name>-<run>/` existing means the copy is whole; only then are the run's state and history removed.
- A drop whose kept folder cannot be written exits 2 naming the path and leaves the run where it was; finishing a cut-off drop deletes any `.partial` folder and builds it again from the run, which is still in place, and skips the copy when the finished folder is already there.
- Dropping a broken saga keeps whatever can still be read: a state that does not parse is kept byte for byte in `.saga/completed/<name>-unknown-<id>/`, `<id>` 16 random hex digits the drop writes into its sealed record before copying and reuses only when finishing that same record, so two broken runs of one saga keep apart whatever their bytes, and a saga file or included chapter that is missing or unreadable is left out and named in `kept.toml` under `missing`, so a broken saga always drops.
- A kept saga is out of `saga list` and every other command, which read only `.saga/state/`, so `saga start <name>` starts a fresh run beside it.
- A dropped saga's tab closes, as the saga leaves `saga list`; its reason stays in its record under `.saga/dropped/` and in its `kept.toml`.
- `saga restore [--run <id>] <name>` asks to bring a kept run back, the newest kept folder of `<name>` by its `kept.toml` time, or the newest of the run `--run` names, which is always the user's decision, since it returns passed work the user dropped: it writes a restore request, replacing any earlier one of the saga, prints `restore of <name> run <id> waits for the user` and exits 3.
- `saga restore` exits 2 with `<name> is started; drop or finish it before restoring a run` while a run of that name is started, `<name> has no kept run` or `<name> has no kept run <id>` when none matches, and `run <id> of <name> was kept broken, so it cannot be restored` for an `unknown` run, asking for nothing in each case.
- The restore request is bound to the project, saga, run and the kept state's bytes; Restore runs `saga decide <id> accept --key <k>`, which copies the kept `state.toml` and `history.log` back into `.saga/state/` and `.saga/history/`, leaving the kept folder as it was, prints `restored <name> run <id>` and exits 0, or exits 2 as stale when a run of that name started since or the kept state changed; Leave runs `saga decide <id> reject --key <k>` and restores nothing.
- A restored run dropped again is kept beside its earlier copies as `.saga/completed/<name>-<run>-<n>/`, `<n>` the first free number from 2, so its new progress is kept and no earlier copy is overwritten.
- A restored run comes back as it was dropped, its passed steps passed, its holds held with fresh keys and its waiting state kept; a saga file changed since its drop waits for the user's Accept, as any change to passed work does.
- A restore request of a saga with no tab shows in the window's requests strip as `restore <name> run <id>` with Leave and Restore, each opening the sign-off dialog.
- `saga drop --chapter <n> --reason <text> [--run <id>] <name>` asks to drop chapter `<n>`, the chapter `saga status` prints as `chapter <n>: <label>`, which is always the user's decision: it writes the saga's drop key, replacing any earlier drop request of the saga or of a chapter, prints `drop of chapter <n> of <name> waits for the user` and exits 3; the agent never drops a chapter itself.
- The chapter drop request is bound to the project, saga, run, the reason, the pins of the chapter's entries and the reviewer command, and names the chapter by its first entry, so an add, move or id stamp before it never retargets or stales it and Drop drops the chapter under its number at the press; Drop runs `saga decide <id> accept --key <k>`, which drops the chapter, prints `dropped chapter <n> of <name>` and exits 0, or exits 2 as stale when any of those changed, and Keep runs `saga decide <id> reject --key <k>`.
- `saga drop --chapter` exits 2 with `<name> holds no chapter <n>` for a number status does not print, `chapter <n> of <name> is already done` when every step of it passed, `entry <id> needs <need>, which chapter <n> holds` when an entry outside the chapter that was not dropped writes a need in `needs` on one inside it, an implicit need on the entry before passing over a dropped chapter as below, and with the running-check or running-review refusal above, asking for nothing in each case.
- A dropped chapter's entries are recorded in the state with the reason: its active steps stop being active, its held steps stop being held and their keys are removed, its open findings go, and a begun run makes active the earliest met entry as when a hold passes, holding each user step it reaches, while a run waiting to begin stays waiting; its steps, passed ones included, no longer count toward the window's `<passed> OF <total> PASSED`, its bar or `complete`, and edits to its entries need no `saga accept`.
- Every step keeps its number after a drop: `current`'s `step <n> of <total>`, `status` and every other selector count the saga file's steps, dropped ones included, so a number never moves; only the window's passed count, total and bar leave dropped steps out.
- A dropped entry is never met: `add`, `move` and every command reading a saga file in which an entry that was not dropped writes a need on a dropped entry exit 2 with `entry <id> needs <need>, which was dropped`, so no entry waits forever on work that will not be done and none passes over it; a dropped entry's own needs are never checked, and an entry with no written `needs`, which needs the entry before it, needs instead the nearest entry before it that was not dropped. The work it left in the tree stays as it is, never reverted.
- `saga status` lists each step of a dropped chapter as `  dropped <n>. <goal> (<reason>)`, `--marks` prints its gate as for any step, and the history records `Chapter <n> dropped: <reason>`.
- `saga drop --chapter <list> --reason <text> [--run <id>] <name>` asks to drop several chapters at once, `<list>` holding chapter numbers and ranges joined by commas with no spaces, as `174,177-180`, each range `<a>-<b>` with `a` below `b` naming every chapter from `a` through `b`: it writes one drop request covering every chapter listed, replacing any earlier drop request of the saga or of a chapter, prints `drop of chapters <n>, <m> of <name> waits for the user`, the chapters in rising order, and exits 3, so the user answers the whole set with one Drop or one Keep.
- A list naming one chapter is the single-chapter drop above, and a chapter named twice, as `3,2-4`, counts once.
- A list that is empty, holds a space or anything but digits, commas and `-`, an empty item, a range whose `a` is not below `b`, or a chapter `0`, exits 2 with `--chapter takes chapter numbers and ranges such as 3,5-7`, asking for nothing.
- Every refusal of the single-chapter drop is checked for each chapter listed before anything is asked: one chapter refused exits 2 with that chapter's refusal and asks for none of them, so the request never covers part of what the agent listed.
- `entry <id> needs <need>, which chapter <n> holds` is refused only for an entry outside every chapter listed, so a list may drop a chapter together with the chapter whose entry needs it.
- The bulk request is bound as a chapter's is, to every listed chapter's first entry and the pins of all their entries, so a change to any of them stales the whole request; Drop drops every chapter listed, in one state write, printing `dropped chapter <n> of <name>` for each in rising order, and Keep keeps them all, printing `kept chapters <n>, <m> of <name>`.
- The window draws a bulk request as a chapter drop on the first listed chapter's first step row, its amber line reading `drop chapters <n>, <m> asked: <reason>`, the sign-off dialog titled `DROP CHAPTERS <n>, <m>`, and the history records one `Chapter <n> dropped: <reason>` line per chapter.
- `saga drop --run <id>` acts only on run `<id>`, the id `saga list` printed, and otherwise exits 2 with `<name> was restarted since run <id>; it acts on no other run`, dropping nothing; a request is bound to its run, so a press after a restart exits 2 as stale.

### `saga add`

- `saga add [--saga <name>] (--before <n> | --after <n>) '<table>'` inserts one top-level entry, written as a TOML inline table such as `'{ goal = "Write X", check = { gate = "agent_review" } }'` or `'{ saga = "tdd", label = "tests" }'`, before or after the whole top-level entry holding step `<n>`, and gives it an id unless it is a milestone entry.
- `add` places a milestone as `'{ milestone = "<label>" }'`, before the entry holding step `<n>` to start the milestone there, as an edit to pending work it needs no Accept; `move` and `label` take step numbers, so a milestone entry, which has none, is not moved or relabeled by them.
- `add` takes step numbers `saga status` prints, and naming any step of an include names the whole include, so it never splits an include or changes the steps inside one.
- `add` exits 2 when the result would leave a worked-past or active entry with a need that is not met, as Dependencies states, which placing an entry before the earliest active entry with no `needs` always does, so every passed step was worked; without `--saga` it acts on the one running saga, as `advance` does.
- `add` rewrites only the started saga file, under the lock, keeping its comments, spacing and order, and first gives every top-level entry lacking an id, other than a milestone entry, one of the form `c<n>`; it never writes an included file.

### `saga move`

- `saga move [--saga <name>] <n> (--before <m> | --after <m>)` moves the whole top-level entry holding step `<n>` before or after the whole entry holding step `<m>`.
- `move` takes step numbers `saga status` prints, and naming any step of an include names the whole include, so it never splits an include or changes the steps inside one.
- `move` exits 2 when the result would leave a worked-past or active entry with a need that is not met, as Dependencies states, or move a worked-past or active entry, so every passed step was worked and the agent stays on its step; without `--saga` it acts on the one running saga, as `advance` does.
- `move` rewrites only the started saga file, under the lock, keeping its comments, spacing and order, and first gives every top-level entry lacking an id, other than a milestone entry, one of the form `c<n>`; it never writes an included file.

### `saga label`

- `saga label [--saga <name>] <n> '<text>'` sets the label of the top-level entry holding step `<n>`, and an empty text removes it.
- `label` takes step numbers `saga status` prints, and naming any step of an include names the whole include, so it never splits an include or changes the steps inside one.
- `label` rewrites only the started saga file, under the lock, keeping its comments, spacing and order, and first gives every top-level entry lacking an id, other than a milestone entry, one of the form `c<n>`; it never writes an included file.

### `saga accept`

- `saga accept [--saga <name>]`, the preview, lists, for an edit to work already done or a changed tools config, each passed, held or active entry whose pin no longer matches the saga files, one line each as `changed <n>. <goal>` for the entry's first step, and for a changed `agent_review` the lines `changed tools.config.json: saga.agent_review`, `was: <old command>` and `now: <new command>`, which alone are printed when no entry's work changed, writes only the accept request the window shows, never the state, and exits 1, or, when every lock matches, prints `drop requested: <reason>`, or `chapter drop requested: <n>: <reason>` for a chapter's, and exits 1 while a drop request waits on the user, else `nothing to accept` and exits 0.
- The window's Accept runs `saga decide <id> accept --key <k>` on the accept request, which records those entries' new pins under the lock, printing `accepted <n>. <goal>` for each, and exits 0, printing `accepted tools.config.json` for a changed reviewer, leaving the passed, active and held steps, round counts and round as they were, and replacing the sign-off request of each held step whose own work changed while keeping the one whose change was guidance only; Reject leaves the edit and the refusal in place.
- `accept` takes only a changed pin: an edit that also moves the active step's place out of its entry, or leaves a passed, active or held id missing, still exits 2 naming what to fix, with nothing written.
- A keyed accept that cannot apply exits 2 naming why, and the window shows the line in its failed-press toast, so a press never ends silently: `accept request is stale: nothing changed` when every pin already matches, `accept request is stale: tools.config.json changed again` or `accept request is stale: the saga files changed again` when the config or saga files changed after the request was written.
- The window draws an accept request whose only change is the tools config as `CHANGED CONFIG` with `agent_review was: <old>` and `agent_review now: <new>`, as `.saga/design/v35-changed-config.png` draws it, instead of an empty `CHANGED STEPS` list.

### `saga decide`

- `saga decide <id> accept|reject|send-back --key <k>` answers request `<id>`, as the window's buttons run it; the agent never runs it.
- It takes saga's lock, exits 2 with `that key is not request <id>'s` for a key that does not hash to the request's record and `request <id> is stale: the window shows the current one` for a binding that no longer matches, and changes nothing either way.
- A Drop pressed on a saga's or chapter's drop request while a check or review of that saga runs is recorded at once and carried out as soon as that run ends, printing `the drop of <name> takes effect once the running check or review finishes`, the request staying shown until then; Keep answers at once, run or not.
- It writes the decision to the decided ledger, `$XDG_STATE_HOME/saga/<project>/decided/<id>.toml`, signed, before acting, acts once, removes both request files, and exits 0 once the decision is recorded, printing what it led to: for a sign-off, `passed step <n>` on accept and `rejected step <n>: by the user` on reject, the step staying held, except that reject on a command check held by its failures sends it back as `send-back` does, and on a check-held step accept reruns the check, printing `passed step <n>` or, when it fails, times out or is cancelled, the failure as `saga advance` prints it and exiting 1 with the hold kept under a fresh request, while `send-back` returns it to the agent as Send back states; for an accept, `accepted <n>. <goal>` lines, or `kept the refusal` on reject, the edit staying in place; for a drop, `dropped <name>` or `kept <name>`; for a chapter's drop, `dropped chapter <n> of <name>` or `kept chapter <n> of <name>`; for Begin, `begun <name>`, or `not begun <name>` on reject, the saga still waiting. `send-back` on any request but a check-held sign-off exits 2 with the usage.
- Each act writes the decision's id with its effect in the same signed state write, or, for a whole-saga drop, into its drop record, so a decide cut off anywhere finishes at the next command without acting twice or on replacement work.

### `saga lint`

- `saga lint <saga>` reads a saga as `saga start` would, its argument resolved the same way and its includes spliced in, and warns on each step or fix whose check an empty or untouched file would pass, needing no started saga, never running a check, and writing nothing; when a saga of that name was started from the same file, it leaves out each step its run has passed, since a passed step can no longer be edited, while a held step is still warned on.
- It reads a `command_succeed` or `agent_build` check's `run` as text split on whitespace into words, each word's surrounding single or double quotes removed and a trailing `;` dropped from the last, and judges three forms weak, each only when `run` does not start with `!`, since a negated check inverts what an empty file gives:
  - a `file_exists` check, any `path`;
  - a freshness test, a `run` whose words are exactly `test <path> -nt <other>` or `[ <path> -nt <other> ]`, nothing before or after;
  - a line count, a `run` whose text holds `wc -l` followed by the end, whitespace or a character that is not a letter, digit or `-`, matched on the text before any word split, so a pipeline, a redirect and a command substitution such as `$(ls out | wc -l)` match alike, on a check with no `output` or `output = "0"`, since any other `output` refuses what an empty file prints.
- Each warning is one line on standard output, `warning: step <n>: <reason>; <suggestion>`, `<n>` numbered as `saga status` numbers steps and a fix written `step <n> fix <k>`, in step order with a step's fixes right after it, any newline in a path written as a space:
  - a `file_exists` check: `an empty file at <path> passes; check what it must hold, such as grep -q '<text>' <path>`;
  - a freshness test: `touching <path> passes; check what was written, such as grep -q '<text>' <path> beside the -nt test`;
  - a line count: `a count of lines passes on files with nothing in them; count what they must hold, such as grep -c '<text>'`.
- `saga lint` exits 0 when no check is weak and 1 after every warning when any is, either way ending with its hint block, `hint: saga lint names checks an empty or untouched file would pass; strengthen each in the saga file before starting it` then the shared `skill:` line; it exits 2 with the shared refusal hint block when the saga file is missing or invalid, as `start` would.
- `saga lint` with no argument or more than one exits 2 with the usage.
- Other forms that count files or test freshness, such as `test "$(ls out | wc -l)" -gt 0` beside other words, are warned on only when they hold `wc -l`; any other is left to review.

### `saga verify-run`

- `saga verify-run` checks the run it is called from was started by saga, as the agent builder gate section states, needing no `--saga`, since it matches the token against every started saga in the project.
- It takes no arguments; any argument exits 2 with the usage.

### `saga wait`

- `saga wait` waits for the user's next press in the window for the project it runs in, so a Claude Code hook can wake the agent that stopped on a hold.
- A finished decision no command has reported to the agent wakes it at once, as a press made while the agent was still finishing its turn, before the hook started the wait; `saga current`, `advance`, `review`, `resolve` and `decline` each report every finished decision of the project, while the window's own runs, which carry `SAGA_WINDOW`, report none.
- Otherwise it exits 0 at once, printing nothing, when no request of the project waits on the user, so it is silent while the agent works.
- Otherwise it watches the project's decided ledger, prints `waiting for the user's press` on standard output once it watches, and, once a decision not yet reported has finished, prints `the user pressed <answer> on the <kind> request of <saga>`, followed by `, which changed nothing: <reason>` when the press was refused as stale, `<reason>` the line the press printed, and `hint: saga current --saga <saga> shows what to do next` on standard error, and exits 2, counting that decision as reported, so the same press never wakes the agent twice, even when the agent runs no command after it, a wait that cannot record it adding one line to stderr starting `warning: `; decisions already in the ledger when it started never wake it.
- It exits 0 after `WAIT_TIMEOUT`, a constant in `crates/saga/src/commands/wait.rs`, with no press, so a forgotten hold leaves no process behind.
- `saga wait --session <id>` waits the same way while holding the session's lock, `<id>` being the session id the hook reads, of letters, digits and dashes, any other id exiting 2 with `--session takes an id of letters, digits and dashes`; a second `saga wait --session` for the same session in the same project, while the first still waits, exits 0 at once printing nothing, so a session's every `Stop` adds no waiter beside the one already watching and one press wakes the session once.
- The lock is a file under the project's saga state folder held only while its wait runs, so a session's next wait, once the last one ended, waits as before.
- It takes no other argument; any other argument exits 2 with the usage.

### `saga window`

- `saga window [<project>...]` opens the window described below.

To have an agent see a saga through:

1. Run `saga init` to copy the library into `chapters/` and `sagas/`, then start `onboarding` or write a saga of your own from the chapters it copied.
2. Run `saga start <saga>`, and once the plan is settled press Begin in the window.
3. Set the harness to keep the agent working while `saga status` exits 1, and to stop it at 0, complete, or 3, held steps waiting on the user, never waiting for 0 alone, which a held step never reaches without the user; in Claude Code the hooks below do this in place of a goal.
4. The agent works the step `saga current` prints, runs `saga advance`, and repeats.

## Window

`saga window [<project>...]`, or `saga-window` directly, opens a window that shows the saga running in each project, every path resolved from the current directory and the current directory itself when none is given, as an agent works it.

- It reads a project when the project joins and whenever a file it watches for that project changes, running `saga list` there, then `saga status --saga <name>` and `saga current --saga <name>` for each saga listed, off the window's own thread, and draws what they print; with nothing changing it runs no command at all.
- It watches, through one inotify descriptor read by one thread, for each project: `.saga/`, `.saga/state/`, `.saga/history/` and `.saga/agents/`; saga's unlock folder for the project, every tool's requests among it; saga's `decided/` folder; and every path `saga status --saga <name> --inputs` prints for each listed saga, each through a watch on its folder that notes only that file's name; and once for the window, the registry's folder and the folder holding the window's own executable.
- Changes are gathered for `WATCH_SETTLE`, a short constant in `crates/saga_window/src/watch.rs`, so one command's several writes cause one read, and only the projects whose watched files changed are read; a kernel queue overflow reads every project.
- A watched folder that does not exist yet is watched through its nearest existing parent, and one deleted, renamed or replaced falls back to its nearest existing parent until it appears again; each new watch is followed by one read of its project, so a change made while the watch was missing is never lost.
- A folder whose watch cannot be placed, as when the user's inotify watches run out, adds one line to stderr starting `warning: ` naming it, and every project reading it is read every `UNWATCHED_REREAD`, in `crates/saga_window/src/watch.rs`, with the watch retried each time, so a saga started there still shows.
- The window reruns `--inputs` for a saga each time it reads that saga: a list it exits 0 after replaces that saga's input watches, while a list it exits 2 after adds watches for every path listed and keeps the earlier ones, so a file a saga newly includes is watched from the read that first sees the include, and a missing include is read once it is created.
- It reads no state or saga file itself, so it shows exactly what the CLI reports, parsing only these lines:
  - `saga list`: one line per saga, its name, a space, `waiting`, `in progress`, `held` or `complete`, a space, and `run <id>`.
  - `saga current --saga <name>`: the one line `<name>: waits for the user to begin it` while the saga waits to begin, else a first line `<name>: step <n> of <total>`, with `, fix <k> of <m>` after it while a fix runs, then lines starting `running: `, `round: `, `goal: `, `check: `, `finding: ` and `next: `, one such block per active entry with one blank line between, `current` and `status` reading on while an attempt runs; for a held saga a first line `<name>: held`, then one `held: <n>. <goal> (<reason>)` line per held step, any `blocked: <n>. <goal> (needs <m>)` lines, and a `next: ` line; or the single line `complete`.
  - `saga status --saga <name>`: a first line holding the saga's name, then one line per step of two spaces, its label `passed`, `held`, `active`, `blocked` or `locked` padded to seven characters, a space, `<n>. ` and its goal, ending ` (round <k>)` or ` (<k> rounds)` on an agent step as above, the fix lines under the active step, each labeled chapter's steps preceded by an unindented `chapter <k>: <label>` line, or `chapter <k> / <kind> <color>: <label>` for a chapter with a kind, and each milestone's chapters by an unindented `milestone <k>: <label>` line, then `complete` once the saga is complete.
- Its header shows `<passed> OF <total> PASSED`, the saga's name, `WAITING` with Begin beside it while the saga waits to begin, its progress bar empty and every step upcoming, Begin running `saga decide <id> accept --key <k>` on the begin request, `IN PROGRESS` while `saga status` exits 1, `HELD` in red while it exits 3, or `COMPLETE` in green when it exits 0, in the same small capitals as the passed count, and a bar of one segment per step, the active one pulsing and each held one red, a small gap between segments of one chapter and a larger one between chapters; each milestone draws as a short upright tick after the last segment of its chapters, white until they pass and blue after; the bar folds each passed milestone's chapters into a short passed block of its own ending at its tick, a tick between neighbouring blocks, so the bar shows how many milestones are done, only while every step before that tick is passed or dropped, so a held, active or locked step before it keeps the bar unfolded, and every segment not folded takes an even share of the rest, so only finished work ever narrows.
- Its list shows every step's number, icon and goal, each chapter headed above its steps by `CHAPTER <n>` in capitals, then, for a chapter with a kind, a muted `/` and its kind in capitals in the kind's color, as the sidebar's `Result / <verdict>` bar is drawn, as `.saga/design/chapter-kinds.png` draws, a rule running right and, once the chapter has begun, under way or finished, the time its first step became active at the rule's end, with no word before it, its label wrapping on the line below, the header and label colored as its steps are, passed green, active white and the rest muted, with a gap above each header twice the sidebar's gap between rounds, as `.saga/design/shared-header-list.png` draws; the chapter heading and the sidebar's round row are one header component drawn alike, in Inter at the secondary size, and a chapter's time is the time of the history's `Step <n> passed` event for the step just before its first, or for the first chapter the time of the run's first event, so only a chapter not yet reached shows no time; a chapter followed by a `needs` line lists under its header a muted `needs` line and then one line per named entry, its chapter number and label or, for an `id:` need, its written id, with a filled green circle when every step of that chapter, or of the steps before the first chapter, has passed, a hollow amber circle and `held for you` when one of them is held, and a hollow circle otherwise, folding to one line, `needs` then a green circle and the met names, once every one has passed; the needs and the steps sit one indent in from the header, and a step's rounds and findings start under its goal, passed ones marked done, held ones marked with a red X, the active one's number highlighted and its goal bold, and locked ones dimmed, with the top of the list fading out while steps sit above it, and no fade once scrolled to the top.
- Each row ends with a muted mark and its gate beside it, a small terminal and `command gate` for a `command_succeed`, `file_exists` or `file_updated` step, a robot and `agent review gate`, a robot and `agent builder gate`, or a person and `user gate`, read from `saga status --marks`, every mark lined up in one column wide enough for the longest, so the user sees which kind of lock each step is behind and who holds its key.
- The band's gate row takes the active step's gate kind as its key, `command gate`, `agent review gate`, `agent builder gate` or `user gate`, its key column wide enough for the longest, beside that gate's mark, drawn at the band's own icon size, larger than the list's marks, and its text says only where the gate stands.
- A command gate's text names its check, as `` `scripts/check lint` must pass ``, or `checking: <check>` while `saga advance` runs it, an agent builder gate's reads `waiting, saga advance hands it to the builder` before the agent runs it, `building, the builder writes the change` while the builder runs and `checking: <check>` while its check runs, as `.saga/design/band-agent-builder-gate.png` draws, and a user gate's reads `held for your sign-off, accept or reject`.
- An agent review gate's text reads `waiting, saga review hands it to the reviewer` whenever no review runs and no finding is open, before the first review and again once every finding of a rejection is resolved, `reviewing, the reviewer holds the unlock` while one runs, and `round <k> rejected, <n> findings open` once the reviewer's latest verdict rejected it with findings still open, the findings listed under it; an approval passes the step, so the band moves on.
- The active step shows its round beside its goal once past the first, each passed or held step its round count once more than one, and while a fix runs the fixes sit as a small cycle under the active row, the running fix highlighted.
- The list's rows sit with no gap between them, each row holding its own space above and below as inner padding, so each active step's row, every row with a spinner, is drawn on a subtle background in the border color that covers that padding and runs from the window's left edge to its right, past the list's side padding, tying its group label, number, goal and mark into one line; no other row is highlighted, held, rejected, failed and drop-asked rows included, and its fixes and findings sit below the highlight.
- Its spinners, on the tabs and the running rows, and the active chapter's pulsing progress segment move in steps on one shared timer, `ANIMATION_STEPS` steps a second as `crates/saga_window/src/animation.rs` sets, a spinner turning a twelfth of a turn per step, and the window draws no frame between steps while nothing else changes, so a visible window showing a running saga wakes about as often as the timer rather than on every display frame.
- It draws its text in Inter, and the agent's text and commands, saga's lines in the sidebar, diffs and stderr blocks in JetBrains Mono, both bundled inside `saga-window` and loaded at startup, so it looks the same whatever fonts the machine has.
- A gradient as tall as a quarter of the list's view, `FADE_SHARE` in `crates/saga_window/src/components/scroll_fade.rs`, shows over the top of the list and, at that same height in pixels, over the top of the sidebar's log while either is scrolled down, fading out as it returns to the top, drawn by one wrapper component around each scroll area, apart from the scroll component, so both gradients are the same height.
- The list keeps the active step's own row, its number, icon and goal without any fixes or findings under it, centered in its view, the scroll clamped between the list's top and its end, so near either end the row sits as near the center as the list allows and its steps and findings run below it; with no active step left, a held saga centers its first held step's row and a complete saga its last step's row: when a refresh passes or adds steps it glides there from where it was, so steps added below never push the active one off the top and the list never jumps to its end first; opening the window, switching tabs, resizing the window, and a restarted saga place it at once.
- The list lays out and paints only the rows inside its view and a margin around it, as a browser's `content-visibility: auto` skips offscreen content: each step's own row is one item and its fixes, findings and a chapter's sign-off block are items after it, each row keeps the height it was last measured at, rows not yet measured take an estimate the scrollbar settles from as they come into view, and a poll's changes keep the measured heights of the rows it did not change, though every frame still builds and lays out the rows in view, so offscreen rows cost no layout or painting however many steps the saga holds.
- A mouse wheel scrolls the list and the band smoothly, a notch gliding to its place rather than jumping, and a trackpad scrolls them as it always does. A notch with Alt held glides `FAST_SCROLL` times as far, a constant in `crates/saga_window/src/components/scroll.rs`, over the same glide, while Shift and the wheel keep scrolling sideways and a trackpad ignores Alt.
- A sidebar shows the shown saga's agent log, read with `saga status --saga <name> --agent-output` each time the window reads that saga, so a change to `.saga/agents/<saga>.log` shows within `WATCH_SETTLE`, as `.saga/design/sidebar-builder-streaming.png`, `sidebar-reviewer-streaming.png`, `sidebar-last-run-kept.png` and `sidebar-no-agent-yet.png` draw it:
  - the window is two columns: the left holds the tab bar, the header with its progress bar, the requests strip, the step list, the band, the toasts and the status bar, and the sidebar runs the window's whole height beside it, on the panel color `#0C0F11` with a 1px left border in the border color;
  - its top bar, as tall as the tab bar so its bottom line continues the tab bar's, reads `RUN LOG` in small capitals, since it shows every check, builder and reviewer run, at the left and, once an agent has run, a dot and a time at the right: a blue dot and how long the run has gone, as `48s` or `2m 14s`, while the output's second line reads `running`, and a green dot and `ended <n>m ago` once it reads `ended`, both times taken from that line;
  - under the top bar a row names the agent and the step, `Builder on step <n>` or `Reviewer on step <n>`, with the step's goal under it;
  - under that row the agent's lines run from the sidebar's foot upward in JetBrains Mono, each wrapped to the sidebar's width: a line starting `Read `, `Edit `, `Write ` or `Bash ` in the text color, and every other line, the agent's prose and its commands' output, muted; the sidebar keeps the newest line in view as lines arrive, until the user scrolls it up, which holds its place, and scrolling back to the bottom follows the newest line again;
  - a unified diff among the agent's lines is drawn as a diff rather than as prose, by the diff component in `crates/saga_window/src/components/diff.rs`, which every place the window shows a diff uses:
    - a diff starts at a line starting `diff --git `, at a line starting `--- ` directly followed by one starting `+++ `, or at a hunk header that parses, as an agent prints under its `Edit <path>` line with no file headers; the file-header forms match whatever paths or timestamps their two lines carry, as `--- src/a.rs` and `+++ src/a.rs\t2026-12-08 10:00` from plain `diff -u` alike, and runs through its file headers and hunks, each hunk opening with a line `@@ -<old>[,<count>] +<new>[,<count>] @@`, any text after it, and holding lines starting ` `, `+`, `-` or `\`, until a line of no such form or the end of the output, where the lines after it are prose again;
    - a diff's `diff --git `, `index `, `--- ` and `+++ ` lines are left out of the block, since the agent's own `Edit <path>` line above it already names the file;
    - the block runs edge to edge across the sidebar, from just inside its left border, which stays drawn, to its right edge, with no side inset or rounded corners, on the window's background `#101315`, ruled above and below in the border color, its text keeping the inset `EDGE` in `crates/saga_window/src/style.rs` sets for every bar and panel along the window's edges, as `.saga/design/sidebar-diff.png` draws;
    - each hunk header is its own row in blue `#2AA4E0`, and each line under it a row of two columns, its sign, ` `, `+` or `-`, in a column one character wide, and its text after it: an added line in green `#3DD68C` on a row of that green at 8 percent, a removed line in red `#F2555A` on a row of that red at 8 percent, and a context line muted, while a `\ No newline at end of file` line is muted with no sign, belongs to the hunk above it, and counts toward neither side of its header;
    - the whole block is drawn in the bundled JetBrains Mono with its ligatures off, so `!=` and `==` show as typed, and a line wider than the sidebar wraps under its own text, its sign column staying empty on the lines after the first;
    - a counted hunk runs only as many lines as its header counts, a `\ ` line right after the last one still belonging to it, so a line after it reads as prose or a new hunk, and a hunk header that does not parse, or a `+` or `-` line before any hunk header, leaves the lines as prose, so nothing that is not a diff is drawn as one;
  - once the run ends the sidebar keeps its lines readable until the next builder or reviewer run of that saga replaces them, with a footer as tall as the status bar, both `FOOT_HEIGHT` in `crates/saga_window/src/style.rs`, so their top lines meet, reading `Run ended: <outcome>. Kept until the next agent run.`, or `Run ended. Kept until the next agent run.` when the output names no outcome;
  - with no log the sidebar reads `No agent has run yet. When a builder or reviewer works a step, its output streams here.`, centered under its top bar, and a saga whose tab shows a refusal or waits to begin shows no sidebar;
  - the sidebar takes `AGENT_SIDEBAR_WIDTH` of the window's width, a constant in `crates/saga_window/src/components/agent_output.rs`, the left column the rest, and below `AGENT_SIDEBAR_MIN_WINDOW` wide, in the same file, the window shows no sidebar, so a narrow window keeps the list readable;
  - the toasts pin to the left column's right edge, just left of the sidebar, under the header;
  - an `--agent-output` read that exits 2 keeps the lines last read and shows the command's first line of stderr above them, as a failed read of the list keeps its last state.
- A click on an earlier step row that ran a builder, reviewer or check selects it: the row takes a lighter fill running edge to edge as the active row's does, with no border, and the sidebar shows that step's kept runs, read with `saga status --saga <name> --agent-output --step <n>` each time the window reads that saga, drawn exactly as a run in progress is, its top bar, agent and step and rounds, with nothing added, as `.saga/design/past-runs.png` draws.
- A selected step with no kept run shows, centered where the empty sidebar's text sits, the one muted line `No run kept for step <n>: it ran before saga kept each step's run.`; a `--step` read that exits 2 keeps the lines last read with the command's first line of stderr above them, as an `--agent-output` read does.
- A click on the active step's row, or Ctrl+G, clears the selection and the sidebar follows the run in progress again; a selection is the window's alone, changes nothing in the saga, and is cleared when its step leaves the list.
- A band under the list shows the active step's gate and check, a rejected review's open findings, and its `next:` line, the `held:` lines and `next:` line `saga current` prints for a held saga, or `complete: all <total> steps passed` once the saga is complete, or, while the saga waits to begin, a `begin` row saying the saga waits for you to begin it and nothing runs until then and a `next` row saying to press Begin once the plan is settled, edits until then needing no accept, with no gate or check row.
- Whenever it reads a project it also reads every `<id>.toml` with its `<id>.key` under `<unlock folder>/<project>/<tool>/` for each open project, and shows each other tool's request in a strip under the shown saga's header, its passed count, name and progress bar, or under the tabs when the shown tab draws no saga header, from every watched project whichever tab is shown, one line each naming the tool, with the project's folder name after it for a project not shown, and its title, cut off at the line's end, its detail shown only under the title in the request's sign-off dialog, the strip growing at most a few lines tall and scrolling past that, so any number of requests leaves the saga in view, with Accept and Reject running that tool's `decide` as the Request section states, the tool's first output line shown when it exits non-zero.
- Two or more requests in the strip from one project with the same tool and kind fold into one line, `<tool>: <n> <title of the first>` for the folded run, with Accept all and Reject all in place of Accept and Reject, as `.saga/design/accept-all-strip.png` draws; a tool and kind with one request keeps its own line, and saga's own drop and restore requests never fold.
- Accept all or Reject all opens the sign-off dialog for the folded line, titled `<n> REQUESTS FROM <TOOL>` over the first request's title and a scrolling list of every request's title, with Reject all and Accept all, as `.saga/design/accept-all-dialog.png` draws; Enter and a click press the focused or clicked button as every dialog does.
- A batch runs `<tool> decide <id> accept|reject --key <k>` once per request of the line, in the order the strip lists them, each as a single press runs it, with its own key and window code, one after another, never two at once.
- While a batch runs, its line reads `, <accepting|rejecting> <k> of <n>` after its title, and every strip button dims and takes no clicks, as `.saga/design/accept-all-running.png` draws.
- A batch stops at the first press that exits non-zero, showing that press's failed toast as a single press does, so the requests after it keep waiting and stay on the line; the window rereads the requests once the batch ends either way.
- The strip also shows saga's own drop request for each saga that has no tab, as one `saga list` leaves out, from every project the window watches whichever tab is shown, one line naming `saga`, the project's folder name and the request's title, its detail in the dialog, with Drop and Keep running `saga decide <id> accept|reject --key <k>` in its project, so a saga with no tab can still be dropped and started again in the current format; a saga with a tab shows its drop on its own row as before, never in the strip.
- The band never holds a button: whenever the shown saga waits on the user, its Accept and Reject sit on what they decide, Accept on the left and Reject on the right, so one Tab reaches Accept first, each running `saga decide <id> accept|reject --key <k>` on the request it shows, in the saga's project, so the user signs off in the window rather than typing it; the window also runs `saga accept --saga <name>`, which writes no state, on each poll, and the first case below that applies decides the buttons:
  - when `saga accept` exits 1, listing `changed` entries, the saga's tab shows the refusal every other command prints, naming what changed, with Accept and Reject under it, which run `saga decide <id> accept|reject --key <k>` on the accept request, Reject keeping the refusal so the edit is put back by hand; a saga hidden as broken or changed still shows its tab with its request's buttons, so no request ever waits where the user cannot press it; this outranks the cases below, since every other command refuses the changed saga;
  - when `saga accept` exits 1 with `drop requested: <reason>`, the header shows DROP REQUESTED, the active step's row takes an amber empty circle, keeping its own goal and gate in their usual colors, with an amber `drop <saga> asked: <reason>` line under its buttons, the band's gate and next lines tell the user to press Drop or Keep, and under that row Drop runs `saga decide <id> accept --key <k>` and Keep `saga decide <id> reject --key <k>` on the drop request;
  - when `saga accept` exits 1 with `chapter drop requested: <n>: <reason>`, the header keeps its state, the first step row of chapter `<n>` takes an amber empty circle, keeping its own goal and gate in their usual colors, with Drop and Keep under it and an amber `drop chapter <n> asked: <reason>` line under them, Drop running `saga decide <id> accept --key <k>` and Keep `saga decide <id> reject --key <k>` on the chapter's drop request, and the band's gate and next lines name the chapter's drop and tell the user to press Drop or Keep;
  - a held step the user rejected keeps its number and goal in their usual colors with an amber X-circle and one amber `rejected: <reason>` line under it, and a check held by its failures shows its chapter label, number and goal in red with a red warning circle, Retry and Send back under its goal in place of Accept and Reject, and one red `failed <n> times: <reason>` line under them, Retry running `saga decide <id> accept --key <k>` to run its check again and Send back, in red, running `saga decide <id> send-back --key <k>`, both on the step's sign-off request;
  - each step of a dropped chapter and its chapter label fade, keeping the step's number, X-circle and gate mark, the reason reaching the user through the history's `Chapter <n> dropped: <reason>` line, and the header's `<passed> OF <total> PASSED` and the bar leave its steps out;
  - when `saga accept` exits 2, refusing an edit it cannot accept, the saga's tab shows only the refusal and the buttons of any request waiting on it, such as a drop, and draws no steps;
  - when `saga status` lists any `held` step, whether the saga is held or still in progress, every held step carries its own Accept and Reject under its goal on its own row in the list, so each pair signs off the step it sits on: Accept runs `saga decide <id> accept --key <k>` and Reject runs `saga decide <id> reject --key <k>` on the step's sign-off request, keeping it held while the user says why in chat, each with that step's key read from the user's unlock folder, which the window rereads and offers again when a press finds its key stale, and a held step whose key file is missing or unreadable shows no buttons;
  - on a complete saga, the header shows `Saga complete: Accept closes it` in amber with Accept beside it, which runs `saga drop --reason complete --run <id> <name>`, keeping the run under `.saga/completed/`, and closes its tab, and Reject is not shown, since nothing is left to refuse.
- The window runs each button's command directly, the saga's name, its run id, the key and the reason each passed as one argument and never through a shell, in the saga's project folder.
- While a button's command runs, every sign-off button of that saga, on its header, on each held step's row, on a drop request's row and in the sign-off dialog, shows dimmed and take no clicks, Enter and Ctrl+Enter do nothing for that saga, and the command stays bound to the project, saga, run and step it was started for, whichever tab is shown meanwhile; the buttons return once the command exits and the next poll of that saga finishes, so they act on what that poll shows.
- A button's command that exits 2 refusing a stale or missing key changes nothing; one that exits otherwise than 0 may still have recorded an outcome, a held check's failed retry keeping the hold with a fresh key, or a hold written without its key; either way the band shows the command's first line of stderr, or of its output when stderr is empty, until the saga's next poll, which shows what the saga now holds.
- Each command records the events it causes in the saga's history, `.saga/history/<name>.log`, one line per event, `<run> <seq> <epoch milliseconds> <event>`, where `<run>` is the run id `saga list` prints and `<seq>` counts the run's events from 1, with any newline in the event written as a space:
  - `Step <n> passed: <goal>` from `advance` or an unlock for the step it passes;
  - `Step <n> held: <goal>` from whatever holds the step: `advance`, a review's `reject` at the round cap or `escalate`, a timeout, or recovery of an interrupted attempt, written after any rejected line of the same outcome, and never again when a receipt replays it;
  - `Review rejected on step <n>: <findings>` from an agent review gate's `reject`, and `Sign-off rejected on step <n>: <reason>` from a user gate's;
  - `Chapter <k> passed: <label>` from the command whose pass leaves every step of labeled chapter `<k>` passed, written right after that step's `passed` line, so a step finishing both its chapter and the saga writes `Step <n> passed`, then `Chapter <k> passed`, then `Saga complete`;
  - `Milestone <k> passed: <label>` once milestone `<k>`'s last entry is passed or dropped, written right after the step passed or drop event that finished it and after that entry's `Chapter <n> passed` line when it writes one;
  - `Findings cleared on step <n>` from the `saga resolve` or `saga decline` that closes the last open finding of step `<n>`'s live round;
  - `Saga complete` from any command that completes the saga, written after the `passed` lines of the same command;
  - `Saga restarted: <name>` from any `start` that replaces a started saga of that name, `--force` over one in progress or held, or a plain `start` over a complete one.
- A saga reopened on reading, as when steps are appended to a complete saga, writes no event, since reading never saves the state and so could not log it once.
- Only the command that caused an event records it, under the state lock: it numbers each event and keeps it in the same signed write as the state it caused, then appends it to the history and clears it from the state in its next write, so a command cut off between the two leaves the event in the state, and the next command that takes the lock appends it once, never twice; `drop` removes the saga's history with its state, so a saga started again under the same name begins with none.
- Before appending, a command drops a last history line left without its newline, as an append cut off partway leaves, and appends only the run's events numbered above its last complete line, so a broken tail never hides or doubles an event.
- `saga status --saga <name> --inputs` prints each absolute path the saga reads, one per line: the saga file, then each included chapter file in splice order, then `tools.config.json`, and exits 0 once every file spliced; a missing or invalid include is still listed, and then it exits 2 with the splice error, so a watcher can watch the file that is not there yet.
- `saga status --saga <name> --agent-output` prints the saga's agent log as it stands, the latest run's head line `<agent> step <n>: <goal>` first, `<agent>` being `builder`, `reviewer` or `check`, then a line `running <started>` while that run goes on or `ended <started> <ended> <outcome>` once it is over, each time in epoch milliseconds and the outcome as the run's record holds it, left off when saga recorded none, as for a run whose saga command died, which ended at its log's last write, then every line the agent printed, and exits 0; with no builder, reviewer or check run of the current run yet it prints nothing and exits 0, and with no saga of that name started it exits 2 as `status` does.
- saga keeps each step's runs apart in `.saga/agents/<saga>/<entry>-<place>.log`, the step's entry id and its place in that entry, in the same format, a further run of the step appended as the saga's log appends one, so a step's runs outlive the next step's run and a restart, and follow the step when steps are added or moved; `drop` removes them with the saga's state.
- `saga status --saga <name> --agent-output --step <n>` prints step `<n>`'s kept runs in the `--agent-output` format and exits 0, printing nothing for a step with no kept run, as one that ran before saga kept each step's runs; a `<n>` that names no step of the saga exits 2 with `no step <n> in <saga>`.
- `saga status --saga <name> --events-after <run>:<seq>` prints each event of run `<run>` numbered above `<seq>`, one per line as `<seq> <event>`, in order, and exits as `saga status` does; `<run>:0` prints the whole run's events, and a `<run>` that is not the saga's current run exits 2 with `<name> was restarted since run <run>; it acts on no other run`, printing no event.
- A failure to append adds one line to stderr starting `warning: `, after anything the command prints there itself, and leaves the command's own output, state and exit code unchanged, the event staying in the state for the next command to append.
- A status bar `FOOT_HEIGHT` tall along the foot of the left column shows the last line of the shown saga's history, on one line that fades out at the bar's edge, with `just now`, `<n>m ago`, `<n>h ago` or `<n>d ago` from its time, so it shows events from while the window was closed, and `No events yet` for a saga with no history.
- The last event stays while a project shows stderr or `saga not found`.
- The window saves its tab order and closed tabs, each tab named by its project's absolute path and saga name, to `$XDG_CONFIG_HOME/saga/window.toml`, or `$HOME/.config/saga/window.toml` when that variable is unset, whenever a tab is moved or closed, writing a temporary file renamed over it, and restores both when it opens: saved tabs in their saved order, then any new tab in poll order. A closed tab is saved with its run's id from `saga list` and stays closed only while `saga list` shows that same run, so a saga dropped, or started again whether the window was open or closed, shows its tab again, and the window saves its settings again without that closure once it sees the run gone. A tab of a registered project that stops being watched, as decision 43 describes, keeps its place in the saved order and returns there when the project is watched again.
- An unreadable or invalid settings file opens the window in its default order with saving off for that run, leaving the file as it is; with neither variable set nothing is saved.
- Scroll position is not saved, since the window places the active step on open.
- It shows a command's stderr whenever that command exits 2, and `no saga is started` under the muted magnifying glass when `saga list` prints nothing, and `saga not found` when neither the `saga` beside its own executable nor one on the PATH runs, each centered in place of the header, list and band, the tab bar and status bar staying.
- A stderr of more than one line shows its first line centered as the message and the lines after it as one block beneath, left-aligned as the command printed them in the bundled JetBrains Mono, so a parse error's pointer stays under the column it marks.
- The tab bar shows whenever a saga is started, with one tab too, and ends with the sidebar toggle at its right, a Phosphor sidebar icon filled while the sidebar is open and outlined and muted while it is closed; a click on it or Ctrl+B hides or shows the sidebar for every tab, the sidebar starting shown each time the window opens.
- It shows a tab per started saga, each its state icon, the saga's name, and its project's folder name once more than one project is watched, the shown tab filled `#1C1F23` with its name in the text color and every other tab's name muted, all at one weight so no tab changes width, and a hovered tab filled `#16191C`; a saga started while the window is open gains a tab on the next poll, clicking a tab shows that saga, the status bar shows the shown saga's events, and the X a hovered tab shows closes it for that window, the last tab never closing.
- Once the tabs are wider than the window, every tab shrinks to share the bar's width, fading its name and folder name out at the tab's edge while its icon and X keep their size, and once every tab is down to its icon and X the tab bar scrolls sideways rather than letting tabs overlap or clipping them.
- The window remembers, for each saga run, known by its project, saga name and run id from `saga list`, the last state a poll read whole and the number of the last event it heard, read with `saga status --events-after`, a poll whose `saga list`, `saga status`, `saga current` or events read fails, exits 2 or prints a line that is not `<seq> <event>` leaving that memory as it was, a run first seen staying unseen rather than taking that read as its starting point, so the next good poll hears what was missed; a run first seen, as when the window opens, a project is sent to it, or a saga is started again under a new run id, only sets that memory to its latest event and plays no sound, and a run gone from `saga list`, dropped or restarted, is forgotten with any bell it had.
- A run a poll reads as complete after the window remembered it in progress or held shows a bell in place of its tab's state icon until its tab is shown, so a bell means work finished and not yet seen; a tab shown when that poll lands never gains the bell, and a tab becomes shown by a click, a keyboard shortcut, the switcher, or the window choosing it, as when the shown tab closes.
- While its bell shows, a tab's background pulses between dark orange `#733D2E` and its own surface, in time with the progress bar's pulse, as an old messenger window flashes for attention, and stops once the tab is shown.
- A step passing in a saga whose tab is not shown turns that tab's background dark blue `#25506E` at once, as its step sound plays, then fades it back to its surface over `DING_FADE`, in `crates/saga_window/src/animation.rs`; the shown tab never turns blue, and a dinging tab that also pulses shows the blue until it fades, then pulses again.
- The window plays four sounds, shown tab or not, each from the events a poll hears: a saga sound for `Saga complete`, a held sound for `Step <n> held`, a chapter sound for `Chapter <k> passed`, and a step sound for `Step <n> passed`, `Review rejected on step <n>` or `Findings cleared on step <n>`, so finished work, a new review round, a cleared round and a step set aside for the user are heard as well as seen; a poll plays at most one sound across every run in every project it read, the saga sound outranking the held sound, the held sound the chapter sound and the chapter sound the step sound, so two cues never overlap however many runs or events arrived at once. The sounds are bundled inside `saga-window` from `assets/sounds/`, all soft sine notes from C major played one after another, never two at once, which `scripts/sounds` writes with sox: `step.wav`, 0.2 seconds, one low G; `chapter.wav`, 0.4 seconds, three quick notes rising C, E and G; `saga.wav`, 0.8 seconds, a pickup G into a held C, then E, G and a high C that rings; and `held.wav`, 0.4 seconds, two notes falling E to C played twice, a call for the user. Each plays by piping the bundled bytes to `paplay` on its standard input, writing no file, off the window's thread; a missing player plays nothing and changes nothing else.
- Whenever its executable's folder changes the window checks whether the file at its own executable's path is still the one it started from, by inode, and once a different regular file stands there, as `cargo install` renames a new build over it, it saves its tab order and closed tabs as above and replaces itself with that file, given every project it watches then, the ones it was started with and the ones sent to it since, so a running window never shows an old version; the registry's projects are found again by the new window as they were by the old.
- While any button's command runs, the window waits to restart until every such command has exited and the poll after it has finished, so no command's result is lost.
- A path with no file at that moment, as mid-install, or an executable whose file could not be read at start, never restarts the window.
- A replacement that fails to start leaves the window running as it was and adds one line to its stderr starting `warning: `, and the window tries again only once yet another file stands at the path.
- `saga window` runs the `saga-window` beside the `saga` executable, or else the one on the PATH, exits as it does, and prints that `saga-window` is not found and exits 2 when neither runs.
- While the window is focused, Ctrl+H and Ctrl+L, or Ctrl+PageUp and Ctrl+PageDown, show the tab to the left and right, Ctrl+Shift+H and Ctrl+Shift+L, or Ctrl+Shift+PageUp and Ctrl+Shift+PageDown, move the shown tab left and right, each wrapping from one end of the bar to the other as tmux does, a move across the end swapping the shown tab with the one there, Ctrl+W closes the shown tab as its X does, Space and Shift+Space glide the list down and up by the part of the view below its top gradient, its height less the gradient's, stopping at either end, Ctrl+? opens a dialog listing these shortcuts over the dimmed window, which takes no clicks or scrolling while open, and Esc closes it.
- The shortcuts dialog ends with a legend naming the three gates and what opens each.
- Ctrl+P opens the switcher, a dialog over the window listing every in-progress saga in the projects the window watches, closed tabs' sagas included, one row each with its state icon, its name and its project's folder name, sorted by project folder and then name, the shown tab's saga selected when it is listed and the first row otherwise, and `no saga in progress` when there is none.
- In the switcher Up and Down move the selection one row, staying put at either end, Enter shows the selected saga's tab, opening it again when it was closed and saving that, then closes the switcher, and Escape or Ctrl+P closes it unchanged; while it is open no other shortcut acts, and the shortcuts dialog lists Ctrl+P.
- Every sign-off button runs its command at the click, with no dialog, since the click on the button is the sign-off: a held or failed step's own row pair, its Accept and Reject or Retry and Send back, the header's Begin, Accept and Reject, a drop request's Drop and Keep, and each row of the requests strip.
- The window opens that dialog by itself once for each new sign-off, as soon as a tab shows a target that was not waiting on its last read: a new hold, a failed step, changed entries, a drop the band asks about, or a saga waiting to begin, on the tab that shows it, the target it opens for being the one Ctrl+Enter picks; a new row in the requests strip, such as a restore request, opens the same dialog for that row.
- Esc closes the opened dialog without answering, and the target keeps waiting on its row, whose buttons still run at the click; the dialog does not open by itself again for the same target, and one that waited when the window started opens none.
- Ctrl+Enter, while the header or a held step's row shows a sign-off that takes clicks, opens the dialog for the same target the header buttons follow, in the same order: the changed entries while `saga accept` lists any, else the drop the band asks about, else the first held step `saga status` lists whose row shows a pair, Accept and Reject or Retry and Send back, else the saga waiting to begin, else the complete saga; the button on the left is focused, Accept, Begin, Drop or Send back.
- The dialog is the same card as the switcher and shortcuts dialogs, naming what its buttons act on above the same two labels the pressed site shows: `WAITING` and the saga's name over Begin and Reject, `HELD STEP <n>` and its goal over Accept and Reject, `CHANGED STEPS` and each changed goal, `DROP SAGA` or `DROP CHAPTER <n>` and the reason over Drop and Keep, `FAILED STEP <n>` and its goal over Retry and Send back, `REQUEST FROM <TOOL>` and the request's title over its own labels, or `COMPLETE` and the saga's name, with the hint `Tab and Shift+Tab choose, Enter presses <focused label>, Esc closes`.
- A held user gate step in a labeled chapter opens the dialog as that chapter's sign-off instead: `SIGN OFF ON CHAPTER <n>` over the chapter's label, the held step as `Step <n>: <goal>` in muted text beneath, and then edge to edge one row per fact the window can read, each left out when it has nothing to say: `Changed` with the project's uncommitted change as `<files> files, +<added> -<removed>`, counting tracked changes from `git diff --shortstat HEAD` and each untracked file from `git ls-files --others --exclude-standard` as one file of its lines added, `Reviews` with the chapter's passed reviewer steps and its resolved findings as `<n> passed, <k> findings resolved`, `Screenshot` and `Design` with the newest file in `.saga/screens/` and in `.saga/design/` written since the project's last commit, each a PNG or JPEG of at most 64 MiB whose checked copy in the temporary folder opens with `xdg-open` on a click, once the file is still a regular file starting with that format's bytes, and `On accept` with the goal of the step after the held one, or `the saga is complete` after the last; the buttons, keys and hint stay those of a held step.
- In the dialog Tab and Shift+Tab move the focus ring between its two buttons, wrapping at either end, Enter runs the focused button's command and a click runs the clicked button's, whichever is focused, each exactly the command that button ran before the dialog existed, bound to the run and request it was opened for, and closes the dialog, and Esc closes it unchanged; it holds no text field, while it is open no other shortcut acts, and a target whose buttons are dimmed, because a command of that saga or the strip runs, opens no dialog.
- A dialog whose target is gone before Enter, as a request another press answered, closes on the next read without running anything.
- With no dialog open, Tab and Shift+Tab move a focus ring through every button in the window, top to bottom, wrapping at either end: the header's sign-off pair, then the requests strip's pairs under it, then each held row's pair in list order; the tab bar takes no focus, and the list glides so the ringed button stays in view.
- The ring is two pixels wide and three out from its button, in the color of the primary button of its pair, amber beside an amber Accept or Begin and blue beside a blue one, on both buttons of that pair; the dialog's ring follows the same rule.
- Enter runs the ringed button exactly as its click does; a click anywhere, a read that removes the ringed button, or a tab switch, a new run or a new decision at the ringed place clears the ring until the next Tab, so Enter never presses a sign-off the ring was not placed on.
- While the active step's row lies out of the list's view, a pill at the bottom center of the list reads an arrow toward it, `Active step <n>` and `Ctrl+G`; a click on it, or Ctrl+G, glides the list to center that row, as a poll does, and the pill goes once the row is in view.
- While `saga current` prints a `running: check` or `running: review` line for a step, a shine five characters wide, white at its center and fading toward the gray at either edge, walks one character at a time along that step row's gray gate label, `command gate` or `agent review gate`, the rest of the label keeping its gray; with no `running:` line the label stays plain, so a step whose check or reviewer runs reads apart from one that only waits.
- The pill is drawn as a tab, by the same component the tab bar draws, in the shown tab's surface, its arrow where a tab's state icon sits, and Tab passes it by, since Ctrl+G, shown on it, already reaches it from the keyboard.
- With no active step the pill names the row the list centers instead, `Held step <n>` for the first held step and `Step <n>` for the last step of a complete saga, and a saga waiting to begin, whose list reads from the top, shows no pill; the shortcuts dialog lists Ctrl+G.
- It checks its arguments before opening any window, so with a project that is not a directory it prints a usage message and exits 2 with no display needed.
- One window serves each user's session: `saga-window` first checks every project as above, then resolves each to an absolute path and sends them all at once, each ended by a NUL byte, which no path can hold, to the window listening on the Unix socket `$XDG_RUNTIME_DIR/saga-window.sock`, then exits 0 without opening a window.
- The window answers each request with one byte once its projects joined the window's list, and `saga-window` exits 0 only on that answer; a window that closes the request unanswered, as one restarting onto a new build does, is sent it again, connection refused included, until `RESEND_FOR`, set in `crates/saga_window/src/socket.rs`, passes, so no project sent during a restart is lost.
- The running window adds each sent project it does not already watch, with a tab per started saga in it, and skips one it watches, so running `saga window` from several agents fills one window; the folder name shows beside each tab once more than one project is watched.
- Only when no window answers does `saga-window` open one, which then listens on that socket; a socket left by a crashed window refuses the connection, so the new window removes it and listens in its place, holding the lock file `saga-window.lock` beside it while it does so two windows starting together never both listen; any other file at that path is left alone, and `saga-window` prints why and exits 2.
- Sharing holds within one `$XDG_RUNTIME_DIR`, so each user's session has its own window; with it unset, `saga-window` opens its own window every run, listening on nothing, since no per-user runtime folder holds the socket safely.
- The window also shows every saga started anywhere for this user: it reads the registry `$XDG_STATE_HOME/saga/projects`, or `$HOME/.local/state/saga/projects` when that variable is unset, whenever the registry's folder changes, and watches each listed project, reading those whose `.saga/state` folder holds a started saga and keeping the `.saga/` watches of the rest, so a saga started again in a registered project shows on that write without the registry changing, beside the projects it was given or sent, so a saga started in another project appears as soon as it is registered, without running `saga window` there.
- A listed project with no started saga left, as after `saga drop` of its last saga or a deleted checkout, shows no tab and is skipped, and the window never writes the registry.
- Every `saga` command that finds a started saga in its project, `start` once it has written the state and every other command once it has read one, whatever its own outcome, adds the project to the registry when it is not listed yet, so sagas started before the registry existed join on the next command run there.
- The registry lists absolute project folders, each ended by a NUL byte; adding one takes the lock `projects.lock` beside it, drops listed projects whose `.saga/state` folder is gone, and replaces the file whole through a temporary file renamed over it, so the window never reads a half-written list.
- A failure to update the registry adds one line to stderr starting `warning: `, after anything the command prints there itself, and leaves the command's own output and exit code unchanged; with neither `$XDG_STATE_HOME` nor `$HOME` set there is no registry and nothing is added.

## Recommended setup

saga runs whatever `agent_review` and `agent_build` commands the tools config names, starting and supervising them itself but confining none of them and holding no code for any one agent harness, so each user sandboxes and wires up agents as they like.
`docs/setup.md` describes the setup we run on Linux, one section per tool, each saying what it does for saga, how we configure it, and what it does not cover, so a user copies what fits:

- **Agents through `scripts/review` and `scripts/build`:** the tools config naming them, and the limits each agent CLI does and does not enforce on its own.
- **bubblewrap around every agent:** the `bwrap` command that mounts the whole disk read-only and binds writable only the folders a builder may change, its session folder and the agent's own state folder, with the reviewer given no writable project folder; why a writable file is granted as its folder, since an agent saving through a temporary file renames it over the original, and why Codex's own sandbox is turned off inside it.
- **Claude Code:** the hooks below and the `permissions.deny` rules Prevention lists.

Each claim in `docs/setup.md` about what a tool confines says whether it was checked by running it, as `.saga/probe.md` records, naming the versions it was checked with, and marks the rest unverified, such as whether Codex's shell commands and its patch tool stay inside bubblewrap's writable folders, which the probe never saw run.

## Claude Code hooks

Three hooks in the project's `.claude/settings.json` keep a Claude Code agent on its saga: the first two are silent unless a saga is in progress, so both fall silent once only held steps, which wait on the user, are left, and the third wakes the agent when the user presses:

```json
{
  "hooks": {
    "SessionStart": [{
      "hooks": [{ "type": "command", "command": "cd \"$CLAUDE_PROJECT_DIR\" || exit 0; saga status > /dev/null 2>&1; [ $? -ne 1 ] || saga current" }]
    }],
    "Stop": [{
      "hooks": [
        { "type": "command", "command": "cd \"$CLAUDE_PROJECT_DIR\" || exit 0; saga status > /dev/null 2>&1; [ $? -ne 1 ] || { saga current >&2; exit 2; }" },
        { "type": "command", "asyncRewake": true, "timeout": 43200, "command": "cd \"$CLAUDE_PROJECT_DIR\" || exit 0; saga wait --session \"$(jq -r .session_id)\" > /dev/null" }
      ]
    }]
  }
}
```

- `SessionStart` runs on startup, resume, and after compaction, and puts the active step and its `next:` line back into the agent's context.
- `Stop` refuses to let the agent stop while `saga status` exits 1, handing it the active step and its `next:` line as the reason, so the agent keeps working until no saga is in progress or the user interrupts it, and a step the agent cannot pass is held rather than looped on.
- The second `Stop` command runs in the background with `asyncRewake`: when the agent stops while a request waits on the user, `saga wait` blocks until the user presses, then exits 2, which Claude Code turns into a message that wakes the same session with what the user decided; it never needs to know which session works which saga, since it runs in the session that stopped, and `--session` keeps one waiter per session however many times the session stops; its `timeout` matches `WAIT_TIMEOUT`, in seconds, since Claude Code otherwise stops a background hook after its default.
- An agent started in a folder above the project, such as a workspace holding several, finds the project from the session's working directory instead of `$CLAUDE_PROJECT_DIR`, since `saga wait` watches the presses of the project it runs in; this `Stop` entry in the workspace's `.claude/settings.json` walks up to the nearest folder holding `.saga/state` from the folder the session has worked in most, read from the `cwd` lines of its transcript, so a session that stops once inside another project's repository does not watch that project, and does nothing outside one:

```json
{ "type": "command", "asyncRewake": true, "timeout": 43200, "command": "input=$(cat); s=$(printf %s \"$input\" | jq -r .session_id); t=$(printf %s \"$input\" | jq -r .transcript_path); d=$(grep -o '\"cwd\":\"[^\"]*\"' \"$t\" 2>/dev/null | sort | uniq -c | sort -rn | head -1 | sed 's/.*\"cwd\":\"//; s/\"$//'); [ -n \"$d\" ] || d=$(printf %s \"$input\" | jq -r .cwd); while [ \"$d\" != / ] && [ ! -d \"$d/.saga/state\" ]; do d=$(dirname \"$d\"); done; [ -d \"$d/.saga/state\" ] || exit 0; cd \"$d\" && saga wait --session \"$s\" > /dev/null" }
```
- With the `auto_advance` feature on, a `PostToolUse` hook, finding the project from the hook's `cwd` as the workspace wake hook does, advances the agent's own command and file steps as soon as its work passes them, handing what `saga advance` printed to the agent as the hook's feedback:

```json
"PostToolUse": [{
  "matcher": "Bash|Edit|Write",
  "hooks": [{ "type": "command", "command": "d=$(jq -r .cwd); while [ \"$d\" != / ] && [ ! -d \"$d/.saga/state\" ]; do d=$(dirname \"$d\"); done; [ -d \"$d/.saga/state\" ] || exit 0; cd \"$d\" || exit 0; out=$(saga advance --auto 2>&1); [ -z \"$out\" ] || { echo \"$out\" >&2; exit 2; }" }]
}]
```
- On an agent review gate the `Stop` hook keeps the agent working, through any fixes after a rejected review and then asking for review again, until its reviewer approves or the step is held after the round cap failed advances, and a user gate is held at once, so the hook never waits on the user.

## What it does

A saga is a TOML file with a `name` and one or more steps, for example:

```toml
name = "Feature"

[[step]]
goal = "Write tests for the behavior, which fail until it exists"
check = { gate = "command_succeed", run = "! cargo test" }

[[step]]
goal = "Review the tests with one reviewer until it comes back clean"
check = { gate = "agent_review" }
```

Each step's `check` names one of six gates in `gate`, each opening only when its condition holds:

- `command_succeed` runs `run` with `sh -c` and opens when it exits 0; a step that wants a failure, such as tests that fail first, writes `!` in `run`, as `! cargo test`, and a step that needs one exit code says so in `run`, as `grep -q TODO src; test $? -eq 1`.
- A `command_succeed` or `agent_build` check may also name `output`, as `{ gate = "command_succeed", run = "grep -c TODO src/main.rs; test $? -le 1", output = "0" }`, and then opens only when `run` exits 0 and its standard output, with trailing whitespace removed, equals `output` exactly; a check with `output` keeps the command's standard output out of the terminal, and a failed advance prints `expected output <output>, got <actual>` beneath the usual failure line, the actual output trimmed of trailing whitespace and shown whole.
- `file_exists` opens once a regular file exists at `path`, never a folder.
- `file_updated` opens once `path` was written since the step's work checkpoint, as `SAGA_STATE` below, and is not empty; a `path` ending in `/` names a folder and opens once a file in it is not empty and was written since then, as `.saga/screens/` for a screenshot step.
- `agent_review` makes the step an agent review gate, `agent_build` an agent builder gate and `user_review` a user gate, as Gates states.
- `output` on any other gate, `run` on a gate other than `command_succeed` and `agent_build`, and `path` on a gate other than `file_exists` and `file_updated` make the saga invalid, as any unknown field does.

A step may instead hold only `saga = "<name>"`, which splices in every step of that saga at its place, so a saga composes from others:

```toml
name = "Window"

[[step]]
saga = "plan"

[[step]]
saga = "feature"
```

- A name holding no `/` and not ending in `.toml` resolves to `chapters/<name>.toml`, never to `sagas/`, so a saga in `sagas/` is never included by name, and anything else is read as a path, whichever folder it names, and every include at any depth resolves from the directory saga runs in, never from the including file's folder; the included saga's own `name` never replaces the including saga's heading and labels nothing.
- An included saga may include others, nesting at most 64 deep, and one saga may be included more than once where that forms no cycle.
- Every command counts the spliced steps as one list, so `step <n> of <total>` and `saga status` number them in order.

A top-level entry may also hold `id = "<slug>"`, which `add`, `move` and `label` write, and `label = "<text>"`, which starts a chapter:

- An include holding `label` is a chapter labeled by it, and includes nested inside it stay in its chapter, so chapters never nest; an include without one starts no chapter, its steps staying in the chapter around it, since an included saga such as `tdd` is a way of working, not a part of the plan.
- A step entry holding `label` starts a chapter running to the next labeled entry or include, and the steps before any label form an unlabeled chapter, which `status` heads with no `chapter` line.
- An entry holding only `milestone = "<label>"` starts a milestone, a collection of chapters such as a release and the chapters leading to it, so one long saga holds several releases; the milestone holds every entry after it up to the next milestone entry or the end of the saga, and passes when the last of them is passed or dropped.
- A milestone entry has no steps, needs or id of its own and no chapter number; an entry holding `milestone` beside any other key exits 2 at any command with `a milestone entry holds only its label`, an empty label exits 2 with `a milestone needs a label`, and a milestone entry with no entry after it before the next milestone or the end exits 2 with `milestone <label> holds no chapters`.
- A milestone entry belongs in the started saga file; one in an included file exits 2 with `milestone in <path> is allowed only in the started saga file`.
- A saga with no milestone entry has no milestones, its bar drawing no tick and folding nothing; `milestone = true`, the old flag, exits 2 with `milestone is a label now: write milestone = "<label>" on its own entry before the chapters it holds`.
- Labeled chapters are numbered 1, 2, 3 in file order, in plain digits, and the unlabeled chapter takes no number, so the first labeled chapter is chapter 1 whether or not steps come before it.
- An entry without an id is known by its position among the top-level entries other than milestone entries, `@1` for the first, so the state can name it and a milestone added later shifts no position; `add`, `move` and `label` replace those with ids in the file and the state, and no other command writes the saga file.
- Two top-level entries sharing an id, and an id starting with `@`, exit 2 at any command.
- An id holding anything but ASCII letters, digits, `_` and `-`, such as `phase.one`, exits 2 at any command, since it names an unlock key file and must never reach outside the key folder.
- A saga name, label or goal holding a control character, such as a newline, a carriage return or a NUL, exits 2 at any command, in the started file and in every file it includes, since `status` prints each on one line the window reads.
- A step holding `saga` beside `goal` or `check`, or holding neither, an included saga that cannot be read, is invalid, or has no steps, and a saga that includes itself through any chain, the same file however it is named, and includes nested deeper than 64, all exit 2, at `start` or at any later command.

A `file` path and a `command` resolve from the directory saga runs in, never from the saga file's folder.
An unknown key, an unknown kind, or a saga with no steps exits 2, at `start` or at any later command.

A reusable saga lives in `sagas/` and starts by name, a reusable chapter lives in `chapters/` and is included by name, and an agent writes a one-off saga or chapter for a single task anywhere and starts or includes it by path.
Each saga's state lives in `.saga/state/<name>.toml`: the saga file's path, each passed step's entry id, place and pin, the active entry's id, the active step's place in that entry and its pin as its attempt began, its failure count, its round and any running fix, each passed or held step's round count above 1, each held step's entry id, place, reason, its sign-off request's id, key hash and the pin that request is bound to, the one running check or review with its id's hash and the identities that prove it alive, and the receipt each unlock leaves until its waiter acknowledges it; a passed entry is one worked past, each step passed or held, and a pin covers each step's goal, check, `by` and its `on_dirty` saga's steps, but never its `next` texts, so guidance can change mid-run, passed or active work included, without exiting 2, nor its round counts.
A pin hashes every field of one spliced step, each after its length, so an edit to a passed, held or active step, inside an include or not, is noticed, while a step not yet reached stays free to edit; a passed step is found again by its entry id and its place among that entry's steps, so an edit that moves or removes a passed step exits 2 naming it, as a changed one does.
A held or active step's pin also covers the steps of its entry before it, since those steps passed but their entry has not, so no entry record pins them yet.
An edit to any held step, a sibling held beside it included, exits 2 at every command until the user accepts the change, and that accept gives every held step a fresh request, so no request stands on work the user has not seen.
Every command that writes a saga's state takes the lock `.saga/lock` for one short read, check and write, never across a check's run or a wait on a reviewer or the user, so concurrent commands take turns and none waits on another's gate.
Every `command_succeed` and `agent_build` check runs with `SAGA_STATE` set to the path of its saga's current work checkpoint, a file under `.saga/checkpoints/` saga selects afresh whenever the work changes, a new active step, fix, review round, start or restart, and never for a check's own attempt, so a check such as `test PLAN.md -nt $SAGA_STATE` passes only on a file written since the step began, and `add`, `move` and `label` never select a new checkpoint, so a file written before them still counts.
`saga start` writes `.saga/.gitignore` holding `*`, so the folder stays out of the project's git without an edit to its own `.gitignore`.
saga reads the saga file again on every command, so an edit to a running saga takes effect at once:

- Adding, removing or reordering entries after the active one takes effect at once, and the active step stays the one the agent is on wherever entries move.
- A complete saga that gains a top-level entry after its last passed one becomes active again at that entry's first step.
- When steps are only appended to the end of a worked-past entry that may reopen, as Dependencies states, that entry leaves the worked-past entries and is ready at its first new step, in a complete saga or a running one, becoming active there only once no entry it leaves undisplaced is active. An active entry needing it as the entry before it becomes pending again, its held steps, round counts, round and any running fix released, and starts over from its first step when reached, and any running check or review of that displaced work is cancelled with its live findings and fix, so nothing from it applies to the new step. An active entry it does not displace keeps its progress and any running check or review, and the reopened entry waits behind it until it is worked past.
- A change to a passed step's pin, or to the active or a held step's pin from when its attempt or hold began, the reviewer command changing as Pin states, and every other edit leaving pending steps, `next` texts and `round_cap` free, a worked-past or active entry with a need that is not met, a missing active, passed or held id, a held step in an entry neither worked past nor active, or in the active entry at or after the active step, and a saga file that is gone or invalid exit 2, naming the entry or file to fix.
- Each round count is saved with its entry's id, the step's place in it and the count; `add`, `move` and `label` restamp held steps' and round counts' ids with the passed and active ids; reopening the last passed entry for appended steps keeps its held steps held; and passing a held step later never changes which entries count as worked past.
- An attempt whose step's pin, ids or reviewer command changed while it ran is cancelled in its outcome write, as `saga unlock` states, except an edit only to `next` texts, which is no change to the work, so the outcome stands and the next step it prints reads the new wording.
- A running fix clears when its step passes, is held, the saga starts over, or its entry is displaced as above, while a step returning from its fixes to its review keeps its round.
- A reviewer command changed while a command check runs cancels it as an edit does, printing `tools.config.json changed while the check ran` and exiting 2; a change to `round_cap` or anything else in the config cancels nothing.

## Project structure

- `Cargo.toml`: The workspace: its three crates and the dependencies, edition and version they share.
- `crates/saga/src/main.rs`: The CLI's entry, routing each command to its module.
- `crates/saga/src/commands/`: One module per command, such as `start`, `advance`, `accept` and `init`.
- `crates/saga/src/format/`: The saga file: reading it, splicing its includes and linting it.
- `crates/saga/src/trust/`: Sign, pin and request: the secret and every record's signature, each step's pin, and the user's requests and the decided ledger.
- `crates/saga/src/gates/`: The gates: command checks, reviews, unlocks and outcomes.
- `crates/saga/src/state/`: The state: its types, its signed store, progression through the steps, the runner record and the history log.
- `crates/saga/src/output/`: What commands print: the step, its hints and warnings.
- `crates/saga_window/src/`: The window, built as `saga-window`, with its reusable pieces in `crates/saga_window/src/components/`.
- `crates/saga_format/src/`: The facts both binaries read about files on disk: the project registry's path and the saga format version.
- `assets/`: The window's bundled files: the Inter and JetBrains Mono fonts in `fonts/`, the sounds in `sounds/`, and the icons in `icons/`, Phosphor's own files copied unchanged beside the spinner.
- `scripts/`: `check`, the project's format, lint and test gate, whose test phase runs the CLI's crate alone, so the CLI never needs the window to build or pass, and then the whole workspace, and `sounds`, which writes the window's sounds into `assets/sounds/` with sox.
- `crates/saga/tests/cli.rs`: The CLI tests, each running the built binary in its own temporary project.
- `crates/saga_window/tests/window.rs`: The window tests that need no display, and `saga window`'s.
- `rustfmt.toml`: The format settings, 240-column lines and two-space indents.
- `library/`: The small library `saga init` copies, and nothing else reads: `library/chapters/` holds the primitive chapters `commit`, `review`, `tdd` and `tweak`, and `library/sagas/` holds `onboarding`, started once `saga init` has written `saga.agent_review`, since a reviewer named after `start` changes the pinned config and waits on the user's Accept, which writes the project's `scripts/check`, then has the user describe a first piece of work and writes it as a saga from the copied chapters, each reviewed, ending at the user's sign-off; `crates/saga/build.rs` embeds this folder alone.
- `chapters/` and `sagas/`: saga's own workflows for its own development, as any project keeps its own, never copied by `saga init`.
- `.saga/`: The running saga's state, its lock, and its working files, kept out of git.

## Testing instructions

- `cargo fmt --all --check` at the root lists any file that needs formatting.
- `cargo clippy --workspace --all-targets -- -D warnings` at the root checks the code, the window included.
- `cargo test --workspace` at the root runs the tests.

## Code style

Load the skill for each kind of change:

- `tools` for a command, flag or saga format setting.
- `test` for a test.
- `write-docs` for this README.

## Unsupported

Nothing has been proposed and declined yet.

## Common issues

Nothing has been proposed and declined yet.

## License

MIT, copyright Dustin Dowell. See [LICENSE](LICENSE).

The window bundles the Inter typeface, copyright 2016 The Inter Project Authors, under the SIL Open Font License 1.1, in [assets/fonts/OFL.txt](assets/fonts/OFL.txt), the JetBrains Mono typeface, copyright 2020 The JetBrains Mono Project Authors, under the SIL Open Font License 1.1, in [assets/fonts/JetBrainsMono-OFL.txt](assets/fonts/JetBrainsMono-OFL.txt), and Phosphor's icons, copyright 2023 Phosphor Icons, under the MIT License, in [assets/icons/LICENSE](assets/icons/LICENSE), each copied into `assets/icons/`, where `scripts/align-icons.py` shifts an icon by the eighth-pixel offset that renders it sharpest at the size the window draws it, wrapping its shapes in a `translate` and changing nothing else; every release archive carries `LICENSE`, `OFL.txt`, `JetBrainsMono-OFL.txt` and `PHOSPHOR-LICENSE` beside `saga` and `saga-window`, so the licenses travel with the binaries that embed the fonts and icons.
