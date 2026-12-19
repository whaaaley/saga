# Agent interface

This document lists every way an agent meets saga: the commands the working agent runs, the text each one prints, the hooks that drive it, and what the reviewer and builder are given and must answer.
The README states the rules. This document shows the words, with examples.
Where the longship progression changed a line, the example shows **Today**, what the last release prints, and **Proposed**, what the working tree prints; the Commands section shows the working tree's commands.

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | success, or complete |
| 1 | a check or saga not yet passed; `status` while a saga is in progress |
| 2 | bad usage, a bad saga file, no saga started, or a refused command; also `saga go --session`'s wake, after it prints the wake lines, which the harness's rewake hook relies on to resume the agent |
| 3 | `status` once only held steps are left; a drop or restore that waits on the user |

## The hint block

Every command but `window`, `list` and `status` ends its output with a hint block after one blank line. The exception is output that is only `complete`.

```text
hint: <what to know or read for the step ahead>
skill: read saga's SKILL.md before acting on this output
next: <the one action to take>
```

When more than one saga is started, every `saga advance`, `saga resolve` and `saga accept` that a `hint:` or `next:` line names carries `--saga <name>`.

The `next:` lines:

| State | `next:` |
| --- | --- |
| command, file or fix step | `next: work toward the goal, then run saga advance` |
| build step | `next: run saga advance, which hands this step to the builder and runs its check` |
| review awaiting | `next: run saga advance, which hands the work to your reviewer and waits for its unlock` |
| findings open | `next: fix each open finding, then run saga resolve <k> for it` |
| user step | `next: run saga advance now, which holds this step and puts Accept and Reject on its row in the window, then show the user the work and stop` |
| held | `next: tell the user these steps wait on them, then stop` |
| waiting to begin | `next: tell the user the saga waits for them to begin it, then stop` |

## Scenarios

### 1. Session starts or resumes (SessionStart hook)

Runs: `saga status; [ $? -ne 1 ] || saga current`

**Today and proposed (unchanged):**
```text
Search: step 4 of 12
goal: Write the failing tests for saga search
check: command `! scripts/check test` must pass

hint: saga advance runs this check itself, so the step passes only once its check holds: command `! scripts/check test` must pass
skill: read saga's SKILL.md before acting on this output
next: work toward the goal, then run saga advance
```
Proposed changes only the last two lines:
```text
hint: saga runs this check itself when you stop, so the step passes only once it holds: command `! scripts/check test` must pass
skill: read saga's SKILL.md before acting on this output
next: work toward the goal, then stop
```

### 2. Agent finishes work, everything passes up to a review

**Today:** the agent runs `saga advance` and gets:
```text
passed step 4
passed step 5
Search: step 6 of 12
running: review
...
```
followed by the review's outcome (scenario 4 or 5).

**Proposed:** the agent just stops. The Stop hook runs `saga go`, which passes steps 4 and 5, starts the review and waits for it. If the review approves and the run goes on to a user step, the agent is not woken (scenario 8). If the review rejects, the hook blocks the stop with:
```text
Search: stopped at step 6 of 12
since your last answer:
  passed 4. Write the failing tests for saga search
  passed 5. Leave the tree formatted and lint-clean
stop: review rejected (round 1)
  1. crates/saga/src/search.rs:41: the empty query returns every step instead of none
  2. crates/saga/tests/cli.rs:880: the test asserts only the exit code

hint: each finding is a subtask; fix it, then mark it with saga resolve <k>
skill: read saga's SKILL.md before acting on this output
next: fix each open finding, then run saga resolve <k> for it
```

### 3. A check fails

**Today** (`saga advance`, exit 1):
```text
not yet: `scripts/check test` exited with exit status: 101, expected 0
<the check's whole output>

Search: step 7 of 12
...
next: work toward the goal, then run saga advance
```

**Proposed** (Stop hook blocks the stop):
```text
Search: stopped at step 7 of 12
since your last answer:
  reviewed 6. Review the tests (approved, 2 rounds)
stop: check failed: command `scripts/check test` exited 101
  <last 40 lines of its output>
  (full output in the agent log and the window's sidebar)

hint: saga runs this check again when you stop: command `scripts/check test` must pass
skill: read saga's SKILL.md before acting on this output
next: fix what failed, then run saga retry
```

### 4. Review approves

**Today:** `saga advance` prints `passed step 6` and the next step.
**Proposed:** nothing reaches the agent. The run goes on by itself and the passed review shows up in the next stop's list as `reviewed 6. Review the tests (approved, 2 rounds)`.

