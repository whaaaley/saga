# saga

<p align="center">
  <a href="https://github.com/whaaaley/saga/actions/workflows/release.yaml"><img src="https://github.com/whaaaley/saga/actions/workflows/release.yaml/badge.svg" alt="Release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="License: MIT"></a>
</p>

saga is a software factory harness for coding agents.
You lay out the assembly line, the order of the work and the gate each step must clear, and saga runs the plumbing: it holds the agent to one step, runs each check itself, hands work to reviewers and stops for your sign-off.
The line is yours to build from reusable, composable sagas, so a team shapes how its work gets made without rebuilding what keeps an agent on it.
saga is a hub for agent work: the builders, reviewers and tracker a project already uses plug in through its saga config, its checks through the steps of its sagas, and saga runs them together as one line.

A saga is a series of chapters. Each chapter is a labeled set of steps. Each step is a goal and a gate. The agent moves to the next step only once the gate opens. A gate opens when its check passes: a command succeeds, a reviewer approves, or the user signs off. A step waiting on the user stops the saga until the user answers it. Starting one saga sets up a whole plan, not a single to-do.
Sagas compose: a project writes its own, or builds one from others by including them, and the chapters and sagas to build from, with the scripts they run, come from the saga-library repository, copied into the project or into `~/.config/saga/`.
saga then holds the agent to the active step alone and unlocks the next only once its check passes. When a check does not pass, the run stops, and the stop names who answers it: the agent, for work it can fix, or the user, for a sign-off or a step that failed too often. Nothing after it runs until then.

![The saga window on a CSV export saga partway through: the test review in its second round, one finding fixed and two open](assets/window.png)

It runs from the root of the project it works on, which holds that project's reusable sagas in `sagas/`, the chapters they include in `chapters/`, and its running saga's state in `.saga/`; `saga` carries no library of its own, and `start` reads the project's files, then `~/.config/saga/`, as [Where saga finds its config](#where-saga-finds-its-config) states.

## How is this different from a to-do list?

A to-do list records what is left, and trusts whoever works it to decide when an item is done.
An agent working a list checks off its own items, so a test that never ran, a review that never happened, or a step skipped to finish sooner all look the same as finished work.

saga changes who decides that a step is done:

- **The agent sees one step.** `saga status` prints only the active step, so the agent cannot reorder the work, skip ahead to an easier item, or start the implementation before the tests exist.
- **A check decides, not the agent.** A step unlocks only when its check passes: a command's exit status, a file's presence, a reviewer's answer, or the user's own press. An agent cannot mark its own step done, since no command it runs does that.
- **Reviews loop until clean.** A review step passes when its reviewer approves, or when the user accepts one the reviewer escalated to them, and a rejection's findings come back to the agent as its next work, so review and fix repeat instead of happening once, through any fixes the step's `on_dirty` gate sets between reviews, until the round cap turns the stop into one the user answers.
- **The order is the method.** A saga such as `feature` encodes a way of working, contract, failing tests, implementation, each reviewed, so every feature runs the same loop rather than whatever order the agent chose that day.
- **saga moves itself.** `saga go` checks the work, starts each review and goes on through every gate that passes, until a check fails, a review rejects or a question comes up for the user. The harness runs `saga go --session <id>` each time the agent stops, which carries on from the user's answers and wakes the agent only with a stop it answers.
- **A question for the user stops the run.** A step only the user can pass, or one the agent fails too often, stops the saga with one question, and `saga status` exits 3, so the agent stops rather than loops and the work goes on once the user answers.
- **Each step says what to do next.** Every printed step ends with a `next:` line, so an agent resuming after a restart or a compaction picks up the exact action, not a list to reread.

A to-do list still has its place: ideas not yet shaped into a saga belong in one.

## Composing work

A saga is composed rather than written out step by step.
Project-local sagas and chapters kept out of the repository belong in `.saga/sagas/` and `.saga/chapters/`, which a bare name finds as it finds `sagas/` and `chapters/`.
To add a piece of work, write one labelled step that starts its chapter and names it, such as the contract for a search command, and an agent step reviewing it, then include the library chapter that carries its method, such as `{ saga = "tdd" }`, which lays down the failing tests, their review, the implementation and its review.
The chapters' goals are generic on purpose: the labelled step says what is being built, and the include says how every piece of that kind is built and checked.
Pick the include by the kind of work: `feature` for a whole feature with its contract and commit, `tdd` after a contract you wrote, `bugfix` for a reported bug, `tweak` for a small change, `feature-ui` and `tweak-ui` for work the user sees, and `plan` for a design decision.
Writing the same work as a list of hand-made steps drops the reviews, so add an agent step after any step its chapters do not cover.

