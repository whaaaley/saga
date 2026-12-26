# Agent interface

This document lists every way an agent meets saga: the commands the working agent runs, the text each one prints, the hooks that drive it, and what the reviewer and builder are given and must answer.
The other files in `docs/` state the rules. This document shows the words, with examples.

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | success, or complete; `saga go` when every saga it drove waits for the user, was stopped by them, is paused or is complete |
| 1 | `status` while a saga is running, paused or stopped for the agent; `lint` with warnings |
| 2 | bad usage, a bad saga file, no saga started, or a refused command; also `saga go` stopping for the agent, which the harness's rewake hook relies on to resume the agent |
| 3 | `status` once every saga left waits for the user |

## The hint block

Every command but `window` and `--version`, and `status` with any flag but `--saga` and `--session`, ends its output with a hint block after one blank line. The exception is output that is only `<Name>: complete`.

```text
hint: <what to know or read for the step ahead>
rule: never loosen a check, and leave saga accept and saga reject to the user
next: <the one action to take>
```

When more than one saga is started, every `saga go` that a `hint:` or `next:` line names carries `--saga <name>`.

| State | `hint:` | `next:` |
| --- | --- | --- |
| a gate running | `saga wakes you only when it stops for you` | `stop` |
| no gate started | `saga go runs every gate it can until one does not pass` | `run saga go` |
| a failed check or build | `saga runs this check again when you go` | `fix what failed, then run saga go` |
| a reviewer's findings | `going closes these findings and starts the next review; write why into .saga/decisions.md for any you will not fix` | `fix each finding, then run saga go` |
| a fix of a rejected review | `going runs this fix's check; the review runs again once every fix passes` | `fix each finding, then run saga go` |
| the user's reject of a user step | `going asks the user again` | `fix each finding, then run saga go` |
| a sign-off | `the user answers this in the window` | `show the user the work, then stop` |
| a stuck step | `going tries again, with the count of failures started over` | `tell the user why it is stuck, then stop; run saga go once you have their answer` |
| paused | `saga go --saga <name> takes it up again where it stopped` | `tell the user the saga is paused, then stop` |
| stopped by the user | `only the user lets it go on, in the window; saga go starts nothing until then` | `stop, and wait for the user` |

## Scenarios

### 1. Session starts or resumes (SessionStart hook)

The hook prints what `saga status --session <id>` prints while any saga is not complete.

```text
Search: stopped at step 4 of 12, for the agent
stop: check failed: exit status: 1, expected 0
prompt: Write the failing tests for saga search
check: command `! scripts/check test` must pass

hint: saga runs this check again when you go
rule: never loosen a check, and leave saga accept and saga reject to the user
next: fix what failed, then run saga go
```

### 2. Agent finishes work, everything passes up to a review

The agent runs `saga go`. It passes steps 4 and 5, starts the review and waits for it. When the review approves, the run goes on. When it rejects, `go` exits 2 with:

```text
Search: stopped at step 6 of 12, round 2, for the agent
since your last answer:
  passed 4. Write the failing tests for saga search
  passed 5. Leave the tree formatted and lint-clean
stop: review rejected
prompt: Review the tests
check: the reviewer approves
finding: 1. high harm, certain: crates/saga/src/search.rs:41: the empty query returns every step instead of none (rule: An empty query finds nothing)
finding: 2. medium harm, certain: crates/saga/tests/cli.rs:880: the test asserts only the exit code (rule: A test covers what the step promises)

hint: going closes these findings and starts the next review; write why into .saga/decisions.md for any you will not fix
rule: never loosen a check, and leave saga accept and saga reject to the user
next: fix each finding, then run saga go
```

### 3. A check fails

```text
Search: stopped at step 7 of 12, for the agent
since your last answer:
  reviewed 6. Review the tests (approved, 2 rounds)
stop: check failed: exit status: 101, expected 0
  <last 40 lines of its output>
  (full output in the agent log and the window's sidebar)
prompt: Implement saga search
check: command `scripts/check test` must pass

hint: saga runs this check again when you go
rule: never loosen a check, and leave saga accept and saga reject to the user
next: fix what failed, then run saga go
```

### 4. A rejected review with fixes

