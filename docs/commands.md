# Commands

Every command, the lines it prints, its exit codes, and the stops, reviews and findings a run goes through.

## Usage

Run each from the project's root.

Every command exits 0 on success, 1 from `status` while a saga is running, paused or stopped for the agent, 2 for bad usage, a bad saga file, no saga started, a refused command, or a run that stopped on something the agent answers, and 3 from `status` once every saga left waits for the user.

### Rules every command shares

- A project runs any number of sagas at once, each known by its name, the file stem of `start`'s argument, such as `plan` for `sagas/plan.toml`, which `--saga`, `status --list`, `end`, the state's path, the sort order and the window's tabs all use, and `start` exits 2 on a stem holding whitespace.
- A saga or chapter file may declare `version = 1`, the saga format it is written for, set by `SAGA_VERSION` in `crates/saga_format/src/version.rs`; a file declaring another version exits 2 at any command with `<path> declares saga version <n>, but this saga reads version <m>: update the file first`, and the window draws no steps of a saga whose file declares no version or another one, or that saga refuses to read, showing its tab with only the refusal and, while an end waits, that request's buttons, so it is always pressable in the window; a saga saga refuses with neither waiting shows no tab. Every library file declares it.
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
  - `init`: `hint: copy the chapters in saga's library/ folder into ~/.config/saga/ or the project, then saga start <name>`; `end`: `hint: saga status shows what else is started`.

### `saga --version`

- `saga --version` and `saga -v` print one line, `saga <version>`, on standard output and nothing on standard error, and exit 0, with no hint block, so a script reads the binary's name as the line's first word and the rest of the line as the version text, any ` (devel)` included; they need no project, take no lock, write nothing and run inside a check as well.
- `<version>` is the release tag the binary was built for, as `v0.1.54`, when the build was given `SAGA_VERSION`, which the release's archive job sets to the tag it publishes; any other build, as `cargo install --path crates/saga` from a clone, prints `<workspace version> (devel)`, as `saga 0.1.0 (devel)`, so a build that is not a release never reads as one.
- `saga-window --version` and `saga-window -v` print `saga-window <version>` the same way, from the same `SAGA_VERSION`, opening no window and reading no config, and `saga window --version` and `saga window -v`, which pass their arguments on to `saga-window`, print that same line.
- The flag stands alone: `saga --version` or `saga-window --version` with any other word beside it exits 2 with its usage, as every unknown form does, and the saga usage lists `saga --version`.

### `saga init`

- `saga init` writes no chapters, sagas, scores or scripts, and `saga` embeds none: the chapters and scripts to start from are in this repository's `library/`, as [The starter set](sagas.md#the-starter-set) states.
- `scripts/check` goes into each project and is filled in there, since chapters run `scripts/check lint`, `test` and `cov` from the project folder; `scripts/review` goes beside the config that names it, in the project for a `hooks.review` set in `.saga/config.toml`, or in `~/.config/saga/scripts/` for one set in the global config.
- `saga init` asks for the agent review command when the merged config names none: it prints `agent review command (the reviewer a run hands each review step to, such as sh ~/.config/saga/scripts/review <agent>):` and reads one line from standard input.
  - A non-empty answer is written as `hooks.review` in the `[saga]` table of the project's `.saga/config.toml`, created when missing, keeping every other key the file holds, and `saga init` prints `wrote .saga/config.toml`.
  - An empty answer, or standard input at its end, as when an agent runs `saga init` with nothing piped in, writes nothing and prints `hint: set saga.hooks.review in .saga/config.toml or the global config before a run reaches a review`.
  - When the merged config's `hooks.review` holds a command with anything but whitespace, or a list a run accepts, `saga init` asks nothing and prints `kept the saga config`; one holding only whitespace counts as unset, is asked for, and is replaced by a non-empty answer.
  - A config file that a run would refuse as unreadable exits 2 with the same `cannot read <path>: <reason>`, changing nothing in it.