saga's own work runs from the user's global chapters in `~/.config/saga/chapters/`, as [Where saga finds its config](#where-saga-finds-its-config) states, so this repository holds no `sagas/` or `chapters/` of its own; every kind of work runs one reusable chapter, `check`, so a check added there reaches every kind at once:

- `check` holds one command gate per check, in order: `scripts/check lint` for format and lint, `scripts/check test` for the tests, and `scripts/check cov` for coverage.
- `scripts/check cov` runs the workspace tests under `cargo llvm-cov` and fails, naming each `<path>:<line>`, when a line the working tree adds or changes against `HEAD` under a crate's `src/` runs in no test; a line in a file it reads as glue a test cannot mount, listed in `scripts/check`, counts for nothing, so a choice made there belongs in a tested function beside it.
- `scripts/check cov` exits 2 with `cargo llvm-cov is not installed: cargo install cargo-llvm-cov` when the tool is missing, and passes when no such line changed.
- The kinds are `feature`, `bugfix`, `tweak`, `feature-ui` and `tweak-ui`, each including `check` after its implementation step, their work steps written as `agent_build` so the `builder` feature alone decides who writes them.
- `tdd`'s implementation review carries `on_dirty = "prove"`, so a rejected implementation runs `prove` as its fixes: first reproduce each finding in a test, whose check passes once the suite fails after a file whose path holds `test` was written since the fix began, or at once when the fix wrote no test, as a style finding needs none; then fix each finding until format, lint and tests pass.
- The tests review carries no `on_dirty`, since its tests are meant to fail until the implementation exists, so a failing test proves nothing there.
- `tweak-ui` and `feature-ui` also hold, after `check`, a step whose goal is to drive each key binding or control the work changed in the running release build, built at low priority, never a debug build, sign-off waiting on the user as before.

## Gates

Every step is a gate: a lock that opens only on its key, and only the gate's opener can produce that key.
A step names its gate as `check = { gate = "<name>", ... }`, one of seven, and every gate opens only when its condition holds, never on a failure.
All gates share one lock interface, read from one gate router in `crates/saga/src/gates/`, so each is as hard to get past as the others:

| Gate | Opened by | Key | How the key reaches the lock |
| --- | --- | --- | --- |
| command gate | saga | a one-time unlock id issued to the check's runner | the runner presents it when the check exits 0 |
| agent review gate | the reviewer the user's saga config names | a one-time unlock id saga holds while the reviewer runs | saga presents it with the JSON line the reviewer ends its reply with |
| agent builder gate | saga, once the builder the user's saga config names has run | a one-time unlock id issued to the check's runner | the runner presents it when the step's check exits 0 after the builder |
| user gate | the user | the id of the question the stop asks | the window's Accept or Reject runs `saga accept --id <id>` or `saga reject --id <id> <reason>` |

Every gate goes through the same steps: saga takes the gate's lock and issues a one-time id, storing only its hash; the opener presents the id through one unlock function; the outcome is applied in one state write; and the lock is released.
While a check or review runs, every command that would change its entry exits 2 naming it, as One entry at a time states, and `status` and the window read on.
The agent never sees a gate's id, which is not the id of a question for the user: saga prints none where the agent works and keeps only hashes in `.saga/`.

A command gate is a `command_succeed`, `file_exists`, `file_updated` or `file_sections` step, and the same step shape covers each kind of proof:

```toml
check = { gate = "command_succeed", run = "cargo fmt --check" }                       # format
check = { gate = "command_succeed", run = "scripts/check test" }                      # tests pass
check = { gate = "command_succeed", run = "! scripts/check test" }                    # tests fail first
check = { gate = "command_succeed", run = "grep -c TODO src/main.rs; test $? -le 1", output = "0" }  # a count is zero
check = { gate = "file_exists", path = ".saga/probe.md" }                             # a file is there
check = { gate = "file_updated", path = ".saga/decisions.md" }                        # a file was written this step
check = { gate = "file_sections", path = "README.md", sections = ["## Install", "## Usage"] }  # a file holds each heading
check = { gate = "agent_review" }                                                     # the reviewer approves
check = { gate = "agent_build", run = "scripts/check lint && scripts/check test" }    # the builder writes, the check decides
check = { gate = "user_review" }                                                      # the user signs off
```

A run, as [`saga go`](#saga-go) states, runs the check itself, under the gate's lock for the whole run, as its own process group bounded by `CHECK_TIMEOUT`, set in `crates/saga/src/main.rs`; every result, pass or fail, goes through the unlock, and a timed-out check rejects with `check timed out` rather than counting as a failing exit.
A check ends when its command exits: saga stops any process the command left running in its group, so a background process never holds the check open.
A check can read saga but never change it: every command that writes a saga exits 2 with `a check cannot change a saga` from inside a check.

An agent review gate is an `agent_review` step, `check = { gate = "agent_review" }`.
A run hands the work to the reviewer the user names in their saga config, so the working agent never picks its own reviewer:

```toml
[saga]
hooks.review = "sh scripts/review"
```

- The saga config is the person's, read from the global `config.toml` and the project's `.saga/config.toml` as [Where saga finds its config](#where-saga-finds-its-config) states, whose `[saga]` table holds `hooks.review`, the agent review command saga runs through `sh -c` in the project folder, so the person's own config chooses the command a run starts.
- `hooks.review` names a command, never a reviewer session: a run starts it with `SAGA_REVIEW_DIR` set to `review/<saga>/` in saga's own state folder for the project, `$XDG_STATE_HOME/saga/<project>/` as Sign names it, outside the project the agent writes, which saga creates and clears whenever the saga starts over, where a reviewer may keep files of its own.
- A configured command, `hooks.review`, `hooks.build`, each command of `saga.agents` and `hooks.issues`, may hold saga's own placeholders, each the lowercased name of a `SAGA_*` variable that command's run is given, written in braces: `{review_dir}` in a review command and `{build_dir}` in a build command, so a command can pass the folder as an argument.
- Every command reading the saga config, `saga init` and `saga issues` included, reads each configured command as written, its placeholders unexpanded, since their values differ by saga and reviewer.
- Only as a run starts does saga expand each placeholder to its run's own value, `review/<saga>/` or `review/<saga>/<k>/` for a reviewer `<k>` of a list, and `.saga/build/<saga>/`, each written single-quoted as one word, then run the command through `sh -c` as before.
- Any other `{<name>}` exits 2 at any command reading the saga config with `cannot read <path>: saga.<key> uses {<name>}, which is not <names>`, `<key>` being `hooks.review`, `hooks.build`, `hooks.issues` or `agents.<name>`, and `<names>` the bare names that key takes joined by ` or `, as `review_dir`, or `nothing` for `hooks.issues`; each command of `saga.agents`, a single command or a list item alike, takes `review_dir` or `build_dir`.
- A placeholder must stand as a whole word of its own outside every quote, since saga writes its value single-quoted as one word; one inside quotes or a larger word, as `"{review_dir}"` or `--dir={build_dir}`, exits 2 at any command reading the saga config with `cannot read <path>: saga.<key> uses {<name>} inside quotes or a larger word, which saga writes only as a whole word`.
- A step naming an agent whose command uses the other gate's placeholder, `{build_dir}` on an `agent_review` step or `{review_dir}` on an `agent_build` step, exits 2 at any command with `step <n> of <path> names agent <name>, whose command uses {<placeholder>}, which an <gate> step does not give`.
- The [Recommended config](#recommended-config) section holds a saga config to start from.
- `SAGA_REVIEW_DIR` sits outside the project rather than in the tree the agent under review edits, so the agent never writes the reviewer's session.
- saga reads the reviewer from the saga config alone, the most specific `hooks.review` as [Where saga finds its config](#where-saga-finds-its-config) states: a saga file holding `reviewer` is invalid as any unknown key is, and no environment variable names one.
- `hooks.review` may instead be a list of commands, as `["sh scripts/review", "sh scripts/review --model <other model>"]`, each one reviewer, `<k>` its place in the list from 1; a single string is one reviewer, as before.
- A run starts every reviewer of a list on the same brief, all at once, each with its own one-time unlock id and its own `SAGA_REVIEW_DIR`, `review/<saga>/<k>/` in saga's state folder for the project, so no reviewer resumes another's thread; with a single string `SAGA_REVIEW_DIR` stays `review/<saga>/`.
- A reviewer's answer, the JSON line it ends with, records that reviewer's verdict and changes nothing else; once the last reviewer has answered or given none, saga applies one outcome in one state write: any `escalate` stops the run for the user with each escalating reviewer's reason, as `[<k>] <reason>` joined by `; `; else any `reject` rejects with the findings of every rejecting reviewer, each opened by `[<k>] `, numbered from 1 across the list in list order; else every reviewer approved and the step passes.
- A reviewer that gives no answer counts as `escalate` with `the reviewer gave no answer`, so one silent reviewer never lets a step pass.
- A reviewer of a list whose last line is no answer gets its follow-up as soon as it exits, while the others still run, so a slow reviewer never delays another's follow-up.
- `REVIEW_TIMEOUT` bounds the whole review, from the first reviewer's start to the last one's answer, and stops every reviewer still running when it passes, each rejecting with `review timed out` as a single reviewer does.
- A review cancelled while a list runs stops every reviewer's process group; a run whose process dies leaves its reviewers running, and the next command that takes the lock takes the review over, as Reviews states.
- Each reviewer of a list writes its output as it arrives into its own part log, `.saga/agents/<saga>.<k>.part`, and once it ends saga appends its whole run to the agent log in one write, headed `reviewer <k> step <n>: <goal>` with its own `run:` lines, in the order the reviewers end, so two reviewers' lines never interleave; `--agent-output` prints that head when it is the latest run's, a single reviewer's head stays `reviewer step <n>: <goal>` and its lines stream into the agent log as before, and saga removes each part log once its run is appended.
- While a list review runs, `--agent-output` prints the latest appended run, so the sidebar shows each reviewer's run once it ends.
- A list that is empty, or holds an item that is not a string or holds only whitespace, exits 2 at any command reading the saga config with `cannot read <path>: saga.hooks.review must name at least one command`, before any reviewer runs.
- An `agent_review` step may hold `brief`, a text saga places in the brief after its fixed opening, the line naming the step, the saga, the project and the goal and the two lines telling the reviewer to find and read the step's changes in the working tree and to open each finding with its path:line, which always stay; saga then writes the settled decisions, the verdict instruction and `unlock id: <id>` after it, so a template only adds what to read and how to judge.
- The brief names no place for the reviewer to start reading, such as `git diff --stat`: three reviews of one passed step's brief in fresh sessions with such a line took a median of 90,197 input tokens, new and cached together, against 67,400 for three without it, so it was left out.
- `brief` fills `{goal}` with the step's goal, `{project}` with the project's absolute path, `{saga}` with the saga's TOML name and `{step}` with the step's number; any other `{<name>}` exits 2 at any command with `brief in <path> uses {<name>}, which is not goal, project, saga or step`, a `brief` on any other gate with `brief is allowed only on an agent_review step`, and one holding only whitespace with `brief in <path> is empty`.
- The reviewer reads its brief on standard input, the brief's last line reading `unlock id: <id>`, and prints its reply on standard output, ending with one JSON line, its only way to answer, its last line that is not blank, as `{"verdict": "reject", "id": "<id>", "findings": ["src/a.rs:3: ..."]}`, which saga parses with serde_json against one schema:
  - `verdict` is `approve`, `reject` or `escalate`, and `id` is the unlock id the brief named;
  - `findings`, a list of strings, goes with `reject`, each string one finding, numbered from 1 in the order listed, a newline inside one joined into a space so it stays on one line;
  - `reason`, a string, goes with `escalate`, the reason only the user can decide;
  - every key is required for its verdict and no other key is allowed, so `approve` holds `verdict` and `id` alone, `reject` those and `findings`, and `escalate` those and `reason`;
  - a finding holding only whitespace is dropped before the rest are numbered, and a `reject` left with no finding is presented as `escalate` with `the reviewer rejected without findings`, so a reject never records a blank finding.
- Any other last line, such as text, a JSON line that does not parse, one naming another id, a verdict saga does not know, a missing key or an extra one, is no answer, so JSON quoted earlier in the reply never counts and only the line the reviewer ends with does; when it exits, saga reads that line once its output ends, or `OUTPUT_GRACE`, set in `crates/saga/src/gates/check.rs`, after the exit when a child it left still holds the output open, and when the line is no answer saga runs the same `hooks.review` command once more, so a reviewer that resumes its own thread answers in the same session, with a follow-up on standard input showing the JSON line it expects with the same id and asking it to resend its review, and reads that reply's last line the same way; only when the follow-up also gives no answer, or `REVIEW_TIMEOUT`, in `crates/saga/src/gates/check.rs`, passes first, does saga present `escalate` with `the reviewer gave no answer`.
- Each of these reviewers reads the brief on standard input and prints its reply:
  - Claude Code: `claude -p`.
  - Codex through the saga-library repository's `scripts/review`, copied into `~/.config/saga/scripts/` and named in the global config as `sh scripts/review`, or into a project's own tree for a project's `.saga/config.toml`, as [Where saga finds its config](#where-saga-finds-its-config) states, handing the brief to `codex exec` through `via`, read-only, and printing each command as it starts, its token line and then the reply.
    It keeps one codex session per saga run, as "One reviewer session per saga run" states: when `$SAGA_REVIEW_DIR/session` is missing it starts a new session and writes the id codex prints there, and otherwise it resumes that session, so each reviewer keeps one thread for the life of the run, every step and round of it, while other runs, other sagas and the other reviewers of a list, each given its own `SAGA_REVIEW_DIR`, never read it.
    saga clears `SAGA_REVIEW_DIR` whenever the saga starts over, so a new run starts a new session, and no session id sits in the saga config.
    It passes every argument it is given on to `via` after its own, so `--model` or `--effort` overrides its default.
    codex reports a session's running token sums, so `scripts/review` keeps the sums its last launch printed in `$SAGA_REVIEW_DIR/tokens`, as `<session id> <new> <cached>`, and prints each launch's own cost as its token line, the new sums less the kept ones, keeping the new sums in their place; a launch starting a session prints its sums whole, and a resumed launch whose kept sums are missing, unreadable, name another session or exceed the new ones prints no token line and keeps the new sums; a launch that reports no sums, or sums that are not two whole numbers, prints no token line and removes the kept sums, so the next resumed launch prints none either; so a round is never charged for another launch's work.
    A copy needs the `codex` and `codex-resume` targets and the output filter in the user's `via` config, which `docs/setup.md` lists.
  - Gemini CLI, which answers once and exits when its input is piped: `gemini`.
  - opencode, handed the brief as its message by a project script holding `opencode run "$(cat)"`, named as `sh <script>`, or set as `hooks.review` itself.
- A run reaching an agent review step naming no agent stops before issuing any id with `no agent review set: run saga init or add saga.hooks.review to <path>` when no config file sets `hooks.review` or it holds only whitespace; with `cannot read <path>: <reason>` when a config file cannot be read for any other reason, is not valid TOML, or holds a `saga` that is not a table, a key in `saga` other than `hooks`, `agents`, `round_cap`, `features` and `kinds`, `agent_review`, `agent_build` and `issues` included, named as `saga.<key> is not a saga setting`, or a `hooks.review` that is neither a string nor a list, named as `saga.hooks.review is neither a command nor a list of commands`, and with `cannot read <path>: saga.hooks.review must name at least one command` for a list that is empty or holds an item that is not a string or holds only whitespace.

An agent builder gate is an `agent_build` step, `check = { gate = "agent_build", run = "<command>" }`, whose work goes to a builder agent the user names beside the reviewer, so the agent working the saga manages it while another agent, such as a local model, writes the code:

```toml
[saga]
hooks.review = "sh scripts/review"
hooks.build = 'opencode run "$(cat)"'
```

- A run reaching an `agent_build` step, or on a running fix of one, hands the step to the `hooks.build` command before running its check, as a run hands an agent review gate to the reviewer, so the working agent never writes that step's code itself; the command runs through `sh -c` in the project folder with `SAGA_BUILD_DIR` set to `.saga/build/<saga>/`, which saga creates and clears whenever the saga starts over, so a builder keeps its own session there as a reviewer does in `SAGA_REVIEW_DIR`.
- The builder reads its brief on standard input: the step's goal, its chapter's label when it has one, its check as the `check:` line words it, and each line of `.saga/decisions.md` when that file exists.
- While the builder runs, `saga status` prints `running: build` for the step, and every command that would change its entry exits 2 with `a build of step <n> is running; wait for it to finish`, as a running check refuses.
- The builder's work comes back as its edits to the working tree, never as a verdict: once the builder exits, saga runs `run` under the gate's lock and the gate opens only when it exits 0, a builder that exits non-zero still having its check run, since the check alone decides; a failed check stops the run with `stop: build failed: <reason>` and counts one failure as any failed check does, and `saga go` hands the step to the builder again.
- A builder that runs past `BUILD_TIMEOUT`, in `crates/saga/src/gates/build.rs`, is stopped with its process group, and the run stops with `stop: build failed: builder timed out`, counting one failure and running no check.
- Every builder and reviewer run saga starts, a follow-up included, writes its standard output and standard error as they arrive into the agent log `.saga/agents/<saga>.log`, which saga heads with one line `<agent> step <n>: <goal>`, `<agent>` being `builder` or `reviewer`, as the run starts, appending each line the agent prints as it prints it; a run of the same step as the last run, as a later review round or a follow-up, adds a blank line and its own head line after what the log holds, so every round of a step stays in the log, and so does a `command_succeed` check a run went on to after a pass, so every command check of such a chain stays in the log, while a `file_exists`, `file_updated` or `file_sections` check of the chain writes nothing to it, as such a check never does, its `passed step <n>` line in the terminal its only record, while any other run of another step empties it first; a saga started over or ended removes its log.
- Beside the log saga keeps the run's record, `.saga/agents/<saga>.run`, holding when the run started and, once it ends, when it ended and its outcome: a review's `approved`, `rejected`, `escalated`, `cancelled` or `interrupted`, a first reviewer run answered by a follow-up `no verdict`, and a build's `check passed`, `check failed`, `builder timed out` or `cancelled` once the check after it decides.
- Under each run's head line saga writes `run: started <epoch ms> <agent>`, `<agent>` being `builder`, `reviewer` or `check` as in the head line, so each round keeps its own kind, every reviewer, each of a list writing `reviewer <k> <name>` and a single one `reviewer <name>` as the next point names it, and as the run ends it writes `run: ended <epoch ms> <outcome>` after the run's last line, the outcome being the one the run record holds, so every round in the log carries its own start, end and outcome.
- Every head line also carries the round of the step it belongs to, from the state, as ` round <r>` after the agent, a follow-up writing the round of the review it follows up and a check or builder of a step with no review `round 1`; a reviewer's head line names it by the word after `--agent` in its command, else the file name of the script it runs, as `review` for `sh scripts/review`, and adds ` model <m>` when the command holds `--model <m>`, a single reviewer written with no place, so the sidebar groups every launch of one round, follow-ups included, under one `ROUND <r>` head by that field rather than by counting launches, and its head row names each reviewer as `<name> (<model>)`, or `<name>` alone when its command names no model.
- The window shows the agent's and the tools' text exactly as printed, never rewording, joining or trimming it, and drops only the prefixes saga and the script add and any terminal escape sequence or other control character but a tab, as a colored `cargo fmt --check` diff prints, which it never draws as text; the agent's text and saga's lines wrap as the sidebar's prose does, a unified diff among them drawing its rows unwrapped and scrolling sideways as the diff rules below state, while a command line too long for the sidebar is cut off on screen alone.
- The window's sidebar starts each round with a row holding `ROUND <r>` in capitals, `<r>` the `round <r>` field of its head lines, so every launch of one round, a follow-up included, stays under its round's one row, a rule running right and the round's start time at its end, from its `run: started` line, shown alike while the round runs and once it ends, with no word before it, as `.saga/design/round-times.png` draws, drawn in the same Inter at the same secondary size and weight by the same header component as the list's chapter headings, as `.saga/design/shared-header-sidebar.png` draws; the round's commands draw as one full-width band with no gap between them, each command after a `$` with its further lines under it and `exit <code>` in red at the right of one that failed.
- A command band's command after `$` is colored as shell, by syntect's bundled shell syntax rather than tree-sitter, each scope mapped onto the same One Dark colors by its first part as a diff's captures are, its further lines and `exit <code>` drawn as before; the agent's prose, saga's lines and a check's printed lines are never colored, so no line of the agent's text is read as code.
- A round's `saga: ` lines draw under a bar reading `Result / <verdict>`, the verdict from the round's `run: ended` outcome, red when rejected or escalated and green when approved, with the round's tokens and then its duration at the bar's right; the tokens line and the `run:` lines are not drawn as text, and a round still running has no bar.
- A review by several reviewers draws as one round, as `.saga/design/reviewers-per-round.png` and `reviewers-approved.png` draw: its head row reads `ROUND <n> / <names>`, each reviewer's name from its `run: started <epoch ms> reviewer <k> <name>` line joined by `, ` in list order, and each reviewer's output ends with its own bar in place of `Result`, `<name> / <verdict>`, the verdict from its `run: ended` outcome, green when approved, red when rejected or escalated and amber `no answer` when it gave none, its tokens and duration at the bar's right and its findings or reason under it; a reviewer line with no name draws `reviewer <k>` in its place, and a round of one reviewer keeps its `Result / <verdict>` bar.
- A reviewer round's verdict line, any line of its output that is a JSON object with a `verdict` of `approve`, `reject` or `escalate`, is never drawn as text, however many times the round printed it; under the round's bar the sidebar draws the last such line's answer, as `.saga/design/verdict-findings.png` draws: for `reject` each finding on its own, its number and `.` in red, then, when the finding opens with `<path>:<line>`, that path and line in the text color on its own line and the rest of the finding muted under it, or else the whole finding muted, each wrapped to the sidebar's width; for `escalate` its `reason` as one muted line; and for `approve` nothing; a line that does not parse as such an object draws as the agent's text, and a round with no such line draws nothing under its bar.
- Every other line draws as the agent's text, and consecutive rounds sit further apart than the lines within a round.
- Every check a step runs, a `command_succeed` or `agent_build` check a run starts, writes into the same agent log through the same path as an agent run, so the sidebar shows it as it shows a builder or reviewer: saga heads it `check step <n>: <goal>` and `run: started <epoch ms> check text round <r>`, the round field after the agent and its `text` as on every head line, writes the check as one command line `tool: <run>`, each line the check prints to standard output or standard error as `tool+ <line>` as it arrives, `tool exit <code>` when it exits non-zero, and `run: ended <epoch ms> <outcome>`, the outcome `check passed`, `check failed` or `check timed out`.
- A check after a builder run is no run of its own: it writes no head or `run:` lines, only its `tool:`, `tool+` and `tool exit` lines after the builder's last line and before the builder's `run: ended` line, so the builder's round holds the check that decided it, its outcome and duration staying the build's as the run record holds them.
- A round whose `run: started` line names `check` draws its head row reading `CHECK` in place of `ROUND <n>`, each round by its own kind, so a reviewer round before a check keeps `ROUND <n>`, its command band holding the check's command alone, then the lines it printed in muted text on the sidebar's own background at its edge padding, and its `Result / <outcome>` bar, green when passed and red otherwise, with its duration at the bar's right.
- A check with `output` still keeps its standard output out of the terminal, as Gates states, while the log and the sidebar carry it; a `file_exists`, `file_updated` or `file_sections` check runs no command and writes nothing to the log.
- The agent's text draws as the lines it printed, in JetBrains Mono, never reworded or restyled, except that a unified diff among them draws as a diff, as below.
- The agent's lines between two command bands form one run, and a diff is found within a run, so a diff never reaches across a command band.
- A blank line among the agent's text draws at half a line's height, so a paragraph break spaces the text without spending a whole line, while blank lines before its first line or after its last draw nothing, so the text sits as far from a band above or below it as any other.
- A line an agent run prints that is one JSON object, `{"tokens": {"new": <new>, "cached": <cached>}}`, which saga parses with serde_json against one schema as it parses the reviewer's verdict line, `tokens` holding exactly the keys `new` and `cached`, each a whole number of at least 0, and the object no other key, adds them to the token count of its step's round under way, the round `saga status` prints, which saga keeps in the saga's state for every run and follow-up of that round and never empties, a check or builder run of a step with no review counting as round 1; any other line, a malformed one or one failing the schema included, is only logged.
- A token line is one launch's cost: each run saga starts prints at most one, counting only what that run spent, never a session's running total, so a round's count is the sum of its launches and a resumed session's earlier launches are never counted again.
- `saga status --saga <name> --tokens` keeps each round's count apart, printing one line per round that reported tokens, `<n> <round> <new> <cached>`, in step order and then round order, so a passed step keeps every round's count, and nothing for a saga none of whose runs reported tokens, exiting as `saga status` does; it takes no other flag beside `--saga`, and a bare `--tokens` exits 2 with the usage.
- The window's step list shows each round's count beside that round's `round <k>` label under the step's goal, as the findings section states, as `<new> new, <cached> cached` in the palette's faint color, one step dimmer than the label's muted color and never faded by opacity, each written in thousands as `84k`, millions as `1.2M` past a million, or billions as `1.2B` past a billion, and a round that reported none shows no count.
- Once a builder or reviewer exits, saga waits at most `OUTPUT_GRACE` for the output it printed to reach the log before the run reads as ended, so a descendant that left the run's process group and keeps its output open never holds the command, and nothing that descendant prints later reaches the log.
- The log is a record for the user to read and decides nothing: the agent's answer still reaches saga only as Gates states, and the unlock id saga hands the reviewer is written as `<id>` in place of every place it appears, so the log never shows a key.
- A log saga cannot create or write adds one line to stderr starting `warning: ` and changes nothing else, the run and its outcome going on as without it.
- saga feeds the brief on standard input to both `hooks.review` and `hooks.build`, so a command that keeps one session across steps reads it from there.
- A builder briefed on a fix step reads that fix's findings under `Findings to fix:`, one `<k>. <finding>` per open finding of the review the fix answers, so the findings reach the builder the same way.
- A builder script, as `scripts/build` named as `sh scripts/build --conversation <id>` in the global config's `scripts/` folder, hands the brief to `agy -p` with every argument it is given, so the builder resumes that conversation; saga ships none, and a person writes one to fit their agent.
- Each of these agents keeps one session across steps when the command names it:
  - Claude Code: `claude -p --resume <session id>`, reading the brief on standard input.
    Start the session once with `claude -p --session-id <uuid>`, choosing the uuid yourself, or copy the id `/status` shows in an interactive session.
  - Codex: `codex exec resume <session id> -c 'sandbox_mode="workspace-write"' -` for a builder, or `sandbox_mode="read-only"` for a reviewer, where `-` reads the brief from standard input.
    `codex exec` prints the session id in its header when the session starts, and `codex exec resume --last -` resumes the newest one instead.
  - Antigravity CLI: `agy -p "$(cat)" --conversation <id> --settings .saga/agy-settings.json`, handed the brief as its prompt.
    `agy conversations list` shows each saved conversation's id.
    The `--settings` file is a JSON object of `settings.json` keys for that session only, never saved, and must allow every command a headless build runs, such as `scripts/check`, since no one is there to approve a prompt.
- A run reaching an `agent_build` step naming no agent stops before running anything with `no agent build set: add saga.hooks.build to <path>` when the saga config names none or `agent_build` holds only whitespace, and with `cannot read <path>: <reason>` for an unreadable config or an `agent_build` that is not a string.

### Hooks

A hook is a named point at which saga runs one project command from the saga config, as git and Claude Code hooks are: `[saga.hooks]` holds `review`, the reviewer an agent review gate hands to, `build`, the builder an agent builder gate hands to, and `issues`, the backlog command `saga issues` runs.

```toml
[saga.hooks]
review = "sh scripts/review"
build = "sh scripts/build --conversation <id>"
issues = "sh scripts/issues.sh"
```

Set in the global `~/.config/saga/config.toml`, `issues` runs `~/.config/saga/scripts/issues.sh`, one script for every project, since a command set in the global config runs in the project folder with that script named by its path.

- saga defines each hook's point, its input and its output: `review` reads the brief on standard input and answers with its verdict line, `build` reads its brief and answers with its edits to the working tree, and `issues` reads nothing and prints one issue per line.
- A check's `run` is not a hook: saga runs it as a step's check and judges it by its exit status and, when the step sets `output`, its standard output.
- The hooks merge one by one, as settings do: each of `review`, `build` and `issues` takes its whole value from the most specific place that sets it, as [Where saga finds its config](#where-saga-finds-its-config) states, so a project setting only `hooks.build` still runs the global `hooks.review` and `hooks.issues`.
- `review` takes a command or a list of commands, each one reviewer, as the agent review gate states; `build` and `issues` take one command.
- `saga.hooks` that is not a table exits 2 at any command reading the saga config with `cannot read <path>: saga.hooks is not a table`, and a key in it other than `review`, `build` and `issues` with `cannot read <path>: saga.hooks.<key> is not a hook`.
- `agent_review`, `agent_build` and `issues` directly in `[saga]` are no saga setting, refused as any unknown key is.

### Named agents

saga hardcodes no agent: the user names as many agents as they like in `saga.agents`, and a review or build step names the one it hands to.

```toml
[saga]
hooks.review = "sh scripts/review"

[saga.agents]
panel = ["sh scripts/review", "sh scripts/review --model <other model>"]
local = "sh scripts/build --conversation <id>"
```

- `saga.agents` maps each name, of lowercase letters, digits and dashes, to a command or a list of commands, each read and refused as `hooks.review`'s is; a name of any other form exits 2 at any command reading the saga config with `cannot read <path>: saga.agents.<name> is not a name of lowercase letters, digits and dashes`, a value that is neither a nonblank string nor a list of them, or an empty list, with `cannot read <path>: saga.agents.<name> must name at least one command`, and an `agents` that is not a table with `cannot read <path>: saga.agents is not a table`.
- An `agent_review` or `agent_build` step names one beside its check, as `agent = "panel"`, the way it holds `brief`; the gate says what saga does with the agent's work, a verdict it parses or a check it runs after, and the name says which agent does it, so a named agent reviews or builds exactly as `hooks.review` or `hooks.build` does, a list reviewing as an `agent_review` list does.
- A step naming no agent hands to `saga.hooks.review` or `saga.hooks.build`, as before, while a step naming one needs neither key set.
- An `agent` that `saga.agents` does not name exits 2 at any command with `step <n> of <path> names agent <name>, which saga.agents in the saga config does not name`, and an `agent_build` step naming a list with `step <n> of <path> names agent <name>, a list, which only an agent_review step takes`, since one check decides a build, and `agent` on any other gate with `agent is allowed only on an agent_review or agent_build step, in <path>`.
- A step's `agent` is part of the saga's hash, as Noticing an edit states, so pointing a step at another agent waits on the user's Accept.
- The agent log and the sidebar name a run by its role, `builder` or `reviewer`, as before, never by the agent's name.

### Features

- `saga.kinds` in the saga config names the project's chapter kinds, as `kinds = { feature = "green", bugfix = "red", design = "blue" }` in `[saga]`, each a name of lowercase letters and dashes mapped to one of `blue`, `green`, `red`, `amber` or `muted`, the window's own colors; saga ships no kinds, so a project without `saga.kinds` has none.
- A top-level entry takes its kind as `kind = "<name>"` beside its `label`; a kind the saga config does not name exits 2 at any command with `entry <id> in <path> has kind <name>, which saga.kinds in the saga config does not name`, a `kind` on an entry with no `label` exits 2 with `entry <id> in <path> has a kind but no label`, and `saga status` prints a labeled chapter with a kind as `chapter <k> / <kind> <color>: <label>`, one without as before, so a kind changes nothing but how its chapter is headed.
- `saga.features` in the saga config turns each optional feature on or off outright, as `features = { builder = false }` in `[saga]`, and each feature's code sits in its own module behind one switch point, so a feature turned off runs none of its code.
- `builder`, on by default, turns on the agent builder gate: on, a run hands an `agent_build` step to the `hooks.build` command as above; off, the working agent writes the step itself and a run starts only its check, as on a `command_succeed` step, so a saga written with `agent_build` steps runs either way without an edit.
- With `builder` off, an `agent_build` step reads in `saga status` as a command step does, its `hint:` and `next:` lines included, and a run needs no `hooks.build` command set.
- A feature name saga does not know exits 2 at any command reading the saga config with `unknown feature <name> in <path>; known: builder`, and a value other than `true` or `false` with `feature <name> in <path> takes true or false`.
- The window's own settings sit in the `[saga-window]` table of the saga config, beside `[saga]`, as `sidebar = true` and `sound = false`, which saga reads and validates, so the window reads no config itself but the sound player, `sound_command`, its text smoothing, `subpixel_text`, and whether it opens with its shortcuts, `shortcuts_on_start`, all in the global file's top-level `[saga-window]`, as [Where saga finds its config](#where-saga-finds-its-config) states; a key there other than `sidebar`, `sound`, `auto_accept`, `sound_command`, `subpixel_text` and `shortcuts_on_start` exits 2 at any command reading the saga config with `cannot read <path>: saga-window.<key> is not a saga-window setting`, a `sidebar`, `sound`, `subpixel_text` or `shortcuts_on_start` value other than `true` or `false` with `cannot read <path>: saga-window.<key> takes true or false`, and a `saga-window` that is not a table with `cannot read <path>: saga-window is not a table`.
- `saga-window.sidebar`, on by default, turns on the window's agent output sidebar, its toggle and Ctrl+R; off, `saga status --saga <name> --agent-output` prints the one line `sidebar off` and exits 0 without reading the agent log, and the window shows that project's sagas with no sidebar, no toggle, and Ctrl+R doing nothing.
- `saga-window.sound`, on by default, turns on the window's four sounds for the project; off, the window plays none of them for that project, its toasts, bells and tab colors staying, and a poll hearing events in several projects plays the one sound the ranking picks among the projects whose sound is on.
- `saga status --features` prints one line per known feature and per-project window flag, in name order, `builder`, `sidebar` and `sound`, each `<name> on` or `<name> off`, and exits 0, the window reading each project's flags from it rather than from the saga config, each time it reads that project, and keeping the flags last read when it exits 2; a saga config refused as unreadable exits 2 with that refusal, and any other flag beside it exits 2 with the usage.
- `saga-window.auto_accept` maps request kinds of any tool to `always` or `ask`, each key `<tool>:<kind>` as a request file names its `tool` and `kind`, as `auto_accept = { "saga:begin" = "always", "other:changed" = "always" }` in `[saga-window]`, a kind left out reading `ask`; any kind may be set, saga's own among them, each question kind [Stops](#stops) lists being its own key, so `"saga:sign-off" = "always"` never passes an escalated review, which only `"saga:escalated"` does.
- A key that is not two nonempty parts joined by one `:`, each only printable ASCII other than space and `:`, exits 2 at any command reading the saga config with `cannot read <path>: saga-window.auto_accept key <key> is not <tool>:<kind>`, a value other than `always` or `ask` with `cannot read <path>: saga-window.auto_accept.<key> takes always or ask`, and an `auto_accept` that is not a table with `cannot read <path>: saga-window.auto_accept is not a table`.
- `saga status --auto-accept` prints one line per key of the `auto_accept` map whose value is `always`, in key order, `<tool>:<kind> always`, leaving out every `ask` key, and exits 0, printing nothing when no key is `always`; a saga config the refusals above name exits 2 as at every command, and any other flag beside it exits 2 with the usage.
- The window reads `saga status --auto-accept` each time it reads a project and, for each request it reads whose `<tool>:<kind>` that prints, reads `saga status --auto-accept` again just before the press, pressing nothing when the kind is no longer listed, and runs `<tool> accept --id <id>` once, as the user's Accept would, one press at a time, opening no dialog for it, and appends the press to the press stream with the answer `auto-accept`; a press that exits non-zero shows its failed toast and leaves the request waiting with its buttons for the user, never pressed again until it is replaced, and opens its dialog once if it still stands, since no dialog has shown it yet; a failed press of the user's own opens none again, as [Window](#window) states.

A user gate is a `user_review` step, `check = { gate = "user_review" }`: a run reaching it stops with a `sign-off` question, which the user answers with Accept or Reject as [Stops](#stops) states.

## Dependencies

A top-level entry may name the entries it needs, as a GitHub Actions job does:

```toml
[[step]]
id = "contract"
saga = "contract"

[[step]]
id = "screens"
needs = ["contract"]
saga = "screens"
```

- `needs = ["<id>", ...]` names earlier top-level entries by their written ids, and `needs = []` needs nothing; an entry without `needs` needs the entry before it in file order, derived from the file on every read, so inserting an entry between two makes it the later one's need; neither form changes the order the run takes.
- A `needs` naming no entry, a later entry, the entry itself, or a position such as `@1` rather than a written id, makes the saga invalid, exiting 2 at any command with `entry <id> in <path> needs <name>, which is no earlier entry's id`, and `needs` in an included saga file exits 2 with `needs in <path> is allowed only in the started saga file`, so an edit placing an entry before one it needs is refused the same way.
- A run always takes the first entry in file order that has not passed, and never skips one to reach a later entry; an entry has passed once every step of it has.
- Everything before the active entry has passed, so an entry's needs, which name only earlier ones, have passed by the time the run reaches it.
- The run still checks an entry's needs as the entry starts. Should one not have passed, it stops there for the agent with `stop: entry <id> needs <name>, which has not passed`, starts no gate, counts no failure and never moves past the entry, and `saga go` checks the needs again.
- Unfinished work never goes before work that has begun, whatever `needs` says: an edit that puts it there is refused, exiting 2 with `entry <id> has begun, so <name> cannot go before it: put <name> after it`, `<id>` being the first passed or active entry with unfinished work before it and `<name>` the first such unfinished entry.
- A saga is complete only when every entry has passed.
- `needs` is part of the saga's hash, as Noticing an edit states.
- Steps appended to a passed entry reopen it at the first new step only while no entry after it has begun, and are otherwise refused, exiting 2 with `entry <id> has passed: put the new steps in an entry of their own after the active one`, or `after the last one that passed` when no entry is active.

### One entry at a time

- A saga has at most one active entry and one active step in it, one gate running and one question for the user, so the agent always works a single step.
- While a gate runs, `start` over that saga, `end` and the Accept of an edit exit 2 with `a check of step <n> is running; wait for it to finish`, or `a review of step <n>` or `a build of step <n>`.
- An outcome cancels its attempt only when its own step's goal, check, agent or brief changed, or the reviewer command differs from the one the attempt started under; an edit to a later step or to `round_cap` cancels nothing.

## Requests

saga holds no trust model: it signs no record and keys no request.
Trust moves to a separate tool, as PLAN.md records; until then the deny rules in Prevention keep the agent from answering a question meant for the user.

Every decision only the user makes is a question, of one of the kinds [Stops](#stops) lists.

- saga writes `<unlock folder>/<project>/saga/<id>.toml` holding `tool = "saga"`, `project`, `kind`, `title` and `detail`, to a temporary name renamed into place; the unlock folder is `$XDG_STATE_HOME/saga/unlock`, or `$HOME/.local/state/saga/unlock`.
- `<id>` is worked out from the run, the kind, what is asked and how many answers the user has given in this run, so `saga status` prints it with nothing written first, asking something else gives a new id, and so does asking the same thing again after a reject.
- A press whose question has since gone exits 2 with `request <id> is stale: the window shows the current one`, changing nothing.
- A command that takes saga's lock writes a missing request file again and removes those of questions that have gone. When the folder cannot be created or written it adds one `warning: ` line to stderr and the question stands, since `saga status` shows it either way.
- The window shows each question where it applies, a sign-off on its step's row, an edit or end on the saga's header, and Begin beside WAITING, and lists any other tool's requests for the project, with Accept and Reject, Accept first so one Tab reaches it.
- A request whose `<tool>:<kind>` the user's `saga-window.auto_accept` map marks `always` is accepted by the window for the user, as Features states, so the user decides once, in their own config, which kinds no longer wait on them.
- A press runs `<tool> accept --id <id>` or `<tool> reject --id <id> <reason>` with its working directory set to the request's `project` and its arguments passed directly, never through a shell.

### Noticing an edit

- `saga start` records one SHA-256 of the saga as it runs, every step's goal, check, any `agent` and any `brief` and every entry's id, label, kind, milestone and `needs`, with every include spliced in, so a comment or spacing edit changes nothing while any edit to what runs, in the saga file or a chapter it includes, changes the hash.
- `saga go` and `saga accept` compare the hash first, while ending a saga stays possible whatever changed. When it differs the saga stops for the user with an `edit` question titled `<saga>: changed saga`, and `saga go --saga <name>` exits 2 with `the saga changed: the user accepts it in the window`. `status` shows the question without writing anything, and `lint` names the change without asking.
- Accept records the new hash and leaves every entry the edit kept as it was: passed steps stay passed, the active step stays active, and round counts and findings stay, and the run goes on. Reject leaves the question in place, its reason shown to the agent, and putting the edit back clears it with nothing to press.

### Editing a saga

The agent changes a saga by editing its TOML, the saga file or a chapter it includes, whether it adds, removes, moves or renames a step, a chapter or a milestone; saga has no command that edits one.

- The agent edits the file, runs `saga lint <saga>`, which names every entry the edit breaks, and says in chat what it changed; the next command that would change the run asks for the user's Accept, as Noticing an edit states.
- A saga waiting to begin takes edits with no Accept, since nothing has been worked.
- `saga start` writes `id = "c<n>"`, `<n>` the first free number from 1, into each top-level entry of the started file that has none, a milestone entry aside, keeping the file's comments, spacing and order, and Begin and the Accept of an edit do the same for entries added since, so an entry inserted above worked steps never moves what passed onto other work; no other command writes a saga file, and an included file is never written.
- A saga started from the global folder is never written, since every project reads it: its run goes on, but an edit to that file cannot be accepted, the Accept exiting 2 with `<path> is shared by every project: copy it into this project to edit it`, until the edit is put back or the run is ended.
- An edit may remove an entry whatever its state: once accepted, its passed steps, round counts, findings and requests go with it, and when it held the active step the run goes on at the first entry that has not passed, a question that step had asked going with it, or the saga is complete when none is left; the steps after it are renumbered, since a number is a step's place in the file, and the work it left in the tree stays as it is.
- The `edit` question's `detail` holds one line for each begun entry that lost something, in the order the entries began, and is empty when none did:
  - `removes <title>: passed`, `removes <title>: in progress` or `removes <title>: waiting on you` for an entry that is gone, by its passed or active state, `waiting on you` when its active step had asked the user something;
  - `shortens <title>: <n> steps, was <m>` for an entry left with fewer steps, as when a step leaves the chapter it includes, `step` when `<n>` is 1.
- `<title>` is the entry's label, or its first step's goal, and `<m>` its steps, as saga recorded them in the state when the entry began or at the last Accept that kept it, so an entry is named after its text is gone.
- Steps inside an entry have no ids, so saga knows the active step by its place in its entry, and an edit may not disturb what comes before it: each time a step becomes active saga records one hash of the entry's steps before it, over the same fields the saga's hash covers, and the Accept exits 2 with `step <n> is being worked: put back the steps before it in <title>` when they differ.
- An entry whose active step, or any step after it, is alike a step before it in every field gives an edit nothing to tell the two apart by, so while it is being worked the Accept of any edit to its steps exits 2 with `<title> repeats a step, so its steps cannot change until it is done`.
- Both rules cover the fixes before a running fix as they cover the steps before an active one; otherwise the active step itself may be reworded and any step after it added, removed or moved.
- Renaming changes the words a user reads, a step's `goal`, an entry's `label` or the saga's `name`; the file's own name is the run's name in every command and tab, so once a started saga's file is renamed, every command that reads it, `status`, `go`, `stop`, `accept` and `reject`, exits 2 with `cannot read <path>` until its name is put back, while `saga status --list` leaves the saga out and `saga end` still ends the run, its missing file named in `kept.toml`.

### Notices

- A failed press shows a red toast titled `<label> failed` with `<project>: <error>`, naming no tool, an error that opens with `<tool>: ` losing that opening, so no toast opens with `saga, ` or any other tool's name.
- A saga on any tab but the shown one raises a toast when a step waits for the user (`Step waiting for you`), when a chapter is done (`Chapter done`) and when the saga completes (`Saga complete`), each naming the project's folder and the saga, as `<folder>: <saga>`, or the folder alone when the saga is named as it, and a step passing raises none.
- The window judges these toasts against what it saw at its own last successful poll of that saga: the first poll of a saga, after the window opens or a new run starts, only notes what it finds and raises nothing, and a poll that fails keeps the last one seen.
- Several chapters done between two polls raise one `Chapter done` toast naming the last; a saga that completes in that poll raises `Saga complete` alone.
- A click on a `Step waiting for you` toast shows the tab of the saga it names, opening it again when it was closed, and glides the list to that saga's stopped step, as Ctrl+G glides it, so the step's Accept and Reject are in view; the toast closes on that click, and a hovered toast lights its surface to show it takes the click, while the other toasts take no click but their close button.
- Every toast, sound, bell and tab ding comes from one `notice` in `crates/saga_window/src/notices.rs`, taking either a poll or a press's result with what the window saw before: a poll answers its activity toasts, its one sound and the tabs it rings or dings together, so a toast, a sound and a bell never disagree about what happened, and a press whose command failed answers its `<label> failed` toast and nothing else; `sound.rs` only plays a sound and `toasts.rs` only shapes and fades toasts.
- A step heard passing in a poll, by its `Step <n> passed` event, pulses its row once on the shown tab: the row's background turns the ding's blue at full strength at once, with no fade in, then fades to the list's background over `DING_FADE`, in `crates/saga_window/src/animation.rs`, as `.saga/design/step-pass-pulse.png` draws; a pass heard while another tab shows pulses nothing later, and a first sighting of a run, which hears no new event, pulses no row.
- While a row pulses its step number draws in the text color, white, whatever its state, so the number reads on the blue, and it takes its state's color again once the pulse ends.
- Every toast fades on its own `TOAST_FADE`, in `crates/saga_window/src/toasts.rs`, after it shows, the window waking for it even while nothing else changes, and its close button takes it down sooner.

### Other tools

saga never chooses a tool for the user: the binary runs no outside program it picked itself, as it would by calling `curl` rather than whatever the user prefers, so every outside program it runs is one the user named.

- The agents come from the saga config, `hooks.review` and `hooks.build`, and each check comes from its saga file's `run`, all run through `sh -c` in the project folder.
- Beyond `sh`, the CLI runs only itself and the `saga-window` installed beside it, so a test names every program it spawns.
- saga names no other tool, reads no other tool's state or requests, and assumes nothing else is installed.

### Prevention

With no key, nothing in saga keeps an agent from answering a request itself, so the user installs these deny rules in each agent harness, such as a `permissions.deny` list in its settings, and the window's buttons stay the only place a request is answered:

- `Bash(saga accept:*)`;
- `Bash(saga reject:*)`.

## Background

saga is a Rust CLI in `crates/saga/`, with an optional window, `saga-window`, in `crates/saga_window/`, two crates of one Cargo workspace whose `docs/architecture.md` says how they fit.
It holds no code for any one agent harness: it keeps its own state, runs each check itself, and reports through its exit codes, so any harness that can wait on a command drives it.

### Prior art

- Vite+, which plugs a project's formatter, linter, test runner and bundler into one entry point and runs them together, is the inspiration for saga as a hub that plugs in the tools agent work needs.
- GitHub Actions, whose jobs name the jobs they need, is the model for an entry's `needs`.

### Size

<img src="results-size.svg" width="100%" alt="Lines of code of saga">

`scripts/loc.sh` counts saga's lines of Rust, tests included, without blanks, comments or generated code, and writes the chart.
`scripts/check lint` fails when `results-size.svg` shows a different line count from the tracked files; run `scripts/loc.sh` to draw it again.

## Install

Each [release](https://github.com/whaaaley/saga/releases) holds `saga-linux-x86_64.tar.gz`, with both binaries for 64-bit x86 Linux:

1. Unpack it and put `saga` and `saga-window` together in a folder on your `PATH`.
2. From the release after v0.2.0 it runs on any distribution with glibc 2.36 or newer, such as Debian 12, Ubuntu 24.04 and Fedora 37; in v0.2.0 and v0.1.54 `saga-window` needs glibc 2.43, so it does not start on Debian 13.
3. `saga-window` also needs a Wayland or X11 session and four libraries, on Debian and Ubuntu `sudo apt install libxcb1 libxcb-xkb1 libxkbcommon0 libxkbcommon-x11-0`.

To build it instead, as on an older system, you need a Rust toolchain with Cargo:

1. Run `cargo install --path crates/saga` from a clone's root for the CLI alone.
2. Run `cargo install --path crates/saga_window` as well to add `saga-window`, which builds on Linux only, links libxcb, libxcb-xkb, libxkbcommon and libxkbcommon-x11, and runs in a Wayland or X11 session.

## Recommended config

A saga config to start from, in the global `~/.config/saga/config.toml`, the reviewer and builder each run through a script in `~/.config/saga/scripts/`, with a second reviewer under a name for when the first stops answering; a project's `.saga/config.toml` overrides any of it, as [Where saga finds its config](#where-saga-finds-its-config) states:

```toml
[saga]
hooks.review = "sh scripts/review"
hooks.build = "sh scripts/build --conversation <id>"

[saga.agents]
fallback = "sh scripts/review --model <other model>"
```

The global `config.toml` sets the sound player under its top-level `[saga-window]`, one of:

```toml
sound_command = ["paplay"]                  # PulseAudio or PipeWire
sound_command = ["pw-play", "-"]            # PipeWire alone
sound_command = ["aplay", "-q"]             # ALSA
```

The same table turns the window's subpixel text smoothing off, drawing every glyph grayscale, for a display whose colored fringes show:

```toml
subpixel_text = false
```

The window opens with its keyboard shortcuts dialog shown until the same table turns that off:

```toml
shortcuts_on_start = false
```

## Where saga finds its config

saga's settings are the person's, not the project's, so no file in a project's tree names them, as git keeps `~/.gitconfig` and ssh `~/.ssh/config`:

```toml
[saga]
hooks.review = "sh scripts/review"
round_cap = 5

[saga-window]
sound_command = ["pw-play", "-"]

[project."~/work/tooling/canon".saga]
hooks.review = "sh scripts/review --model <other model>"

[project."~/work/clients/**".saga]
round_cap = 3
```

- saga reads two files and no others: the global `$XDG_CONFIG_HOME/saga/config.toml`, or `$HOME/.config/saga/config.toml` when that variable is unset, and the project's own `.saga/config.toml`, uncommitted with the rest of `.saga/`; it never walks up the folders above the project, and reads no `tools.config.json`.
- The global file's top-level `[saga]` and `[saga-window]` tables are the person's defaults for every project.
- Its `[project."<path>"]` tables hold one project's settings, each with its own `saga` and `saga-window` tables: `<path>` is an absolute path or one starting `~/`, which names the user's home, and matches the project folder it names, or, ending `/**`, every project inside that folder; several matching tables apply from the least specific to the most, a longer path being more specific and an exact path more specific than a `/**` one.
- The project's `.saga/config.toml` holds the same `[saga]` and `[saga-window]` tables, and overrides the global file.
- The tables merge setting by setting within `saga` and within `saga-window`, each setting taking its whole value from the most specific place that sets it, in this order from least to most: the global top-level tables, each matching `[project]` table, then `.saga/config.toml`; so a project setting only `round_cap` still runs the reviewer the global file names, while an `agents`, `features`, `kinds` or `auto_accept` table is never merged inside; `hooks` merges hook by hook, as Hooks states.
- Every started saga of a project reads the same merged settings, so a project runs any number of sagas under one config.
- A file that is not valid TOML exits 2 at any command reading the config with `cannot read <path>: <reason>`, `<path>` naming the file, and each table is refused as the settings sections state, each refusal naming the file it is in; a `project` key that is not a table of tables, or a `<path>` that is neither absolute nor starting `~/`, exits 2 with `cannot read <path>: project.<key> is not an absolute or ~/ path`.
- `sound_command`, `subpixel_text` and `shortcuts_on_start` sit only in the global file's top-level `[saga-window]`, since which player a machine has, how its display draws text and whether the window greets them with its shortcuts are the person's; anywhere else, a `[project]` table or a project's `.saga/config.toml`, any of them exits 2 at any command reading the saga config with `cannot read <path>: saga-window.<key> is allowed only in the top-level [saga-window] of <global path>`.
- A command, `hooks.review`, `hooks.issues` or a `saga.agents` command, runs through `sh -c` in the project folder; a script it names by a path relative to the folder of the file that set it, `$XDG_CONFIG_HOME/saga/` for the global file, top-level or a `[project]` table, and the project folder for `.saga/config.toml`, is run from that folder, so `sh scripts/review` set globally runs `~/.config/saga/scripts/review` in every project, with no copy in any tree.
- `saga start <name>` and every include look for `sagas/<name>.toml` and `chapters/<name>.toml` in the project first, `.saga/sagas/` included for a saga and `.saga/chapters/` for a chapter, then in `$XDG_CONFIG_HOME/saga/`; only the project's `sagas/` and `.saga/sagas/`, or `chapters/` and `.saga/chapters/`, holding the same name exit 2, and a name found nowhere exits 2 naming every folder it looked in, as `saga start` states.
- A change to either config file applies at the next command, needing no Accept; `saga status --inputs` lists both config files, each whether or not it exists, so the window watches each.
- After its `state:` line, `saga start` prints one `config: <path>` line per config file it read, the global file first, and one `found: <path>` line per saga or chapter file read from the global folder, so the run shows where its settings came from.
- The window's saved tabs sit beside the global file in `tabs.toml`, as Window states, so `config.toml` holds only settings.
- saga writes into the project only: `saga init` writes only the project's `.saga/config.toml`, and never writes the global file.

## Usage

Run each from the project's root.

Every command exits 0 on success, 1 from `status` while a saga is running, paused or stopped for the agent, 2 for bad usage, a bad saga file, no saga started, a refused command, or a run that stopped on something the agent answers, and 3 from `status` once every saga left waits for the user.

### Rules every command shares

- A project runs any number of sagas at once, each known by its name, the file stem of `start`'s argument, such as `plan` for `sagas/plan.toml`, which `--saga`, `status --list`, `end`, the state's path, the sort order and the window's tabs all use, and `start` exits 2 on a stem holding whitespace.
- A saga or chapter file may declare `version = 1`, the saga format it is written for, set by `SAGA_VERSION` in `crates/saga_format/src/version.rs`; a file declaring another version exits 2 at any command with `<path> declares saga version <n>, but this saga reads version <m>: update the file first`, and the window draws no steps of a saga whose file declares no version or another one, or that saga refuses to read, showing its tab with only the refusal and, while changed work awaits Accept or an end waits, that request's buttons, so either is always pressable in the window; a saga saga refuses with neither waiting shows no tab. Every library file declares it.
- The saga file's TOML `name` stays the heading: `sagas/plan.toml` holding `name = "Planning work"` is `plan` to `--saga`, `status --list` and the tabs, and prints `Planning work: running step 1 of 2` in `status`, `Planning work` atop `status --steps`, and `Planning work` as the window's header.
- A saga is started once `start` writes its state, `.saga/state/<name>.toml`, and stays started until ended. It is always in exactly one of five states:
  - `running`: a gate runs, or the next one is about to;
  - `agent`: stopped for the agent;
  - `user`: stopped for the user;
  - `paused`: stopped by `saga stop`;
  - `complete`: every step has passed.
- `go`, `stop` and `status` take `--saga <name>`, naming any started saga, and exit 2 with `no saga named <name> is started` when there is none.
- A complete saga stays in `status` and the window's tabs until ended, so finished work stays visible.
- Every step or stop a command prints ends with one `next:` line telling the agent what to do, and `complete` with none:
  - running a gate, `next: stop`;
  - running with no gate started, `next: run saga go`;
  - stopped for the agent on a failed check or build, or on a need that has not passed, `next: fix what failed, then run saga go`;
  - stopped for the agent on findings, from a reviewer or the user, `next: fix each finding, then run saga go`;
  - stopped for the user on a sign-off, `next: show the user the work, then stop`, and on any other question, `next: tell the user what waits on them, then stop`;
  - paused, `next: tell the user the saga is paused, then stop`;
  - a step's own `next` replaces the line while the agent works a command, file or `agent_build` step or fix, or a rejected `user_review` step, and `next_dirty` replaces it on a rejected review, a step's own key winning over its saga file's top-level default of the same name, and an included step taking only its own file's defaults; `next` on an `agent_review` step, `next_dirty` on any other, and a text holding a newline exit 2 at any command;
  - whenever more than one saga is started, each `saga go` in a `next:` or `hint:` line reads `saga go --saga <name>`, so the command it gives never refuses, and one a written text already follows with `--saga ` is left as written.
- Every command but `window` and `--version`, and `status` with any flag but `--saga` and `--session`, whose output the window, hooks and scripts read, ends its output with a hint block, except output that is only `<Name>: complete`, after one blank line, for the agent reading it: one `hint: <text>` line saying what to know or read for the step ahead, then `skill: read saga's SKILL.md before acting on this output`, then the `next:` line where the output has one, so an agent reading from the bottom meets the next step first.
- Output holding several sagas' blocks gives each block its own hint block, directly above its `next:` line.
- The hint block follows the state the output leaves, refusals and failures included:
  - a gate running: `hint: saga wakes you only when it stops for you`;
  - no gate started: `hint: saga go runs every gate it can until one does not pass`;
  - stopped on a failed check or build: `hint: saga runs this check again when you go`;
  - stopped on a need that has not passed: `hint: saga checks the needs again when you go`;
  - stopped on a reviewer's findings: `hint: going closes these findings and starts the next review; write why into .saga/decisions.md for any you will not fix`;
  - stopped on a fix of a rejected review: `hint: going runs this fix's check; the review runs again once every fix passes`;
  - stopped on the user's reason: `hint: going asks the user again` on a `user_review` step, and the hint of the gate it runs on any other;
  - stopped for the user: `hint: the user answers this in the window`;
  - paused: `hint: saga go --saga <name> takes it up again where it stopped`;
  - a saga a command leaves complete: `hint: the saga is complete; saga end --reason <text> <name> clears it`;
  - a refusal, exit 2: after the reason, `hint: run saga status to see every started saga`;
  - `init`: `hint: get chapters and sagas from the saga-library repository into ~/.config/saga/ or the project, then saga start <name>`; `end`: `hint: saga status shows what else is started`.

### `saga --version`

- `saga --version` and `saga -v` print one line, `saga <version>`, on standard output and nothing on standard error, and exit 0, with no hint block, so a script reads the binary's name as the line's first word and the rest of the line as the version text, any ` (devel)` included; they need no project, take no lock, write nothing and run inside a check as well.
- `<version>` is the release tag the binary was built for, as `v0.1.54`, when the build was given `SAGA_VERSION`, which the release's archive job sets to the tag it publishes; any other build, as `cargo install --path crates/saga` from a clone, prints `<workspace version> (devel)`, as `saga 0.1.0 (devel)`, so a build that is not a release never reads as one.
- `saga-window --version` and `saga-window -v` print `saga-window <version>` the same way, from the same `SAGA_VERSION`, opening no window and reading no config, and `saga window --version` and `saga window -v`, which pass their arguments on to `saga-window`, print that same line.
- The flag stands alone: `saga --version` or `saga-window --version` with any other word beside it exits 2 with its usage, as every unknown form does, and the saga usage lists `saga --version`.

### `saga init`

- `saga init` writes no chapters, sagas, scores or scripts, and `saga` embeds none: the chapters, sagas and scripts come from the saga-library repository.
- `scripts/check` goes into each project and is filled in there, since chapters run `scripts/check lint`, `test` and `cov` from the project folder; `scripts/review` goes beside the config that names it, in the project for a `hooks.review` set in `.saga/config.toml`, or in `~/.config/saga/scripts/` for one set in the global config.
- `saga init` asks for the agent review command when the merged config names none: it prints `agent review command (the reviewer a run hands each review step to, a project or global script such as the saga-library repository's scripts/review):` and reads one line from standard input.
  - A non-empty answer is written as `hooks.review` in the `[saga]` table of the project's `.saga/config.toml`, created when missing, keeping every other key the file holds, and `saga init` prints `wrote .saga/config.toml`.
  - An empty answer, or standard input at its end, as when an agent runs `saga init` with nothing piped in, writes nothing and prints `hint: set saga.hooks.review in .saga/config.toml or the global config before a run reaches a review`.
  - When the merged config's `hooks.review` holds a command with anything but whitespace, or a list a run accepts, `saga init` asks nothing and prints `kept the saga config`; one holding only whitespace counts as unset, is asked for, and is replaced by a non-empty answer.
  - A config file that a run would refuse as unreadable exits 2 with the same `cannot read <path>: <reason>`, changing nothing in it.
- `saga init` given any argument exits 2 with the usage, and a `.saga/config.toml` it cannot create or write exits 2 naming the path.

### `saga start`

- `saga start [--force] <saga>` begins a saga, an argument holding no `/` and not ending in `.toml` resolving to `sagas/<name>.toml` under the current directory, or to `.saga/sagas/<name>.toml` when only that exists, and anything else read as a path, and leaves the new run stopped for the user with a `begin` question: no step is active, and it prints that stop's block, `<Name>: waits for the user to begin it`.
- After that block's first line, `saga start` prints `state: <path>`, the absolute path of the run's state file `.saga/state/<name>.toml`, and `window: saga window <project>`, the project's absolute path single-quoted whenever it holds anything but letters, digits, `/`, `.`, `_` and `-`, so the line runs as printed; the unlock folder stays unnamed.
- Until the user begins it, edits to its saga file need no Accept, since nothing has been worked, and `saga go --saga <name>` exits 2 with `<name> waits for the user: begin`.
- The window's Begin runs `saga accept --id <id>` on the `begin` question, which makes the first step active, printing `begun <name>`. A reject leaves the saga waiting to begin, its reason shown to the agent.
- Without `--force`, `saga start` exits 2 while a saga of that name is started and not complete, one reopened by an appended step included, and while a saga of that name, complete or not, was started from another path, so `sagas/plan.toml` and `other/plan.toml` never share a state by accident; it replaces a complete saga's state started from the same path.
- `.saga/sagas/` holds one-off sagas, written for a single task and kept out of git with the rest of `.saga/`, so `sagas/` holds only the project's reusable sagas; a name found in both folders exits 2 with `<name> is in both sagas/ and .saga/sagas/: rename one`, starting neither, and a name in neither is looked for in `$XDG_CONFIG_HOME/saga/sagas/`, as [Where saga finds its config](#where-saga-finds-its-config) states, and a name found nowhere exits 2 with `no saga <name>: looked in <folder>, <folder>`, naming every folder searched in order; `saga lint` and `saga status --preview` resolve a name the same way.
- Every `start`, with `--force` or without, first reads the saga it is given, so a missing or invalid saga file exits 2 before any state changes.
- With `--force`, `saga start` replaces that name's state in every case, running or complete, same path or another, and touches no other saga's state; the new run waits to begin like any other.
- A `start`, with `--force` or without, that would replace a state that does not parse exits 2 with `<name> cannot be read: the user ends it in the window first`, writing an end request; once the user's End removes it, `start` begins anew.

### `saga go`

- `saga go` runs every gate saga can check by itself, a `command_succeed`, `file_exists`, `file_updated`, `file_sections` or `agent_build` check, a fix, and an agent review, each as an attempt of its own with its own one-time id, taking saga's lock to decide and issue it in one write and again to settle it, never holding the lock while it runs, and goes on after each pass until one does not pass, a question comes up for the user, the saga is paused, or it is complete.
- It is also how the agent answers its stop: once it has fixed what the stop names, `saga go` runs the stopped gate again. On a rejected review or user step that closes the open findings and starts the next review, or asks the user again; on a fix of a rejected review the findings stay open until the last fix passes, as [Findings](#findings) states.
- `saga go [--saga <name>]` drives the saga `--saga` names, or every started saga in name order, each to its stop:
  - with `--saga`, it answers that saga's stop for the agent and takes a paused saga up again;
  - without it, it answers the agent's stop only when one saga is started, so one session never reruns what another session's agent has not fixed, and it skips every paused saga;
  - on a saga waiting for the user, `--saga` exits 2 with `<name> waits for the user: <kind>`, and a bare `go` prints its block;
  - on a complete saga it prints `<Name>: complete` and exits 0.
- It prints `passed step <n>` or `passed fix <k>` as each gate passes, then the block `saga status` prints for where the saga stopped, with `since your last answer:` and one line per passed gate under its first line, `passed <n>. <goal>`, `passed fix <k>` or `reviewed <n>. <goal> (approved, <k> rounds)`, `(approved)` alone for a review approved on its first round, at most 10 then `and <k> more`, and, for a failed check, its last 40 lines under the `stop:` line. It exits 2 when a saga stopped for the agent, and 0 otherwise.
- `saga go --session <id>`, which the harness's Stop hook runs in the background, drives the same way but answers nothing: it never reruns a gate whose stop the agent has not answered with `saga go`, and never lifts a pause. While every saga it drives waits for the user, is paused or has a stop it has already reported, and at least one waits for the user, it waits too, printing `waiting for the user` on standard output each time it begins to sleep, its watch already in place, then sleeping on `.saga/state/` and the press stream with inotify, and drives again once an answer changes the state.
- It exits 2, waking the agent, with:
  - the block of the first stop for the agent it has not reported, the user's reject among them, headed `the user rejected step <n>: <reason>`, or `the user rejected the <kind> question: <reason>` for a question that names no step;
  - `the user pressed <answer> on the <kind> request of <tool>: <title>` and the saga's block on an acted press that leaves no new stop, such as the one completing the saga;
  - the saga's completion block, once, when its own run completes a saga.
- It exits 0 after `WAIT_TIMEOUT`, in `crates/saga/src/commands/go.rs`, with nothing to do, and at once when no saga it drives is running or waits for the user and it read no acted press.
- `<id>` is the session id the hook reads, of letters, digits and dashes, any other id exiting 2 with `--session takes an id of letters, digits and dashes`; a second `saga go --session` for the same session in the same project replaces the first, stopping it, matched by the pid, start time and boot id it wrote into the session's lock, so each session holds one driver; the stopped one exits 0 printing nothing.
- `saga go --session` keeps its press cursor in `waits/<id>.cursor` in saga's state folder for the project, so each driver of a session resumes where the last ended, a session's first starting at the stream's end so presses from before it never wake it.
- Beside it, `waits/<id>.reported` keeps the stop the session last reported, by each saga's name, run, count of recorded events, count of the user's answers and its stop, so a stop the agent left unanswered never wakes the session twice, while a later stop of the same kind, as a second review's rejection, always wakes it, since each records new events.
- A gate already running in another process reads as in flight: a run meeting it starts nothing, releases the lock and waits on its end, so two drivers never act on the same idle step.
- While it waits on an in-flight gate, a run watches `.saga/state/` with inotify and decides again on the next change or after `IN_FLIGHT_LIMIT`, in `crates/saga/src/commands/go.rs`, whichever comes first, so a missed event never stalls it; when the watch cannot be placed it sleeps `RUNNING_POLL`, in the same file, and decides again.
- A run's stop is written from the state the run decided on, read under the same lock as the decision, never from a read after it, so a press landing after the run released the lock changes nothing it prints.
- Every line saga prints for an agent, and every brief it hands a reviewer or builder, is rendered by one renderer from one message per block, so each block reads the same wherever it prints, byte for byte as `docs/agent-interface.md` shows.
- A check a run starts prints its output to the terminal only when the gate rejects it, by a non-zero exit, an `output` mismatch or a timeout, and stays quiet when it passes, its every line still written to the agent log; a check with `output` keeps its standard output out of the terminal either way.

### `saga stop`

- `saga stop [--saga <name>]` pauses a saga until `saga go --saga <name>` takes it up again where it stopped, as `saga end` finishes one for good. Without `--saga` it acts on the one started saga, and exits 2 with `several sagas are started: name one with --saga` and their names when there are several.
- It never waits: it records the pause, prints one line and exits 0. With no gate running that line is `<Name>: paused at step <n> of <total>`. With one running it is `<Name>: pauses once the <check|build|review> of step <n> finishes`, the saga reading `running` until that gate's result is recorded and `paused` after, so nothing already paid for is lost.
- A pause sits over whatever stop the gate led to, a question for the user included, and `saga go --saga <name>` lifts it and goes on from that stop: a stop for the agent or the user that came up under the pause is shown rather than answered.
- Pausing a paused saga prints the same line and changes nothing; a complete one exits 2 with `<name> is complete`, and one waiting for the user with `<name> already waits for the user`.

### Stops

A run only goes or stops, and each stop names who answers it. Nothing passes a stop but its answer.

A stop for the agent is one of:

- a check or build that failed;
- a review that rejected, or a fix of it whose gate did not pass;
- a step the user rejected;
- an entry whose need has not passed, as [Dependencies](#dependencies) states.

The agent answers it with `saga go`, once it has fixed what the stop names.

A stop for the user asks one question, of one of these kinds:

| Kind | Raised by | Accept | Reject |
| --- | --- | --- | --- |
| `begin` | `saga start` | the first step becomes active | the saga still waits to begin |
| `sign-off` | a `user_review` step | the step passes | a stop for the agent, the reason its finding |
| `escalated` | a reviewer that escalated or gave no answer | the step passes | a stop for the agent, the reason a finding of that round |
| `capped` | the round cap | the gate runs again, its count cleared | a stop for the agent, its count cleared and the reason a finding |
| `edit` | a saga whose hash changed | the new hash is recorded | the question stays |
| `end` | `saga end` on an unfinished saga | the saga ends | the saga goes back to the stop it was at |
| `restore` | `saga restore` | the kept run comes back | nothing changes |

- After an Accept the run goes on: the session's waiting driver sees the answer and drives, and with no driver waiting the saga reads `running` with `next: run saga go`.
- Every Reject carries a reason, which reaches the agent: as a finding where the table says so, and otherwise as a `rejected: <reason>` line on the saga's block. `saga go --session` wakes the agent with it.
- Accepting a `capped` question never passes a check that fails, so a gate still opens only when its condition holds; to skip a check for good, the user has the agent edit the saga.
- A saga asks one question at a time. An `edit` or `end` raised while another question waits is asked first, `end` before `edit`, and once it is answered the older question returns only if the step that raised it is still there and still stopped.
- A run reaching a `user_review` step stops there at once, counting nothing.

The round cap is the saga config's `saga.round_cap`, a whole number of at least 1, or `DEFAULT_ROUND_CAP`, set in `crates/saga/src/main.rs`, when the file or the key is missing; any other value exits 2 with `cannot read <path>: saga.round_cap is not a whole number of at least 1`.

- A step's count rises by one on each failed check that answers the agent, one run by a `saga go` on that stop or after a builder ran, a fix's included, and on each review rejection. The first check of a step or fix the run has just reached counts nothing, since nobody has worked on it yet.
- The outcome that brings the count to the cap stops the run for the user with a `capped` question, whose title gives the last failure, instead of stopping it for the agent.
- The count clears when the step passes, when the user answers, and when the saga starts over.
- An `agent_review` step may hold `on_dirty = "<saga>"`, resolved as an include is, whose steps become that step's fixes; each fix must be a `command_succeed`, `file_exists`, `file_updated` or `agent_build` check, and the named saga may hold no `on_dirty` of its own, each otherwise exiting 2 at any command.
- A rejected review below the round cap always stops for the agent. When its step has `on_dirty` it stops on the first fix, showing the findings beside that fix's goal and check, and `saga go` runs that fix's gate, handing an `agent_build` fix to the builder with the findings. When a fix passes the run reaches the next one and runs its gate, stopping for the agent on the first that does not pass, and after the last it goes on to the next review.
- A review rejection that reaches the round cap starts no fix; when the user rejects that `capped` question, the agent's stop starts the fixes as any rejection does.
- A review step's round starts at 1 and rises by one on each rejection, by its reviewer or by the user, with or without `on_dirty`, stays when the step returns to its review, and clears when the step passes or the saga starts over, passing first recording a round above 1 as the step's round count; a `user_review` step the user rejects counts its rounds the same way.

### Reviews

- A run on an active agent review gate issues its one-time id, starts the reviewer the saga config names with the id in its brief on standard input, and waits for its printed answer, never printing the id.
- An `approve` passes the step and the run goes on; a `reject` stops the run for the agent with the findings, or for the user with a `capped` question when it reaches the round cap; an `escalate` stops it for the user with an `escalated` question; a review cancelled because the saga file changed during it counts nothing, and the run decides again.
- A review with no answer within `REVIEW_TIMEOUT`, set in `crates/saga/src/main.rs`, is rejected with `review timed out` and its reviewer stopped.
- A review outlives the run that started it: each reviewer runs in its own process group, writing its standard output to a file in saga's state folder rather than to a pipe, so a `saga go` that is killed, cut off by its harness or replaced by another driver leaves the reviewer running.
- The run that started a review holds a lock on a lease file in saga's state folder for as long as it runs, and each reviewer holds its own lease, inherited by its whole process group, so whether either is alive is read from whether its lease is still locked, never from a pid, which another PID namespace does not share.
- The next command that takes saga's lock after the run that started a review has gone takes the review over: while a reviewer still runs it leaves the review in flight, so a run meeting it waits on it as on any running gate, and once the reviewer has exited it reads the reviewer's verdict line from its output file and applies it as if the reviewer had answered the run that started it.
- Takeover accounts for each reviewer of a list on its own: one still running stays running, one gone with a verdict line records that ballot, and one gone without one records `escalate` with `the reviewer gave no answer`, sending no follow-up; the round applies one combined outcome, by the same rules as a live list, only once every reviewer is accounted for.
- `review interrupted` is kept for a round whose every reviewer is gone with no ballot at all: that next command rejects the round with it, counting one failure.
- Each reviewer runs under a wrapper of saga's own that stops its process group at `REVIEW_TIMEOUT`, first writing its own record, `<attempt>.<k>.timeout`, beside the reviewer's output file, which the reviewer never writes; takeover reads that record before the output, and it counts as that reviewer's `reject` with the finding `review timed out`, the round still waiting on every ballot, so a timeout never outranks another reviewer's escalation.
- A command taking a review over never stops a process group it found in saga's state; it reads only leases and files.
- A reviewer's lease still held past `REVIEW_TIMEOUT` plus `OUTPUT_GRACE` means its wrapper failed to stop it: takeover then records that reviewer's `reject` with `review timed out` without signaling it, so a held lease never waits forever.
- A check whose run died is rejected with `check interrupted` by the next command that takes the lock, counting one failure as any failed check does.
- That recovery stops a dead check's process group only while its runner's lease is still held, so processes it left behind after its runner exited, whose group id may belong to another process, are not stopped.
- `saga status` and the window's reads only inspect a saga: they never settle, take over or stop a running check or review, so reading a saga from another process or PID namespace never ends its work.
- A run meeting a gate of that step's entry already running elsewhere waits on it rather than starting another.

### Findings

- A reviewer's `reject` gives its findings, numbered from 1, each on one line, and a user's Reject gives its reason as one finding. Each stays open while the agent works on it.
- `saga go` closes every open finding of the round as it starts the next review, or asks the user again, so the next answer says what is still wrong. With `on_dirty` fixes they stay open through the fixes and close as the review after the last one starts.
- saga never claims a finding was fixed, since only the next review can say so: a closed finding reads `answered`.
- An agent that will not fix a finding, because a settled decision or a later step already answers it, writes why into `.saga/decisions.md`. Every review brief carries what the working agent claims is settled, worded as its claims for the reviewer to check, never as rulings: each line of `.saga/decisions.md`, when that file exists, under `Decisions the working agent copied from PLAN.md, which you check against PLAN.md before relying on them:`; a `.saga/decisions.md` that exists but cannot be read stops the run with `cannot read .saga/decisions.md: <reason>` before issuing any id, counting nothing, so no reviewer runs without the decisions it was promised.
- `saga status` prints one `finding: <k>. <text>` line per open finding after the check, and `saga status --steps` lists them under the active step after any fix lines, each indented six spaces, labeled `open` or `answered` padded to eight characters, then a space, `<k>. ` and the finding.
- Findings are kept by round: the findings a rejected review gives belong to that review's round, so the first rejection's findings are round 1's while `saga status` already prints `round 2`. When the next review ends the round, or the step passes, that set stays with the step in the state, cleared only when the saga starts over or an edit removes the step.
- Kept rounds are a record and never change, and only the live findings of the round under way decide anything.
- `saga status --steps` lists a step's kept rounds under it, then on the active step its live findings, each set headed by a line `    round <k>` indented four spaces, the heading printed even when a step has one round, a round with no findings headed alone once its reviewers approved it or an escalation stopped it, and nothing printed for a step whose review never ended a round. On the first rejection of step 9 it prints:

  ```text
    active  9. Review the tests (round 2)
      round 1
        open     1. src/window.rs:3748 asserts only the command
  ```

  and once a later review is clean and the step passes:

  ```text
    passed  9. Review the tests (2 rounds)
      round 1
        answered 1. src/window.rs:3748 asserts only the command
  ```
- saga records each round's reviewers, their names and models in list order as the head lines name them, with the round when its review is issued, and `saga status --steps` prints them on the round's heading, `    round <k> / <name> (<model>), <name>`, or `    round <k> / user` for one the user rejected, a round the reviewers approved or one an escalation stopped keeping its heading even with no finding, so the window draws its `no findings` row under it; under each kept round, after its findings, it prints each fix that ran in answer to that round, `      done     <goal>` for a fix that passed and `      stopped  <goal>` for one the round left unfinished, a round whose review approved or reached its cap listing none, while the live round prints its fixes as `done`, `active` or `locked`.
- The window shows the findings indented under their step, the active one and every passed one alike, each with its own state icon, an open circle for an open finding and a check for an answered one, each round's under a muted `round <k>` label in the same checklist, always shown, with that round's tokens beside the label and the row's right column holding only its gate, as `.saga/design/stacked-meta.png` draws, so a review with findings reads as issues being answered, and a passed step shows how it got through review.
- Each round label in the step list reads as `saga status --steps` heads the round, `round <k> / <reviewers>`, its findings under it, then the fixes that ran in answer to it, placed as `.saga/design/round-rows.png` draws and colored as `.saga/design/round-rows.md` lists: answered findings in the passed green, the fixes the agent ran in blue, a done fix with its check and the running fix with the active step's spinner, so the agent's work on the findings reads apart from what passed, and a fix not yet started muted; a round whose review gave no finding shows a row `no findings` under its label, with the passed check and in the passed green as an answered finding draws, as `.saga/design/no-findings-row.png` draws, worked out by the window from the round having no finding, never asked of the reviewer, its token count staying beside the label.

### `saga status`

- `saga status [--saga <name>] [--session <id>]` prints a short block for each started saga, or the one `--saga` names, sorted by name with one blank line between, writing nothing and starting nothing:
  - its first line, one of `<Name>: running step <n> of <total>`, `<Name>: stopped at step <n> of <total>, for the agent`, `<Name>: stopped at step <n> of <total>, for the user`, `<Name>: paused at step <n> of <total>` or `<Name>: complete`, with `, fix <k> of <m>` after the total while on a fix and then `, round <k>` past the first round, a saga that has not begun reading `<Name>: waits for the user to begin it`;
  - `running: check`, `running: build` or `running: review` while a gate runs, followed by ` (pauses after it)` once `saga stop` was given;
  - `stop: <what>` on a stop: `check failed: <reason>`, `build failed: <reason>`, `review rejected`, `rejected by the user`, `entry <id> needs <name>, which has not passed`, or for a question its kind and title, as `sign-off: <goal>`;
  - `id: <id>` on a stop for the user, then each line of the question's `detail` indented two spaces, then `rejected: <reason>` when the user rejected this question and it still stands;
  - `goal:` and `check:` of the active step or fix, when there is one, and one `finding: <k>. <text>` line per open finding;
  - the hint block.
- It exits 0 once every saga it covers is complete, 1 while any is running, paused or stopped for the agent, 3 when what is left waits for the user, and 2 with no saga started.
- `saga status --list` prints one line per started saga, sorted by name, `<name> <state> run <id>`, `<state>` one of the five states [Rules every command shares](#rules-every-command-shares) lists and `<id>` the number `start` gives each run, new at every start, and exits 0, printing nothing with no saga started. It leaves out a started saga whose file is gone or declares no `version` or another one, and one whose state cannot be read is left out too, so no one saga stops the listing of the rest.
- `saga status --steps [--saga <name>]` lists every step of the sagas it covers, headed by the saga's name, as passed, active or locked, padded to seven characters:
  - an agent step's line ends ` (round <k>)` while it is active past its first round and ` (<k> rounds)` once passed after more than one, as a rejected `user_review` step's does, and any step whose goal itself ends like one of these always ends with one, ` (round 1)` or ` (1 rounds)` included, so a reader taking off one suffix keeps the whole goal;
  - under the active step while on a fix, one line per fix, indented four spaces, labeled `done`, `active` or `locked`, padded to eight characters, then a space and the fix's goal;
  - under a stopped step, `    stop     <what>`, as the short block words it, and `    asks     <kind> <id>` when it waits for the user;
  - each labeled chapter is headed by a line `chapter <k>: <label>`, `<k>` its chapter number, and followed, when its entry writes a nonempty `needs`, by a line `    needs <m>, <j>` indented four spaces naming each needed entry in the order written, by the number of the chapter it sits in, or by `id:` and its written id when it sits before any labeled chapter, as `needs 3, id:setup`, and by no line for an entry with no written `needs` or `needs = []`;
  - a chapter whose first step has become active is also followed, right after its `chapter` line, by `    began <epoch ms>`, the time that happened, kept by the chapter's entry id so an edit elsewhere never moves it;
  - each milestone's chapters are preceded by a line `milestone <k>: <label>`, `<k>` its number among the saga's milestones;
  - a saga that has not begun has every step locked;
  - it exits as the short form does.
- `saga status [--saga <name>] --marks` prints one line per step of every saga it covers, the saga's name, a space, the step's number, a space, and its gate's name, `command_succeed`, `file_exists`, `file_updated`, `file_sections`, `agent_review`, `agent_build` or `user_review`, and exits as `saga status` does.
- `saga status --saga <name> --screens <n>` prints, in place of the usual listing, the absolute path of each `.png` file directly in `.saga/design/` or `.saga/screens/` whose modification time is at or after the time step `<n>`'s chapter began, the `began <epoch ms>` time `saga status` prints under its chapter line, and before the earlier of the time the next chapter to begin after it began and the time the user's Accept passed step `<n>`, as the state records for each step the user passes, so each sign-off of a chapter keeps the pictures it showed, one per line in path order, so a design comes before a capture, and exits 0, printing nothing when the chapter has not begun, both folders are missing, or neither holds such a file; a step `<n>` the saga does not hold exits 2 with `<name> holds no step <n>`, a `--screens` without `--saga` or without a whole number after it exits 2 with the usage, and it takes no other flag.
- When the user's Accept passes a step, saga copies each picture `--screens` lists for it into `signed/<saga>/<run>/<time>/` of saga's state folder for the project, keeping `design/` and `screens/` apart, `<time>` the epoch ms the sign-off passed; from then on `--screens` prints only those copies, in path order, and nothing when none was kept, never reading `.saga/design/` and `.saga/screens/` for that step again, so a picture written again under the same name never changes what the step's sign-off showed. Each copy is written under a hidden temporary name and renamed into place once whole, so an unfinished copy is never listed; a picture saga cannot copy adds one `warning:` line to stderr and the rest are copied, and starting the saga again removes its copies.
- `saga status --preview <saga>` prints the steps a start would lay down, before anything starts: its argument resolves as `saga start` resolves one, every include is spliced, and it prints the listing `saga status --steps` prints for a saga waiting to begin, its `chapter`, `milestone`, `needs` and step lines with every step `locked` and numbered as a start would number it, then each `warning:` line `saga lint` would print for the same file.
- `saga status --preview` needs no started saga, takes no lock, makes no request and writes nothing, exiting 0; a missing or invalid saga file exits 2 with the refusal `saga start` gives for it.
- `saga status --preview --marks <saga>` prints each step's gate as `saga status --marks` does, and `saga status --preview --inputs <saga>` the paths `saga status --inputs` would, the saga file, each included chapter in splice order and both config files, exiting 2 with the splice error after listing a missing include; `--preview` with no argument, more than one, or any other flag exits 2 with the usage.
- Every other flag of `saga status` stands alone but for `--saga` and what its own line names; any other pairing exits 2 with the usage.

### `saga issues`

- `saga.hooks.issues` in the saga config names a command that prints the project's backlog, run through `sh -c` in the project folder as `hooks.review` is, so the project chooses its tracker, as `tk query` piped through a `jq` filter, or `gh issue list --json` through one; saga names no tracker and reads no tracker's files.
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
- With no `saga.hooks.issues` set, `saga issues` prints the one line `issues off` and exits 0, running nothing, so a project without a backlog shows no issue sidebar; a `hooks.issues` that is not a string, or holds only whitespace, exits 2 with `cannot read <path>: saga.hooks.issues is not a command`.
- A command that exits non-zero exits 2 with `saga.hooks.issues exited <code>: <first line of its stderr>`, output that is not UTF-8 exits 2 with `saga.hooks.issues printed text that is not UTF-8`, a line that is not such an object exits 2 with `saga.hooks.issues line <n> is not an issue: <reason>`, `<n>` counting from 1, and a command still running after `ISSUES_TIMEOUT`, in `crates/saga/src/commands/issues.rs`, is stopped with its process group and exits 2 with `saga.hooks.issues timed out`; each prints no issue, so the window keeps the backlog it last read.
- `saga.hooks.issues` runs as configured, the window running it as it reads the project; with no saga started it prints `issues off` and runs nothing.

### `saga end`
- `saga end [--run <id>] --reason <text> <name>` finishes a saga for good, always a whole one: it ends a complete saga whose hash matches at once, prints `ended <name>` and exits 0; it exits 2 when no saga of that name is started, without `--reason`, and with a reason holding a newline or other control character, since the reason is shown on one line.
- Ending any other saga, running, stopped, paused, not yet begun, complete with an edit not yet accepted, or broken, is the user's decision: `saga end` asks an `end` question, prints `end of <name> waits for the user` and exits 3, and the window shows END REQUESTED with the reason and End and Keep buttons on the saga's row, the question showing even for a saga the window otherwise hides as broken.
- End runs `saga accept --id <id>` on the `end` question, which prints `ended <name>` and exits 0, or exits 2 as stale when the saga's run changed since the request was written; a later end of the same saga replaces it, so a press on the old one exits 2 as stale.
- `saga end` exits 2 with `a check of step <n> is running; wait for it to finish`, or `a review of step <n>` or `a build of step <n>`, while that gate of the saga runs, and with `a check or review of <name> is running; wait for it to finish` on a saga whose state does not parse.
- Only once the user's End is pressed, or the end needs none, and before anything is removed, it writes `.saga/ended/<op>.toml`, holding the operation id, saga, run (`unknown` for a state that does not parse), reason, time and `done = false`; an end whose record cannot be written exits 2 and removes nothing. Once the run is kept and its requests and runners are gone it rewrites the record with `done = true`.
- Every command that takes the lock first finishes any record still `done = false`, and only while the saga's state is absent or is the one the record names; it never touches another run.
- Keep runs `saga reject --id <id> <reason>`, which removes the question, prints `kept <name>` and exits 0, leaving the saga at the stop it was at, the reason shown to the agent.
- Ending keeps the run rather than deleting it: it moves the saga's state and history into `.saga/completed/<name>-<run>/` as `state.toml` and `history.log`, copies the saga file it was started from as `saga.toml` and each chapter it reads, its includes and `on_dirty` chapters alike, through nested includes, under `includes/` at the path the loader read it from, as `includes/chapters/step.toml` for `saga = "step"`, with a leading `/` written `@root/`, each `..` written `@up` and a folder or file of its own starting with `@` given one more `@`, so two includes never share a copy; a history log that exists but cannot be read exits 2 and leaves the run where it was, and writes `kept.toml` holding `saga`, `run`, `ended`, `reason`, `time`, `missing` and `[chapters]`, the last mapping each chapter name the saga reads by name to the kept path of the file that name resolves to at the end, resolved as every command resolves it then: as `check = "includes/.saga/chapters/check.toml"`, where `ended` is `completed` for a complete saga whose hash matched and `stopped` for any other; every kept file is made read-only.
- Ending builds the kept folder first as `.saga/completed/.<name>-<run>.partial/` and renames it into place only once every file is written, so `.saga/completed/<name>-<run>/` existing means the copy is whole; only then are the run's state and history removed.
- An end whose kept folder cannot be written exits 2 naming the path and leaves the run where it was; finishing a cut-off end deletes any `.partial` folder and builds it again from the run, which is still in place, and skips the copy when the finished folder is already there.
- Ending a broken saga keeps whatever can still be read: a state that does not parse is kept byte for byte in `.saga/completed/<name>-unknown-<id>/`, `<id>` 16 random hex digits it writes into its record before copying and reuses only when finishing that same record, so two broken runs of one saga keep apart whatever their bytes, and a saga file or included chapter that is missing or unreadable is left out and named in `kept.toml` under `missing`, so a broken saga always ends; a chapter name found nowhere or in both `chapters/` and `.saga/chapters/` is named under `missing` with its reason, as `check (in both chapters/ and .saga/chapters/)`, gets no `[chapters]` entry, and saga copies every other chapter it can read.
- A kept saga is out of `saga status` and every other command, which read only `.saga/state/`, so `saga start <name>` starts a fresh run beside it.
- An ended saga's tab closes, as the saga leaves `saga status --list`; its reason stays in its record under `.saga/ended/` and in its `kept.toml`.
- `saga restore [--run <id>] <name>` asks to bring a kept run back, the newest kept folder of `<name>` by its `kept.toml` time, or the newest of the run `--run` names, which is always the user's decision, since it returns work the user ended: it writes a restore request, replacing any earlier one of the saga, prints `restore of <name> run <id> waits for the user` and exits 3.
- `saga restore` exits 2 with `<name> is started; end it before restoring a run` while a run of that name is started, `<name> has no kept run` or `<name> has no kept run <id>` when none matches, and `run <id> of <name> was kept broken, so it cannot be restored` for an `unknown` run, asking for nothing in each case.
- Restore runs `saga accept --id <id>` on the `restore` question, which copies the kept `state.toml` and `history.log` back into `.saga/state/` and `.saga/history/`, leaving the kept folder as it was, prints `restored <name> run <id>` and exits 0, or exits 2 as stale when a run of that name started since or the kept state changed; Leave runs `saga reject --id <id> <reason>` and restores nothing.
- A restored run ended again is kept beside its earlier copies as `.saga/completed/<name>-<run>-<n>/`, `<n>` the first free number from 2, so its new progress is kept and no earlier copy is overwritten.
- A restored run comes back as it was ended, its passed steps passed, its stop and any question kept; a saga file changed since its end waits for the user's Accept, as any change to passed work does.
- A restore request of a saga with no tab shows in the window's requests strip as `restore <name> run <id>` with Leave and Restore, each running its command at the click as a strip row's Accept and Reject do for its one request, while the sign-off dialog opens by itself for a restore request that arrives after the window's first read.
- `saga end --run <id>` acts only on run `<id>`, the id `saga status --list` printed, and otherwise exits 2 with `<name> was restarted since run <id>; it acts on no other run`, ending nothing; a request is bound to its run, so a press after a restart exits 2 as stale.
### `saga accept` and `saga reject`

- `saga accept [--id <id>]` and `saga reject [--id <id>] <reason>` answer the question a saga asks the user, as the window's buttons run them; the agent never runs them, as Prevention states.
- The window always passes the id it drew, so a press never answers a newer question. Without `--id` they answer the one question waiting in the project, and with several exit 2 with `several sagas wait for the user: name one with --id`, then one line for each, `<id> <name>: <kind>: <title>`.
- Each takes saga's lock, does what the table in [Stops](#stops) states in one state write, removes the request file and exits 0, never running a gate itself, so a press returns at once. An end writes its record first, so an answer cut off anywhere finishes at the next command without acting twice.
- `saga accept` prints `begun <name>`, `passed step <n>` for a `sign-off` or `escalated` question, `step <n> runs again` for a `capped` one, `accepted the saga`, `ended <name>` or `restored <name> run <id>`, then the saga's block.
- `saga reject` prints `rejected step <n>: <reason>` for a question that names a step, and otherwise `not begun <name>`, `kept the refusal`, `kept <name>` or `left <name> run <id>`, then the saga's block.
- An edit that breaks the run, one Editing a saga refuses, or one placing unfinished work before passed or active work, makes `accept` exit 2 naming what to fix, with nothing written.
- The reason is one line: a missing or blank one exits 2 with `a reject needs its reason`, and one holding a newline or other control character with `a reject reason must be one line with no control characters`.
- With nothing waiting both exit 2 with `nothing waits for the user`, and with an id whose question has gone, with `request <id> is stale: the window shows the current one`.

### `saga lint`

- `saga lint <saga>` reads a saga as `saga start` would, its argument resolved the same way and its includes spliced in, and warns on each step or fix whose check an empty or untouched file would pass, needing no started saga, never running a check, and writing nothing; when a saga of that name was started from the same file, it leaves out each step its run has passed, since a passed step can no longer be edited.
- It reads a `command_succeed` or `agent_build` check's `run` as text split on whitespace into words, each word's surrounding single or double quotes removed and a trailing `;` dropped from the last, and judges three forms weak, each only when `run` does not start with `!`, since a negated check inverts what an empty file gives:
  - a `file_exists` check, any `path`;
  - a `file_sections` check, any `path` and `sections`;
  - a freshness test, a `run` whose words are exactly `test <path> -nt <other>` or `[ <path> -nt <other> ]`, nothing before or after;
  - a line count, a `run` whose text holds `wc -l` followed by the end, whitespace or a character that is not a letter, digit or `-`, matched on the text before any word split, so a pipeline, a redirect and a command substitution such as `$(ls out | wc -l)` match alike, on a check with no `output` or `output = "0"`, since any other `output` refuses what an empty file prints.
- Each warning is one line on standard output, `warning: step <n>: <reason>; <suggestion>`, `<n>` numbered as `saga status` numbers steps and a fix written `step <n> fix <k>`, in step order with a step's fixes right after it, any newline in a path written as a space:
  - a `file_exists` check: `an empty file at <path> passes; check what it must hold, such as grep -q '<text>' <path>`;
  - a `file_sections` check: `headings alone in <path> pass; review what each section says, such as an agent_review step after it`;
  - a freshness test: `touching <path> passes; check what was written, such as grep -q '<text>' <path> beside the -nt test`;
  - a line count: `a count of lines passes on files with nothing in them; count what they must hold, such as grep -c '<text>'`.
- `saga lint` exits 0 when no check is weak and 1 after every warning when any is, either way ending with its hint block, `hint: saga lint names checks an empty or untouched file would pass; strengthen each in the saga file before starting it` then the shared `skill:` line; it exits 2 with the shared refusal hint block when the saga file is missing or invalid, as `start` would.
- On a saga started from the same file, `saga lint` also checks the file against the run's state with the checker every command uses, and prints, after the warnings, one line `error: <refusal>` for every entry the file breaks, `<refusal>` the text any command would exit 2 with for it, as `error: entry c12 has begun, so c9 cannot go before it: put c9 after it`: a passed or active entry placed after unfinished work, steps appended to a passed entry once a later one has begun, an edit to the steps of the entry being worked that Editing a saga refuses, and a saga whose hash no longer matches, which the user's Accept settles rather than an edit; a removed entry is no error, since an edit may remove any.
- When any `error:` line printed, `saga lint` exits 2, ahead of the exit 1 for a weak check, ending with the same hint block; it still writes nothing, takes no lock, makes no request and finishes no cut-off decision, so a changed saga is named but asks for no Accept.
- Run `saga lint <saga>` after every hand edit of a started saga's file, before any other command, and put back each break it names, or stop for the user's Accept on a changed saga.
- `saga lint` with no argument or more than one exits 2 with the usage.
- Other forms that count files or test freshness, such as `test "$(ls out | wc -l)" -gt 0` beside other words, are warned on only when they hold `wc -l`; any other is left to review.

### Releases

- The release workflow runs on each push to `main` and on a manual dispatch, and its release job runs only once the checks of `check.yaml` pass, so a run whose checks fail publishes nothing.
- The release job runs cadence, `go run github.com/whaaaley/cadence@v0.2.17 release`, which tags and publishes the release on the commit the checks ran on, numbered from the Conventional Commits since the newest `vX.Y.Z` tag: before 1.0.0 a `feat` or a breaking change raises the minor version and anything else the patch.
- The archive job builds both binaries with `SAGA_VERSION` set to the tag the release job made, so each prints that tag for `--version`, as `saga --version` states; `Cargo.toml` keeps its workspace version, and no commit bumps it.
- `scripts/ci/archive.sh` builds the archive in a Debian 12 container, so it runs wherever glibc is 2.36 or newer, then starts both binaries with `--version` in a clean Debian 12 and a clean Debian stable container, each holding only the libraries Install names, and fails before anything is uploaded when either does not start or prints another version.
- A tag is never moved or reused, and a rerun of a released commit prints the same tag and publishes nothing new, so the release workflow never cancels a run in progress, since a run cut short between the tag and the release would leave a tag with no release.
- Each commit message is checked by the `commit-msg` hook in `.hooks/`: one Conventional Commits subject line of at most 72 characters, with no `Co-Authored-By`, generated-by or session lines.
- The release job hands its tag to the archive job, which checks out that tag, builds and starts `saga` and `saga-window`, and uploads `saga-linux-x86_64.tar.gz` to the release, skipping an archive already uploaded and replacing one left half uploaded, so a rerun finishes the release and a binary and its release never name different tags.

### Session-owned sagas
A started saga may belong to one agent session, so a session's hooks drive and wake it on its own sagas alone; ownership routes work between sessions and is no security, so it carries no lease, key or takeover.
- Each saga's owner is the one line `owners/<saga>` in saga's state folder for the project, holding a session id; a saga without one is unowned, and starting or ending a saga removes it.
- `saga start --session <id> <saga>` starts the saga owned by `<id>`; without `--session` it starts unowned.
- `saga go --session <id>` first claims every unowned started saga for `<id>`, then drives the sagas `<id>` owns, skipping every saga another session owns and printing nothing about it.
- The runner checks ownership where it decides each gate: under the store lock that decides and issues the next gate, it reads the saga's owner, and when another session now owns it, issues nothing and the driver skips the saga, so a claim stops the former owner before its next gate while a gate it already issued runs to its end.
- A press wakes `saga go --session <id>` only when it acted on a saga that driver drives, its own or an unowned one, the saga read from the press by `Press::saga` in `saga_format::stream`: `restore <saga> run <id>` for a restore, and a title opening `<saga>: ` for every other saga request; a press on another session's saga is read past without waking, and a saga press naming no saga wakes every driver.
- `saga status --session <id>` prints the blocks bare `saga status` prints for the sagas `<id>` owns and the unowned ones, then one line `owned by <owner>: <name>` per saga another session owns, sorted by name, followed by `next: saga go --saga <name> --session <id> to take it` when any is listed, naming the saga when only one is.
- An owned saga changes hands only by `saga go --saga <name> --session <id>`, which takes the store lock, writes `<id>` as `<name>`'s owner by rename whatever owned it, so two never interleave, then drives that saga alone to its next stop and exits as `saga go --saga <name>` does, answering its stop for the agent and lifting a pause as that does, never waiting on the user and leaving the session's driver as it is; no started saga `<name>` exits 2 with `no saga named <name> is started`.
- A resumed session with a new id takes its sagas back that way, as its `saga status --session` names them.
- `--session` on `start` and `status` takes letters, digits and dashes, any other id exiting 2 with `--session takes an id of letters, digits and dashes`, as on `go`.
- `saga status` without `--session` and the window show every saga whoever owns it, since ownership filters only what a session drives and wakes on.
### The press stream
- The window appends one line per press, and per dismissal of a request's dialog, to the project's press stream, `presses.log` in saga's state folder for the project, once the tool's command exits: `<epoch ms>\t<tool>\t<request id>\t<kind>\t<title>\t<answer>\t<outcome>`, the outcome `acted`, `stale`, `dismissed` or `failed: <reason>`, every tab, carriage return or newline inside a field written as a space, so each line holds seven fields; the window is the stream's only writer, and saga reads no other tool's files; the window's writer and `saga go --session`'s reader share one codec, `saga_format::stream`'s `Line` for `Press`.
- A press the window makes for the user under `saga-window.auto_accept` writes its line like any other, its answer `auto-accept`, so the stream shows which presses no one made, and `saga go --session` names it as it names any press.
- The window writes each line with one append, creating `presses.log` and its folder when missing, for every press it runs, Accept, Reject and every other answer word, a strip row's, a dialog's, a stopped step's and a batch's alike, one line per request a batch presses; a dismissal is a request's sign-off dialog closed with Esc or its close button without a press, its answer `dismiss`; a press whose tool exits 0 is `acted`, one exiting 2 with a stale-request refusal is `stale`, and any other exit, or a tool that cannot start, is `failed: <first line of its stderr>`.
- A line the window cannot write adds one line to its stderr starting `warning: ` and changes nothing else, the press keeping its outcome.
- `saga go --session` reads the press stream past its cursor, the byte offset it has read up to, moving the cursor past each complete line it reads, and when it wakes the agent after a press it prints, above the stop or the saga's block, `the user pressed <answer> on the <kind> request of <tool>: <title>`, or the reject's own first line as [`saga go`](#saga-go) states, for the last such line, followed by `, which was stale`, `, which was dismissed` or `, which failed: <reason>` when the outcome is not `acted`; a `stale`, `dismissed` or `failed` line alone wakes nothing, and a line with any other count of fields is skipped with one `warning: ` line on stderr.


### `saga window`
- `saga window [--all] [-C <dir>]... [<project>...]` opens the window described below, on the given projects alone, as Window states.
- `saga-window [-C <dir>]... --tab <saga> [--show <row>] [<project>...]` opens on the tab of the started saga `<saga>` in the first project listing it, and, with `--show`, places `<row>` just below the list's top fade once its first read draws, so it draws at full strength, `<row>` being a step number, `chapter:<k>` or `milestone:<k>`, numbered as `saga status` prints them; the list then stays where it was placed, never gliding to the active step on a refresh, so a screenshot taken after the first draw shows that row.
- A window opened with `--tab` checks the tab and row through the CLI before it opens, reopens that tab when it was closed, and neither sends its projects to a window already running nor listens for another's, so it always opens itself on what it was asked to show.
- `--tab` naming no started saga, a `--show` row the saga does not hold, a `--show` without `--tab` or of any other form, and a flag without its value exit 2 before the window opens, with `no started saga <saga>`, `<saga> holds no <row>` or the usage.
- `saga window --preview <saga>` shows a saga before it starts, as `.saga/design/preview-tab.png` draws: the project is the current directory, where it resolves `<saga>` as `saga status --preview` does, `<name>` being the saga's name as `saga start` would give it, the file stem of the file it resolves to; it sends the preview, the project and the saga argument, first to the `--all` window's socket, `$XDG_RUNTIME_DIR/saga-window.sock`, then to the socket of a window opened on the current project alone, `saga-window-<hash>.sock` for that one-project set, and the first window that answers adds the project to its list when it lacks it, opens one more tab, `preview: <name>`, for that project and shows it, or only shows it when that preview is already open, while the command exits 0; a window opened on another set of projects, the current one among them, has another socket and is not asked; when neither socket answers, a new window opens on the current project alone, listening on that project's socket as `saga window` there would, with its usual tabs and the preview tab shown first.
- The preview tab reads `saga status --preview <saga>` for the listing and warnings, `saga status --preview --marks <saga>` for each step's gate and `saga status --preview --inputs <saga>` for the files it watches, in the project, and rereads whenever one of those files changes; while `--inputs` exits 2 it watches every path it printed and every folder a name resolves in, the project's `sagas/`, `.saga/sagas/`, `chapters/` and `.saga/chapters/`, the global config's `sagas/` and `chapters/`, and the argument's own folder when it is a path, so creating or fixing a file there rereads it.
- Its header reads `PREVIEW / <n> STEPS / <k> WEAK CHECKS / NOTHING STARTED`, `STEP` and `CHECK` when the count is 1, the saga's TOML name as its title and `PREVIEW` where a started saga shows its state, over an empty progress bar; its steps draw as a waiting saga's do, every one locked and numbered as a start would number them, with its gate, under its chapter and milestone headings, and each step a `warning:` line names, a `step <n> fix <k>` warning under step `<n>`, draws that warning's reason under its goal in amber after the warning icon.
- A saga `saga status --preview` refuses draws the tab with the refusal alone, as a started saga saga refuses to read draws, and the tab stays open, so fixing the file brings the steps back.
- Its status bar reads `preview: nothing is started; edit <path> and this tab rereads`, `<path>` the saga file relative to the project; it draws no Begin, Accept or Reject, no agent output sidebar or its toggle, no band and raises no toast, so nothing on it presses anything.
- On the preview tab the step keys select nothing, since every row is locked, and Ctrl+G does nothing, as it has no active step; Ctrl+W closes it, Ctrl+H and Ctrl+L reach it as any tab, Ctrl+P's switcher does not list it, and it is never saved in `tabs.toml`, so the next launch without `--preview` does not reopen it.
- With raw mode on, the preview tab's left column shows, under a muted `SAGA STATUS` label, the `saga status --preview <saga>` output exactly as printed, its warnings or its refusal included, in JetBrains Mono, and no `RUN OUTPUT`, since nothing has run; the `RAW` toggle stays in its status bar, on the refusal view too, as on any tab.
- `--preview` with no saga, given twice, or with `--tab`, `--show`, `--all`, `-C` or a project exits 2 with the usage before the window opens, since the preview's project is the current directory.
- `scripts/screens <name> --tab <saga> --show <row>` launches a test `saga-window` with those flags on its own runtime folder, under a config of its own that sets `shortcuts_on_start = false` so no shortcuts dialog covers the capture, so the user's window is never replaced, captures its output with `grim` once the window prints `shown <row>` on standard output, which it does once the row sits in view after its first read draws, writes `.saga/screens/<name>.png`, and closes the test window and its display, pressing no key and moving no focus or workspace; it exits 2 with the window's refusal when the flags are refused, and with `the window never showed <row>` when no such line comes within `SCREENS_WAIT` seconds, `120` when unset, since a debug build's first read of a large project takes most of a minute, capturing nothing either way.
### Window preview
`saga-window-preview`, built beside `saga-window`, shows each of the window's components in every state it can take, on made-up sagas in the shapes `saga` prints, so a design is judged without a running saga in that state.
- `saga-window-preview [<component>]` opens on the component named, or the first, its list at the left choosing another by a click or the arrow keys; a name it does not hold exits 2, and `--list` prints every name.
- It draws through the window's own component functions and palette, never a copy, and its tests fail when a component file has no page, when a color is written outside `crates/saga_window/src/style.rs`, when a mix of two colors is not the mix the Palette page says, or when one of that file's colors is missing from the Palette page.
- `scripts/dev/preview [<component>]` opens it and keeps it current, building a release binary at low priority on each change to the window's sources and restarting the open preview on the component it showed, while a failed build keeps the last one open.
- `scripts/dev/preview-screens [<component>...]` writes `.saga/screens/<component>.png` for each component named, or every one, from a headless display of its own, so the user's screen is never touched, and with none named also `component-list.png`, the last component opened in a window too short for the list; it needs `sway` and `grim`.
- Its Stress pages hold a saga of 2,000 steps, a run log of about 110,000 lines, the same log in the raw view and a backlog of 2,000 issues, each several times the largest real one, one page for each and one for the saga and the log at once, with a button that scrolls them end to end, one that adds lines to the log as a running check does, and a line saying how long a frame took to draw and how many were drawn a second over the last two seconds; the preview draws at the display's full rate even without focus, where `saga-window` falls to 30 frames a second, as gpui holds an unfocused window.
- `saga-window-preview --measure <component> <seconds>` scrolls a Stress page that long, prints the middle, 95th percentile and worst time a frame took, and quits; `scripts/dev/preview-stress [<component>...]` runs it on each Stress page from a release build in a headless display of its own, which needs `sway`.
To have an agent see a saga through:
1. Copy the chapters and sagas you want from the saga-library repository into the project or `~/.config/saga/`, `scripts/check` into the project, filled in for it, and `scripts/review` into `~/.config/saga/scripts/`, setting `hooks.review = "sh scripts/review"` in the global config, so every project runs the same reviewer; a project that needs its own copies `scripts/review` into its tree and sets `hooks.review = "sh scripts/review"` in its `.saga/config.toml`, which overrides the global one.
2. Run `saga start <saga>`, and once the plan is settled press Begin in the window.
3. Set the harness to run `saga go --session <id>` in the background each time the agent stops, waking the agent when it exits 2; in Claude Code the hooks below do this.
4. The agent works the step `saga status` prints and runs `saga go`; the run checks it, goes on through every gate that passes, and stops when the agent or the user has something to answer. The Stop hook carries on from the user's answers while the agent sleeps, and wakes it only with a stop it answers.
## Window
`saga window [<project>...]`, or `saga-window` directly, opens a window that shows the saga running in each project, every path resolved from the current directory and the current directory itself when none is given, as an agent works it.
- A window shows the projects it was opened on and no others, so `saga window` run in a repository shows that repository's sagas alone, however many other projects run sagas.
- `-C <dir>` names a project as `make -C` and `git -C` name a folder, the same as giving `<dir>` bare, so `saga window -C ~/work/tooling/saga` opens that repository's window from anywhere; `-C` may repeat, and one without its folder exits 2 with the usage.
- `--all` opens the one window for every project the registry lists, beside any given, as below.
- It reads a project when the project joins and whenever a file it watches for that project changes, running `saga status --list` there, then `saga status --steps --saga <name>` and `saga status --saga <name>` for each saga listed, off the window's own thread, and draws what they print; with nothing changing it runs no command at all.
- A read of several projects reads each project on its own thread at once, and draws each project's tabs as soon as its own read ends, so one slow project never holds back another's tabs.
- The window's first read since it opened counts reads, not projects: each project's `saga status --list` and each saga it lists' first `saga status --steps` is one read, started as the list naming it lands, so the total grows as lists land, and a read that fails, exits 2 or times out counts as done, so no refusal leaves the count short.
- While no tab is drawn and any read of that first read is still running, the window shows, centered in its body, a bar 240 pixels wide and 4 high on the palette's `LINE` track, filled in `BLUE` to the share of reads done, with `reading <k> of <n>` in the muted color under it, `<k>` the reads done and `<n>` those started so far, as `.saga/design/loading-progress.png` draws on its left; the first tab of any kind, a usable saga or a problem tab showing a refusal or a missing saga, replaces the bar as soon as its project's reads land, and `no saga is started` shows only once every read is done and no project lists a saga.
- Once a tab is drawn and while any read of that first read is still running, the centered bar being gone, the tab bar's right end shows a small spinner and `reading <m> more`, `<m>` the reads left, as the same file draws in its middle, gone once the last read ends; a later read of a changed project shows neither the bar nor the spinner.
- A project whose read fails counts as read, its refusal showing as before.
- It watches, through one inotify descriptor read by one thread, for each project: `.saga/`, `.saga/state/`, `.saga/history/` and `.saga/agents/`; saga's unlock folder for the project, every tool's requests among it; and every path `saga status --saga <name> --inputs` prints for each listed saga, each through a watch on its folder that notes only that file's name; and once for the window, the registry's folder and the folder holding the window's own executable.
- Changes are gathered for `WATCH_SETTLE`, a short constant in `crates/saga_window/src/watch.rs`, so one command's several writes cause one read, never longer than `WATCH_SETTLE_LIMIT` after the first change, in the same file, so a gate printing without pause streams into the run log as it prints rather than waiting for its output to stop, and only the projects whose watched files changed are read; a kernel queue overflow reads every project.
- A watched folder that does not exist yet is watched through its nearest existing parent, and one deleted, renamed or replaced falls back to its nearest existing parent until it appears again; each new watch is followed by one read of its project, so a change made while the watch was missing is never lost.
- A folder whose watch cannot be placed, as when the user's inotify watches run out, adds one line to stderr starting `warning: ` naming it, and every project reading it is read every `UNWATCHED_REREAD`, in `crates/saga_window/src/watch.rs`, with the watch retried each time, so a saga started there still shows.
- The window reruns `--inputs` for a saga each time it reads that saga: a list it exits 0 after replaces that saga's input watches, while a list it exits 2 after adds watches for every path listed and keeps the earlier ones, so a file a saga newly includes is watched from the read that first sees the include, and a missing include is read once it is created.
- It draws only what the CLI reports, reading no saga's state or file itself beyond each started saga's declared version and its history log, and parses only these lines:
  - `saga status --list`: one line per saga, its name, a space, `running`, `agent`, `user`, `paused` or `complete`, a space, and `run <id>`.
  - `saga status --saga <name>`: the saga's short block, as [`saga status`](#saga-status) states, its first line, then its `running: `, `stop: `, `id: `, indented detail, `rejected: `, `goal: `, `check: `, `finding: ` and `next: ` lines, or the single line `<Name>: complete`.
  - `saga status --steps --saga <name>`: a first line holding the saga's name, then one line per step of two spaces, its label `passed`, `active` or `locked` padded to seven characters, a space, `<n>. ` and its goal, ending ` (round <k>)` or ` (<k> rounds)` as above, the fix, `stop` and `asks` lines under the active step, each labeled chapter's steps preceded by an unindented `chapter <k>: <label>` line, or `chapter <k> / <kind> <color>: <label>` for a chapter with a kind, and each milestone's chapters by an unindented `milestone <k>: <label>` line, then `complete` once the saga is complete.
- Its header shows `<passed> OF <total> PASSED`, the saga's name, `WAITING` with Begin beside it while the saga waits to begin, its progress bar empty and every step upcoming, Begin running `saga accept --id <id>` on the `begin` question, `IN PROGRESS` while its state is `running` or `agent`, `WAITING ON YOU` in amber while it is `user`, `PAUSED` in the muted color while it is `paused`, or `COMPLETE` in green, in the same small capitals as the passed count, and a bar of one segment per chapter, the steps before the first labeled chapter forming one segment of their own, each segment a gray track that fills blue from the left by the share of its steps passed, then amber for a step waiting on the user, the fill of the chapter holding the active step pulsing, every track full green once the saga is complete, and one gap between segments, as `.saga/design/progress-segments.png` draws; each milestone draws as a short upright tick after the last segment of its chapters, dim gray until they pass and blue after, set one 6px gap from the tracks beside it, the same gap as between segments; the bar folds each passed milestone's chapters into a short passed block of its own ending at its tick, a tick between neighbouring blocks, so the bar shows how many milestones are done, only while every step before that tick is passed, so an active or locked step before it keeps the bar unfolded, and every segment not folded takes an even share of the rest, so only finished work ever narrows.
- Every dimmed text in the window takes the palette's muted color, `MUTED` in `crates/saga_window/src/style.rs`, but a round's token count, which takes the faint color one step dimmer, and no text at rest is dimmed by opacity; every dialog, the sign-off, shortcuts and switcher dialogs alike, fades whole through the shared dialog component as it opens and closes, which is a transition, not a dimmed text.
- No two window components or helpers draw the same element or compute the same value: each such pair is one shared component its callers use, an argument keeping each caller's look, as the milestone and chapter headings share one heading component.
- Its list shows every step's number, icon and goal, each chapter headed above its steps by `CHAPTER <n>` in capitals, then, for a chapter with a kind, a muted `/` and its kind in capitals in the kind's color, as the sidebar's `Result / <verdict>` bar is drawn, as `.saga/design/chapter-kinds.png` draws, a rule running right and, once the chapter has begun, under way or finished, the time its first step became active at the rule's end, with no word before it, its label wrapping on the line below, the header and label colored as its steps are, passed green, active white and the rest muted, with the same gap above each header as above the sidebar's rounds, as `.saga/design/shared-header-list.png` draws; the chapter heading and the sidebar's round row are one header component drawn alike, in Inter at the secondary size, and a chapter's time is the `began <epoch ms>` line `saga status` prints under its chapter line, which names the chapter by its entry id and so holds when steps are added or moved, so only a chapter not yet reached shows no time; a chapter followed by a `needs` line draws its needs in its heading line, after the rule and before the time, as `.saga/design/needs-in-heading.png` draws, so they spend no row: a muted `needs`, then one chip per named entry in the order written, a dot and `<k>`, or `<id>` for an `id:` need, with no outline or background around it and underlined while hovered, green with a filled dot once that entry's every step has passed, amber with a hollow dot and `<k> waits on you` while one of its steps waits on the user, and muted with a hollow dot while it is still to come, the chips wrapping onto further lines within the heading when they run past its width; once every one has passed the chips fold to one green dot and `needs <k>, <m>` in green; hovering a chip shows a card under the pointer, as a tooltip, naming the entry, `chapter <k>, <label>` or `<id>`, with `waits on you` in amber under that for such a one, and a click on a chip glides the list to that entry's first row, its chapter header or, for an entry before any chapter, its first step, as Ctrl+G glides to the active step; the steps sit one indent in from the header, and a step's rounds and findings start under its goal, passed ones marked done, one waiting on the user marked with an amber circle, the active one's number highlighted and its goal bold, and locked ones dimmed, with the top of the list fading out while steps sit above it, and no fade once scrolled to the top.
- Each milestone draws in the list as a header above its first chapter's header, drawn by the same header component as a chapter's: `MILESTONE <k>` in capitals, the same rule, and, once its first chapter has begun, that chapter's start time at the rule's end, with its label wrapping on the line below, always muted whatever its state, as the sidebar's round headings are, and set apart from the list above by twice a chapter header's gap, so the list divides where the progress bar's ticks do; chapters before the first milestone draw no milestone header.
- Each row ends with a muted mark and its gate beside it, a small terminal and `command gate` for a `command_succeed`, `file_exists`, `file_updated` or `file_sections` step, a robot and `agent review gate`, a robot and `agent builder gate`, or a person and `user gate`, read from `saga status --marks`, every mark lined up in one column wide enough for the longest, so the user sees which kind of lock each step is behind and who holds its key.
- The band's gate row takes the active step's gate kind as its key, `command gate`, `agent review gate`, `agent builder gate` or `user gate`, its key column wide enough for the longest, beside that gate's mark, drawn at the band's own icon size, larger than the list's marks, and its text says only where the gate stands.
- A command gate's text names its check, as `` `scripts/check lint` must pass ``, or `checking: <check>` while a run checks it, an agent builder gate's reads `waiting, the run hands it to the builder` before the builder starts, `building, the builder writes the change` while the builder runs and `checking: <check>` while its check runs, as `.saga/design/band-agent-builder-gate.png` draws, and a user gate's reads `waits for your sign-off, accept or reject`.
- An agent review gate's text reads `waiting, the run hands it to the reviewer` whenever no review runs and no finding is open, before the first review and again once a rejection is answered, `reviewing` while one runs, and `round <k> rejected, <n> findings open` once the reviewer's latest verdict rejected it with findings still open, the findings listed under it; an approval passes the step, so the band moves on.
- A step shows no round beside its goal, its `round <k>` labels under the goal already naming each round, and while a fix runs the fixes sit as a small cycle under the active row, the running fix highlighted.
- The list's rows sit with no gap between them, each row holding its own space above and below as inner padding, so each active step's row, every row with a spinner, is drawn on a subtle background in the border color that covers that padding and runs from the window's left edge to its right, past the list's side padding, tying its group label, number, goal and mark into one line; no other row is highlighted, waiting, rejected, failed and end-asked rows included, and its fixes and findings sit below the highlight.
- Its spinners, on the tabs and the running rows, and the active chapter's pulsing progress segment move on one shared clock that advances with every frame the display draws, a spinner making a whole turn a second, so they run at the display's own rate; the window asks for the next frame only while something moves, so a window with nothing moving, or one the desktop hides, draws none for them.
- It draws its text in Inter, and the agent's text and commands, saga's lines in the sidebar, diffs and stderr blocks in JetBrains Mono, both bundled inside `saga-window` and loaded at startup, so it looks the same whatever fonts the machine has.
- A gradient as tall as a quarter of the list's view, `FADE_SHARE` in `crates/saga_window/src/components/scroll_fade.rs`, shows over the top of the list and, at that same height in pixels, over the top of the sidebar's log while either is scrolled down, fading out as it returns to the top, drawn by one wrapper component around each scroll area, apart from the scroll component, so both gradients are the same height.
- The list keeps the active step's own row, its number, icon and goal without any fixes or findings under it, centered in its view, the scroll clamped between the list's top and its end, so near either end the row sits as near the center as the list allows and its steps and findings run below it; a complete saga centers its last step's row: when a refresh passes or adds steps it glides there from where it was, so steps added below never push the active one off the top and the list never jumps to its end first; opening the window, switching tabs, resizing the window, and a restarted saga place it at once.
- The list lays out and paints only the rows inside its view and a margin around it, as a browser's `content-visibility: auto` skips offscreen content: each step's own row is one item and its fixes, findings and a chapter's sign-off block are items after it, each row keeps the height it was last measured at, rows not yet measured take an estimate the scrollbar settles from as they come into view, and a poll's changes keep the measured heights of the rows it did not change, though every frame still builds and lays out the rows in view, so offscreen rows cost no layout or painting however many steps the saga holds.
- A mouse wheel scrolls the list and the band smoothly, a notch gliding to its place rather than jumping, and a trackpad scrolls them as it always does. A notch with Alt held glides `FAST_SCROLL` times as far, a constant in `crates/saga_window/src/components/scroll.rs`, over the same glide, while Shift and the wheel keep scrolling sideways and a trackpad ignores Alt.
- A sidebar shows the shown saga's agent log, read with `saga status --saga <name> --agent-output` each time the window reads that saga, so a change to `.saga/agents/<saga>.log` shows within `WATCH_SETTLE`, as `.saga/design/sidebar-builder-streaming.png`, `sidebar-reviewer-streaming.png`, `sidebar-last-run-kept.png` and `sidebar-no-agent-yet.png` draw it:
  - the window is two columns: the left holds the tab bar, the header with its progress bar, the step list, the requests strip, the band, the toasts and the status bar, and the sidebar runs the window's whole height beside it, on the panel color `#0C0F11` with a 1px left border in the border color;
  - its top bar, as tall as the tab bar so its bottom line continues the tab bar's, reads `RUN LOG` in small capitals, since it shows every check, builder and reviewer run, at the left and, once an agent has run, a dot and a time at the right: a blue dot and how long the run has gone, as `48s` or `2m 14s`, while the output's second line reads `running`, and a green dot and `ended <n>m ago` once it reads `ended`, both times taken from that line;
  - under the top bar a row names the agent and the step, `Builder on step <n>` or `Reviewer on step <n>`, with the step's goal under it;
  - under that row the agent's lines run from the sidebar's foot upward in JetBrains Mono, each wrapped to the sidebar's width but for a unified diff's rows, which never wrap, as below: a line starting `Read `, `Edit `, `Write ` or `Bash ` in the text color, and every other line, the agent's prose and its commands' output, muted; the sidebar keeps the newest line in view as lines arrive, until the user scrolls it up, which holds its place, and scrolling back to the bottom follows the newest line again;
  - a unified diff among the agent's lines is drawn as a diff rather than as prose, by the diff component in `crates/saga_window/src/components/diff.rs`, which every place the window shows a diff uses:
    - a diff starts at a line starting `diff --git `, at a line starting `--- ` directly followed by one starting `+++ `, or at a hunk header that parses, as an agent prints under its `Edit <path>` line with no file headers; the file-header forms match whatever paths or timestamps their two lines carry, as `--- src/a.rs` and `+++ src/a.rs\t2026-12-08 10:00` from plain `diff -u` alike, and runs through its file headers and hunks, each hunk opening with a line `@@ -<old>[,<count>] +<new>[,<count>] @@`, any text after it, and holding lines starting ` `, `+`, `-` or `\`, until a line of no such form or the end of the output, where the lines after it are prose again;
    - a diff's `diff --git `, `index `, `--- ` and `+++ ` lines are left out of the block, since the agent's own `Edit <path>` line above it already names the file;
    - the block runs edge to edge across the sidebar, from just inside its left border, which stays drawn, to its right edge, with no side inset or rounded corners, on the window's background `#101315`, ruled above and below in the border color, its text keeping the inset `EDGE` in `crates/saga_window/src/style.rs` sets for every bar and panel along the window's edges, as `.saga/design/sidebar-diff.png` draws;
    - each hunk header is its own row in blue `#2AA4E0`, and each line under it a row of two columns, its sign, ` `, `+` or `-`, in a column one character wide, and its text after it: an added line in green `#3DD68C` on a row of that green at 8 percent, a removed line in red `#F2555A` on a row of that red at 8 percent, and a context line muted, while a `\ No newline at end of file` line is muted with no sign, belongs to the hunk above it, and counts toward neither side of its header;
    - the whole block is drawn in the bundled JetBrains Mono with its ligatures off, so `!=` and `==` show as typed, and every row, hunk header, added, removed, context and `\ No newline at end of file` line alike, draws on one line and never wraps, so a long line never reads as two lines of the diff;
    - a block whose widest row runs past the sidebar scrolls sideways as one, by a horizontal wheel, a trackpad swipe or Shift with the wheel, every row moving together with its sign and tint, each row's tint running the width of the widest row, while a plain wheel over the block still scrolls the sidebar up and down, as `.saga/design/diff-no-wrap.png` draws;
    - while it runs past, a thumb 4 px tall, rounded, in the border color `#22272B`, draws along the block's bottom inside its lower rule, inset 4 px as the sidebar's own thumb is, its length the share of the block's width in view and its place the share scrolled, and a block whose rows all fit draws no thumb and nothing to scroll;
    - each hunk line's code is colored by its file's language, read from the extension of the path on the agent's `Edit <path>` line above the block, or on its `+++ ` header when the agent printed one: `.rs` as Rust, `.ts`, `.mts` and `.cts` as TypeScript, `.tsx` as TSX, `.toml` as TOML and `.md` as Markdown, each parsed with its tree-sitter grammar compiled into `saga-window` and highlighted with tree-sitter-highlight through the highlight query its grammar crate bundles, as `.saga/design/diff-highlight.png` draws;
    - each capture name maps onto One Dark's syntax colors by its first part: `keyword` and `storage` purple `#C678DD`, `string` green `#98C379`, `comment` gray `#5C6370`, `number`, `constant` and `boolean` orange `#D19A66`, `function` blue `#61AFEF`, `type` yellow `#E5C07B`, `punctuation` and `operator` muted, and every other capture or uncaptured text in the text color, while an added or removed row keeps its tinted background and its sign keeps its green or red, so a line reads as added or removed first;
    - the path is the text after `Edit ` or after `+++ ` with a leading `b/` dropped, up to a tab, and resolves against the shown tab's project folder; when it names a regular file inside that folder that exists, a path through `..`, an absolute path elsewhere or a symlink resolving outside the folder counting as no file, the window reads that whole file and highlights it once, coloring each added and context line from the file's line at that line's new-side number when the two lines read the same, so a line inside a block comment or string colors as the whole file parses it, and every other line, a removed line, a line the file no longer holds as printed, or every line of a file it cannot read, is highlighted from the hunk's own lines on its side; a path with no extension the window knows, or none, leaves the lines' code in their plain colors;
    - a counted hunk runs only as many lines as its header counts, a `\ ` line right after the last one still belonging to it, so a line after it reads as prose or a new hunk, and a hunk header that does not parse, or a `+` or `-` line before any hunk header, leaves the lines as prose, so nothing that is not a diff is drawn as one;
  - once the run ends the sidebar keeps its lines readable until the next builder or reviewer run of that saga replaces them, with a footer as tall as the status bar, both `FOOT_HEIGHT` in `crates/saga_window/src/style.rs`, so their top lines meet, reading `Run ended: <outcome>. Kept until the next agent run.`, or `Run ended. Kept until the next agent run.` when the output names no outcome;
  - while it follows the run in progress, the sidebar draws above it the kept runs of each earlier step of the same chapter that ran a builder, reviewer or check, oldest at the top, each round's head row naming its step after its kind, as `CHECK / step <n>` or `ROUND <k> / step <n> / <names>`, with no row above it, as `.saga/design/step-on-round-header.png` draws, each run after the first set apart by the gap a later round takes, and drawn as a selected step's runs are but with every plain text, the agent's prose, saga's lines, a check's printed lines, a round head's words and a finding's place and text, in the palette's muted color, while a command band's shell colors, a diff's colors, a bar's verdict color and a finding's red number keep their own, and nothing is drawn with opacity, as `.saga/design/consistency.png` draws, so the log reads as one history with the live run at full strength; each is read once with `saga status --saga <name> --agent-output --step <n>` and kept, since a passed step's runs never change, and a step whose read exits 2 or prints nothing draws nothing;
  - with no log the sidebar reads `No agent has run yet. When a builder or reviewer works a step, its output streams here.`, centered under its top bar in balanced lines of near equal width, as CSS's `text-wrap: balance` sets them, rather than full lines and a short orphan, which a tab that shows a refusal or waits to begin also reads, its sidebar staying open, so switching tabs never moves the list;
  - the sidebar takes `AGENT_SIDEBAR_WIDTH` of the window's width, a constant in `crates/saga_window/src/components/agent_output.rs`, the left column the rest, and below `AGENT_SIDEBAR_MIN_WINDOW` wide, in the same file, the window shows no sidebar, so a narrow window keeps the list readable, and with the issues sidebar open too, a window too narrow for both closes the issues sidebar first, keeping the run log while the window is at least `AGENT_SIDEBAR_MIN_WINDOW` wide;
  - the toasts pin to the left column's right edge, just left of the sidebar, inside the step list's own area just under the header, which clips the stack at the list's bottom edge, so a toast never covers a header, strip or band button; when the window is short or several toasts stack, a toast past the list's bottom is cut off and, the newest sitting on top and the oldest fading first, can fade without being seen whole: an activity toast's news still shows in the step list, the tab's ring and sound or the status bar, while a failed press's toast can be the only place its error shows, as for a press the window made under `auto_accept`, so such a cut-off toast can fade before its error is read, the request still waiting with its buttons, while a strip press the user made also shows its error in red under the strip's lines;
  - an `--agent-output` read that exits 2 keeps the lines last read and shows the command's first line of stderr above them, as a failed read of the list keeps its last state.
- A click on an earlier step row that ran a builder, reviewer or command check selects it, while a `file_exists`, `file_updated` or `file_sections` step, which runs no command and keeps no run, takes no click and the step keys pass it by: the row takes a lighter fill running edge to edge as the active row's does, with no border, and the sidebar shows that step's kept runs, read with `saga status --saga <name> --agent-output --step <n>` each time the window reads that saga, drawn exactly as a run in progress is, its top bar, agent and step and rounds, with nothing added, as `.saga/design/past-runs.png` draws.
- A selected step with no kept run shows, centered where the empty sidebar's text sits, the one muted line `No run kept for step <n>: it ran before saga kept each step's run.`; a `--step` read that exits 2 keeps the lines last read with the command's first line of stderr above them, as an `--agent-output` read does.
- A click on the active step's row, a second click on the selected row, or Ctrl+G, clears the selection and the sidebar follows the run in progress again; a selection is the window's alone, changes nothing in the saga, and is cleared when its step leaves the list.
- While no dialog is open, Up or K selects the nearest step above the selected one that ran a builder, reviewer or check, the steps a click selects, or with no selection the nearest such step above the active step, staying put on the first, and Down or J selects the next such step below the selected one, Down past the last such step above the active step clearing the selection, as a click on the active row does, so the sidebar follows the run in progress again, as `.saga/design/step-keys.png` draws; a complete saga, which has no active step, walks the same way from below its last step, Up with no selection selecting the last step that ran, and Down past the last step that ran clearing the selection, so the sidebar shows the latest run as with no selection; the keys move only the shown tab's selection, and switching tabs keeps each tab's own, as a click's is.
- A step a key selects shows as a clicked one does, and when its row lies out of the list's view the list glides to center it, as Ctrl+G glides to the active step, a row already in view leaving the list where it is; a key with no step to move to leaves the selection as it was, and the keys do nothing in raw mode, on a tab drawing no steps, or while the switcher, shortcuts or sign-off dialog is open, where Up and Down move the switcher's selection as before.
- The shortcuts dialog lists `Up or K`, `Select the step above that ran`, and `Down or J`, `Select the step below that ran`, right after Ctrl+G's row.
- A band under the list shows the active step's gate and check, a rejected review's open findings, and its `next:` line, its `stop:` line in their place while the saga waits on the user or is paused, over the `rejected` reason of a question the user rejected that still stands, or `complete: all <total> steps passed` once the saga is complete, or, while the saga waits to begin, a `begin` row saying the saga waits for you to begin it and nothing runs until then and a `next` row saying to press Begin once the plan is settled, edits until then needing no accept, with no gate or check row.
- Whenever it reads a project it also reads every `<id>.toml` under `<unlock folder>/<project>/<tool>/` for each open project and each project the registry lists, with a started saga or none, and shows each other tool's request in a strip between the step list and the band, its top edge a 1px line in the border color, or at the foot of the body above the status bar when the shown tab draws no band, so the header and the list's top rows never move when a request comes or goes, the list shortening from its bottom instead, as `.saga/design/requests-strip-above-band.png` draws, from every watched project whichever tab is shown, one line each naming the tool, with the project's folder name after it for a project not shown, and its title, cut off at the line's end, its detail shown only under the title in the request's sign-off dialog, the strip growing at most a few lines tall and scrolling past that, so any number of requests leaves the saga in view, with Accept and Reject running that tool's `accept` or `reject` as [Requests](#requests) states, the tool's first output line shown when it exits non-zero.
- Each strip line, stopped row and sign-off dialog is bound to the tool, project and request id it shows, so its buttons answer that request alone, never another tool's or another request of the same project, a dialog opened for one request staying bound to it while the strip below it changes.
- Every sign-off dialog names where its request comes from in a muted line under its title, `<folder> / <saga>` for a saga's sign-off, accept, end or Begin and `<folder> / <tool>` for another tool's request, `<folder>` the name of the project's folder as the tab switcher names it, so the user knows which project and saga or tool a press answers before pressing; a saga or tool named as its project's folder is named once, as `canon` for the `canon` saga of the `canon` folder.
- The row of a step waiting on the user lists the designs and screenshots `saga status --saga <name> --screens <n>` prints for it, read each time the window reads that saga, as thumbnails in a row under a muted `screens` label, each named by its file name, as `.saga/design/screens-under-step.png` draws, scaled down to the pixels it covers with every one of its own pixels counted, so small text stays smooth, and a click on one opens it in the screenshot viewer; a step with no such file lists none, a read that exits 2 lists none.
- A passed `user_review` step keeps the designs and screenshots its sign-off showed, listed by the same command, as a strip under its row after its rounds, so every picture a sign-off showed stays once its step is checked complete; the window reads a passed step's listing once per run once its chapter has passed, and every other read, a waiting step's included, each time it reads that saga.
- The thumbnails are decoded once per file, kept at twice their width, and decoded again whenever the file changes, and the screenshot viewer reads a picture whole when it opens; active steps and passed steps of any other gate show none.
- The sign-off dialog of a step shows the same row of thumbnails under the goal, above Reject and Accept, scrolling when they run past the dialog's height, and a click on one opens it in the viewer over the dialog; a file the window cannot decode as a PNG shows `cannot show <file>` in muted text in place of its thumbnail.
- A file name or path too long for its place, under a thumbnail or in the sign-off dialog, is cut with `…` at the middle of the width it has, as Finder cuts one, so as much of its start shows as of its ending.
- The screenshot viewer covers the window with the step's screenshots one at a time, opening on the one clicked, whole and centered and never larger than its own size, under a bar with its file name, `<k> of <n>` when the step has several, and a close button; scrolling zooms in and out around the pointer, from the whole picture to `FURTHEST_ZOOM` times its own size, in `crates/saga_window/src/components/viewer.rs`, a drag moves a zoomed picture no further than its edges, the pointer an open hand over a picture larger than the view and a closed one while it drags, and a button at each side, or Left and Right, shows the previous or next one whole, each side's button gone at that end of the list.
- Esc, the close button or a click beside the picture closes the viewer, leaving a sign-off dialog under it open as it was, and no other shortcut acts while it is open, so Enter never presses a button it covers.
- Two or more requests in the strip from one project with the same tool and kind fold into one line, `<tool>: <n> <title of the first>` for the folded run, with Accept all and Reject all in place of Accept and Reject, as `.saga/design/accept-all-strip.png` draws; a tool and kind with one request keeps its own line, and saga's own end and restore requests never fold.
- Accept all or Reject all opens the sign-off dialog for the folded line, titled `<n> REQUESTS FROM <TOOL>` over the first request's title and a scrolling list of every request's title, with Reject all and Accept all, as `.saga/design/accept-all-dialog.png` draws; Reject all taking one reason for them all, and Enter and a click press the focused or clicked button as every dialog does.
- A batch runs `<tool> accept --id <id>` or `<tool> reject --id <id> <reason>` once per request of the line, in the order the strip lists them, each as a single press runs it, one after another, never two at once.
- While a batch runs, its line reads `, <accepting|rejecting> <k> of <n>` after its title, and every strip button dims and takes no clicks, as `.saga/design/accept-all-running.png` draws.
- A batch stops at the first press that exits non-zero, showing that press's failed toast as a single press does, so the requests after it keep waiting and stay on the line; the window rereads the requests once the batch ends either way.
- The strip also shows saga's own end request for each saga that has no tab, as one `saga status --list` leaves out, from every project the window watches whichever tab is shown, one line naming `saga`, the project's folder name and the request's title, its detail in the dialog, with End and Keep running `saga accept` and `saga reject` with its id in its project, so a saga with no tab can still be ended and started again in the current format; a saga with a tab shows its end on its own row as before, never in the strip.
- The band never holds a button: whenever the shown saga waits on the user, its Accept and Reject sit on what they decide, Accept on the left and Reject on the right, so one Tab reaches Accept first, each running `saga accept --id <id>` or `saga reject --id <id> <reason>` in the saga's project with the `id:` its last read printed, so the user signs off in the window rather than typing it; the kind of the question that read shows decides where they sit:
  - `edit`: the saga's header shows `the saga changed: Accept takes the change`, each `removes` and `shortens` line of its detail in amber under that, as the sign-off dialog titled `CHANGED SAGA` shows them under the saga's name, with Accept and Reject under it; a saga saga refuses still shows its tab with the buttons of its question, so no question waits where the user cannot press it;
  - `end`: the header shows END REQUESTED, the active step's row takes an amber empty circle, keeping its own goal and gate in their usual colors, with an amber `end <saga> asked: <reason>` line under its buttons, the band's gate and next lines tell the user to press End or Keep, and under that row End accepts and Keep rejects;
  - `sign-off` and `escalated`: the step's own row carries Accept and Reject under its goal, with the reviewer's reason in one amber line under them for an escalated one;
  - `capped`: the step's chapter label, number and goal show in red with a red warning circle, Accept and Reject under its goal, and one red line under them with the last failure, the dialog saying that Accept runs the check again and Reject hands it to the agent;
  - a saga whose file `saga status` refuses, its read exiting 2, shows only the refusal and the buttons of any question waiting on it, such as an end, and draws no steps;
  - no question, on a complete saga, the header shows `Saga complete: Accept closes it` in amber with Accept beside it, which runs `saga end --reason complete --run <id> <name>`, keeping the run under `.saga/completed/`, and closes its tab, and Reject is not shown, since nothing is left to refuse.
- The window runs each button's command directly, the saga's name, its run id, the request's id and the reason each passed as one argument and never through a shell, in the saga's project folder.
- Every Reject, Keep and Leave needs a reason: a click on one opens the sign-off dialog for its question with one text field focused, `Tell the agent what to change`, Enter sends it, and the button stays dimmed while the field is blank.
- A step the user rejected is the agent's again: it draws as any active step does, with the reason as its open finding.
- While a button's command runs, every sign-off button of that saga, on its header, on the stopped step's row, on an end request's row and in the sign-off dialog, shows busy and takes no clicks, drawn on the quiet `LINE` fill with its label in the palette's muted color, with no opacity and no spinner, as `.saga/design/consistency.png` draws, Enter and Ctrl+Enter do nothing for that saga, and the command stays bound to the project, saga, run and step it was started for, whichever tab is shown meanwhile; the buttons return once the command exits and the next poll of that saga finishes, so they act on what that poll shows.
- A button's command that exits 2 refusing a stale or missing question changes nothing; when one exits otherwise than 0 the band shows the command's first line of stderr, or of its output when stderr is empty, until the saga's next poll, which shows what the saga now asks.
- Each command records the events it causes in the saga's history, `.saga/history/<name>.log`, one line per event, `<run> <seq> <epoch milliseconds> <event>`, where `<run>` is the run id `saga status --list` prints and `<seq>` counts the run's events from 1, with any newline in the event written as a space:
  - `Step <n> passed: <goal>` from a run or the user's Accept for the step it passes;
  - `Step <n> waits for the user: <kind>: <title>` from whatever asks the user about the step, a run reaching a `user_review` step, a review's `escalate`, or the round cap, written after any rejected line of the same outcome;
  - `Review rejected on step <n>: <findings>` from an agent review gate's `reject`, and `Rejected by the user on step <n>: <reason>` from the user's;
  - `Check failed on step <n>: <reason>` from each failed check a run starts, a fix's included, `<reason>` as its stop gives it;
  - `Run ended on step <n>: <agent> <outcome> <duration ms> <lines>` once each builder, reviewer or check run ends, `<agent>` and `<outcome>` as its `run:` lines in the agent log name them, `<duration ms>` from its start to its end and `<lines>` the lines it printed, so a run's numbers outlast the agent log, which empties at the next step's run;
  - `Chapter <k> passed: <label>` from the command whose pass leaves every step of labeled chapter `<k>` passed, written right after that step's `passed` line, so a step finishing both its chapter and the saga writes `Step <n> passed`, then `Chapter <k> passed`, then `Saga complete`;
  - `Milestone <k> passed: <label>` once milestone `<k>`'s last entry is passed, written right after the step passed event that finished it and after that entry's `Chapter <n> passed` line when it writes one;
  - `Findings answered on step <n>` from the `saga go` that closes the open findings of step `<n>`'s live round;
  - `Paused at step <n>` and `Resumed at step <n>` from `saga stop`, once the pause takes hold, and from the `saga go` that lifts it;
  - `Saga complete` from any command that completes the saga, written after the `passed` lines of the same command;
  - `Saga restarted: <name>` from any `start` that replaces a started saga of that name, `--force` over one not complete, or a plain `start` over a complete one.
- A saga reopened on reading, as when steps are appended to a complete saga, writes no event, since reading never saves the state and so could not log it once.
- Only the command that caused an event records it, under the state lock: it numbers each event and keeps it in the same write as the state it caused, then appends it to the history and clears it from the state in its next write, so a command cut off between the two leaves the event in the state, and the next command that takes the lock appends it once, never twice; `end` moves the saga's history away with its state, so a saga started again under the same name begins with none.
- Before appending, a command drops a last history line left without its newline, as an append cut off partway leaves, and appends only the run's events numbered above its last complete line, so a broken tail never hides or doubles an event.
- `saga status --saga <name> --inputs` prints each absolute path the saga reads, one per line: the saga file, then each included chapter file in splice order, then the global config and the project's `.saga/config.toml`, and exits 0 once every file spliced; a missing or invalid include is still listed, and then it exits 2 with the splice error, so a watcher can watch the file that is not there yet.
- `saga status --saga <name> --agent-output` prints the saga's agent log as it stands, the latest run's head line `<agent> step <n>: <goal>` first, `<agent>` being `builder`, `reviewer` or `check`, then a line `running <started>` while that run goes on or `ended <started> <ended> <outcome>` once it is over, each time in epoch milliseconds and the outcome as the run's record holds it, left off when saga recorded none, as for a run whose saga command died, which ended at its log's last write, then every line the agent printed, and exits 0; with no builder, reviewer or check run of the current run yet it prints nothing and exits 0, and with no saga of that name started it exits 2 as `status` does.
- saga keeps each step's runs apart in `.saga/agents/<saga>/<entry>-<place>.log`, the step's entry id and its place in that entry, in the same format, a further run of the step appended as the saga's log appends one, so a step's runs outlive the next step's run and a restart, and follow the step when steps are added or moved; `end` removes them with the saga's state.
- `saga status --saga <name> --agent-output --step <n>` prints step `<n>`'s kept runs in the `--agent-output` format and exits 0, printing nothing for a step with no kept run, as one that ran before saga kept each step's runs; a `<n>` that names no step of the saga exits 2 with `no step <n> in <saga>`.
- `saga status --saga <name> --events-after <run>:<seq>` prints each event of run `<run>` numbered above `<seq>`, one per line as `<seq> <event>`, in order, and exits as `saga status` does; `<run>:0` prints the whole run's events, and a `<run>` that is not the saga's current run exits 2 with `<name> was restarted since run <run>; it acts on no other run`, printing no event.
- A failure to append adds one line to stderr starting `warning: `, after anything the command prints there itself, and leaves the command's own output, state and exit code unchanged, the event staying in the state for the next command to append.
- A `RAW` toggle at the status bar's right, a rounded rectangle like a tab that fits the bar, so the bar keeps its height, lit while on, swaps the left column's step list and band for the plain text the agent reads, as `.saga/design/raw-mode.png` draws: under a muted `SAGA STATUS` label the shown saga's `saga status --saga <name>` output exactly as printed, then under a muted `RUN OUTPUT` label the same runs the sidebar shows, as `.saga/design/raw-run-history.png` draws: the kept runs of each earlier step of the same chapter that ran a builder, reviewer or check, oldest first, each as `saga status --saga <name> --agent-output --step <n>` printed it, then the lines `--agent-output` prints for the live run, every line prefixes included and nothing added between runs, since each run's own head line names its step; a step that ran no command adds nothing, a new chapter starts the history over, and with the sidebar off for the project `RUN OUTPUT` stays empty; all of it in JetBrains Mono, running top to bottom with the newest line at the foot and following it as lines arrive while the view sits at most one pixel above its foot, one pixel itself included, an earlier step's runs read after the live one inserting above it and the view staying at the foot; scrolled further up than that, the view keeps the line it shows as lines arrive below it, as an earlier step's runs insert above it, and as the `SAGA STATUS` block above changes length, the raw view and the sidebar drawing their rows through one log component that owns this following and keeping, as the run log does; the tabs, header, requests strip, sidebar and status bar stay as they are, a click on it turns raw mode off again, the mode holds for every tab, turning it on clears any selected step so the run output, and the sidebar, show the live run, and it starts off each time the window opens.
- A status bar `FOOT_HEIGHT` tall along the foot of the left column, on the band's darker shade, shows the last line of the shown saga's history, on one line that fades out at the bar's edge, with `just now`, `<n>m ago`, `<n>h ago` or `<n>d ago` from its time, so it shows events from while the window was closed, and `No events yet` for a saga with no history.
- The last event stays while a project shows stderr or `saga not found`.
- The window saves its tab order and closed tabs, each tab named by its project's absolute path and saga name, to `tabs.toml` beside the global config, `$XDG_CONFIG_HOME/saga/tabs.toml`, or `$HOME/.config/saga/tabs.toml` when that variable is unset, its own file, so `config.toml` holds only settings, whenever a tab is moved or closed, writing a temporary file renamed over it, leaving out every tab whose saga no project read lists as started, so the saved order never keeps a saga ended long ago, and restores both when it opens: saved tabs in their saved order, then any new tab in poll order. A closed tab is saved with its run's id from `saga status --list` and stays closed only while that shows that same run, so a saga ended, or started again whether the window was open or closed, shows its tab again, and the window saves its settings again without that closure once it sees the run gone. A tab of a registered project that stops being watched, keeps its place in the saved order and returns there when the project is watched again.
- An unreadable or invalid settings file opens the window in its default order with saving off for that run, leaving the file as it is; with neither variable set nothing is saved.
- Scroll position is not saved, since the window places the active step on open.
- It shows a command's stderr whenever that command exits 2, and `no saga is started` under the muted magnifying glass when `saga status --list` prints nothing, and `saga not found` when neither the `saga` beside its own executable nor one on the PATH runs, each centered in place of the header, list and band, the tab bar and status bar staying.
- A stderr of more than one line shows its first line centered as the message and the lines after it as one block beneath, left-aligned as the command printed them in the bundled JetBrains Mono, so a parse error's pointer stays under the column it marks.
- The tab bar shows whenever a saga is started, with one tab too, and ends with the sidebar toggle at its right, a Phosphor sidebar icon filled while the sidebar is open and outlined and muted while it is closed; a click on it or Ctrl+R hides or shows the sidebar for every tab, the sidebar starting shown each time the window opens.
- The window shows the shown project's backlog in an issues sidebar at the window's left, open on every tab while its toggle is on and listing no issue for a project whose saga config sets no `saga.hooks.issues`, so switching tabs never moves the list, beside the left column, as `.saga/design/issues-sidebar.png` draws the whole window: the tab bar starts with its toggle, a Phosphor left-sidebar icon filled while the sidebar is open and outlined and muted while closed, and a click on it or Ctrl+B hides or shows the issues sidebar for every tab, starting shown each time the window opens; the tab bar keeps 8px on every side of its 32px buttons.
- The issues sidebar runs the window's whole height on the panel color with a 1px right border in the border color, its top bar as tall as the tab bar reading `ISSUES` in small capitals and `<n> open` at its right, `<n>` counting the issues not closed.
- It reads `saga issues` in the shown tab's project when the window reads that project, at most once per `ISSUES_INTERVAL`, in `crates/saga_window/src/tabs.rs`, so a tracker queried over the network runs no more often than that; a read inside the interval keeps the backlog last read, and the interval passing reads nothing by itself, the next read of the project reading the backlog again.
- It lists its in-progress issues under `ACTIVE` and its open ones under `NEXT`, each group by priority, an issue with none after those with one, then by id, a group with no issue left out, and leaves closed issues out, as `.saga/design/issues-states.png` draws.
- Each issue is a row of its state icon at the step icons' size, a blue spinner for `in_progress`, a muted open circle for `open`, or a muted lock for an open issue any of whose `deps` is not closed, then its title, in the text color or muted when locked, and under it its id, then `P<n>` when it has a priority, then its labels joined by `, ` when it has any, muted and each joined by a muted ` / `.
- Under an issue with `deps`, each dependency it names draws as one muted line, its id and title after its own state icon at the findings' icon size, a green check once closed, and each dependency's own `deps` under it one indent further, every level shown, as `.saga/design/issues-deps-nested.png` draws three; a dependency the backlog does not list draws as its id alone after a muted open circle, and an issue already shown in the same row, above it in its chain or under another dependency, is drawn again without its own dependencies, so a cycle or a shared dependency ends; one issue draws at most `DEP_CAP` dependency lines, set in `crates/saga_window/src/issues.rs`, the lines past it left out.
- A click on an issue with a `link` opens it with `xdg-open`, its arguments passed directly, never through a shell.
- When `saga issues` prints `issues off`, the issues sidebar lists no issue for that project, its toggle and Ctrl+B working as on any project; a read that exits 2 keeps the backlog last read and shows the command's first line of stderr above it, as a failed `--agent-output` read does.
- It shows a tab per started saga, each its state icon, the saga's name, and its project's folder name once more than one project is watched, the shown tab filled `#1C1F23` with its name in the text color and every other tab's name muted, all at one weight so no tab changes width, and a hovered tab filled `#16191C`; a saga started while the window is open gains a tab on the next poll, clicking a tab shows that saga, the status bar shows the shown saga's events, and the X a hovered tab shows closes it for that window, the last tab never closing.
- Once the tabs are wider than the window, every tab shrinks to share the bar's width, fading its name and folder name out at the tab's edge while its icon and X keep their size, and once every tab is down to its icon and X the tab bar scrolls sideways rather than letting tabs overlap or clipping them.
- The window remembers, for each saga run, known by its project, saga name and run id from `saga status --list`, the last state a poll read whole and the number of the last event it heard, read with `saga status --events-after`, a poll whose `saga status --list`, `saga status` or events read fails, exits 2 or prints a line that is not `<seq> <event>` leaving that memory as it was, a run first seen staying unseen rather than taking that read as its starting point, so the next good poll hears what was missed; a run first seen, as when the window opens, a project is sent to it, or a saga is started again under a new run id, only sets that memory to its latest event and plays no sound, and a run gone from `saga status --list`, ended or restarted, is forgotten with any bell it had.
- A run a poll reads as complete after the window remembered it as not complete shows a bell in place of its tab's state icon until its tab is shown, so a bell means work finished and not yet seen; a tab shown when that poll lands never gains the bell, and a tab becomes shown by a click, a keyboard shortcut, the switcher, or the window choosing it, as when the shown tab closes.
- While its bell shows, a tab's background pulses between dark orange `#733D2E` and its own surface, in time with the progress bar's pulse, as an old messenger window flashes for attention, and stops once the tab is shown.
- A tab whose saga waits on the user, whatever it asks, pulses its background between its own surface and dark amber `#6B5418`, in time with the bell's pulse, whether or not it is shown, and stops once nothing waits on the user.
- A step passing in a saga whose tab is not shown turns that tab's background dark blue `#25506E` at once, as its step sound plays, then fades it back to its surface over `DING_FADE`, in `crates/saga_window/src/animation.rs`; the shown tab never turns blue, and a dinging tab that also pulses shows the blue until it fades, then pulses again.
- The window plays four sounds, shown tab or not, each from the events a poll hears: a saga sound for `Saga complete`, a waiting sound for `Step <n> waits for the user`, a chapter sound for `Chapter <k> passed`, and a step sound for `Step <n> passed`, `Review rejected on step <n>` or `Findings answered on step <n>`, so finished work, a new review round, an answered round and a step waiting on the user are heard as well as seen; a poll plays at most one sound across every run in every project it read, the saga sound outranking the waiting sound, the waiting sound the chapter sound and the chapter sound the step sound, so two cues never overlap however many runs or events arrived at once. The sounds are bundled inside `saga-window` from `crates/saga_window/assets/sounds/`, all soft sine notes from C major played one after another, never two at once, which `scripts/dev/sounds` writes with sox: `step.wav`, 0.2 seconds, one low G; `chapter.wav`, 0.4 seconds, three quick notes rising C, E and G; `saga.wav`, 0.8 seconds, a pickup G into a held C, then E, G and a high C that rings; and `waiting.wav`, 0.4 seconds, two notes falling E to C played twice, a call for the user. Each plays by piping the bundled bytes to the player `sound_command` names, below, on its standard input, writing no file, off the window's thread; a player that is missing or fails plays nothing and changes nothing else.
- The window plays each sound by running the `sound_command` of the global `config.toml`'s top-level `[saga-window]` table, a list of strings as `sound_command = ["paplay"]`, the player first and its arguments after, run directly, never through a shell, with the sound's WAV bytes on its standard input; with no file, no key, or a `sound_command` that is not a nonempty list of nonempty strings, it runs `paplay`, the last case adding one line to stderr starting `warning: ` naming the file, and a `config.toml` that is not valid TOML plays through `paplay` too, while a `tabs.toml` that is not valid TOML opens the window in its default tab order; the window reads `sound_command` once as it opens, so a change shows at its next start; the [Recommended config](#recommended-config) section shows players for other systems.
- The window draws text with the platform's smoothing, on Linux subpixel wherever the GPU supports it, unless the global `config.toml`'s top-level `[saga-window]` sets `subpixel_text = false`, which draws every glyph of every label, list, run log and diff grayscale; `true` or no key keeps the platform's smoothing. The window reads it once as it opens, with `sound_command`, so a change shows at its next start; a value other than `true` or `false` keeps the platform's smoothing and adds one line to stderr, `warning: subpixel_text in <path> is not true or false; text keeps the platform's smoothing`, so a typo never stops the window, while every saga command reading the config refuses it as Features states. `subpixel_text` is no feature flag, so `saga status --features` does not list it, since it is no per-project setting.
- Whenever its executable's folder changes the window checks whether the file at its own executable's path is still the one it started from, by inode, and once a different regular file stands there, as `cargo install` renames a new build over it, it saves its tab order and closed tabs as above and replaces itself with that file, given every project it watches then, the ones it was started with and the ones sent to it since, so a running window never shows an old version; the registry's projects are found again by the new window as they were by the old.
- While any button's command runs, the window waits to restart until every such command has exited and the poll after it has finished, so no command's result is lost.
- A path with no file at that moment, as mid-install, or an executable whose file could not be read at start, never restarts the window.
- A replacement that fails to start leaves the window running as it was and adds one line to its stderr starting `warning: `, and the window tries again only once yet another file stands at the path.
- `saga window` runs the `saga-window` beside the `saga` executable, or else the one on the PATH, exits as it does, and when neither runs prints the one line `saga: saga-window not found; install it with cargo install --path crates/saga_window` on standard error and exits 2.
- While the window is focused, Ctrl+H and Ctrl+L show the tab to the left and right, Ctrl+Shift+H and Ctrl+Shift+L move the shown tab left and right, each wrapping from one end of the bar to the other as tmux does, a move across the end swapping the shown tab with the one there, Ctrl+PageUp and Ctrl+PageDown doing the same as Ctrl+H and Ctrl+L, and with Shift the same as Ctrl+Shift+H and Ctrl+Shift+L, as Chrome's tab keys do, Ctrl+1 and Ctrl+9 show the first and last tab, as Chrome's do, Ctrl+W closes the shown tab as its X does, Space and Shift+Space, or PageDown and PageUp, glide the list down and up by the part of the view below its top gradient, its height less the gradient's, stopping at either end, Ctrl+? opens a dialog listing these shortcuts over the dimmed window, which takes no clicks or scrolling while open, and Esc closes it.
- The sign-off, shortcuts and switcher dialogs each have a close button in the top right corner, which does what Esc does: it closes the dialog and answers nothing, so a request it showed keeps waiting.
- The shortcuts dialog lists the shortcuts in two columns, read down the left one first, then a legend naming the three gates and what opens each, then `Esc closes this` and, last, the line naming `shortcuts_on_start` below.
- The window opens with the shortcuts dialog shown from its first frame, over the first read's bar and every tab that lands behind it, as `.saga/design/shortcuts-on-start.png` draws, unless the global `config.toml`'s top-level `[saga-window]` sets `shortcuts_on_start = false`, which opens it with no dialog; the window reads the setting from that file itself, as it reads `subpixel_text`, before any project is read.
- Shown on start or by Ctrl+?, the dialog is the same and closes the same way, by Esc or its close button, Ctrl+? only opening it; under `Esc closes this` it reads `Set shortcuts_on_start = false in [saga-window] of <global path> to open without this`, `<global path>` the global `config.toml` with the home folder written `~`.
- Requests already waiting when the window opens open no sign-off dialog over it, as the first read holds sign-offs until it settles, while a sign-off that starts waiting after that opens its dialog in its place, as it replaces the shortcuts dialog whenever one shows.
- A `shortcuts_on_start` in the global file that is not `true` or `false` opens the window with the dialog shown and prints `warning: shortcuts_on_start in <path> is not true or false; the window opens with the shortcuts` on stderr, as `subpixel_text` warns, while saga's own commands refuse it as above.
- Ctrl+P opens the switcher, a dialog over the window listing every in-progress saga in the projects the window watches, closed tabs' sagas included, one row each with its state icon, its name and its project's folder name, sorted by project folder and then name, the shown tab's saga selected when it is listed and the first row otherwise, and `no saga in progress` when there is none.
- In the switcher Up and Down move the selection one row, staying put at either end, Enter shows the selected saga's tab, opening it again when it was closed and saving that, then closes the switcher, and Escape or Ctrl+P closes it unchanged; while it is open no other shortcut acts, and the shortcuts dialog lists Ctrl+P.
- Every accepting button, Accept, Begin, End and Restore, runs its command at the click, with no dialog, since the click on the button is the sign-off, wherever it sits: a stopped step's row, the header, an end request's row or the requests strip.
- The window opens that dialog by itself once for each question, known by its id, or a strip request's by its project, tool and id: it remembers each one a dialog opened for or a press answered until the run or project it belongs to leaves the window, so neither a read begun before the press nor an older question returning unanswered once an edit is put back opens it again.
- It opens for a step waiting on the user, a changed saga, an end the band asks about, or a saga waiting to begin, on the tab that shows it, the target it opens for being the one Ctrl+Enter picks; a new row in the requests strip, such as a restore request, opens the same dialog for that row, and one that arrives while another dialog is open waits until that one closes.
- A question the user rejected that still stands, its `rejected:` line in `saga status`, opens no dialog though the reject gave it a new id, its buttons staying where they show; one the agent's next edit asks opens its own.
- A press of the user's that fails shows its failed toast and leaves the question its buttons, with no second dialog.
- Esc closes the opened dialog without answering, and the target keeps waiting on its row, whose buttons still run at the click; the dialog does not open by itself again for the same target, and one that waited when the window started opens none.
- Ctrl+Enter, while the shown saga asks the user something, opens the dialog for that question, or for closing a complete saga; the button on the left is focused, Accept, Begin or End.
- The dialog is the same card as the switcher and shortcuts dialogs, naming what its buttons act on above the same two labels the pressed site shows: `WAITING` and the saga's name over Begin and Reject, `STEP <n>` and its goal over Accept and Reject, an escalated one's reason under its goal, `CHANGED SAGA`, the saga's name and each `removes` and `shortens` line over Accept and Reject, `END SAGA` and the reason over End and Keep, `FAILED STEP <n>`, its goal and its last failure over Accept and Reject, `REQUEST FROM <TOOL>` and the request's title over its own labels, or `COMPLETE` and the saga's name, with the hint `Tab and Shift+Tab choose, Enter presses <focused label>, Esc closes`.
- A user gate step in a labeled chapter opens the dialog as that chapter's sign-off instead: `SIGN OFF ON CHAPTER <n>` over the chapter's label, the step as `Step <n>: <goal>` in muted text beneath, and then edge to edge one row per fact the window can read, each left out when it has nothing to say: `Changed` with the project's uncommitted change as `<files> files, +<added> -<removed>`, counting tracked changes from `git diff --shortstat HEAD` and each untracked file from `git ls-files --others --exclude-standard` as one file of its lines added, `Reviews` with the chapter's passed reviewer steps and its resolved findings as `<n> passed, <k> findings resolved`, `Screenshot` and `Design` with the newest file in `.saga/screens/` and in `.saga/design/` written since the project's last commit, each a PNG or JPEG of at most 64 MiB whose checked copy in the temporary folder opens with `xdg-open` on a click, once the file is still a regular file starting with that format's bytes, and `On accept` with the goal of the step after it, or `the saga is complete` after the last; the buttons, keys and hint stay those of any step.
- In the dialog Tab and Shift+Tab move the focus ring between its two buttons, wrapping at either end, Enter runs the focused button's command and a click runs the clicked button's, whichever is focused, bound to the question it was opened for, and closes the dialog, and Esc closes it unchanged; while its reason field is focused typed keys go into it, Tab moves from it to the buttons, and while the dialog is open no other shortcut acts, and a target whose buttons are dimmed, because a command of that saga or the strip runs, opens no dialog.
- A dialog whose target is gone before Enter, as a request another press answered, closes on the next read without running anything.
- With no dialog open, Tab and Shift+Tab move a focus ring through every button in the window, top to bottom, wrapping at either end: the header's sign-off pair, then the stopped row's pair, then the requests strip's pairs, as the strip sits under the list; the tab bar takes no focus, and the list glides so the ringed button stays in view.
- The ring is two pixels wide and three out from its button, in the color of the primary button of its pair, amber beside an amber Accept or Begin and blue beside a blue one, on both buttons of that pair; the dialog's ring follows the same rule.
- Enter runs the ringed button exactly as its click does; a click anywhere, a read that removes the ringed button, or a tab switch, a new run or a new decision at the ringed place clears the ring until the next Tab, so Enter never presses a sign-off the ring was not placed on.
- While the active step's row lies out of the list's view, a pill at the bottom center of the list reads an arrow toward it, `Active step <n>` and `Ctrl+G`; a click on it, or Ctrl+G, glides the list to center that row, as a poll does, and the pill goes once the row is in view.
- While `saga status` prints a `running: check` or `running: review` line for a step, a shine five characters wide, white at its center and fading toward the gray at either edge, walks one character at a time along that step row's gray gate label, `command gate` or `agent review gate`, the rest of the label keeping its gray; with no `running:` line the label stays plain, so a step whose check or reviewer runs reads apart from one that only waits.
- The pill is drawn as a tab, by the same component the tab bar draws, in the shown tab's surface, its arrow where a tab's state icon sits, and Tab passes it by, since Ctrl+G, shown on it, already reaches it from the keyboard.
- With no active step the pill names the row the list centers instead, `Step <n>` for the last step of a complete saga, and a saga waiting to begin, whose list reads from the top, shows no pill; the shortcuts dialog lists Ctrl+G.
- While the run log is scrolled up from its newest line, a pill at the bottom center of the log reads a down arrow, `Latest` and `Ctrl+J`, drawn by the same tab component as the list's pill in the shown tab's surface; a click on it, or Ctrl+J, glides the log to its newest line as the list's pill glides the list, and the log follows new lines again from there; the pill goes once the log follows its newest line again, and lines streaming in never bring it back, since only a scroll by the user stops the log following, Tab passes it by, and the shortcuts dialog lists Ctrl+J.
- It checks its arguments before opening any window, so with a project that is not a directory it prints a usage message and exits 2 with no display needed.
- One window serves each user's session: `saga-window` first checks every project as above, then resolves each to an absolute path and sends them all at once, each ended by a NUL byte, which no path can hold, to the window listening on its socket, then exits 0 without opening a window: `$XDG_RUNTIME_DIR/saga-window.sock` for the `--all` window, else `$XDG_RUNTIME_DIR/saga-window-<hash>.sock`, `<hash>` sixteen hex digits of FNV-1a over the sorted absolute project paths, each ended by a NUL byte, so opening the same projects again in any order reaches the window already showing them, while another repository's window opens beside it.
- The window answers each request with one byte once its projects joined the window's list, and `saga-window` exits 0 only on that answer; a window that closes the request unanswered, as one restarting onto a new build does, is sent it again, connection refused included, until `RESEND_FOR`, set in `crates/saga_window/src/socket.rs`, passes, so no project sent during a restart is lost.
- The running window adds each sent project it does not already watch, with a tab per started saga in it, and skips one it watches, so running `saga window` from several agents fills one window; the folder name shows beside each tab once more than one project is watched.
- Only when no window answers does `saga-window` open one, which then listens on that socket; a socket left by a crashed window refuses the connection, so the new window removes it and listens in its place, holding the lock file `saga-window.lock` beside it while it does so two windows starting together never both listen; any other file at that path is left alone, and `saga-window` prints why and exits 2.
- Sharing holds within one `$XDG_RUNTIME_DIR`, so each user's session has its own window; with it unset, `saga-window` opens its own window every run, listening on nothing, since no per-user runtime folder holds the socket safely.
- The `--all` window also shows every saga started anywhere for this user, and a window without `--all` reads no registry: it reads the registry `$XDG_STATE_HOME/saga/projects`, or `$HOME/.local/state/saga/projects` when that variable is unset, whenever the registry's folder changes, and watches each listed project, reading those whose `.saga/state` folder holds a started saga and keeping the `.saga/` watches of the rest, so a saga started again in a registered project shows on that write without the registry changing, beside the projects it was given or sent, so a saga started in another project appears as soon as it is registered, without running `saga window` there.
- A listed project with no started saga left, as after `saga end --reason <text> <name>` of its last saga or a deleted checkout, shows no tab, while its requests still show in the requests strip, and the window never writes the registry.
- The window reads no tool's decided records, state folders or names: it knows another tool only by the requests it files and the `accept` and `reject` commands each press runs, so a tool the user adds needs no change to the window.
- Every `saga` command that finds a started saga in its project, `start` once it has written the state and every other command once it has read one, whatever its own outcome, adds the project to the registry when it is not listed yet, so sagas started before the registry existed join on the next command run there.
- The registry lists absolute project folders, each ended by a NUL byte; adding one takes the lock `projects.lock` beside it, drops listed projects whose `.saga/state` folder is gone, and replaces the file whole through a temporary file renamed over it, so the window never reads a half-written list.
- A failure to update the registry adds one line to stderr starting `warning: `, after anything the command prints there itself, and leaves the command's own output and exit code unchanged; with neither `$XDG_STATE_HOME` nor `$HOME` set there is no registry and nothing is added.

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

- It drives every started saga as [`saga go`](#saga-go) states, so a check or review that runs for minutes never holds the stop, and exits 2 with the stop message once a run stops on something the agent answers, or with the press line once an acted press leaves no new stop, for the harness to wake the session with it; it exits 0 after `WAIT_TIMEOUT` having woken nothing, so the session sleeps, and a later stop of the same session replaces it.
- A stop only the user answers never wakes the agent: the driver waits on the user's answer, drives again after an Accept, and wakes the agent with a Reject's reason.
- A harness whose background command has a timeout sets it to at least `WAIT_TIMEOUT`.

The Claude Code hooks below wire these three points into Claude Code, as one example of a harness doing so.

## Agent interface

`docs/agent-interface.md` shows every way an agent meets saga, scenario by scenario, with the exact text each command, hook, brief and stop prints.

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

Each step's `check` names one of seven gates in `gate`, each opening only when its condition holds:

- `command_succeed` runs `run` with `sh -c` and opens when it exits 0; a step that wants a failure, such as tests that fail first, writes `!` in `run`, as `! cargo test`, and a step that needs one exit code says so in `run`, as `grep -q TODO src; test $? -eq 1`.
- A `command_succeed` or `agent_build` check may also name `output`, as `{ gate = "command_succeed", run = "grep -c TODO src/main.rs; test $? -le 1", output = "0" }`, and then opens only when `run` exits 0 and its standard output, with trailing whitespace removed, equals `output` exactly; a check with `output` keeps the command's standard output out of the terminal, and a failed check's stop prints `expected output <output>, got <actual>` beneath the usual failure line, the actual output trimmed of trailing whitespace and shown whole.
- `file_exists` opens once a regular file exists at `path`, never a folder.
- `file_updated` opens once `path` was written since the step's work checkpoint, as `SAGA_STATE` below, and is not empty; a `path` ending in `/` names a folder and opens once a file in it is not empty and was written since then, as `.saga/screens/` for a screenshot step.
- `file_sections` opens once the file at `path` holds, for each text listed in `sections`, a line that reads exactly that text with trailing whitespace ignored, as `{ gate = "file_sections", path = "README.md", sections = ["## Install", "## Usage"] }`, so a line that only mentions a heading never counts; a failed check's stop prints `<path> lacks <heading>, <heading>`, naming every missing heading in list order, or `<path> does not exist` when no regular file is there, and counts one failure as any failed check does.
- `sections` must list at least one heading, each one nonblank line: an empty list exits 2 at any command with `sections in <path> must list at least one heading`, and an item that is blank or holds a newline with `section <k> in <path> must be one nonblank line`, `<k>` counting from 1.
- A `file_sections` step's `check:` line reads `` `<path>` must hold <n> sections ``, and its `path` and `sections` are part of the saga's hash, so editing either needs the user's Accept, as editing a `run` does.
- A `command_succeed`, `hooks.build`, `file_exists`, `file_updated` or `file_sections` check may name `cwd`, the folder it runs in, as `{ gate = "command_succeed", run = "cargo test", cwd = "../components" }`, so a chapter checks the files of another repository beside the project: `cwd` resolves from the folder saga runs in, never from the saga file's folder, and may be absolute or lie outside the project; a command check runs with it as its working directory, and a file check reads its `path` from it.
- `SAGA_STATE` stays an absolute path in every folder, and a `file_updated` check with `cwd` compares its file against the project's own work checkpoint, so a file in that folder written before the step began fails and one written during it passes.
- A check with `cwd` ends its `check:` line ` in <cwd>`, as `` command `cargo test` must pass in ../components ``, while the agent log's `tool:` line stays the command alone; `cwd` is part of the saga's hash, so pointing a step's check at another folder needs the user's Accept.
- A `cwd` that is blank exits 2 at any command with `cwd in <path> must name a folder`, `cwd` on an `agent_review` or `user_review` step makes the saga invalid as any unknown field does, and a `cwd` that names no folder when the check runs fails it with `not yet: working folder <cwd> does not exist`, running nothing and counting one failure as any failed check does.
- `hooks.review` makes the step an agent review gate, `hooks.build` an agent builder gate and `user_review` a user gate, as Gates states.
- `output` on any other gate, `run` on a gate other than `command_succeed` and `agent_build`, `path` on a gate other than `file_exists`, `file_updated` and `file_sections`, and `sections` on a gate other than `file_sections`, make the saga invalid, as any unknown field does.

A step may instead hold only `saga = "<name>"`, which splices in every step of that saga at its place, so a saga composes from others:

```toml
name = "Window"

[[step]]
saga = "plan"

[[step]]
saga = "feature"
```

- A name holding no `/` and not ending in `.toml` resolves to the first of `chapters/<name>.toml` in the project, `.saga/chapters/<name>.toml` in the project, and `chapters/<name>.toml` in the global folder, `$XDG_CONFIG_HOME/saga/` when that variable is set and not empty or `~/.config/saga/` otherwise, never to `sagas/`, so a saga in `sagas/` is never included by name, and anything else is read as a path, whichever folder it names, and every include at any depth resolves from the directory saga runs in, never from the including file's folder; the included saga's own `name` never replaces the including saga's heading and labels nothing.
- `.saga/chapters/` holds chapters kept out of git with the rest of `.saga/`, as `.saga/sagas/` holds one-off sagas; a name found in both `chapters/` and `.saga/chapters/` exits 2 at every command reading the saga with `<name> is in both chapters/ and .saga/chapters/: rename one`.
- A name found in none of the three exits 2 with `no chapter <name>: looked in chapters, .saga/chapters, <global>/chapters`, `<global>` the global folder's path, naming every folder searched in order; a name read as a path that cannot be read exits 2 with `cannot read <path>: <reason>`.
- An `on_dirty` name resolves exactly as an include does, refusals included.
- An included saga may include others, nesting at most 64 deep, and one saga may be included more than once where that forms no cycle.
- Every command counts the spliced steps as one list, so `step <n> of <total>` and `saga status` number them in order.

A top-level entry may also hold `id = "<slug>"`, which saga writes when an entry has none, as Editing a saga states, and `label = "<text>"`, which starts a chapter:

- An include holding `label` is a chapter labeled by it, and includes nested inside it stay in its chapter, so chapters never nest; an include without one starts no chapter, its steps staying in the chapter around it, since an included saga such as `tdd` is a way of working, not a part of the plan.
- A step entry holding `label` starts a chapter running to the next labeled entry or include, and the steps before any label form an unlabeled chapter, which `status` heads with no `chapter` line.
- An entry holding only `milestone = "<label>"` starts a milestone, a collection of chapters such as a release and the chapters leading to it, so one long saga holds several releases; the milestone holds every entry after it up to the next milestone entry or the end of the saga, and passes when the last of them is passed.
- A milestone entry has no steps, needs or id of its own and no chapter number; an entry holding `milestone` beside any other key exits 2 at any command with `a milestone entry holds only its label`, an empty label exits 2 with `a milestone needs a label`, and a milestone entry with no entry after it before the next milestone or the end exits 2 with `milestone <label> holds no chapters`.
- A milestone entry belongs in the started saga file; one in an included file exits 2 with `milestone in <path> is allowed only in the started saga file`.
- A saga with no milestone entry has no milestones, its bar drawing no tick and folding nothing; `milestone = true`, the old flag, exits 2 with `milestone is a label now: write milestone = "<label>" on its own entry before the chapters it holds`.
- Labeled chapters are numbered 1, 2, 3 in file order, in plain digits, and the unlabeled chapter takes no number, so the first labeled chapter is chapter 1 whether or not steps come before it.
- An entry saga has written no id for, as in a saga started from the global folder, is known by its position among the top-level entries other than milestone entries, `@1` for the first, so the state can name it.
- Two top-level entries sharing an id, and an id starting with `@`, exit 2 at any command.
- An id holding anything but ASCII letters, digits, `_` and `-`, such as `phase.one`, exits 2 at any command, since it names a request and must never reach outside the unlock folder.
- A saga name, label or goal holding a control character, such as a newline, a carriage return or a NUL, exits 2 at any command, in the started file and in every file it includes, since `status` prints each on one line the window reads.
- A step holding `saga` beside `goal` or `check`, or holding neither, an included saga that cannot be read, is invalid, or has no steps, and a saga that includes itself through any chain, the same file however it is named, and includes nested deeper than 64, all exit 2, at `start` or at any later command.

A `file` path and a `command` resolve from the directory saga runs in, never from the saga file's folder.
An unknown key, an unknown kind, or a saga with no steps exits 2, at `start` or at any later command.

A reusable saga lives in `sagas/` and starts by name, a reusable chapter lives in `chapters/` and is included by name, and an agent writes a one-off saga or chapter for a single task anywhere and starts or includes it by path.
Each saga's state lives in `.saga/state/<name>.toml`: the saga file's path, the saga's hash as Noticing an edit states, each passed step's entry id and place, the active entry's id, the active step's place in that entry, its failure count, its round and any fix it is on, each passed step's round count above 1, its stop, who answers it and any question it asks, whether it is paused, how many answers the user has given, and the one running gate with its id's hash and the identities that prove it alive.
The hash covers every field of every spliced step, each after its length, but never its `next` texts, so guidance can change mid-run without an Accept; a passed step is found again by its entry id and its place among that entry's steps, so an edit to the steps before the one being worked is refused, as Editing a saga states.
An edit to a step waiting on the user is an edit like any other: the `edit` question is asked first, and the step's own question returns after it if the step is still there.
Every command that writes a saga's state takes the lock `.saga/lock` for one short read, check and write, never across a check's run or a wait on a reviewer or the user, so concurrent commands take turns and none waits on another's gate.
Every `command_succeed` and `agent_build` check runs with `SAGA_STATE` set to the path of its saga's current work checkpoint, a file under `.saga/checkpoints/` saga selects afresh whenever the work changes, a new active step, fix, review round, start or restart, and never for a check's own attempt, so a check such as `test PLAN.md -nt $SAGA_STATE` passes only on a file written since the step began, and an accepted edit selects a new checkpoint only when it removes the active entry, so a file written before any other edit still counts.
`saga start` writes `.saga/.gitignore` holding `*`, so the folder stays out of the project's git without an edit to its own `.gitignore`.
saga reads the saga file again on every command, so an edit to a running saga takes effect once the user accepts it:

- Adding, removing or reordering entries after the active one takes effect at once, and the active step stays the one the agent is on wherever entries move.
- A complete saga that gains a top-level entry after its last passed one becomes active again at that entry's first step.
- When steps are only appended to the end of a passed entry that may reopen, as Dependencies states, that entry is no longer passed, and the run takes it up at its first new step. No entry after it has begun, so no other work moves.
- A changed hash, waiting on the user's Accept as Noticing an edit states, an edit Dependencies refuses, and a saga file that is gone or invalid exit 2, naming the entry or file to fix.
- Each round count is saved with its entry's id, the step's place in it and the count.
- An attempt whose step's goal, check, agent or brief, or whose reviewer command, changed while it ran is cancelled in its outcome write, counting nothing, and the run decides again, so an edit made mid-review never passes unreviewed, except an edit only to `next` texts, which is no change to the work, so the outcome stands and the next step it prints reads the new wording.
- A running fix clears when its step passes or the saga starts over, while a step returning from its fixes to its review keeps its round.
- A reviewer command changed while its review runs cancels that review, printing `the reviewer command changed while the review ran`, and the run reviews again with the new command; any other config change cancels nothing.

## Project structure

- `Cargo.toml`: The workspace: its three crates and the dependencies, edition and version they share.
- `crates/saga/src/main.rs`: The CLI's entry, routing each command to its module.
- `crates/saga/src/commands/`: One module per command, such as `start`, `go`, `stop`, `accept` and `init`.
- `crates/saga/src/format/`: The saga file: reading it, splicing its includes and linting it.
- `crates/saga/src/requests/`: The user's requests and the saga's hash.
- `crates/saga/src/gates/`: The gates: command checks, reviews, builds and outcomes.
- `crates/saga/src/state/`: The state: its types, its store, progression through the steps, the runner record and the history log.
- `crates/saga/src/output/`: What commands print: the step, its hints and warnings.
- `crates/saga_window/src/`: The window, built as `saga-window`, with its reusable pieces in `crates/saga_window/src/components/`.
- `crates/saga_window/src/preview/`: The window preview, built as `saga-window-preview` from `window_preview.rs`: its component list, each component's states, and the made-up sagas they draw.
- `crates/saga_format/src/`: The facts both binaries read about files on disk: the project registry's path and the saga format version.
- `assets/`: The window's bundled files: the Inter and JetBrains Mono fonts in `fonts/` and the icons in `icons/`, the sounds living in the window crate's own `crates/saga_window/assets/sounds/`, Phosphor's own files copied unchanged beside the spinner.
- `scripts/`: `check`, the project's format, lint and test gate, whose test phase runs the CLI's crate alone, so the CLI never needs the window to build or pass, and then the whole workspace, and `sounds`, which writes the window's sounds into `crates/saga_window/assets/sounds/` with sox.
- `crates/saga/tests/cli.rs`: The CLI tests, each running the built binary in its own temporary project.
- `crates/saga_window/tests/window.rs`: The window tests that need no display, and `saga window`'s.
- `rustfmt.toml`: The format settings, 240-column lines and two-space indents.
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

saga is released under the [MIT license](LICENSE), copyright 2026 Dustin Dowell.

The window bundles the Inter typeface, copyright 2016 The Inter Project Authors, under the SIL Open Font License 1.1, in [assets/fonts/OFL.txt](assets/fonts/OFL.txt), the JetBrains Mono typeface, copyright 2020 The JetBrains Mono Project Authors, under the SIL Open Font License 1.1, in [assets/fonts/JetBrainsMono-OFL.txt](assets/fonts/JetBrainsMono-OFL.txt), and Phosphor's icons, copyright 2023 Phosphor Icons, under the MIT License, in [assets/icons/LICENSE](assets/icons/LICENSE), each copied into `assets/icons/`, where `scripts/dev/align-icons.py` shifts an icon by the eighth-pixel offset that renders it sharpest at the size the window draws it, wrapping its shapes in a `translate` and changing nothing else; every release archive carries `LICENSE`, `OFL.txt`, `JetBrainsMono-OFL.txt` and `PHOSPHOR-LICENSE` beside `saga` and `saga-window`, so the licenses travel with the binaries that embed the fonts and icons.