A step holding `on_dirty` stops on its first fix, its findings under that fix's prompt and check:

```text
Search: stopped at step 8 of 12, fix 1 of 2, round 2, for the agent
stop: review rejected
prompt: Reproduce each finding in a test
check: command `! scripts/check test` must pass
finding: 1. high harm, certain: crates/saga/src/search.rs:71: the limit is off by one (rule: A search returns at most 20 steps)

hint: going runs this fix's check; the review runs again once every fix passes
rule: never loosen a check, and leave saga accept and saga reject to the user
next: fix each finding, then run saga go
```

### 5. A sign-off

```text
Search: stopped at step 9 of 12, for the user
stop: sign-off: Show the user the results page
id: 91b7c2d0e8a4f635
prompt: Show the user the results page
check: the user signs off

hint: the user answers this in the window
rule: never loosen a check, and leave saga accept and saga reject to the user
next: show the user the work, then stop
```

With `approve_for_me` set, the reviewer is asked first. A step it approves passes, and the next stop says so under `since your last answer:`:

```text
  reviewed 9. Show the user the results page (approved for the user)
```

A step it leaves to the user stops as above, with its reason under the id:

```text
stop: sign-off: Show the user the results page
id: 91b7c2d0e8a4f635
  left to the user: only the user can say whether the page may go public
```

Only a `user_review` step asks the user. A step that is stuck stops for the agent instead, who asks in the chat. A step is stuck when its reviewer escalates or gives no answer, or when it has failed as often as the round cap allows:

```text
Search: stopped at step 6 of 12, for the agent
stop: stuck: the reviewer asks whether search should match labels
prompt: Review the tests
check: the reviewer approves

hint: going tries again, with the count of failures started over
rule: never loosen a check, and leave saga accept and saga reject to the user
next: tell the user why it is stuck, then stop; run saga go once you have their answer
```

At the round cap the line reads:

```text
stop: stuck: failed 5 times, the last: exit status: 101, expected 0
```

### 6. The user answers in the window (wake through `saga go --session`)

After an Accept the waiting driver goes on by itself, and the agent wakes only at the next stop it answers, headed by the press:

```text
the user pressed accept on the sign-off request of saga: search: step 9. Show the user the results page
Search: stopped at step 10 of 12, for the agent
stop: check failed: exit status: 101, expected 0
...
```

After a Reject the agent wakes at once with the reason:

```text
the user rejected step 9: the empty state needs a message
Search: stopped at step 9 of 12, round 2, for the agent
stop: rejected by the user
prompt: Show the user the results page
check: the user signs off
finding: 1. the empty state needs a message

hint: going asks the user again
rule: never loosen a check, and leave saga accept and saga reject to the user
next: fix each finding, then run saga go
```

### 7. A saga is paused

```text
Search: paused at step 7 of 12
prompt: Implement saga search
check: command `scripts/check test` must pass

hint: saga go --saga search takes it up again where it stopped
rule: never loosen a check, and leave saga accept and saga reject to the user
next: tell the user the saga is paused, then stop
```

When the user stopped it from the window, `saga go` starts nothing and prints:

```text
Search: stopped by the user at step 7 of 12
prompt: Implement saga search
check: command `scripts/check test` must pass

hint: only the user lets it go on, in the window; saga go starts nothing until then
rule: never loosen a check, and leave saga accept and saga reject to the user
next: stop, and wait for the user
```

### 8. The saga changed

`saga go` takes an edit before it runs a gate, and says so ahead of its own lines, with one line for each begun entry the edit removes or shortens:

```text
took the edited saga
  removes Search filters: in progress
  shortens Export: 4 steps, was 6
```

An edit saga cannot take is a refusal (scenario 10), as `step 7 is being worked: put back the steps before it in Export`, until the file is fixed.

### 9. Saga complete

When the run itself finishes the saga:

```text
Search: complete
since your last answer:
  reviewed 11. Review the change (approved)
  passed 12. Commit the work

hint: the saga is complete; add the next chapter at its end, then run saga go
rule: never loosen a check, and leave saga accept and saga reject to the user
```

`saga status` prints a complete saga as the one line `Search: complete`.

### 10. Refusals (exit 2)