- `saga init` given any argument exits 2 with the usage, and a `.saga/config.toml` it cannot create or write exits 2 naming the path.

### `saga start`

- `saga start [--force] <saga>` begins a saga, an argument holding no `/` and not ending in `.toml` resolving to `sagas/<name>.toml` under the current directory, or to `.saga/sagas/<name>.toml` when only that exists, and anything else read as a path, and leaves the new run stopped for the user with a `begin` question: no step is active, and it prints that stop's block, `<Name>: waits for the user to begin it`.
- After that block's first line, `saga start` prints `state: <path>`, the absolute path of the run's state file `.saga/state/<name>.toml`, and `window: saga window <project>`, the project's absolute path single-quoted whenever it holds anything but letters, digits, `/`, `.`, `_` and `-`, so the line runs as printed; the unlock folder stays unnamed.
- Until the user begins it, `saga go --saga <name>` exits 2 with `<name> waits for the user: begin`.
- The window's Begin runs `saga accept --id <id>` on the `begin` question, which makes the first step active, printing `begun <name>`. A reject leaves the saga waiting to begin, its reason shown to the agent.
- Without `--force`, `saga start` exits 2 while a saga of that name is started and not complete, one reopened by an appended step included, and while a saga of that name, complete or not, was started from another path, so `sagas/plan.toml` and `other/plan.toml` never share a state by accident; it replaces a complete saga's state started from the same path.
- `.saga/sagas/` holds one-off sagas, written for a single task and kept out of git with the rest of `.saga/`, so `sagas/` holds only the project's reusable sagas; a name found in both folders exits 2 with `<name> is in both sagas/ and .saga/sagas/: rename one`, starting neither, and a name in neither is looked for in `$XDG_CONFIG_HOME/saga/sagas/`, as [Where saga finds its config](config.md#where-saga-finds-its-config) states, and a name found nowhere exits 2 with `no saga <name>: looked in <folder>, <folder>`, naming every folder searched in order; `saga lint` and `saga status --preview` resolve a name the same way.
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
- It prints `passed step <n>` or `passed fix <k>` as each gate passes, then the block `saga status` prints for where the saga stopped, with `since your last answer:` and one line per passed gate under its first line, `passed <n>. <goal>`, `passed fix <k>` or `reviewed <n>. <goal> (approved, <k> rounds)`, `(approved)` alone for a review approved on its first round and `(approved, <s> findings skipped, <k> rounds)`, `1 finding skipped` for one, when saga skipped any, the rounds left out on the first, at most 10 then `and <k> more`, and, for a failed check, its last 40 lines under the `stop:` line. It exits 2 when a saga stopped for the agent, and 0 otherwise.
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
- an entry whose need has not passed, as [Dependencies](sagas.md#dependencies) states.

The agent answers it with `saga go`, once it has fixed what the stop names.

A stop for the user asks one question, of one of these kinds:

| Kind | Raised by | Accept | Reject |
| --- | --- | --- | --- |
| `begin` | `saga start` | the first step becomes active | the saga still waits to begin |
| `sign-off` | a `user_review` step | the step passes | a stop for the agent, the reason its finding |
| `escalated` | a reviewer that escalated or gave no answer | the step passes | a stop for the agent, the reason a finding of that round |
| `capped` | the round cap | the gate runs again, its count cleared | a stop for the agent, its count cleared and the reason a finding |
| `end` | `saga end` on an unfinished saga | the saga ends | the saga goes back to the stop it was at |
| `restore` | `saga restore` | the kept run comes back | nothing changes |

- After an Accept the run goes on: the session's waiting driver sees the answer and drives, and with no driver waiting the saga reads `running` with `next: run saga go`.
- Every Reject carries a reason, which reaches the agent: as a finding where the table says so, and otherwise as a `rejected: <reason>` line on the saga's block. `saga go --session` wakes the agent with it.
- Accepting a `capped` question never passes a check that fails, so a gate still opens only when its condition holds; to skip a check for good, the user has the agent edit the saga.
- A saga asks one question at a time. An `end` raised while another question waits is asked first, and once it is answered the older question returns only if the step that raised it is still there and still stopped.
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
- An `approve` passes the step and the run goes on, and so does a `reject` none of whose findings stand, as [Which findings stand](gates.md#which-findings-stand) states; a `reject` with any left stops the run for the agent with those, or for the user with a `capped` question when it reaches the round cap; an `escalate` stops it for the user with an `escalated` question; a review cancelled because the saga file changed during it counts nothing, and the run decides again.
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

- A reviewer's `reject` gives its findings that stand, numbered from 1, each on one line, and a user's Reject gives its reason as one finding. Each stays open while the agent works on it.
- `saga go` closes every open finding of the round as it starts the next review, or asks the user again, so the next answer says what is still wrong. With `on_dirty` fixes they stay open through the fixes and close as the review after the last one starts.
- saga never claims a finding was fixed, since only the next review can say so: a closed finding reads `answered`.
- An agent that will not fix a finding, because a settled decision or a later step already answers it, writes why into `.saga/decisions.md`. Every review brief carries what the working agent claims is settled, worded as its claims for the reviewer to check, never as rulings: each line of `.saga/decisions.md`, when that file exists, under `Decisions the working agent copied from PLAN.md, which you check against PLAN.md before relying on them:`; a `.saga/decisions.md` that exists but cannot be read stops the run with `cannot read .saga/decisions.md: <reason>` before issuing any id, counting nothing, so no reviewer runs without the decisions it was promised.
- saga keeps each skipped finding with its round, with why it was skipped, and never asks the agent to answer it. After the `finding:` lines `saga status` prints `skipped: <n> findings, kept in the agent log`, or `skipped: 1 finding, kept in the agent log`, when the open round has any, and then `second opinion failed: <why>` when it did. An approval that skipped any reads `(approved, <n> findings skipped)`, or `(approved, 1 finding skipped)`, in the lines after `since your last answer:`, the round count after it.
- `saga status` prints one `finding: <k>. <text>` line per open finding after the check, and `saga status --steps` lists them under the active step after any fix lines, each indented six spaces, labeled `open` or `answered` padded to eight characters, then a space, `<k>. ` and the finding.
- Findings are kept by round: the findings a rejected review gives belong to that review's round, so the first rejection's findings are round 1's while `saga status` already prints `round 2`. When the next review ends the round, or the step passes, that set stays with the step in the state, cleared only when the saga starts over or an edit removes the step.
- Kept rounds are a record and never change, and only the live findings of the round under way decide anything.
- `saga status --steps` lists a step's kept rounds under it, then on the active step its live findings, each set headed by a line `    round <k>` indented four spaces, the heading printed even when a step has one round, a round with no findings headed alone once its reviewers approved it or an escalation stopped it, and nothing printed for a step whose review never ended a round. On the first rejection of step 9 it prints:

  ```text
    active  9. Review the tests (round 2)
      round 1
        open     1. src/window.rs:3748: asserts only the command (rule: A test covers what the step promises)
  ```

  and once a later review is clean and the step passes:

  ```text
    passed  9. Review the tests (2 rounds)
      round 1
        answered 1. src/window.rs:3748: asserts only the command (rule: A test covers what the step promises)
  ```
- Under a round's findings `saga status --steps` prints each skipped one, `      skipped  <k>. <finding>: <reason>`, numbered from 1 on its own, then `      failed   second opinion: <why>` when it failed.
- saga records each round's reviewers, their names and models in list order as the head lines name them, with the round when its review is issued, and `saga status --steps` prints them on the round's heading, `    round <k> / <name> (<model>), <name>`, or `    round <k> / user` for one the user rejected, a round the reviewers approved or one an escalation stopped keeping its heading even with no finding, so the window draws its `no findings` row under it; under each kept round, after its findings, it prints each fix that ran in answer to that round, `      done     <goal>` for a fix that passed and `      stopped  <goal>` for one the round left unfinished, a round whose review approved or reached its cap listing none, while the live round prints its fixes as `done`, `active` or `locked`.
- The window shows the findings indented under their step, the active one and every passed one alike, each with its own state icon, an open circle for an open finding and a check for an answered one, each round's under a muted `round <k>` label in the same checklist, always shown, with that round's tokens beside the label and the row's right column holding only its gate, as `.saga/design/stacked-meta.png` draws, so a review with findings reads as issues being answered, and a passed step shows how it got through review.
- A round's skipped findings fold into one muted row under its findings, `<n> skipped`, which a click opens to show each with its reason, muted, and closes again. A round whose only findings were skipped keeps its `no findings` row above it.
- Each round label in the step list reads as `saga status --steps` heads the round, `round <k> / <reviewers>`, its findings under it, then the fixes that ran in answer to it, placed as `.saga/design/round-rows.png` draws and colored as `.saga/design/round-rows.md` lists: answered findings in the passed green, the fixes the agent ran in blue, a done fix with its check and the running fix with the active step's spinner, so the agent's work on the findings reads apart from what passed, and a fix not yet started muted; a round whose review gave no finding shows a row `no findings` under its label, with the passed check and in the passed green as an answered finding draws, as `.saga/design/no-findings-row.png` draws, worked out by the window from the round having no finding, never asked of the reviewer, its token count staying beside the label.

### `saga status`

- `saga status [--saga <name>] [--session <id>]` prints a short block for each started saga, or the one `--saga` names, sorted by name with one blank line between, writing nothing and starting nothing:
  - its first line, one of `<Name>: running step <n> of <total>`, `<Name>: stopped at step <n> of <total>, for the agent`, `<Name>: stopped at step <n> of <total>, for the user`, `<Name>: paused at step <n> of <total>` or `<Name>: complete`, with `, fix <k> of <m>` after the total while on a fix and then `, round <k>` past the first round, a saga that has not begun reading `<Name>: waits for the user to begin it`;
  - `running: check`, `running: build` or `running: review` while a gate runs, followed by ` (pauses after it)` once `saga stop` was given;
  - `stop: <what>` on a stop: `check failed: <reason>`, `build failed: <reason>`, `review rejected`, `rejected by the user`, `entry <id> needs <name>, which has not passed`, or for a question its kind and title, as `sign-off: <goal>`;
  - `id: <id>` on a stop for the user, then each line of the question's `detail` indented two spaces, then `rejected: <reason>` when the user rejected this question and it still stands;
  - `goal:` and `check:` of the active step or fix, when there is one, one `finding: <k>. <text>` line per open finding, and the `skipped: ` and `second opinion failed: ` lines [Findings](#findings) states;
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
- Ending any other saga, running, stopped, paused, not yet begun, complete with an edit that adds work, or broken, is the user's decision: `saga end` asks an `end` question, prints `end of <name> waits for the user` and exits 3, and the window shows END REQUESTED with the reason and End and Keep buttons on the saga's row, the question showing even for a saga the window otherwise hides as broken.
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
- A restored run comes back as it was ended, its passed steps passed, its stop and any question kept; a saga file changed since its end is an edit like any other, which the next `saga go` takes.
- A restore request of a saga with no tab shows in the window's requests strip as `restore <name> run <id>` with Leave and Restore, each running its command at the click as a strip row's Accept and Reject do for its one request, while the sign-off dialog opens by itself for a restore request that arrives after the window's first read.
- `saga end --run <id>` acts only on run `<id>`, the id `saga status --list` printed, and otherwise exits 2 with `<name> was restarted since run <id>; it acts on no other run`, ending nothing; a request is bound to its run, so a press after a restart exits 2 as stale.

### `saga accept` and `saga reject`

- `saga accept [--id <id>]` and `saga reject [--id <id>] <reason>` answer the question a saga asks the user, as the window's buttons run them; the agent never runs them, as Prevention states.
- The window always passes the id it drew, so a press never answers a newer question. Without `--id` they answer the one question waiting in the project, and with several exit 2 with `several sagas wait for the user: name one with --id`, then one line for each, `<id> <name>: <kind>: <title>`.
- Each takes saga's lock, does what the table in [Stops](#stops) states in one state write, removes the request file and exits 0, never running a gate itself, so a press returns at once. An end writes its record first, so an answer cut off anywhere finishes at the next command without acting twice.
- `saga accept` prints `begun <name>`, `passed step <n>` for a `sign-off` or `escalated` question, `step <n> runs again` for a `capped` one, `ended <name>` or `restored <name> run <id>`, then the saga's block.
- `saga reject` prints `rejected step <n>: <reason>` for a question that names a step, and otherwise `not begun <name>`, `kept <name>` or `left <name> run <id>`, then the saga's block.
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
- On a saga started from the same file, `saga lint` also checks the file against the run's state with the checker every command uses, and prints, after the warnings, one line `error: <refusal>` for every entry the file breaks, `<refusal>` the text any command would exit 2 with for it, as `error: entry c12 has begun, so c9 cannot go before it: put c9 after it`: a passed or active entry placed after unfinished work, steps appended to a passed entry once a later one has begun, and an edit to the steps of the entry being worked that Editing a saga refuses; a removed entry is no error, since an edit may remove any.
- When any `error:` line printed, `saga lint` exits 2, ahead of the exit 1 for a weak check, ending with the same hint block; it still writes nothing, takes no lock and finishes no cut-off decision. A sound edit prints nothing and exits 0.
- Run `saga lint <saga>` after every hand edit of a started saga's file, before any other command, and put back each break it names.
- `saga lint` with no argument or more than one exits 2 with the usage.
- Other forms that count files or test freshness, such as `test "$(ls out | wc -l)" -gt 0` beside other words, are warned on only when they hold `wc -l`; any other is left to review.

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

### `saga watch`

`saga watch [--all | <project>...]` is for the window on [Windows](windows.md), never for a person or an agent, so the usage line leaves it out.
It tells the window of changes to files inside WSL, which Windows is not told of, and holds the window's socket there.

- It reads one request on each line of stdin, and prints one event on each line of stdout. In a path, `\` is written `\\`, a tab `\t` and a newline `\n`, a folder that is not UTF-8 is left out, and a name that is not is told as the folder alone, with no name.

| Request | Meaning |
| --- | --- |
| `watch <folder>` | Tell of each file created, written, renamed or removed in the folder; for one that does not exist yet, tell once it does, as `changed <folder><tab>` with no name |
| `done <folder>` | Stop telling of that folder |
| `taken` | The window has listed what the oldest `sent`, `all` or `preview` it has not answered yet named |

| Event | Meaning |
| --- | --- |
| `ready` | Printed first, once this window holds the socket |
| `joined` | Another Windows window holds the socket and took the projects; `saga watch` exits 0 |
| `changed <folder><tab><name>` | That file of that folder changed |
| `lost` | More changed than could be told: read everything again |
| `sent <project>` | `saga window`, or a second start on Windows, sent this project |
| `all` | `saga window --all`, or a second start on Windows with no project, asked for every started saga |
| `preview <project><tab><saga>` | `saga window --preview` sent this preview |

- A line it cannot read ends it: it prints `saga watch: cannot read <line>` to stderr and exits 2.
- It exits 0 once stdin closes, so closing the window leaves nothing running.
- It holds `$XDG_RUNTIME_DIR/saga-window-windows.sock`. `saga window` sends its projects or its preview to that socket before it looks for a Linux window, and exits 0 once it is answered, which is after the window has sent `taken` for each of them; with `--tab` it does not, as with a Linux window.
- It resolves each project from the current directory, and refuses one that is not a folder with exit 2: `<project> is not a folder`.
- A socket left by one that was killed is replaced.
- With `XDG_RUNTIME_DIR` unset it holds no socket and prints `ready` at once.

## Agent interface

`docs/agent-interface.md` shows every way an agent meets saga, scenario by scenario, with the exact text each command, hook, brief and stop prints.