### 5. Agent resolves or declines a finding

`saga resolve 1`, then `saga decline 2 "a later step adds that test"`

**Today:**
```text
resolved finding 1
...
next: fix each open finding, then run saga resolve <k> for it
```
then, once all are closed, `next: run saga advance, which hands the work to your reviewer…`

**Proposed:** identical for every finding but the last. Closing the last one starts the next review round by itself:
```text
declined finding 2
Search: step 6 of 12, round 2
running: review

hint: the review runs now; saga wakes you only if it rejects
skill: read saga's SKILL.md before acting on this output
next: stop
```

### 6. Review escalates, or a step hits the round cap

**Today and proposed:**
```text
held step 6: the reviewer asks whether search should match labels
Search: held
held: 6. Review the tests (the reviewer asks whether search should match labels)

hint: held steps wait on the user's sign-off, given with the window's buttons, which hold the only key
skill: read saga's SKILL.md before acting on this output
next: tell the user these steps wait on them, then stop
```
Proposed: this is a user-only stop, so the Stop hook lets the agent stop and `saga go --session` does not wake it.

### 7. The user presses in the window (wake through `saga go --session`)

**Today and proposed (stderr, exit 2):**
```text
the user pressed accept on the sign-off request of saga: search: step 6. Review the tests
Search: step 7 of 12
goal: Implement saga search
...
hint: saga current shows what to do next
```
Other forms: `the user pressed reject …`, `…, which was stale`, `…, which failed: <reason>`.

### 8. A user step is reached (sign-off)

**Today:** `held step 9: by user` after the outcome, then the held block (scenario 6).
**Proposed:** the same block. The agent shows the user the work and stops.

### 9. A saga waits for Begin

```text
Search: waits for the user to begin it

hint: the user begins it with the window's Begin, which holds the only key
skill: read saga's SKILL.md before acting on this output
next: tell the user the saga waits for them to begin it, then stop
```

### 10. The saga config changed

**Today** (every refusing command, exit 2), while `saga status` still says "keep working":
```text
saga: the saga config changed since saga start: the user accepts it in the window

hint: run saga status to see every started saga and its steps
```
**Proposed:** a user-only stop that names the tab holding the request:
```text
Search: stopped at step 7 of 12
stop: the saga config changed: the user accepts it on Search's tab in the window

hint: only the user answers this stop
skill: read saga's SKILL.md before acting on this output
next: tell the user the config change waits on their Accept, then stop
```

### 11. Saga complete

```text
complete
```
Proposed, when the run itself finishes the saga:
```text
Search: complete
since your last answer:
  reviewed 11. Review the change (approved)
  passed 12. Commit the work

hint: the saga is complete; saga list shows every started saga and saga drop <name> clears a finished one
skill: read saga's SKILL.md before acting on this output
```

### 12. Editing the plan

| Command | Prints |
| --- | --- |
| `saga add --after 7 '{ saga = "tdd", label = "x" }'` | the hint `saga status shows the new order and numbers` |
| `saga move 9 --before 8` | the same hint |
| `saga label 7 'text'` | the same hint |
| `saga drop --chapter 3 --reason "…"` | `drop of chapter 3 of feature waits for the user`, exit 3 |
| `saga accept` | `changed 4. <goal>` lines or `nothing to accept`, and `hint: accept is the user's sign-off…` |

### 13. Refusals (exit 2)

```text
saga: <reason>

hint: run saga status to see every started saga and its steps
skill: read saga's SKILL.md before acting on this output
```
For example, `no saga is started; run saga start <saga>`, `a check of step 7 is running; wait for it to finish`, `a check cannot change a saga`.

---


## The stop message

Under longship, the Stop hook runs `saga go`. When the run stops on something the agent answers, `go` exits 2 and prints this on stderr. When the stop is one only the user answers, `go` exits 0 and the agent may stop.

```text
<Saga>: stopped at step <n> of <total>
since your last answer:
  passed <n>. <goal>
  reviewed <n>. <goal> (approved, <k> rounds)
  and <k> more
stop: <kind>
  <the last 40 lines of a failing check, or every open finding>

hint: <the stop's hint>
skill: read saga's SKILL.md before acting on this output
next: <the stop's answer>
```

