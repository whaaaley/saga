---
name: saga
description: "Runs a saga, an ordered list of steps each passed by a check, from the project's root: reading the active step with saga current, working toward its goal, stopping so the saga go Stop hook checks it and hands review gates to the reviewer, answering failed checks with saga retry and rejected reviews with saga resolve, and stopping only when held steps wait on the user. Use when working a saga or epic, running saga current, go, retry, resolve, status or init, or when a step is blocked."
---

Run every saga command yourself, never handing one to the user
Saga exists so an agent works the loop unattended, and a handed-off command stops it

Run each command from the project's root, the folder holding `.saga/` and any `sagas/` or `chapters/` of its own
Saga resolves saga names, includes and its state from the working directory, so another folder reads another project or none

Copy chapters and sagas from the saga-library repository into the project or `~/.config/saga/`, run `saga init` to set the reviewer, then `saga start <saga>`
`init` writes only the reviewer into `.saga/config.toml`, copying no chapter, saga or script

Set `hooks.review` in the `[saga]` table of the global `~/.config/saga/config.toml`, or of the project's `.saga/config.toml`, to `sh scripts/review`, copying `scripts/review` from the saga-library repository to `~/.config/saga/scripts/review` for the global file or to the project's own `scripts/review` for `.saga/config.toml`, and copying it again whenever saga-library's changes, before `saga start`
The script keeps one session per saga and prints the reviewer's messages, which saga streams into the window's sidebar, so a reviewer command that prints nothing leaves the sidebar empty, and with `config_approval` on a later change to the config stops `saga go` and `saga issues` until the user accepts it

Add work as one labelled chapter naming it, then the library chapter carrying its method, as `saga add --after 4 '{ label = "Search", goal = "Write search into README.md as the contract", check = { kind = "command", run = "test README.md -nt \"$SAGA_STATE\"" } }'`, its review with `saga add --after 5 '{ goal = "Review the search contract with one reviewer, back and forth, until it comes back clean", check = { kind = "agent" } }'`, then `saga add --after 6 '{ saga = "tdd" }'`
A library chapter's goals are generic, so a bare list of to-dos names the work but drops the failing tests and reviewer loops the include brings

Pick the included chapter by the kind of work, from the names in the project's `chapters/` or the global `~/.config/saga/chapters/`: `feature` or `tdd` after a contract for new behavior, `bugfix` for a reported bug, `tweak` for a small change, `feature-ui` or `tweak-ui` for work the user sees, `plan` for a design decision
Each one encodes the order and reviews its kind of work needs, so a hand-written sequence skips the step that kind most often gets wrong

Add an agent review step, `check = { kind = "agent" }`, after any hand-written step the library does not cover, and a `check = { kind = "user" }` step where the user must sign off
Only a reviewer's verdict catches what a check cannot run, so work with no review passes on the agent's word alone

Gate a step on a command that proves its goal, adding `output` where what it prints is the proof, as `check = { kind = "command", run = "grep -c TODO src/main.rs", expect = "fail", output = "0" }`
A command saga runs itself passes only on real work, where a goal checked by the agent's word passes on a claim

Write a reusable saga as `sagas/<name>.toml` holding `name` and one `[[step]]` table per step, each a `goal` and `check` or only `saga = "<name>"` to include a chapter from `chapters/`, write a reusable chapter the same way as `chapters/<name>.toml`, and start a one-off saga by its path
`start` resolves a bare name to `sagas/<name>.toml` and an include to `chapters/<name>.toml`, looking in `~/.config/saga/` after the project, anything else as a path, so a one-off never joins the library

Read the active step with `saga current`, work toward its goal, then stop, letting the `saga go` Stop hook run its check
Only a run checks a step, going on through every gate that passes and waking you only with a stop you answer, and the `next:` line says what to do after

Follow each `next:` line exactly as printed, `--saga <name>` included
It is written for the step's state, and the flag keeps the command from refusing when several sagas run

Stop on a review gate so the run hands it to the reviewer, never running `saga unlock` yourself
The reviewer alone holds the gate's key, so an unlock from the agent it judges is refused and passes nothing

Fix each open finding a rejected review prints, then mark it with `saga resolve <k>`, the last resolve going on into any fixes and the next review by itself
A run starts no review while a finding is open, and a resolve on an unfixed finding sends the same finding back next round

Fix what a failed check printed, then run `saga retry`, which reruns that check and goes on from it
A run never reruns a failed check by itself, so only a retry shows the fix holds