```text
saga: <reason>

hint: run saga status to see every started saga
rule: never loosen a check, and leave saga accept and saga reject to the user
```

For example, `no saga is started; run saga start <saga>`, `search waits for the user: sign-off`, `a check of step 7 is running; wait for it to finish`, `a check cannot change a saga`.

## The stop message

`saga go` prints the block `saga status` prints for where the saga stopped, with the passes since the last answer under its first line:

```text
<Name>: stopped at step <n> of <total>[, fix <k> of <m>][, round <k>], for the <agent|user>
since your last answer:
  passed <n>. <title>
  passed fix <k>
  skipped step <n>: nothing from: <when>
  skipped steps <n> to <m>: nothing from: <when>
  reviewed <n>. <title> (approved[ for the user][, <s> findings skipped | , 1 finding skipped][, <k> rounds])
  and <k> more
stop: <what>
  <the last 40 lines of a failing check>
id: <id>
  <each line of the question's detail>
meanwhile: step <k> waits for the user: <title> (<id>)
prompt: <prompt>
check: <check>
finding: <k>. <text>
skipped: <n> findings, kept in the agent log | skipped: 1 finding, kept in the agent log
asking again failed: <why>

hint: <the stop's hint>
rule: never loosen a check, and leave saga accept and saga reject to the user
next: <the stop's answer>
```