- The `since your last answer:` list is capped at 10 gates, with `and <k> more` after that.
- A failing check shows its last 40 lines. The full output stays in the agent log and the window's sidebar.
- Stops the agent answers are a failed check, a failed build and a rejected review. Stops only the user answers are a held step, an escalation, a round cap, a user step, a config change waiting on Accept, and a saga waiting for Begin.

## Hooks

The README's Claude Code hooks are the harness points:

| Event | Runs | What the agent gets |
| --- | --- | --- |
| SessionStart | `saga status`, then `saga current` while one is in progress | the active step block (scenario 1) |
| Stop (asyncRewake) | `saga go --session <id>` in the background | the stop message on a stop the agent answers, or the wake lines (scenario 7) after a press |

## Commands

### `saga init`

Copies the library into `chapters/`, `sagas/`, `scores/` and `scripts/`. Prints `wrote <path>` or `kept <path>` per file, then asks for the agent review command when none is set. Exit 0, or 2 on any argument or an unwritable path.

```text
wrote chapters/commit.toml
kept scripts/check
kept the saga config

hint: saga start <name> begins one of the sagas in sagas/
skill: read saga's SKILL.md before acting on this output
```

### `saga lint <saga>`

Warns on each check an empty or untouched file would pass, and on a started saga prints `error:` lines for each break. Exit 0 when clean, 1 with warnings, 2 with errors or a bad file.

```text
warning: step 3: an empty file at PLAN.md passes; check what it must hold, such as grep -q '<text>' PLAN.md

hint: saga lint names checks an empty or untouched file would pass; strengthen each in the saga file before starting it
skill: read saga's SKILL.md before acting on this output
```

### `saga show [--marks | --inputs] <saga>`

Prints the listing a start would lay down, every step `locked`, then `saga lint`'s warnings. `--marks` prints each step's gate, and `--inputs` the files read. Exit 0, or 2 on a bad file.

```text
chapter 1: Search
  locked  1. Write the contract for saga search
```

### `saga start [--force] <saga>`

Starts a run that waits for the user's Begin. Exit 0, or 2 when a run of that name is running or held, the file is bad, or the state changed outside saga.

```text
Search: waits for the user to begin it
state: /home/dustin/work/demo/.saga/state/feature.toml
window: saga window /home/dustin/work/demo

hint: the user begins it with the window's Begin, which holds the only key
skill: read saga's SKILL.md before acting on this output
next: tell the user the saga waits for them to begin it, then stop
```

### `saga current [--saga <name>]`

Prints the active step block (scenario 1), the held block (scenario 6), the waiting line (scenario 9) or `complete`. Exit 0, or 2 when no saga is started.

```text
Search: step 6 of 12
round: 2
goal: Review the tests
check: an approving unlock from its opener
finding: 1. src/search.rs:41: the empty query returns every step (open)
```

### `saga retry [--saga <name>]`

Runs the failed check of the active step again, its builder first when the builder is on, and on a pass goes on as `saga go` does, printing the same passes and stop message. Exit 2 on a stop the agent answers, 0 on one the user answers or completion, and 2 with `step <n> has no failed check to retry` when its last check did not fail.

```text
passed step 4
passed step 5
Search: stopped at step 6 of 12
...
```

### `saga unlock <id> approve | reject <findings> | escalate <reason>`

Run by the reviewer alone, presenting its review key. Exit 0 when the id matches a pending review, and 2 otherwise, or `a held step takes the window's Accept` for a hold's id.
When other reviewers of a list are still out, the answer is only recorded:

```text
recorded the verdict
```

When the answer settles the gate, it prints the outcome and then what the step now prints, such as:

```text
passed step 6
Search: step 7 of 12
goal: Implement saga search
...
```

### `saga decide <id> accept|reject|send-back --key <k>`

Run by the window alone, never by an agent: it answers a request with the key only the window reads. Prints what the answer led to, such as `passed step 9`, `accepted config`, `dropped <name>` or `begun <name>`.

```text
passed step 9
```

### `saga status [--saga <name>]`

Lists every step as passed, held, active, locked, blocked or dropped, under its `chapter <k>:` line, with findings by round under a reviewed step. Exit 1 while a saga is in progress, 3 while held or waiting, 0 when complete, and 2 with no saga started. Without `--saga` it prints every started saga, separated by a blank line.

```text
Search
chapter 1: Search
    began 1797539398990
  passed  1. Write the contract for saga search
  active  2. Review the contract (round 2)
    round 1
    open    1. PLAN.md:12 does not say what an empty query returns
```