Work each fix a rejected review prints, when the step holds `on_dirty`, until the run hands the step back to review
The steps prove the fix before the reviewer sees it, and review refuses until the last one passes

Let saga hold a step it cannot pass, a `user` step or one failed too often, and work on from the next step it prints
Held steps exist so a loop never waits on the user, and stopping to ask stalls every step after it

Ask for an approval the harness refused, such as a merge or push a step needs, through a saga user gate on that step, never in chat
The user answers in the window, so a question in chat makes them answer twice outside it

Skip a check gate blocked on the user's decision by running `saga retry` until saga holds it, and leave a review gate that needs the user to the reviewer, which escalates it with its own key
The hold sets it aside for the user without anyone passing work that was not done, and a run on a review gate starts the review, whose rejections count toward the round cap, so only the reviewer holds one

Install the hooks README.md's Claude Code hooks section gives into the settings the session loads before working a saga, the workspace form where the session starts above the project, and check `saga go --session` is in that file's `Stop` hooks
Without the `saga go --session` hook nothing checks a step when you stop or wakes the session when the user presses, so the saga stalls until the user writes in chat

End the turn once only the user's press is left, letting the `saga go --session` Stop hook wake the session, never running `saga go --session` or a polling loop yourself
The hook watches the window in the background, so a wait run by the agent blocks the user's messages until the press

Run a project as one long-lived backbone saga grown with `saga add` as work comes up, pulling in fixed reusable sagas and chapters, such as a daily saga, as its entries
One backbone keeps every piece of work in one ordered, checked history, where a saga started per task scatters it across runs nobody sees together

Refine a reusable chapter between runs, never while a running saga has already passed it
Passed work is fingerprinted, so editing a chapter a run passed refuses that saga until the user accepts the change

Add each new piece of work the user asks for while a saga runs to that saga with `saga add` after its last entry, or before a closing release chapter, or where the user names, a labeled chapter naming the work and a review, or an include such as `bugfix` or `tweak`, before starting it, never doing it beside the saga; a correction to one chapter's own work stays in that chapter, in its fix loop while it is active
Work done outside a step passes no check and no review, so the saga reads complete over changes nobody verified

Change a running saga's file only through `saga add`, `saga move` and `saga label`, never by hand
A hand edit that removes or moves an active, passed or held entry leaves the state naming work the file lacks, so every command refuses the saga and its tab leaves the window

Run `saga lint <saga>` after any hand edit of a started saga's file, before any other command, putting back each `error:` line it names or stopping for the user's Accept on a changed step
Lint names every break at once with the refusal every command would give, where the next command stops at the first and the window shows only that refusal

Stop and tell the user when `add` or `move` refuses a change at the active entry, asking for a chapter drop with `saga drop --chapter <n> --reason <text> <name>` where the active chapter should go, which the user settles with the window's Drop or Keep
Only the user moves past an active entry, since the window has a Drop for a chapter but no way to move one, and a refusal routed around ends work nobody checked

Leave docs, tests and code uncommitted through a piece of work's chapters, committing them together as one commit at its commit chapter
One commit per feature or fix reads and reverts as a unit, where a docs, test or feat commit alone records a step nobody can use apart from the others

Leave a step's check, its saga file and any saga it includes unchanged to make it pass
Passed work is fingerprinted, so an edit refuses the whole saga, and a loosened check passes work nobody did

Tell the user which edit to passed work needs their Accept, and leave the change to the Accept the window shows
Only the user's press records the change, since accepting your own edit to passed work undoes the check that it was done

Stop once `saga status` exits 3, telling the user which held steps wait on them
Only held steps are left, and each clears on the user's sign-off, given with the window's buttons

Leave a held step to the user's Accept or Reject in the window, never reading its key from the user's unlock folder
The key is the user's sign-off, so presenting it yourself passes work nobody signed off

Keep working while `saga status` exits 1, and stop at 0, when every saga is complete
Exit 1 means an active step remains, so stopping there leaves the saga unfinished

Expect a completed run, once the user accepts it, to move to `.saga/completed/<name>-<run>/` and its tab to leave the window, running it again with `saga start <name>` and the user's Begin
The run is kept, not lost, so restarting it is a fresh run rather than a repair

Run `saga status` in a project whose tab does not appear after `saga window` there, reading why it holds no started saga at the current version
`saga window` exits silently both when it hands the project to a window already open and when nothing qualified, so only the missing tab tells them apart, and status names the refused saga and its reason

`docs/agent-interface.md` in saga's repository shows every block saga prints, scenario by scenario, with examples.
