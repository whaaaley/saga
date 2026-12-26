# Commands

Every command `saga` has, what it prints, and what its exit code means.

A saga's life from the command line looks like this, each command run from the project's root:

```sh
saga lint greeting     # is the saga file sound?
saga start greeting    # begin at the first step
saga status            # what is the agent to do now?
saga go                # run the checks, and stop where one does not pass
saga end --reason "done" greeting
```

## Usage

| Command | What it does | Who runs it |
| --- | --- | --- |
| [`saga start`](#saga-start) | starts a saga at its first step | you or the agent |
| [`saga go`](#saga-go) | runs every gate it can, until one needs someone | the agent, and its stop hook |
| [`saga status`](#saga-status) | says where each saga stands | anyone |
| [`saga stop`](#saga-stop) | pauses a saga | you or the agent |
| [`saga end`, `saga restore`](#saga-end) | finishes a saga for good, or brings one back | you or the agent |
| [`saga accept`, `saga reject`](#saga-accept-and-saga-reject) | answer a sign-off | you, through the window's buttons |
| [`saga lint`](#saga-lint) | names weak checks and edits that break a run | anyone |
| [`saga init`](#saga-init) | sets your reviewer, and shows the stop hook | you |
| [`saga issues`](#saga-issues) | prints the project's backlog | the window |
| [`saga window`](#saga-window) | opens the window | you |
| [`saga watch`](#saga-watch) | tells the window on Windows what changed inside WSL | that window |
| [`saga --version`](#saga---version) | prints the version | anyone |
| [`saga --help`](#saga---help) | prints how each command is written | anyone |

Every command exits with one of four codes:

| Exit | Means |
| --- | --- |
| 0 | it worked |
| 1 | from `status`: a saga is running, paused or stopped for the agent; from `lint`: a check is weak |
| 2 | bad usage, a bad saga file, no saga started, a refused command, or a run that stopped on something the agent answers |
| 3 | from `status`: every saga left waits for the user |

[Running a saga in CI](ci.md) shows what each means for a job.

The examples on this page leave out the [hint block](#the-hint-block) that most output ends with.
The rest of the page takes the ideas first, [stops](#stops), [reviews](#reviews) and [findings](#findings), and then each command.

## Rules every command shares

### Names and states

- A project has one saga, and new work goes to its end as chapters. [`saga start`](#saga-start) refuses a second one, while sagas already started side by side carry on.
- A saga is known by its name, the file stem of `start`'s argument, such as `plan` for `sagas/plan.toml`.
- `--saga`, `status --list`, `end`, the state's path and the sort order all use that name. `start` exits 2 on a stem holding whitespace.
- The saga file's TOML `name` is the heading people read. `sagas/plan.toml` holding `name = "Planning work"` is `plan` to `--saga` and `status --list`. It prints `Planning work: running step 1 of 2` in `status`, and `Planning work` atop `status --steps`, in the window's header and on its tab.
- `go`, `stop` and `status` take `--saga <name>`, naming any started saga, and exit 2 with `no saga named <name> is started` when there is none.
- A saga is started once `start` writes its state, `.saga/state/<name>.toml`, and stays started until ended. A complete one therefore stays in `status` and the window's tabs, so finished work stays visible.

A started saga is always in exactly one of six states:

| State | Means |
| --- | --- |
| `running` | a gate runs, or the next one is about to |
| `agent` | stopped for the agent |
| `user` | stopped for the user |
| `paused` | stopped by `saga stop` |
| `held` | stopped by the user, from the window |
| `complete` | every step has passed |

### The format version

- A saga or chapter file may declare `version = 1`, the saga format it is written for. `SAGA_VERSION` in `crates/saga_format/src/version.rs` sets it, and every library file declares it.
- A file declaring another version exits 2 at any command with `<path> declares saga version <n>, but this saga reads version <m>: update the file first`.
- The window draws no steps for a saga the CLI refuses to read, such as one with a gate it does not know. Its tab shows only the refusal.

### The `next:` line

Every step or stop a command prints ends with one `next:` line telling the agent what to do. `complete` has none.

| The saga is | The line |
| --- | --- |
| running a gate | `next: stop` |
| running with no gate started | `next: run saga go` |
| stopped for the agent on a failed check or build, or on a need that has not passed | `next: fix what failed, then run saga go` |
| stopped for the agent on findings, from a reviewer or the user | `next: fix each finding, then run saga go` |
| stopped for the user on a sign-off | `next: show the user the work, then stop` |
| a stuck step | `next: tell the user why it is stuck, then stop; run saga go once you have their answer` |
| paused | `next: tell the user the saga is paused, then stop` |
| stopped by the user | `next: stop, and wait for the user` |

A saga file can word the line itself:

- A step's own `next` replaces it while the agent works a command, file or `agent_build` step or fix, or a rejected `user_review` step, and `next_dirty` replaces it on a rejected review.
- A step's own key wins over its saga file's top-level default of the same name. An included step takes only its own file's defaults.
- `next` on an `agent_review` step, `next_dirty` on any other, and a text holding a newline exit 2 at any command.

Whenever more than one saga is started, each `saga go` in a `next:` or `hint:` line reads `saga go --saga <name>`, so the command it gives never refuses. A `saga go` in a text the saga file wrote itself is left as written when `--saga ` already follows it.

### The hint block

Output ends with a hint block for the agent reading it, after one blank line: one `hint: <text>` line saying what to know or read for the step ahead, then `rule: never loosen a check, and leave saga accept and saga reject to the user`, then the `next:` line where there is one. An agent reading from the bottom meets the next step first. The block names no file to read, so an agent that has only the command knows what to do.

- Every command prints it but `window`, `--version`, and `status` with any flag but `--saga` and `--session`, whose output the window, hooks and scripts read. Output that is only `<Name>: complete` has none either.
- Output holding several sagas' blocks gives each its own hint block, directly above its `next:` line.

The hint follows the state the output leaves, refusals and failures included:

| The saga is, or the command did | The line |
| --- | --- |
| a gate running | `hint: saga wakes you only when it stops for you` |
| no gate started | `hint: saga go runs every gate it can until one does not pass` |
| stopped on a failed check or build | `hint: saga runs this check again when you go` |
| stopped on a need that has not passed | `hint: saga checks the needs again when you go` |
| stopped on a reviewer's findings | `hint: going closes these findings and starts the next review; write why into .saga/decisions.md for any you will not fix` |
| stopped on a fix of a rejected review | `hint: going runs this fix's check; the review runs again once every fix passes` |
| stopped on the user's reason, on a `user_review` step | `hint: going asks the user again` |
| stopped on the user's reason, on any other step | the hint of the gate it runs |
| stopped for the user | `hint: the user answers this in the window` |
| paused | `hint: saga go --saga <name> takes it up again where it stopped` |
| stopped by the user | `hint: only the user lets it go on, in the window; saga go starts nothing until then` |
| a command left it complete | `hint: the saga is complete; add the next chapter at its end, then run saga go` |
| a refusal, exit 2, after the reason | `hint: run saga status to see every started saga` |
| `init` | `hint: copy the chapters in saga's library/ folder into ~/.config/saga/ or the project, then saga start <name>` |
| `end` | `hint: saga status shows what else is started` |

### One renderer

- Every line saga prints for an agent, and every brief it hands a reviewer or builder, is rendered by one renderer from one message per block. Each block therefore reads the same wherever it prints, byte for byte as [agent-interface.md](agent-interface.md) shows.

## Stops

A run only goes or stops, and each stop names who answers it. Nothing passes a stop but its answer.

A stop for the agent is one of:

- a check or build that failed;
- a review that rejected, or a fix of it whose gate did not pass;
- a step the user rejected;
- a step that is stuck, as [Stuck steps](#stuck-steps) states;
- an entry, a step or an included chapter, that names another in its `needs` which has not passed yet, as [Dependencies](sagas.md#dependencies) states.

The agent answers it with `saga go`, once it has fixed what the stop names.

Only a `user_review` step stops for the user, and with `approve_for_me` set only one the reviewer left to them, as [Approve for me](gates.md#approve-for-me) states. It asks for a sign-off: Accept passes the step, and Reject stops it for the agent with the reason as its finding.

- After an Accept the run goes on. The session's driver, the `saga go --session <id>` its stop hook started, waits for the answer and runs the next gates. With no driver waiting the saga reads `running` with `next: run saga go`.
- Every Reject carries a reason, which reaches the agent as a finding. `saga go --session` wakes the agent with it.
- Starting, ending and restoring a saga ask nothing and act at once.

### Stuck steps

A step is stuck when its reviewer escalates or gives no answer, or when it reaches [the round cap](#the-round-cap). It stops for the agent with `stop: stuck: <why>`, and the agent tells the user in the chat.

- `saga go` tries the step again, with its count of failures started over. It never passes a check that fails, so a gate still opens only when its condition holds.
- A stop hook's `saga go --session` reports a stuck step once and never tries it again by itself, so an agent does not loop on it.

### The sign-off

- A run reaching a `user_review` step stops there at once, counting nothing.

### The round cap

A step that keeps failing gets stuck, so an agent never loops on it.

- The cap is the saga config's `saga.round_cap`, a whole number of at least 1, or `DEFAULT_ROUND_CAP`, set in `crates/saga/src/gates/review.rs`, when the file or the key is missing. Any other value exits 2 with `cannot read <path>: saga.round_cap is not a whole number of at least 1`.
- A step's count rises by one on each review rejection. It also rises on each failed check that answers the agent's work: a check `saga go` runs again after the step stopped for the agent, or one that runs after a builder. A fix's failed checks count the same way.
- The first check of a step or fix the run has just reached counts nothing, since nobody has worked on it yet.
- The outcome that brings the count to the cap leaves the step stuck, the last failure as its reason.
- The count clears when the step passes, when `saga go` tries a stuck step again, when the user answers, and when the saga starts over.

### Fixes after a rejected review

An `agent_review` step may hold `on_dirty = "<saga>"`, resolved as an include is. That saga's steps become the step's fixes, each with a check of its own.

- Each fix must be a `command_succeed`, `file_exists`, `file_updated` or `agent_build` check, and the named saga may hold no `on_dirty` of its own. Each otherwise exits 2 at any command.
- A rejected review below the round cap always stops for the agent. When its step has `on_dirty` it stops on the first fix, showing the findings beside that fix's prompt and check.
- `saga go` then runs that fix's gate, handing an `agent_build` fix to the builder with the findings.
- When a fix passes, the run reaches the next one and runs its gate, stopping for the agent on the first that does not pass. After the last it goes on to the next review.
- A review rejection that reaches the round cap leaves the step stuck and starts no fix.

### Rounds

- A review step's round starts at 1 and rises by one on each rejection, by its reviewer or by the user, with or without `on_dirty`. It stays when the step returns to its review.
- It clears when the step passes or the saga starts over. Passing first records a round above 1 as the step's round count.
- A `user_review` step the user rejects counts its rounds the same way.

## Reviews

- A run on an active agent review gate issues its one-time id and starts the reviewer the saga config names, with the id in its brief on standard input. It waits for the printed answer, and never prints the id.
- A review with no answer within `REVIEW_TIMEOUT`, set in `crates/saga/src/gates/check.rs`, is rejected with `review timed out` and its reviewer stopped.

| The reviewer's answer | What happens |
| --- | --- |
| `approve` | the step passes and the run goes on |
| `reject`, none of whose findings stand, as [Which findings stand](gates.md#which-findings-stand) states | the same |
| `reject`, with any left | the run stops for the agent with those, or with the step stuck when it reaches the round cap |
| `escalate` | the run stops for the agent with the step stuck, the reason the reviewer's |
| cancelled, because the saga file changed during the review or can no longer be read | it counts nothing, and the run decides again |

### When the run that started a review dies

A review outlives the run that started it:

- Each reviewer runs in its own process group and writes its standard output to a file in saga's state folder rather than to a pipe. A `saga go` that is killed, cut off by its harness or replaced by another driver leaves the reviewer running.
- Each run of a reviewer, a second one asked for an answer included, writes to a new file. What an earlier run left behind neither holds the next one up nor prints into its answer.
- The run holds a lock on a lease file in saga's state folder for as long as it runs. Each reviewer holds its own lease, inherited by its whole process group.
- Whether a reviewer is alive is read from whether its lease is still locked, never from a pid, which another PID namespace does not share.
- The run is alive while its lease is locked or its process lives. A command with another `XDG_STATE_HOME` can't see the lease, and one in another PID namespace can't see the process, so either is enough.

The next command that takes saga's lock after that run has gone takes the review over:

- While a reviewer still runs it leaves the review in flight, so a run meeting it waits on it as on any running gate.
- Once the reviewer has exited it reads the verdict line from the output file and applies it as if the reviewer had answered the run that started it.
- A rejection applied this way has been shown to nobody, so the next `saga go` shows its findings and stops, whichever command applied it. The `saga go` after that answers it. A round rejected with `review interrupted` has no findings to show, so it is reviewed again at once.
- A reviewer gone with no verdict line, and no answer recorded before, has the round rejected with `review interrupted`, counting one failure.
- It never stops a process group it found in saga's state. It reads only leases and files.

Timeouts hold without the run too:

- The reviewer runs under a wrapper of saga's own that stops its process group at `REVIEW_TIMEOUT`. The wrapper first writes its own record, `review.timeout`, beside the reviewer's output file, which the reviewer never writes.
- Takeover reads that record before the output. It counts as a `reject` with the finding `review timed out`.
- A reviewer's lease still held past `REVIEW_TIMEOUT` plus `OUTPUT_GRACE` means its wrapper failed to stop it. Takeover then records a `reject` with `review timed out` without signaling it, so a held lease never waits forever.

### When a check's run dies

A run is known to be alive the same way while it runs a check, a build or a [`when`](sagas.md#when), so a command in an agent's sandbox, or one with another state folder, sees that it still runs.

- The next command that takes the lock rejects the check with `check interrupted`, counting one failure as any failed check does.
- While the saga can't be read, the check is left as it is, and the next command that can read it does this.
- It stops a dead check's process group only while its runner still lives, known by its pid, start time and boot. Processes left behind after the runner exited are not stopped, since their group id may belong to another process.

### Reading never changes a run

- `saga status` and the window's reads only inspect a saga. They never settle, take over or stop a running check or review, so reading a saga from another process or PID namespace never ends its work.
- Once the run of a gate is gone, `saga status` no longer calls it running and says `next: run saga go`. A review is gone only when its reviewer has ended too.
- When a run reaches a step and another process is already running a gate of the same entry, it waits on that gate rather than starting a second one.

## Findings

- A reviewer's `reject` gives its findings that stand, numbered from 1, each on one line. A user's Reject gives its reason as one finding. Each stays open while the agent works on it.
- `saga go` closes every open finding of the round as it starts the next review, or asks the user again, so the next answer says what is still wrong.
- With `on_dirty` fixes they stay open through the fixes, and close as the review after the last one starts.
- Saga never claims a finding was fixed, since only the next review can say so: a closed finding reads `answered`.
- `saga status` prints one `finding: <k>. <text>` line per open finding after the check.

### Findings the agent will not fix

- An agent that will not fix a finding, because a settled decision or a later step already answers it, writes why into `.saga/decisions.md`.
- Every review brief carries each line of that file, when it exists, under `Decisions the working agent copied from PLAN.md, which you check against PLAN.md before relying on them:`. PLAN.md is where a project may keep what its user decided, at its root; saga neither writes it nor needs it. The lines are the working agent's claims for the reviewer to check, never rulings.
- A `.saga/decisions.md` that exists but cannot be read stops the run with `cannot read .saga/decisions.md: <reason>` before any id is issued, counting nothing, so no reviewer runs without the decisions it was promised.

### Skipped findings

- Saga keeps each finding it skipped with its round and with why, and never asks the agent to answer it.
- After the `finding:` lines `saga status` prints `skipped: <n> findings, kept in the agent log`, or `skipped: 1 finding, kept in the agent log`, when the open round has any, then `asking again failed: <why>` when it did.
- An approval that skipped any reads `(approved, <n> findings skipped)`, or `(approved, 1 finding skipped)`, in the lines after `since your last answer:`, the round count after it.

### Kept rounds

- Findings are kept by round. Those a rejected review gives belong to that review's round, so the first rejection's findings are round 1's while `saga status` already prints `round 2`.
- When the next review ends the round, or the step passes, that set stays with the step in the state. It is cleared only when the saga starts over or an edit removes the step.
- Kept rounds are a record and never change. Only the live findings of the round under way decide anything.

`saga status --steps` prints a step's kept rounds under it and then, on the active step, its live findings. On the first rejection of step 9 it prints:

```text
  active  9. Review the tests (round 2)
    round 1
      open     1. medium harm, certain: src/window.rs:3748: asserts only the command (rule: A test covers what the step promises)
```

and once a later review is clean and the step passes:

```text
  passed  9. Review the tests (2 rounds)
    round 1
      answered 1. medium harm, certain: src/window.rs:3748: asserts only the command (rule: A test covers what the step promises)
```

Each round is laid out in this order:

| Line | What it says |
| --- | --- |
| `    round <k>` | the round |
| `    round <k> / user` | the same, for a round the user rejected |
| `      open     <k>. <finding>` or `      answered <k>. <finding>` | a finding, its label padded to eight characters |
| `      skipped  <k>. <finding>: <reason>` | a skipped finding, numbered from 1 on its own |
| `      failed   asking again: <why>` | why the reviewer could not be asked again, when that failed |
| `      done     <title>` | a fix that passed in answer to the round |
| `      stopped  <title>` | a fix the round left unfinished |

- The heading prints even when a step has one round, and even with no finding once the reviewer approved it or an escalation stopped it, so the window draws its `no findings` row under it. Nothing prints for a step whose review never ended a round.
- A round whose review approved or reached its cap lists no fix. The live round prints its fixes as `done`, `active` or `locked`.

### Skipped steps

A step whose [`when`](sagas.md#when) had nothing to list is `skipped`, never `passed`, with the reason under it:

```text
chapter 4: Benchmarks
  skipped 12. Run the benchmarks
    reason   nothing from: find src -newer "$SAGA_STATE"
```

The reason is always the command itself, with any line breaks as spaces.

### Findings in the window

- The findings show indented under their step, the active one and every passed one alike, so a review with findings reads as issues being answered, and a passed step shows how it got through review.
- Each finding has its own state icon, an open circle for an open one and a check for an answered one.
- Each round has a muted label in the same checklist, always shown, reading as `saga status --steps` heads the round, `round <k>`, or `round <k> / user` for one the user rejected. Beside the label come the model that reviewed and that round's tokens, as [The model](gates.md#the-model) states, which wrap under it where the window is narrow. The row's right column holds only its gate.
- The findings come under the label, then the fixes that ran in answer to the round, placed as `.saga/design/round-rows.png` draws and colored as `.saga/design/round-rows.md` lists.
- Answered findings are in the passed green. The fixes the agent ran are in blue, so its work on the findings reads apart from what passed: a done fix with its check, and the running fix with the active step's spinner. A fix not yet started is muted.
- When the reviewer was [asked again](gates.md#asking-the-reviewer-again) in a round, those tokens are added to the round's.
  The round still has one label.
- A round whose review gave no finding shows a row `no findings` under its label, with the passed check and in the passed green as an answered finding draws, as `.saga/design/no-findings-row.png` draws. The window works it out from the round having no finding, never asking the reviewer. The round's token count stays beside the label.
- A round's skipped findings fold into one muted row under its findings, `<n> skipped`, which a click opens to show each with its reason, muted, and closes again. A round whose only findings were skipped keeps its `no findings` row above it.

## The commands

### `saga --version`

```text
$ saga --version
saga v0.3.0
```

- `saga --version` and `saga -v` print one line, `saga <version>`, on standard output and nothing on standard error, and exit 0 with no hint block. A script reads the binary's name as the line's first word and the rest as the version text, any ` (devel)` included.
- They need no project, take no lock, write nothing, and run inside a check as well.
- `<version>` is the release tag the binary was built for, as `v0.1.54`, when the build was given `SAGA_VERSION`, which the release's archive job sets to the tag it publishes.
- Any other build, as `cargo install --path crates/saga` from a clone, prints `<workspace version> (devel)`, as `saga 0.1.0 (devel)`, so a build that is not a release never reads as one.
- `saga-window --version` and `saga-window -v` print `saga-window <version>` the same way, from the same `SAGA_VERSION`, opening no window and reading no config. `saga window --version` and `saga window -v` pass their arguments on to `saga-window`, so they print that same line.
- The flag stands alone. With any other word beside it, `saga --version` or `saga-window --version` exits 2 with its usage, as every unknown form does. The saga usage lists `saga --version`.

### `saga --help`

- `saga --help`, `saga help`, and `--help` alone after any command print every form of every command, one a line under `usage:`, and exit 0 with no hint block. A command given `--help` does nothing else, `saga reject --help` and `saga window --help` included.
- They need no project, take no lock, write nothing, and run inside a check as well.
- Bad usage is refused with the same forms on one line, `saga: usage: saga <form> | <form>`, and exit 2.

### `saga init`

`saga init` asks for your reviewer command, saves it for every project, and shows the stop hook to set.

- It asks when the merged config names none: it prints `read hook (the command a run hands each review step to, such as via claude --read-only):` and reads one line from standard input.
- A non-empty answer is written as `hooks.read` in the `[saga]` table of the global config, created when missing, keeping every other key the file holds. It prints `wrote <path>`. Every other project then has its reviewer, and `saga init` asks nothing there.
- The answer goes into the project's `.saga/config.toml` instead when that file holds a blank `hooks.read`, which would hide the global one, or when neither `XDG_CONFIG_HOME` nor `HOME` is set, so there is no global config.
- An empty answer, or standard input at its end, as when an agent runs it with nothing piped in, writes nothing and prints `hint: set saga.hooks.read in <path> before a run reaches a review`, `<path>` being the file it would have written.
- When the merged config's `hooks.read` holds a command with anything but whitespace, it asks nothing and prints `kept the saga config`. One holding only whitespace counts as unset, is asked for, and is replaced by a non-empty answer.
- It exits 2 with the usage when given any argument, with `cannot read <path>: <reason>` for a config file a run would refuse as unreadable, changing nothing in it, and naming the path of a config file it cannot create or write.

Then it prints the stop hook, the command that keeps a saga going when the agent stops, and where to find the lines for Claude Code. It prints this in every project, and sets no hook itself, since saga changes no other program's settings:

```text
stop hook: saga go --session <id>
  set the program that runs your agent to run it in the background each time the agent stops, and to wake the agent when it exits 2
  for Claude Code, copy the two hooks from https://github.com/whaaaley/saga/blob/main/docs/harness.md#claude-code-hooks
```

It sets up nothing else:

- `saga init` writes no chapters, sagas, scores or scripts, and `saga` embeds none. The ones to start from are in this repository's `library/`, as [The starter set](sagas.md#the-starter-set) states.
- `scripts/check` goes into each project and is filled in there, since chapters run `scripts/check lint`, `test` and `cov` from the project folder.
- The targets in `library/via.toml` go into `~/.config/via/via.toml`, where via finds them from every project.

### `saga start`

```text
$ saga start greeting
Greeting: running step 1 of 2
state: /home/you/project/.saga/state/greeting.toml
window: saga window /home/you/project
prompt: Write greet.sh, which prints hello
check: command `sh greet.sh` must pass and print hello
```

`saga start [--force] <saga>` lays a saga's steps down and begins the first one. It runs no gate: `saga go` does.

What it prints:

- The saga's block, as `saga status` prints it.
- After that line, `state: <path>`, the absolute path of the run's state file, and `window: saga window <project>`. The project's absolute path is single-quoted whenever it holds anything but letters, digits, `/`, `.`, `_` and `-`, so the line runs as printed. It never names the unlock folder, where the user's requests wait, as [Requests](sagas.md#requests) states.

Which file it reads:

- An argument holding no `/` and not ending in `.toml` is a name. Anything else is read as a path.
- A name is looked for as `sagas/<name>.toml` under the current directory, then `.saga/sagas/<name>.toml`, then in `$XDG_CONFIG_HOME/saga/sagas/`, as [Where saga finds its config](config.md#where-saga-finds-its-config) states.
- `sagas/` holds the project's reusable sagas. `.saga/sagas/` holds one-off sagas, written for a single task and kept out of git with the rest of `.saga/`.
- A name found in both of those exits 2 with `<name> is in both sagas/ and .saga/sagas/: rename one`, starting neither.
- A name found nowhere exits 2 with `no saga <name>: looked in <folder>, <folder>`, naming every folder searched in order.
- `saga lint` and `saga status --preview` resolve a name the same way.
- Every `start`, with `--force` or without, first reads the saga it is given, so a missing or invalid file exits 2 before any state changes.

A project has one saga, so `start` begins no second one:

- When the saga is not started itself and another one is, in any state, it exits 2 and starts nothing, with `--force` or without: `this project already has a saga, <name>: add the work to it as a chapter, or for a reset run saga end --reason <text> <name> first`. With several started, it names each, split by commas.
- `saga restore` still brings back a run you ask for beside another.

When a saga of that name is already started, alone or beside others:

- Without `--force` it exits 2 while that saga is not complete, one reopened by an appended step included.
- It also exits 2 when that saga, complete or not, was started from another path, so `sagas/plan.toml` and `other/plan.toml` never share a state by accident.
- It exits 2 on a complete saga too, and keeps its progress: `<name> is complete: add the next chapter at its end and run saga go, or for a reset run saga end --reason <text> <name> first`.
- With `--force` it replaces that name's state in every case, running or complete, same path or another, and touches no other saga's state. The new run begins at its first step like any other.
- A `start` that would replace a state that does not parse exits 2, with `--force` or without, with `<name> cannot be read: end it with saga end --reason <text> <name> first`. After that, `start` begins anew.

### `saga go`

```text
$ saga go
Greeting: stopped at step 1 of 2, for the agent
stop: check failed: printed other output
  expected output hello, got hi
  (full output in the agent log and the window's sidebar)
prompt: Write greet.sh, which prints hello
check: command `sh greet.sh` must pass and print hello
next: fix what failed, then run saga go
```

`saga go [--saga <name>]` runs every gate saga can check by itself, one after another. It stops when one does not pass, a `user_review` step asks the user, the saga is paused, or it is complete.
It exits 2 when a saga stopped for the agent, and 0 otherwise.

- It asks a step's [`when`](sagas.md#when) before the step's gate, and goes on past a step it skips.
- The gates it runs are a `command_succeed`, `file_exists`, `file_updated`, `file_sections` or `agent_build` check, a fix, and an agent review.
- It is also how the agent answers its stop: once it has fixed what the stop names, `saga go` runs the stopped gate again.
- On a rejected review or user step that closes the open findings and starts the next review, or asks the user again. On a fix of a rejected review the findings stay open until the last fix passes, as [Findings](#findings) states.

Which sagas it drives:

| | `saga go --saga <name>` | `saga go` |
| --- | --- | --- |
| drives | that saga | every started saga, in name order, each to its stop |
| a stop for the agent | answers it | answers it only when one saga is started, so one session never reruns what another session's agent has not fixed |
| a paused saga | takes it up again | skips it |
| a saga the user stopped | prints its block, starts nothing and exits 0 | the same |
| a saga waiting for the user | exits 2 with `<name> waits for the user: sign-off` | prints its block |
| a complete saga | prints `<Name>: complete` and exits 0 | the same |

What it prints:

- `passed step <n>` or `passed fix <k>` as each gate passes, and `skipped step <n>: <reason>` or `skipped steps <n> to <m>: <reason>` for each skip, then the block `saga status` prints for where the saga stopped.
- Under that block's first line, `since your last answer:` and one line for each gate passed, at most 10 and then `and <k> more`: `passed <n>. <title>`, `passed fix <k>` or `reviewed <n>. <title> (approved, <k> rounds)`. A skip has one line there too, reading as it did when it happened.
- A user gate the reviewer answered reads `(approved for the user)` in place of `(approved)`, with the same words after it.
- A review approved on its first round reads `(approved)` alone. One in which saga skipped findings reads `(approved, <s> findings skipped, <k> rounds)`, `1 finding skipped` for one, the rounds left out on the first.
- For a failed check, its last 40 lines under the `stop:` line, then `(full output in the agent log and the window's sidebar)`.
- A check's own output reaches the terminal only when the gate rejects it, by a non-zero exit, an `output` mismatch or a timeout. A check that passes stays quiet. Every line is still written to the agent log.
- A check with `output` keeps its standard output out of the terminal either way.

How it runs a gate:

- Each gate is an attempt of its own with its own one-time id. Saga takes its lock to decide and issue the attempt in one write, and again to settle it, and never holds the lock while the gate runs.
- A gate already running in another process reads as in flight. A run meeting it starts nothing, releases the lock and waits on its end, so two drivers never act on the same idle step.
- While it waits, a run watches `.saga/state/` and the folder of that gate's lease files, with inotify, on a Mac with FSEvents.
  On Linux a lease file being closed tells it at once that the gate's run or reviewer has ended.
  FSEvents never tells of a closed file, so a Mac finds that out when it next looks.
  It decides again on the next change or after `IN_FLIGHT_LIMIT`, in `crates/saga/src/commands/go.rs`, whichever comes first, so a missed event never stalls it.
  On a Mac that limit is shorter, so it looks more often.
  When the watch cannot be placed it sleeps `RUNNING_POLL`, in the same file, and decides again.
- A run's stop is written from the state the run decided on, read under the same lock as the decision and never from a read after it. A press landing after the run released the lock changes nothing it prints.

#### After an Accept: `saga go --saga <name> --carry-on`

The window runs it once an Accept has passed a step, and after a [Resume](#saga-resume). It drives that saga as `saga go` does, but answers nothing. It never reruns a gate whose stop the agent has not answered, and never lifts a pause. Nobody reads what it prints, so findings it meets are shown by the next `saga go`, which starts no review of its own. When the stop hook's run got there first, it waits on that run's gate.

#### From a stop hook: `saga go --session <id>`

- `saga go --session <id>`, which the harness's Stop hook runs in the background, drives the same way but answers nothing. It never reruns a gate whose stop the agent has not answered with `saga go`, and never lifts a pause.
- It waits while every saga it drives waits for the user, is paused or has a stop it has already reported, and at least one waits for the user or was stopped by them. An answer that changes the state makes it drive again.
- Each time it begins to sleep it prints `waiting for the user` on standard output, its watch already in place, then sleeps on `.saga/state/` and the press stream the same way.

It exits 2, waking the agent, with:

- the block of the first stop for the agent it has not reported, the user's reject among them, headed `the user rejected step <n>: <reason>`;
- `the user pressed <answer> on the <kind> request of <tool>: <title>` and the saga's block on an acted press that leaves no new stop, such as the one completing the saga;
- the saga's completion block, once, when its own run completes a saga.

It exits 0 after `WAIT_TIMEOUT`, in `crates/saga/src/commands/go.rs`, with nothing to do. It exits 0 at once when no saga it drives is running or waits for the user and it read no acted press.

One driver for each session:

- `<id>` is the session id the hook reads, of letters, digits and dashes. Any other id exits 2 with `--session takes an id of letters, digits and dashes`.
- A second `saga go --session` for the same session in the same project replaces the first, stopping it, so each session holds one driver. It is matched by the pid, start time and boot id it wrote into the session's lock. The stopped one exits 0 printing nothing. One in the middle of a gate finishes it first, and the second waits in line. A third ends the second, so one runs and one waits at most. The one that waited reads the saga again before it does anything, and never runs that gate again for a stop already reported.
- `waits/<id>.cursor`, in saga's state folder for the project, keeps how far the session has read the press stream, so each driver resumes where the last ended. A session's first starts at the stream's end, so presses from before it never wake it.
- `waits/<id>.reported`, beside it, keeps the stop the session last reported, by each saga's name, run, count of recorded events, count of the user's answers and its stop.
- So a stop the agent left unanswered never wakes the session twice. A later stop of the same kind, as a second review's rejection, always wakes it, since each records new events.

### `saga stop`

`saga stop [--saga <name>]` pauses a saga until `saga go --saga <name>` takes it up again where it stopped. `saga end` finishes one for good.

- Without `--saga` it acts on the one started saga. With several it exits 2 with `several sagas are started: name one with --saga` and their names.
- It never waits: it records the pause, prints one line and exits 0.
- With no gate running that line is `<Name>: paused at step <n> of <total>`.
- With one running it is `<Name>: pauses once the <check|build|review> of step <n> finishes`. The saga reads `running` until that gate's result is recorded and `paused` after, so nothing already paid for is lost.
- A pause sits over whatever stop the gate led to, a sign-off included. `saga go --saga <name>` lifts it and goes on from that stop: a stop for the agent or the user that came up under the pause is shown rather than answered.
- Pausing a paused saga prints the same line and changes nothing. A complete one exits 2 with `<name> is complete`, and one waiting for the user with `<name> already waits for the user`.

#### The user's own stop: `saga stop --hold`

The window's Stop button runs `saga stop --hold --saga <name>`. It finishes a running gate first, as a pause does, but only the user lifts it.

- With no gate running it prints `<Name>: stopped by the user at step <n> of <total>`, and with one running `<Name>: stops once the <check|build|review> of step <n> finishes`.
- `saga go` on such a saga answers nothing, starts nothing, prints its block and exits 0. An agent in the middle of a step is told by the next saga command it runs, `saga status` included, and is not sent back to work when its turn ends.
- A saga both paused and stopped by the user reads as stopped by the user.

### `saga resume`

`saga resume [--saga <name>]` lets a saga go on that the user stopped, or that `saga stop` paused. The window's Resume button runs it. It is for the user: like `saga accept`, block your agent from running it, as [setup.md](setup.md) shows.

- It prints `<Name>: goes on from step <n> of <total>` and exits 0. It runs no gate itself: the window [carries on](#after-an-accept-saga-go---saga-name---carry-on) after it.
- It wakes an agent whose stop hook waits, with the block of its step, even when that stop was told before.
- With no stop hook waiting it also prints `no agent is waiting to go on: tell yours to run saga go`.
- While the gate of a stop still runs, it takes that stop back, and the saga goes on as if nobody had asked.
- One that is neither stopped by the user nor paused exits 2 with `<name> is not stopped`.

### `saga status`

```text
$ saga status
Greeting: running step 1 of 2
prompt: Write greet.sh, which prints hello
check: command `sh greet.sh` must pass and print hello
next: run saga go
```

`saga status [--saga <name>] [--session <id>]` prints a short block for each started saga, or the one `--saga` names, sorted by name with one blank line between. It writes nothing and starts nothing.

| Exit | When |
| --- | --- |
| 0 | every saga it covers is complete |
| 1 | any is running, paused or stopped for the agent |
| 2 | no saga is started |
| 3 | what is left waits for the user, or was stopped by them |

A block holds these lines, each only when it applies:

| Line | What it says |
| --- | --- |
| `<Name>: running step <n> of <total>` | the first line of a running saga |
| `<Name>: stopped at step <n> of <total>, for the agent` or `, for the user` | of a stopped one |
| `<Name>: paused at step <n> of <total>` | of a paused one |
| `<Name>: stopped by the user at step <n> of <total>` | of one the user stopped |
| `<Name>: complete` | of a complete one |
| `running: check`, `running: build`, `running: review` or `running: when` | a gate, or a step's [`when`](sagas.md#when), runs, followed by ` (pauses after it)` once `saga stop` was given, or ` (stops after it, by the user)` once the user stopped it |
| `stop: <what>` | why it stopped, as below |
| `id: <id>` | the sign-off's id, on a stop for the user, then each line of its `detail` indented two spaces: `left to the user: <reason>` on a step the reviewer left to them, and none on any other |
| `meanwhile: step <k> waits for the user: <title> (<id>)` | a question the run [went on past](sagas.md#going-on-past-a-question), or how it was answered |
| `prompt:` and `check:` | those of the active step or fix |
| `finding: <k>. <text>` | one for each open finding, then the `skipped: ` and `asking again failed: ` lines [Skipped findings](#skipped-findings) states |

- The first line adds `, fix <k> of <m>` after the total while on a fix, and then `, round <k>` past the first round.
- `<what>` is `check failed: <reason>`, `build failed: <reason>`, `review rejected`, `rejected by the user`, `entry <id> needs <name>, which has not passed`, `stuck: <why>`, or `sign-off: <title>` on a stop for the user.
- The [hint block](#the-hint-block) ends it.

The other forms of `saga status` print something else in place of these blocks. Each flag stands alone but for `--saga` and what its own section names. Any other pairing exits 2 with the usage. [window.md](window.md#commands-that-exist-for-the-window) states `--inputs`, `--agent-output` and `--events-after`.

#### What the work costs

`--costs` shows where time, tokens, CPU and memory went. It reads the [history log](window.md#the-history-log) and changes nothing.

`saga status --saga <name> --costs` answers it for one started saga, in the order the work was done:

- A line for each chapter that passed, `chapter <k>: <label>`, sums its steps. A line for each step sums its runs: the builder, reviewer and check runs, each with its outcome. So each review round is a line of its own.
- What has not passed yet comes last, under `under way`: the steps since the last chapter passed. A step there that has not passed shows only its number, since the history names a step as it passes.
- A skipped step has a line in its place, `step <n>: <title>: skipped: <reason>`, with no figures. A chapter with only skipped steps is headed `chapter <k>: <label>: skipped`.
- Steps outside any labeled chapter sit with the chapter that passes next, or under `under way`.
- A step's time runs from the pass before it to its own pass, so it holds the agent's own work too. The first step's begins with its first run, or with the restart the history names. `waited` is the time it stood waiting for the user, or paused, and is not part of that time.
- `<n> calls of <size>` is how often the runs asked their model, and what one call carried on average: `new` and `cached` together, divided by the calls, over the runs that reported calls. For a reviewer that keeps its conversation, that is close to how large the conversation is.
- `<time> CPU` is the processor time the checks used, and `<size> at most` the memory of the largest one. More CPU time than time means a check kept several cores busy, and much less means it waited. [What a check used](#what-a-check-used) says what is counted.
- A `+` after the CPU time, as in `40m+ CPU`, says that some of the runs with a check were recorded before saga measured it, so the real sum is higher.
- A part that is 0 is left out, but for the time.

`saga status --costs` answers it across every project saga knows, running and [ended](#what-is-kept) sagas alike:

- Each line is one kind of run: the agent and the first sentence of the step's title. A step from a shared chapter reads the same in every project, so its runs add up on one line. Runs of a step that has not passed are left out, and a skipped step has none.
- `runs` counts them, and `first` is the share of steps that passed on that agent's first run. A low number means rework.
- The most new tokens come first, then the longest time, then the title in alphabetical order.
- `cpu` adds up the processor time of the runs, and `memory` is the largest any of them used. Both are `-` when none of the runs was measured, as for a reviewer.
- A run whose agent reported no tokens counts too, as does one from before saga logged them.
  The five token columns are `-` when that is so for every run on the line, and a `+` after `new` says that it is so for some.
- A `+` after `cpu` says the same as above. The tokens, time and rounds of such a run count as any other's.
- A project whose folder or history can't be read is skipped.

Times read as `39s`, `9m` or `1h 4m`, memory as `48 MB` or `2.1 GB`, and counts as in [Token counts](gates.md#token-counts).
The command exits 0, `--saga` with no such saga started exits 2, and any other flag beside `--costs` exits 2 with the usage.

##### Whether it gets better

`saga status --scores` compares the last 7 days with the 7 before, for each shared chapter in `~/.config/saga/chapters/`, over every project saga knows.
It reads the same history log and stores nothing.

```text
done  was  rounds  was  first  was  new  was  time  was  chapter
   2    1     1.5  3.0    50%   0%   4k  10k    2m   4m  fix
```

- Each figure stands beside what it `was` in the 7 days before.
  A `-` says there was nothing to measure.
- `done` counts how often the chapter passed.
  `rounds` is how many reviews a reviewed step took on average, so 1.0 is the best.
- `first` is the share of reviewed steps approved in the first round.
  A round whose findings were all [dismissed](gates.md#asking-the-reviewer-again) counts as approved.
- `new` is the new tokens one chapter took on average, over the chapters whose tokens were counted.
  One with a run whose agent reported none, or from before saga logged them, still counts for the other figures.
- `time` is how long one chapter took on average, without the time it waited for the user.
- The chapter that passed most often comes first, then the names in alphabetical order.
- The history names steps and not files, so a chapter counts for the shared one that holds more than half of its steps by title.
  A step renamed since no longer matches, and work of a saga's own is left out.
- With no such chapter in those 14 days it prints `no shared chapter passed in the last 14 days` in place of the table, and exits 0 all the same.

##### What a check used

Saga records the CPU time and the memory of each command a gate runs as its check, whether it passes, fails or times out. A builder's run holds what the check after it used. A reviewer's run and a check that only looks at a file have 0 for both, and so does the builder's own work.

The numbers come from the system as the command ends, so measuring slows nothing down:

- The CPU time covers the command and every process it started and waited for. One it left behind, or that was still at work when the check timed out, is not in it.
- The memory is the most that any single one of those processes held, not all of them together.

#### `--list`

- `saga status --list` prints one line per started saga, sorted by name, `<name> <state> run <id>`. `<state>` is one of the five states above, and `<id>` the number `start` gives each run, new at every start.
- It exits 0, printing nothing with no saga started.
- It leaves out a started saga whose file is gone or declares another `version`, and one whose state cannot be read is left out too, so no one saga stops the listing of the rest. One whose file does not parse is listed as `agent`, since its agent has the file to fix.

#### `--worked`

`saga status --worked` tells an agent that works on its step from one nobody has touched for hours. It prints one line for each saga `--list` calls `agent`, sorted by name, `<name> worked <at> until <until>`, both in epoch milliseconds. A saga the user stopped has a line too, with the time they stopped it as both.

`<at>` is the newest sign of work, whichever of these is latest:

- The saga's state was written, as a `saga` command does.
- Saga woke the session that owns the saga, and that session has not ended its turn since.
- A file changed in a folder `.saga/repos` names, or without that list in the project's own repository. Files git ignores do not count, and a commit does.
- A file directly in `.saga/` changed, or in the project's folder when the project is in no repository.

`<until>` is when the saga stops counting as worked on: 15 minutes after `<at>`, or two hours after saga woke the session when that is later and its turn goes on. Past it, nobody has worked on the step since `<at>`.

- A file changed in a project counts for each of its sagas that waits for an agent, since a file does not say who wrote it.
- It exits 0, printing nothing with no such saga.
- It names no agent tool and needs no hook beyond [the one that waits](harness.md).

#### `--steps`

`saga status --steps [--saga <name>]` lists every step of the sagas it covers, headed by the saga's name, and exits as the short form does.

| Line | What it says |
| --- | --- |
| `  passed  <n>. <title>` | a step, its label `passed`, `active` or `locked` padded to seven characters; a saga that has not begun has every step locked |
| `    done     <title>` | a fix, under the active step while on one, its label `done`, `active` or `locked` padded to eight characters |
| `    stop     <what>` | under a stopped step, as the short block words it |
| `    asks     <kind> <id>` | under a step that waits for the user |
| `  waiting <n>. <title>` | a step whose question the run [went on past](sagas.md#going-on-past-a-question), until the user answers it |
| `chapter <k>: <label>` | heads each labeled chapter, `<k>` its chapter number |
| `    began <epoch ms>` | right after the `chapter` line, when the chapter's first step became active, kept by the chapter's entry id so an edit elsewhere never moves it |
| `    needs <m>, <j>` | after a `chapter` line, when its entry writes a nonempty `needs` |
| `milestone <k>: <label>` | comes before each milestone's chapters, `<k>` its number among the saga's milestones |

- An agent step's line ends ` (round <k>)` while it is active past its first round, and ` (<k> rounds)` once passed after more than one. A rejected `user_review` step's does too.
- A step whose title itself ends like one of these always ends with one, ` (round 1)` or ` (1 rounds)` included, so a reader taking off one suffix keeps the whole title.
- A `needs` line names each needed entry in the order written: by the number of the chapter it sits in, or by `id:` and its written id when it sits before any labeled chapter, as `needs 3, id:setup`. An entry with no written `needs`, or `needs = []`, prints no such line.
- [Kept rounds](#kept-rounds) states the lines for a step's findings.

#### `--marks`

- `saga status [--saga <name>] --marks` prints one line per step of every saga it covers: the saga's name, the step's number and its gate's name, a space between each. It exits as `saga status` does.
- The gate is `command_succeed`, `file_exists`, `file_updated`, `file_sections`, `agent_review`, `agent_build` or `user_review`.
- With the `builder` feature off, an `agent_build` step prints as the `command_succeed` it then runs as.

#### `--screens`

`saga status --saga <name> --screens <n>` prints the absolute path of each picture that belongs to step `<n>`, one per line in path order, so a design comes before a capture. It exits 0.

- A picture is a `.png` file directly in `.saga/design/` or `.saga/screens/`.
- It belongs to the step when its modification time is at or after the time step `<n>`'s chapter began, the `began <epoch ms>` line. It must also be before the next chapter to begin after it began, and before the user's Accept passed step `<n>`, as the state records for each step the user passes. Each sign-off of a chapter so keeps the pictures it showed.
- It prints nothing when the chapter has not begun, both folders are missing, or neither holds such a file.
- A step `<n>` the saga does not hold exits 2 with `<name> holds no step <n>`. A `--screens` without `--saga` or without a whole number after it exits 2 with the usage, and it takes no other flag.

When the user's Accept passes a step, saga keeps copies of its pictures:

- Each picture `--screens` lists for the step is copied into `signed/<saga>/<run>/<time>/` of saga's state folder for the project, keeping `design/` and `screens/` apart. `<time>` is the epoch ms the sign-off passed.
- From then on `--screens` prints only those copies, in path order, and nothing when none was kept. It never reads the two folders for that step again, so a picture written again under the same name never changes what the sign-off showed.
- Each copy is written under a hidden temporary name and renamed into place once whole, so an unfinished copy is never listed.
- A picture saga cannot copy adds one `warning:` line to stderr, and the rest are copied. Starting the saga again removes its copies.

#### `--preview`

- `saga status --preview <saga>` prints the steps a start would lay down, before anything starts. Its argument resolves as `saga start` resolves one, and every include is spliced.
- It prints the listing `--steps` prints for a saga waiting to begin: its `chapter`, `milestone`, `needs` and step lines, every step `locked` and numbered as a start would number it. Then comes each `warning:` line `saga lint` would print for the same file.
- It needs no started saga, takes no lock, makes no request and writes nothing, and exits 0. A missing or invalid saga file exits 2 with the refusal `saga start` gives for it.
- `saga status --preview --marks <saga>` prints each step's gate as `saga status --marks` does.
- `saga status --preview --inputs <saga>` prints the paths `saga status --inputs` would: the saga file, each included chapter in splice order and both config files. It exits 2 with the splice error after listing a missing include.
- `--preview` with no argument, more than one, or any other flag exits 2 with the usage.

### `saga issues`

`saga issues` prints your tracker's backlog for the window's issues sidebar. Saga names no tracker and reads no tracker's files: you name a command that prints the backlog.

```toml
[saga.hooks]
issues = "sh scripts/issues"
```

- The command, `saga.hooks.issues`, runs through `sh -c` in the project folder as `hooks.read` does. It can be `tk query` piped through a `jq` filter, or `gh issue list --json` through one.
- `saga issues` runs it, prints each issue it printed, one JSON object per line, and exits 0. It takes no argument, any argument exiting 2 with the usage.
- With no `saga.hooks.issues` set, or no saga started, it prints the one line `issues off`, runs nothing and exits 0.
- The window runs it as it reads the project.

Each line the command prints holds one JSON object with these keys and no other:

| Key | Holds |
| --- | --- |
| `id` | a nonempty string, the tracker's own id, as `nw-5c46` or `#123` |
| `title` | a nonempty string |
| `status` | `open`, `in_progress` or `closed` |
| `priority` | optional, a whole number from 0, the highest, to 4 |
| `labels` | optional, a list of nonempty strings |
| `deps` | optional, a list of the ids this issue waits on |
| `link` | optional, a nonempty string, a file path or URL the window opens |

- No string holds a newline or other control character, so each issue prints on one line. A blank line is skipped.
- `saga issues` prints each object with its keys in the order above, an optional key it lacks left out, so the window reads one shape whatever the tracker printed.

Each failure exits 2 and prints no issue, so the window keeps the backlog it last read:

| What went wrong | It prints |
| --- | --- |
| `hooks.issues` is not a string, or holds only whitespace | `cannot read <path>: saga.hooks.issues is not a command` |
| the command exits non-zero | `saga.hooks.issues exited <code>: <first line of its stderr>` |
| its output is not UTF-8 | `saga.hooks.issues printed text that is not UTF-8` |
| a line is not such an object, `<n>` counting from 1 | `saga.hooks.issues line <n> is not an issue: <reason>` |
| it still runs after `ISSUES_TIMEOUT`, in `crates/saga/src/commands/issues.rs`, and is stopped with its process group | `saga.hooks.issues timed out` |

### `saga end`

`saga end [--run <id>] --reason <text> <name>` finishes a saga for good, always a whole one. The run is kept under `.saga/completed/`, not deleted.

- It acts at once, whether the saga is complete, running, stopped, paused or broken, prints `ended <name>` and exits 0.

When it refuses, with exit 2:

- when no saga of that name is started, without `--reason`, and with a reason holding a newline or other control character, since the reason is shown on one line;
- while a gate of the saga runs, with `a check of step <n> is running; wait for it to finish`, or `a review of step <n>` or `a build of step <n>`;
- while one runs on a saga whose state does not parse, with `a check or review of <name> is running; wait for it to finish`;
- with `--run <id>`, unless `<id>` is the saga's run, as `saga status --list` printed it: `<name> was restarted since run <id>; it acts on no other run`.

After it ends:

- Its tab closes, as the saga leaves `saga status --list`. Its reason stays in its record under `.saga/ended/` and in its `kept.toml`.
- A kept saga is out of `saga status` and every other command, which read only `.saga/state/`, so `saga start <name>` starts a fresh run beside it.

#### What is kept

The run's folder is `.saga/completed/<name>-<run>/`, and every file in it is read-only:

| File | Holds |
| --- | --- |
| `state.toml`, `history.log` | the saga's state and history, moved there |
| `saga.toml` | the saga file it was started from |
| `includes/` | each chapter it reads, its includes and `on_dirty` chapters alike, through nested includes, at the path the loader read it from, as `includes/chapters/step.toml` for `saga = "step"` |
| `kept.toml` | `saga`, `run`, `ended`, `reason`, `time`, `missing` and `[chapters]` |

- Under `includes/` a leading `/` is written `@root/` and each `..` is written `@up`. A folder or file of its own starting with `@` is given one more `@`, so two includes never share a copy.
- In `kept.toml`, `ended` is `completed` for a complete saga whose hash matched and `stopped` for any other.
- `[chapters]` maps each chapter name the saga reads by name to the kept path of the file that name resolves to at the end, resolved as every command resolves it then: as `check = "includes/.saga/chapters/check.toml"`.
- A history log that exists but cannot be read exits 2 and leaves the run where it was.

A broken saga always ends too, keeping whatever can still be read:

- A state that does not parse is kept byte for byte in `.saga/completed/<name>-unknown-<id>/`. `<id>` is 16 random hex digits it writes into its record before copying and reuses only when finishing that same record, so two broken runs of one saga keep apart whatever their bytes.
- A saga file or included chapter that is missing or unreadable is left out and named in `kept.toml` under `missing`.
- An included name found nowhere, or in both of the project's folders for its kind, `chapters/` and `.saga/chapters/` or `sagas/` and `.saga/sagas/`, is named under `missing` with its reason, as `check (in both chapters/ and .saga/chapters/)`, and gets no `[chapters]` entry. Saga copies every other file it can read.

#### An end that is cut off

- Before anything is removed, saga writes `.saga/ended/<op>.toml`. It holds the operation id, saga, run (`unknown` for a state that does not parse), reason, time and `done = false`. An end whose record cannot be written exits 2 and removes nothing.
- The kept folder is built first as `.saga/completed/.<name>-<run>.partial/` and renamed into place only once every file is written, so `.saga/completed/<name>-<run>/` existing means the copy is whole. Only then are the run's state and history removed.
- Once the run is kept and its requests and runners are gone, saga rewrites the record with `done = true`.
- Every command that takes the lock first finishes any record still `done = false`, and only while the saga's state is absent or is the one the record names. It never touches another run.
- Finishing a cut-off end deletes any `.partial` folder and builds it again from the run, which is still in place, and skips the copy when the finished folder is already there.
- An end whose kept folder cannot be written exits 2 naming the path and leaves the run where it was.

### `saga restore`

`saga restore [--run <id>] <name>` brings a kept run back.

- It takes the newest kept folder of `<name>` by its `kept.toml` time, or the newest of the run `--run` names.
- It copies the kept `state.toml` and `history.log` back into `.saga/state/` and `.saga/history/`, leaving the kept folder as it was, prints `restored <name> run <id>`, then the saga's block, and exits 0.

It exits 2 and restores nothing:

| When | It prints |
| --- | --- |
| a run of that name is started | `<name> is started; end it before restoring a run` |
| no kept run matches | `<name> has no kept run` or `<name> has no kept run <id>` |
| the run is an `unknown` one | `run <id> of <name> was kept broken, so it cannot be restored` |

What comes back:

- The run comes back as it was ended, its passed steps passed, its stop and any question kept. A saga file changed since its end is an edit like any other, which the next `saga go` takes.
- A restored run ended again is kept beside its earlier copies as `.saga/completed/<name>-<run>-<n>/`, `<n>` the first free number from 2, so its new progress is kept and no earlier copy is overwritten.

### `saga accept` and `saga reject`

`saga accept [--id <id>]` and `saga reject [--id <id>] <reason>` answer the question a saga asks the user, as the window's buttons run them. The agent never runs them, as [Prevention](sagas.md#prevention) states.

- The window always passes the id it drew, so a press never answers a newer question.
- Without `--id` they answer the one question waiting in the project. With several they exit 2 with `several sagas wait for the user: name one with --id`, then one line for each, `<id> <name>: sign-off: <title>`.
- Each takes saga's lock, does what [Stops](#stops) states in one state write, removes the request file and exits 0. It never runs a gate itself, so a press returns at once. After an Accept the window [carries on](#after-an-accept-saga-go---saga-name---carry-on).
- The reason is one line. A missing or blank one exits 2 with `a reject needs its reason`, and one holding a newline or other control character with `a reject reason must be one line with no control characters`.
- An answer to a question the run [went on past](sagas.md#going-on-past-a-question) is kept: it prints `accepted step <n>, taken up once this chapter ends`, or `rejected step <n>: <reason>, taken up once this chapter ends`, and the next answer to it is refused.
- With nothing waiting both exit 2 with `nothing waits for the user`, and with an id whose question has gone, with `request <id> is stale: the window shows the current one`.

Each prints one of these lines, then the saga's block:

| `saga accept` | `saga reject` |
| --- | --- |
| `passed step <n>` | `rejected step <n>: <reason>` |

### `saga lint`

```text
$ saga lint greeting
warning: step 1: an empty file at greet.sh passes; check what it must hold, such as grep -q '<text>' greet.sh
```

`saga lint <saga>` reads a saga as `saga start` would and warns on each step or fix whose check an empty or untouched file would pass. Run it after every hand edit of a started saga's file, before any other command, and put back each break it names.

| Exit | When |
| --- | --- |
| 0 | no check is weak, and no edit breaks the run |
| 1 | a check is weak, or an entry goes on past a question too early |
| 2 | an `error:` line printed, the saga file is missing or invalid, or it was given no argument or more than one |

- It needs no started saga, never runs a check, and writes nothing. Its argument is resolved as `saga start` resolves one, and includes are spliced in.
- It ends with its hint block, `hint: saga lint names checks an empty or untouched file would pass; strengthen each in the saga file before starting it` then the shared `skill:` line. A missing or invalid saga file ends with the shared refusal hint block instead, as `start` would.

Weak checks:

| A check is weak when it is | The warning says |
| --- | --- |
| a `file_exists` check, any `path` | `an empty file at <path> passes; check what it must hold, such as grep -q '<text>' <path>` |
| a `file_sections` check, any `path` and `sections` | `headings alone in <path> pass; review what each section says, such as an agent_review step after it` |
| a freshness test: a `run` whose words are exactly `test <path> -nt <other>` or `[ <path> -nt <other> ]` | `touching <path> passes; check what was written, such as grep -q '<text>' <path> beside the -nt test` |
| a line count: a `run` that holds `wc -l`, on a check with no `output` or `output = "0"` | `a count of lines passes on files with nothing in them; count what they must hold, such as grep -c '<text>'` |

- Each warning is one line on standard output, `warning: step <n>: <reason>; <suggestion>`, numbered as `saga status` numbers steps. A fix is written `step <n> fix <k>`. They come in step order with a step's fixes right after it, any newline in a path written as a space.
- When a saga of that name was started from the same file, lint leaves out each step its run has passed, since a passed step can no longer be edited.
- The `run` of a `command_succeed` or `agent_build` check is read as text split on whitespace into words, each word's surrounding single or double quotes removed and a trailing `;` dropped from the last.
- An entry that would [go on past a question](sagas.md#going-on-past-a-question) before the commit that follows the question gets `it goes on while step <k> waits for the user, before the commit at step <m>; commit the work before step <k>`. A step whose `run` holds `git status --porcelain` counts as a commit.
- A `run` that starts with `!` is never weak, since a negated check inverts what an empty file gives.
- `wc -l` counts when it is followed by the end, whitespace or a character that is not a letter, digit or `-`. It is matched on the text before any word split, so a pipeline, a redirect and a command substitution such as `$(ls out | wc -l)` match alike. Any other `output` than `"0"` refuses what an empty file prints.
- Other forms that count files or test freshness, such as `test "$(ls out | wc -l)" -gt 0` beside other words, are warned on only when they hold `wc -l`. Any other is left to review.

Edits that break a run:

- On a saga started from the same file, lint also checks the file against the run's state with the checker every command uses. After the warnings it prints one line `error: <refusal>` for every entry the file breaks. `<refusal>` is the text any command would exit 2 with for it, as `error: entry c12 has begun, so c9 cannot go before it: put c9 after it`.
- It names a passed or active entry placed after unfinished work, steps appended to a passed entry once a later one has begun, and an edit to the steps of the entry being worked that [Editing a saga](sagas.md#editing-a-saga) refuses. A removed entry is no error, since an edit may remove any.
- It still writes nothing, takes no lock and finishes no cut-off decision. A sound edit prints nothing.

### `saga window`

`saga window [--all] [-C <dir>]... [<project>...]` opens [the window](window.md) on the given projects alone.
`saga window -a [-C <dir>]... [<project>...]` adds them to [the window used last](window.md#adding-to-the-window-used-last).

#### Opening on one row, for a screenshot

- `saga-window [-C <dir>]... --tab <saga> [--show <row>] [<project>...]` opens on the tab of the started saga `<saga>` in the first project listing it.
- With `--show` it places `<row>` just below the list's top fade once its first read draws, so it draws at full strength. `<row>` is a step number, `chapter:<k>` or `milestone:<k>`, numbered as `saga status` prints them.
- The list then stays where it was placed, never gliding to the active step on a refresh, so a screenshot taken after the first draw shows that row.
- Such a window checks the tab and row through the CLI before it opens, and reopens that tab when it was closed. It neither sends its projects to a window already running nor listens for another's, so it always opens itself on what it was asked to show.
- A `--tab` naming no started saga exits 2 before the window opens with `no started saga <saga>`, and a `--show` row the saga does not hold with `<saga> holds no <row>`. When saga refuses to read that saga, it exits 2 with saga's own reason. A `--show` without `--tab` or of any other form, and a flag without its value, exit 2 with the usage.

`scripts/screens <name> --tab <saga> --show <row> [<project>...]` takes such a screenshot into `.saga/screens/<name>.png`, and `scripts/screens <name> --log [<project>...]` takes one of the log. The project it runs in comes first, and each project named has its tabs beside it:

- It builds `saga` and `saga-window` first, since the window runs the `saga` beside it.
- It launches a test `saga-window` with those flags on its own runtime folder, so the user's window is never replaced. Of the user's config it sees only the shared `chapters/` and `sagas/`, so `shortcuts_on_start` never covers the capture with the shortcuts dialog.
- It captures the output with `grim` once the window prints `shown <row>` on standard output, which it does once the row sits in view after its first read draws. The log prints no such line, so it gets three seconds. Then it closes the test window and its display, moving no focus or workspace.
- `CAPTURE_SIZE` sets the window's size, `1920x1200` when unset. `CAPTURE_KEYS` types keys into the test window alone before the capture, as `wtype` names them, such as `-M ctrl -k r`.
- `scripts/dev/pictures` takes the README's three pictures through it, of made-up projects whose sagas really run.
- It exits 2 with the window's refusal when the flags are refused. It exits 2 with `the window never showed <row>` when no such line comes within `SCREENS_WAIT` seconds, `120` when unset, since a debug build's first read of a large project takes most of a minute. It captures nothing either way.

#### Previewing a saga before it starts

`saga window --preview <saga>` shows a saga before it starts, in a tab named `preview: <name>`, as `.saga/design/preview-tab.png` draws.

- The project is the current directory, where it resolves `<saga>` as `saga status --preview` does. `<name>` is the saga's name as `saga start` would give it, the file stem of the file it resolves to.
- It sends the project and the saga argument first to the `--all` window's socket, `saga-window.sock` in the folder [One window for the same projects](window.md#one-window-for-the-same-projects) names, then to the socket of a window opened on the current project alone, `saga-window-<hash>.sock` for that one-project set.
  A window opened on another set of projects, the current one among them, has another socket and is not asked.
- The first window that answers adds the project to its list when it lacks it, opens the tab and shows it, or only shows it when that preview is already open. The command exits 0.
- When neither answers, a new window opens on the current project alone, listening on that project's socket as `saga window` there would, with its usual tabs and the preview tab shown first.
- `--preview` with no saga, given twice, or with `--tab`, `--show`, `--all`, `-a`, `-C` or a project exits 2 with the usage before the window opens, since the preview's project is the current directory.

What the tab reads:

- `saga status --preview <saga>` gives it the listing and warnings, `saga status --preview --marks <saga>` each step's gate, and `saga status --preview --inputs <saga>` the files it watches, in the project. It rereads whenever one of those files changes.
- While `--inputs` exits 2 it watches every path it printed and every folder a name resolves in, so creating or fixing a file there rereads it. Those are the project's `sagas/`, `.saga/sagas/`, `chapters/` and `.saga/chapters/`, the global config's `sagas/` and `chapters/`, and the argument's own folder when it is a path.

What it shows:

- Its header reads `PREVIEW / <n> STEPS / <k> WEAK CHECKS / NOTHING STARTED`, `STEP` and `CHECK` when the count is 1. The saga's TOML name is its title, and `PREVIEW` stands where a started saga shows its state, over an empty progress bar.
- Its steps draw as a waiting saga's do, every one locked and numbered as a start would number them, with its gate, under its chapter and milestone headings.
- Each step a `warning:` line names draws that warning's reason under its title in amber after the warning icon. A `step <n> fix <k>` warning draws under step `<n>`.
- A saga `saga status --preview` refuses draws the tab with the refusal alone, as a started saga saga refuses to read draws. The tab stays open, so fixing the file brings the steps back.
- Its status bar reads `preview: nothing is started; edit <path> and this tab rereads`, `<path>` the saga file relative to the project.
- It draws no Begin, Accept or Reject, no agent output sidebar or its toggle, and no band, and raises no toast, so nothing on it presses anything.
- The step keys select nothing, since every row is locked, and Ctrl+G does nothing, as it has no active step. Ctrl+W closes it, and Ctrl+H and Ctrl+L reach it as any tab. Ctrl+P's switcher does not list it.
- It is never saved in `tabs.toml`, so the next launch without `--preview` does not reopen it.
- With raw mode on, its left column shows the `saga status --preview <saga>` output exactly as printed, its warnings or its refusal included, in JetBrains Mono under a muted `SAGA STATUS` label. There is no `RUN OUTPUT`, since nothing has run. The `RAW` toggle stays in its status bar, on the refusal view too, as on any tab.

### `saga watch`

`saga watch [--all | <project>...]` is for the window on [Windows](windows.md), never for a person or an agent, so the usage line leaves it out.
It tells the window of changes to files inside WSL, which Windows is not told of, and holds the window's socket there.

It reads one request on each line of stdin, and prints one event on each line of stdout:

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

- In a path, `\` is written `\\`, a tab `\t` and a newline `\n`. A folder that is not UTF-8 is left out, and a name that is not is told as the folder alone, with no name.
- A line it cannot read ends it: it prints `saga watch: cannot read <line>` to stderr and exits 2.
- It exits 0 once stdin closes, so closing the window leaves nothing running.
- It holds `$XDG_RUNTIME_DIR/saga-window-windows.sock`. A socket left by one that was killed is replaced. With `XDG_RUNTIME_DIR` unset it holds no socket and prints `ready` at once.
- `saga window` sends its projects or its preview to that socket before it looks for a Linux window. It exits 0 once it is answered, which is after the window has sent `taken` for each of them. With `--tab` it does not, as with a Linux window.
- It resolves each project from the current directory, and refuses one that is not a folder with exit 2: `<project> is not a folder`.

## Session-owned sagas

A started saga may belong to one agent session, so a session's hooks drive and wake it on its own sagas alone. Ownership routes work between sessions and is no security, so it carries no lease, key or takeover.

| Command | What it does with owners |
| --- | --- |
| `saga start <saga>` | starts the saga unowned |
| `saga start --session <id> <saga>` | starts it owned by `<id>` |
| `saga go --session <id>` | claims every unowned started saga of the project for `<id>`, then drives the sagas `<id>` owns in every project, printing nothing about the others |
| `saga go --saga <name> --session <id>` | takes that saga over, whatever owned it |
| `saga status --session <id>` | prints the project's sagas that `<id>` owns and the unowned ones, names the others, then prints the unfinished sagas `<id>` owns in other projects |

- Each saga's owner is the one line `owners/<saga>` in saga's state folder for the project, holding a session id. A saga without one is unowned, and starting or ending a saga removes it.
- `--session` takes letters, digits and dashes on `start` and `status` as on `go`, any other id exiting 2 with `--session takes an id of letters, digits and dashes`.
- `saga status` without `--session` and the window show every saga whoever owns it, since ownership filters only what a session drives and wakes on.
- With `--session`, the project is the nearest folder at or above the current one that holds `.saga/state`. The other projects are those in saga's list of projects in which `<id>` owns a started saga.
- Both commands print `project: <folder>` above what they print about another project. The commands that block names are run in that folder.
- `saga go --session` never claims an unowned saga in another project. One process drives every project in turn, so a long check in one holds up the others.
- A project other than the current one that can't be read is skipped with a warning. `saga status --session` prints `cannot be read: <reason>` for it.
- For the current project, `saga status --session <id>` ends with one line `owned by <owner>: <name>` per saga another session owns, sorted by name, then `next: saga go --saga <name> --session <id> to take it` when any is listed, naming the saga when only one is.

Changing hands:

- An owned saga changes hands only by `saga go --saga <name> --session <id>`. It takes the store lock and writes `<id>` as the owner by rename, so two never interleave.
- It then drives that saga alone to its next stop and exits as `saga go --saga <name>` does, answering its stop for the agent and lifting a pause as that does. It never waits on the user, and leaves the session's driver as it is.
- No started saga `<name>` exits 2 with `no saga named <name> is started`.
- A resumed session with a new id takes its sagas back that way, as its `saga status --session` names them.
- The runner reads the saga's owner under the store lock that decides and issues the next gate. When another session now owns it, it issues nothing and the driver skips the saga. A claim therefore stops the former owner before its next gate, while a gate it already issued runs to its end.

Which presses wake a session:

- A press wakes `saga go --session <id>` only when it acted on a saga that driver drives, its own or an unowned one. A press on another session's saga is read past without waking, and a saga press naming no saga wakes every driver.
- `Press::saga` in `saga_format::stream` reads the saga from the press: `restore <saga> run <id>` for a restore, and a title opening `<saga>: ` for every other saga request.

## The press stream

The window writes down every press, so `saga go --session` can tell the agent about it. The stream is `presses.log` in saga's state folder for the project, one line for each press once the tool's command exits:

```text
<epoch ms>\t<tool>\t<request id>\t<kind>\t<title>\t<answer>\t<outcome>
```

| Outcome | When |
| --- | --- |
| `acted` | the tool's command exits 0 |
| `stale` | it exits 2 with a stale-request refusal |
| `failed: <first line of its stderr>` | any other exit, or a tool that cannot start |
| `dismissed` | a request's sign-off dialog was closed with Esc or its close button without a press, its answer `dismiss` |

Writing it:

- Every press writes a line, Accept, Reject and every other answer word: a strip row's, a dialog's, a stopped step's and a batch's alike, one line per request a batch presses.
- Every tab, carriage return or newline inside a field is written as a space, so each line holds seven fields.
- The window writes each line with one append, creating `presses.log` and its folder when missing. It is the stream's only writer, and saga reads no other tool's files.
- A line the window cannot write adds one line to its stderr starting `warning: ` and changes nothing else, the press keeping its outcome.
- The writer and the reader share one codec, `saga_format::stream`'s `Line` for `Press`.

Reading it:

- `saga go --session` reads the stream past its cursor, the byte offset it has read up to, moving the cursor past each complete line it reads.
- When it wakes the agent after a press it prints, above the stop or the saga's block, `the user pressed <answer> on the <kind> request of <tool>: <title>` for the last such line, or the reject's own first line as [`saga go`](#saga-go) states.
- That line is followed by `, which was stale`, `, which was dismissed` or `, which failed: <reason>` when the outcome is not `acted`. A `stale`, `dismissed` or `failed` line alone wakes nothing.
- A line with any other count of fields is skipped with one `warning: ` line on stderr.

## Agent interface

[agent-interface.md](agent-interface.md) shows every way an agent meets saga, scenario by scenario, with the exact text each command, hook, brief and stop prints.