Each flag below replaces the listing. A flag a form does not take exits 2 with the usage.

#### `saga status [--saga <name>] --marks`

One line per step: the saga's name, the step number and its gate. It exits as the listing does.

```text
work 1 command_succeed
work 2 agent_review
```

#### `saga status --saga <name> --screens <n>`

Needs `--saga`. Prints the absolute path of each `.png` in `.saga/screens/` written since step `<n>`'s chapter began, one per line in name order, or nothing. Exit 0, or 2 with `<name> holds no step <n>`.

```text
/home/dustin/work/demo/.saga/screens/search-empty.png
```

#### `saga status --saga <name> --tokens`

One line per review round that reported tokens: step, round, new tokens, cached tokens. Exit as `status`.

```text
2 1 127364 5358362
2 2 130186 5777624
```

#### `saga status --features`

One line per feature and window setting, in name order. Exit 0, or 2 on an unreadable config.

```text
auto_advance on
builder off
config_approval off
sidebar on
sound on
```

#### `saga status --auto-accept`

One line per request kind the approved `saga-window.auto_accept` map presses for the user. It prints nothing while the map is unapproved or a config change waits. Exit 0.

```text
saga:begin always
```

#### `saga status --saga <name> --inputs`

The absolute path of every file the window watches for that saga: the saga file, each included chapter in splice order, and both config files. Exit 0.

```text
/home/dustin/work/demo/sagas/feature.toml
/home/dustin/work/demo/chapters/tdd.toml
```

#### `saga status --saga <name> --agent-output`

The latest agent run's log for the window's sidebar: its head line, its run record and every line the run printed, or `sidebar off`. Exit 0.

```text
reviewer step 6: Review the tests
ended 1797541174612 1797541188165 rejected
run: started 1797541089326 reviewer
```

#### `saga status --saga <name> --agent-output --step <n>`

The same log, kept for step `<n>` rather than the latest run, so the sidebar can show a passed step's rounds. Exit 0.

```text
reviewer step 2: Review the contract
ended 1797540942289 1797540946687 approved
run: started 1797540890884 reviewer
```

#### `saga status --saga <name> --events-after <run>:<seq>`

The saga's history events after sequence `<seq>` of run `<run>`, one per line as `<seq> <event>`, for the window's toasts and pulses. Exit 0. A cursor of any other form exits 2 with `<cursor> is not a <run>:<seq> cursor`, and a cursor of an earlier run with `<name> was restarted since run <run>; it acts on no other run`.

```text
1 Run ended on step 1: check check passed 51416 3319
2 Step 1 passed: Write the contract for saga search
3 Chapter 1 passed: Search
```

### `saga resolve [--saga <name>] <k>`

Marks finding `k` resolved. Exit 0, or 2 when there is no such open finding.

```text
resolved finding 1
```

### `saga decline [--saga <name>] <k> <reason>`

Marks finding `k` declined with a one-line reason; it is closed like a resolved finding and the reviewer weighs the reason. Exit 0, or 2 as `resolve` does, or on a blank or multi-line reason.

```text
declined finding 2
```

### `saga list`

Prints one line per started saga: its name, `waiting`, `in progress`, `held` or `complete`, and `run <id>`. Exit 0.

```text
feature in progress run 3
work held run 1
```

### `saga stats --saga <name> [--run <id>]`

Scores a run into `.saga/scores/<name>-<run>.toml`. Exit 0, or 2 on a missing saga or run.

```text
wrote .saga/scores/feature-3.toml
```

### `saga drop [--chapter <list>] --reason <text> [--run <id>] <name>`

Drops a complete, unchanged saga at once (exit 0, `dropped <name>`). Anything else becomes a request the user answers (exit 3). A chapter drop is always a request.

```text
drop of chapter 3 of feature waits for the user
```

### `saga restore [--run <id>] <name>`

Asks the user to bring back a kept run. Exit 3 while it waits, and 2 when the saga is started or no kept run matches.

```text
restore of feature run 2 waits for the user
```

### `saga add [--saga <name>] (--before | --after) <n> '<table>'`

Inserts one top-level entry. Exit 0, or 2 when a need would break.

```text
hint: saga status shows the new order and numbers
skill: read saga's SKILL.md before acting on this output
```

### `saga move [--saga <name>] <n> (--before | --after) <m>`

Moves the whole entry holding step `n`. Exit 0, or 2 when it would move worked-past work or break a need.