- A prompt of several lines prints its first after `prompt: ` and each further line under it, indented by two spaces.
- `<title>` is the step's `label`, or its prompt's first line.
- The `since your last answer:` list is capped at 10 gates, with `and <k> more` after that.
- A step's [`when`](sagas.md#when) that fails stops the run before the step begins. The stop is `when failed: <why>` with the lines it printed, its hint `the step has not begun: saga asks its when again when you go`, and its `next:` line `fix what failed, then run saga go`.
- A failing check shows its last 40 lines. The full output stays in the agent log and the window's sidebar.
- `meanwhile:` names a question the run [went on past](sagas.md#going-on-past-a-question). Once the user has answered it reads `step <k> was accepted, taken up once this chapter ends`, or `was rejected`. The agent has nothing to do about it until the run comes back to that step.
- `id:` and the detail belong to a sign-off, and `finding:`, `skipped:` and `asking again failed:` to a stop for the agent.
  The agent has nothing to do about the last two.

## Hooks

The [Claude Code hooks](harness.md#claude-code-hooks) are the harness points:

| Event | Runs | What the agent gets |
| --- | --- | --- |
| SessionStart | `saga status --session <id>` | each saga's block (scenario 1) while any is not complete |
| Stop (asyncRewake) | `saga go --session <id>` in the background | the stop message on a new stop the agent answers, or the wake lines (scenario 6) after the user answers |

## Commands

### `saga init`

Asks for the agent review command when none is set, writes it to the global config, and shows the stop hook to set. Exit 0, or 2 on any argument or an unwritable path.

```text
kept the saga config

stop hook: saga go --session <id>
  set the program that runs your agent to run it in the background each time the agent stops, and to wake the agent when it exits 2
  for Claude Code, copy the two hooks from https://github.com/whaaaley/saga/blob/main/docs/harness.md#claude-code-hooks

hint: copy the chapters in saga's library/ folder into ~/.config/saga/ or the project, then saga start <name>
rule: never loosen a check, and leave saga accept and saga reject to the user
```

### `saga lint <saga>`

Warns on each check an empty or untouched file would pass, and on a started saga prints `error:` lines for each break. Exit 0 when clean, 1 with warnings, 2 with errors or a bad file.

```text
warning: step 3: an empty file at PLAN.md passes; check what it must hold, such as grep -q '<text>' PLAN.md

hint: saga lint names checks an empty or untouched file would pass; strengthen each in the saga file before starting it
rule: never loosen a check, and leave saga accept and saga reject to the user
```

### `saga status --preview [--marks | --inputs] <saga>`

Prints the listing a start would lay down, every step `locked`, then `saga lint`'s warnings. `--marks` prints each step's gate, and `--inputs` the files read. Exit 0, or 2 on a bad file.

```text
chapter 1: Search
  locked  1. Write the contract for saga search
```

### `saga start [--force] [--session <id>] <saga>`

Starts a run at its first step. Exit 0, or 2 when the project already has a saga or the file is bad. New work goes to that saga's end as a chapter.

```text
Search: running step 1 of 12
state: /home/you/work/demo/.saga/state/feature.toml
window: saga window /home/you/work/demo
prompt: Write the contract for saga search
check: command `test -s PLAN.md` must pass

hint: saga go runs every gate it can until one does not pass
rule: never loosen a check, and leave saga accept and saga reject to the user
next: run saga go
```

### `saga go [--saga <name>]`

Answers the agent's stop and drives on, through each gate that passes, to the next stop, printing the stop message. Without `--saga` it drives every started saga, and answers a stop only when one is started. It takes a paused saga up again only when `--saga` names it. Exit 2 on a stop for the agent, 0 otherwise.

### `saga go --saga <name> --carry-on`

Run by the window after an Accept, never by an agent. It drives that saga the same way but answers no stop and lifts no pause.

### `saga go --session <id>`

Run by the harness's Stop hook in the background. It drives the same way but answers no stop and lifts no pause. While a saga waits for the user it waits too, printing `waiting for the user` each time it sleeps, then prints the wake lines (scenario 6) and exits 2, or exits 0 after `WAIT_TIMEOUT`.
It also drives the sagas the session owns in other projects. When one of those wakes it, `project: <folder>` comes first, and the agent runs that saga's commands in that folder.

```text
waiting for the user
```

### `saga stop [--saga <name>] [--hold]`

Pauses a saga and returns at once. Exit 0, or 2 on a complete saga, one waiting for the user, or several started with no `--saga`.

```text
Search: paused at step 7 of 12
```

With a gate running:

```text
Search: pauses once the review of step 8 finishes
```

With `--hold`, which the window alone runs, the stop is the user's:

```text
Search: stopped by the user at step 7 of 12
```

### `saga resume [--saga <name>]`

Run by the window alone, never by an agent: it lets a saga go on that the user stopped or that is paused. Exit 0, or 2 on one that is not stopped.

```text
Search: goes on from step 7 of 12
no agent is waiting to go on: tell yours to run saga go
```

### `saga accept [--id <id>]` and `saga reject [--id <id>] <reason>`

Run by the window alone, never by an agent: they answer the question a saga asks the user. Without `--id` they answer the one question waiting. Exit 0, or 2 with nothing waiting, a stale id, or a missing reason. Each prints what it did, then the saga's block.

```text
passed step 9
Search: running step 10 of 12
prompt: Commit the work
...
```

```text
rejected step 9: the empty state needs a message
Search: stopped at step 9 of 12, round 2, for the agent
...
```

With several waiting and no `--id`, exit 2:

```text
saga: several sagas wait for the user: name one with --id
91b7c2d0e8a4f635 search: sign-off: Show the user the results page
0c77d1e2b9f3a648 export: sign-off: Show the user the export page
```

### `saga status [--saga <name>] [--session <id>]`

Prints each started saga's block, as the scenarios show. Exit 1 while a saga is running, paused or stopped for the agent, 3 when what is left waits for the user or was stopped by them, 0 when complete, and 2 with no saga started. With a gate running:

```text
Search: running step 6 of 12, round 2
running: review
prompt: Review the tests
check: the reviewer approves

hint: saga wakes you only when it stops for you
rule: never loosen a check, and leave saga accept and saga reject to the user
next: stop
```

With `--session`, sagas another session owns are named under the blocks:

```text
owned by 5f0c: export

next: saga go --saga export --session 91aa to take it
```

Each flag below replaces the blocks. A flag a form does not take exits 2 with the usage.

#### `saga status --list`

One line per started saga: its name, `running`, `agent`, `user`, `paused`, `held` or `complete`, and `run <id>`. Exit 0.

```text
feature agent run 3
work user run 1
```

#### `saga status --steps [--saga <name>]`

Every step as passed, active, locked or [skipped](commands.md#skipped-steps), under its `chapter <k>:` line, with findings by round under a reviewed step. It exits as the blocks do.

```text
Search
chapter 1: Search
    began 1797539398990
  passed  1. Write the contract for saga search (2 rounds)
    round 1 / codex (gpt-6)
      answered 1. medium harm, certain: PLAN.md:12: says nothing of an empty query (rule: The contract covers every input)
  active  2. Show the user the results page
    stop     sign-off: Show the user the results page
    asks     sign-off 91b7c2d0e8a4f635
  locked  3. Commit the work
```

#### `saga status [--saga <name>] --marks`

One line per step: the saga's name, the step number and its gate. It exits as `saga status` does.

```text
work 1 command_succeed
work 2 agent_review
```

#### `saga status --saga <name> --screens <n>`

Needs `--saga`. Prints the absolute path of each `.png` in `.saga/design/` or `.saga/screens/` written since step `<n>`'s chapter began, and before the next chapter began and before step `<n>`'s sign-off passed, one per line in path order, or nothing; once the user's Accept passed step `<n>`, the copies saga kept of those pictures in its state folder. Exit 0, or 2 with `<name> holds no step <n>`.

```text
/home/you/work/demo/.saga/screens/search-empty.png
```

#### `saga status --saga <name> --tokens`

One line for each agent in each round: step, round, agent, new tokens, cached tokens, and the model it named or `unknown`. Exit as `status`.

```text
2 1 reviewer 127364 5358362 claude-fable-5-2
2 2 reviewer 130186 5777624 claude-fable-5-2
```

#### `saga status --saga <name> --costs`

What each chapter, step and run of the started run cost, in order. [What the work costs](commands.md#what-the-work-costs) says how to read it. Exit 0, or 2 when no saga of that name is started.

```text
chapter 29: Correct token counts: 1h 4m, waited 41m, 25k new, 1.8M cached, 3k output, 10 calls of 179k
  step 87: Review the reproducing tests: 9m, 25k new, 1.8M cached, 3k output, 10 calls of 179k
    reviewer rejected: 39s, 21k new, 1.4M cached, 2k output, 8 calls of 172k
    reviewer approved: 21s, 4k new, 410k cached, 1k output, 2 calls of 207k
  step 88: Show the user the design: 55m, waited 41m
under way: 12s, 1m CPU, 2.1 GB at most
  step 89: 12s, 1m CPU, 2.1 GB at most
    check check failed: 12s, 1m CPU, 2.1 GB at most
```

#### `saga status --costs`

What costs the most across every project, one line for each kind of run. Exit 0. It prints `no costs recorded yet` when there is nothing to list.

```text
 new  cached  output  calls  per call    time      cpu  memory  runs  first  what
812k   31.2M     90k    180      177k  2h 14m        0       0    41    63%  reviewer: Review the fix
   0       0       0      0         0  5h 12m  21h 40m  2.1 GB   211    48%  check: Make every test pass
```

#### `saga status --features`

One line for `approve_for_me`, each feature and each window setting, in name order. Exit 0, or 2 on an unreadable config.

```text
approve_for_me off
builder off
sidebar on
sound on
```

#### `saga status --saga <name> --inputs`

The absolute path of every file the window watches for that saga: the saga file, each included chapter in splice order, and both config files. Exit 0.

```text
/home/you/work/demo/sagas/feature.toml
/home/you/work/demo/chapters/tdd.toml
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

The saga's history events after sequence `<seq>` of run `<run>`, one per line as `<seq> <epoch ms> <event>`, for the window's log, toasts and pulses. Exit 0. A cursor of any other form exits 2 with `<cursor> is not a <run>:<seq> cursor`, and a cursor of an earlier run with `<name> was restarted since run <run>; it acts on no other run`.

```text
1 1797540942289 Run ended on step 1: check check passed 51416 3319 0 0 0 0 203180 2050781
2 1797540942291 Step 1 passed: Write the contract for saga search
3 1797540942291 Chapter 1 passed: Search
```

### `saga end --reason <text> [--run <id>] <name>`

Finishes a saga for good, always a whole one, and keeps its run. Run it only when the user asks for a reset, since a complete saga waits for its next chapter. Exit 0, or 2 when no such saga is started or a gate of it runs.

```text
ended feature
```

### `saga restore [--run <id>] <name>`

Brings back a kept run and prints its block. Exit 0, or 2 when the saga is started or no kept run matches.

```text
restored feature run 2
```

### `saga issues`

Runs `saga.hooks.issues` and prints one JSON issue per line, or `issues off`. Exit 0, or 2 on a failing, slow or malformed command.

```text
{"id":"#12","title":"Search ignores labels","status":"open"}
```

### `saga window [<project>...]`

Opens the window, which is the user's, not the agent's. Prints nothing for the agent.

## The reviewer

**Brief, on stdin:**
```text
Review step 6 of the saga Search in /home/you/work/demo: Review the tests
Find what this step changed in the working tree yourself, read it and run what you need, proving each finding against the code.
Each finding holds six parts: rule, what the lines break, a rule of the project, what the step asks for, or what the code must do; at, the path:line; lines, the lines it rests on, copied from that file as they stand; problem, what is wrong with them; level; and harm.
The level says how sure you are, not how much it matters: certain when the quoted lines alone show it, likely when it follows from them and something else you read or worked out, doubtful when you could not confirm it. A finding about something missing quotes the lines where it belongs and is likely at most.
The harm says what happens if you are right, not how sure you are: high when work or data is lost, a result is wrong, it crashes or it is open to attack, medium when some case misbehaves or misleads or a promised test or document is missing, low when nobody using it would notice.
Decisions the working agent copied from PLAN.md, which you check against PLAN.md before relying on them:
<each line of .saga/decisions.md>
End your reply with one JSON line and nothing after it: {"verdict": "approve", "id": "<id>"} when nothing is wrong, {"verdict": "reject", "id": "<id>", "findings": [{"rule": "...", "at": "path:line", "lines": "...", "problem": "...", "level": "certain, likely or doubtful", "harm": "high, medium or low"}]} with one object for each finding, or {"verdict": "escalate", "id": "<id>", "reason": "..."} with the reason only the user can decide.
unlock id: <id>
```
**Its answer:** the last line, one of
```json
{"verdict": "approve", "id": "<id>"}
{"verdict": "reject", "id": "<id>", "findings": [{"rule": "A second start never loses a project", "at": "src/a.rs:3", "lines": "let _ = sent;", "problem": "a failed send is dropped", "level": "certain", "harm": "high"}]}
{"verdict": "escalate", "id": "<id>", "reason": "..."}
```
On a `user_review` step, which the reviewer sees with `approve_for_me` set, this line comes after the first:

```text
The user signs off this step and is away, so you answer for them: approve only what they would plainly accept, reject what is wrong, and escalate when it is a matter of taste, cannot be undone or you are unsure, which leaves it to them.
```

Optionally one `{"tokens": {"new": 1200, "cached": 48000}}` line, which may hold `output` and `calls` too, as [Token counts](gates.md#token-counts) says.
Optionally one `{"model": "claude-fable-5-2"}` line, before the answer, as [The model](gates.md#the-model) says.
**Follow-up when the last line is no answer:**
```text
Your reply did not end with a JSON line saga could read, so resend your review.
<the expected JSON line with the same id>
unlock id: <id>
```
**Follow-up when quoted lines are not in the file named:**
```text
Your reply did not quote lines saga could find, so resend your whole review with these copied exactly as they stand in the file, or without a finding that was wrong.
not found: high harm, certain: src/a.rs:3: a failed send is dropped (rule: A second start never loses a project)
<the expected JSON line with the same id>
unlock id: <id>
```

## The reviewer asked again

The same command as the reviewer, when a review left `likely` findings.

**Brief, on stdin:**
```text
Judge 2 claims about step 6 of the saga Search in /home/you/work/demo: Review the tests
Each claim may be wrong. Read the file it names and whatever else it rests on, test it there, and change nothing.
claim 1
rule: A second start never loses a project
at: src/a.rs:3
lines:
  let _ = sent;
problem: a failed send is dropped
claim 2
...
End your reply with one JSON line and nothing after it, judging every claim by its number: {"id": "<id>", "judged": [{"finding": 1, "stands": true}, {"finding": 2, "stands": false, "reason": "..."}]}, with a reason for each that does not stand.
unlock id: <id>
```
**Its answer:** that last line. It gets no follow-up, and without an answer every claim stands.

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
| `SAGA_STATE` | checks | the saga's state file, for `-nt` freshness tests |
| `SAGA_CHECK` | checks | set inside a check, so saga refuses writes |