```text
hint: saga status shows the new order and numbers
skill: read saga's SKILL.md before acting on this output
```

### `saga label [--saga <name>] <n> '<text>'`

Sets or clears the label of the entry holding step `n`. Exit 0.

```text
hint: saga status shows the new order and numbers
skill: read saga's SKILL.md before acting on this output
```

### `saga accept [--saga <name>]`

Previews a change to passed work or the saga config and writes the request the window shows. Exit 1 while there is something to accept, 0 for `nothing to accept`.

```text
changed config: saga.hooks.review
was: sh scripts/review
now: sh scripts/review --model other

hint: accept is the user's sign-off: show the user the change, and the window's Accept records it
skill: read saga's SKILL.md before acting on this output
```

### `saga go [--saga <name>]`

Drives every started saga, or the one named, through each gate that passes and prints the stop message. Exit 2 on a stop the agent answers, 0 when every saga stops on the user or is complete.

### `saga go --session <id>`

Drives the same way, run by the harness's Stop hook in the background, and takes no other flag. While every saga stops on the user it waits, printing `waiting for the user` each time it sleeps, then prints the wake lines (scenario 7) and exits 2, or exits 0 after `WAIT_TIMEOUT`.

```text
waiting for the user
```

### `saga update`

Updates `saga` and `saga-window` to the latest GitHub release. Exit 0, or 2 on a build not installed from a release, a network failure or a bad archive.

```text
updated saga v0.1.48 to v0.1.49
```

### `saga verify-run`

Run by a reviewer or builder script first: exit 0, printing nothing, when `SAGA_RUN_TOKEN` matches a run saga started, and 2 otherwise.

```text
no saga run started this agent: saga starts builder and reviewer runs from agent_build and agent_review steps
```

### `saga issues`

Runs `saga.hooks.issues` and prints one JSON issue per line, or `issues off`. Exit 0, or 2 on a failing, slow or malformed command, or an unaccepted config.

```text
{"id":"#12","title":"Search ignores labels","status":"open"}
```

### `saga window [<project>...]`

Opens the window, which is the user's, not the agent's. Prints nothing for the agent.

## The reviewer

**Brief, on stdin:**
```text
Review step 6 of the saga Search in /home/dustin/work/demo: Review the tests
Find what this step changed in the working tree yourself, read it and run what you need, proving each finding against the code.
Number each finding and open it with the path:line it concerns.
<the step's brief template, if any>
Decisions the working agent copied from PLAN.md, which you check against PLAN.md before relying on them:
<each line of .saga/decisions.md>
Findings the working agent declined with its reason, which you weigh, raising one again when its reason does not hold:
2. crates/saga/tests/cli.rs:880: … (declined: a later step adds that test)
End your reply with one JSON line and nothing after it: {"verdict": "approve", "id": "<id>"} when nothing is wrong, {"verdict": "reject", "id": "<id>", "findings": ["path:line: ..."]} with each finding one string, or {"verdict": "escalate", "id": "<id>", "reason": "..."} with the reason only the user can decide.
unlock id: <id>
```
**Its answer:** the last line, one of
```json
{"verdict": "approve", "id": "<id>"}
{"verdict": "reject", "id": "<id>", "findings": ["src/a.rs:3: ..."]}
{"verdict": "escalate", "id": "<id>", "reason": "..."}
```
Optionally one `{"tokens": {"new": 1200, "cached": 48000}}` line.
**Follow-up when the last line is no answer:**
```text
Your reply did not end with a JSON line saga could read, so resend your review.
<the expected JSON line with the same id>
unlock id: <id>
```

## The builder

**Brief, on stdin:**
```text
Build step 8 of the saga Search: Implement saga search
Its chapter: <label>
It passes once this check holds: command `scripts/check lint && scripts/check test` must pass
Settled decisions the work follows:
<each line of .saga/decisions.md>
Findings to fix:
1. <finding>
```
It answers with edits to the tree; the check decides.

## Environment

| Variable | Given to | Holds |
| --- | --- | --- |
| `SAGA_REVIEW_DIR` | reviewer | its own folder for a session, cleared when the saga starts over |
| `SAGA_BUILD_DIR` | builder | its own folder |
| `SAGA_RUN_TOKEN` | reviewer, builder | a one-time token `saga verify-run` checks |
| `SAGA_STATE` | checks | the saga's state file, for `-nt` freshness tests |
| `SAGA_CHECK` | checks | set inside a check, so saga refuses writes |

