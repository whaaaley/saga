---
name: saga
description: "Runs a saga, an ordered list of steps each passed by a check, from the project's root: reading the active step with saga status, doing what its prompt asks, answering a failed check or a rejected review by fixing it and running saga go, and stopping when a question waits on the user. Use when working a saga or epic, running saga status, go, stop, lint or init, or when a saga is stopped or paused."
---

Run every saga command yourself, never handing one to the user
Saga exists so an agent works the loop unattended, and a handed-off command stops it

Run each command from the project's root, the folder holding `.saga/` and any `sagas/` or `chapters/` of its own
Saga resolves saga names, includes and its state from the working directory, so another folder reads another project or none

From a clone of saga, put its starter chapters and scripts in place with `config="${XDG_CONFIG_HOME:-$HOME/.config}/saga"; mkdir -p "$config" && cp -rn library/. "$config/"`, install [via](https://github.com/whaaaley/via) and `jq`, and put the targets of `library/via.toml` in `~/.config/via/via.toml`, copy its `scripts/check` into the project as `scripts/check` and fill it in, run `saga init` to set the reviewer, then `saga start <saga>`
`init` writes only the reviewer into `.saga/config.toml`, copying no chapter, saga or script

Set `hooks.read` in the `[saga]` table of the global `~/.config/saga/config.toml`, or of the project's `.saga/config.toml`, to `via claude --read-only`, a target of the starter set's `library/via.toml`, before `saga start`
That target keeps one conversation for each project and prints the reviewer's reply once it is done, so the window's sidebar shows the reply and none of the work before it

Add work by editing the saga's TOML: one labelled chapter naming it, then the library chapter carrying its method, as `[[step]]` tables `label = "Search"`, `prompt = "Write search into README.md as the contract"`, `check = { gate = "command_succeed", run = "test README.md -nt \"$SAGA_STATE\"" }`, then `prompt = "Review the search contract"`, `check = { gate = "agent_review" }`, then `saga = "tdd"`
A library chapter's prompts are generic, so a bare list of to-dos names the work but drops the failing tests and reviewer loops the include brings

Pick the included chapter by the kind of work, from the names in the project's `chapters/` or the global `~/.config/saga/chapters/`: `feature` or `tdd` after a contract for new behavior, `bugfix` for a reported bug, `tweak` for a small change, `feature-ui` or `tweak-ui` for work the user sees, `plan` for a design decision
Each one encodes the order and reviews its kind of work needs, so a hand-written sequence skips the step that kind most often gets wrong

Add an agent review step, `check = { gate = "agent_review" }`, after any hand-written step the library does not cover, and a `check = { gate = "user_review" }` step where the user must sign off
Only a reviewer's verdict catches what a check cannot run, so work with no review passes on the agent's word alone

Gate a step on a command that proves its work, adding `output` where what it prints is the proof, as `check = { gate = "command_succeed", run = "grep -c TODO src/main.rs; test $? -le 1", output = "0" }`
A command saga runs itself passes only on real work, where a step checked by the agent's word passes on a claim

Write a reusable saga as `sagas/<name>.toml` holding `name` and one `[[step]]` table per step, each a `prompt` and `check`, with a short `label` as its title when the prompt is long, or `saga = "<name>"` to include a chapter, or a whole ready-made saga, write a reusable chapter the same way as `chapters/<name>.toml`, and start a one-off saga by its path
`start` resolves a bare name to `sagas/<name>.toml` and an include to `chapters/<name>.toml`, or to `sagas/<name>.toml` when no chapter has the name, looking in `~/.config/saga/` after the project, anything else as a path, so a one-off never joins the library

Read the active step with `saga status`, do what its prompt asks, then run `saga go`
A run checks the step and goes on through every gate that passes, until one stops it, and the `next:` line says what to do after

Follow each `next:` line exactly as printed, `--saga <name>` included
It is written for the step's state, and the flag keeps the command from refusing when several sagas run

Leave a review to the run, which hands it to the reviewer
The reviewer answers saga itself, so nothing the working agent runs can pass its own work

Fix every finding a rejected review prints, then run `saga go`, which closes them all and starts the next review
The next review judges the work afresh, so a finding left unfixed comes back and counts toward the round cap

Write why into `.saga/decisions.md` for a finding you will not fix, before running `saga go`
Every review brief carries that file, so the reviewer weighs your reason instead of finding the same thing again

Fix what a failed check printed, then run `saga go`, which runs that check again and goes on from it
A run never reruns a failed check until you go, so going without a fix only spends the round cap

Work each fix a rejected review stops on, when the step holds `on_dirty`, running `saga go` after each until the run is back at the review
The fixes prove the work before the reviewer sees it, and no review runs until the last one passes

Stop when a saga is stopped for the user, showing them the work a sign-off asks about
Only their Accept or Reject moves the saga, and a Reject wakes you with the reason as your next finding

Ask for an approval the harness refused, such as a merge or push a step needs, through a saga user gate on that step, never in chat
The user answers a gate in the window, so asking for it in chat too makes them answer twice

Tell the user in the chat why a step is stuck, then stop, and run `saga go` once you have their answer
A step gets stuck when its reviewer escalates or gives no answer, or at the round cap, and no window button answers it

Tell the user what a check is waiting on when only they can decide it, rather than running it again
A check you know will fail only spends the round cap

Install the hooks the Claude Code hooks section of docs/harness.md gives into the settings the session loads before working a saga, the workspace form where the session starts above the project, and check `saga go --session` is in that file's `Stop` hooks
Without the `saga go --session` hook nothing checks a step when you stop or wakes the session when the user presses, so the saga stalls until the user writes in chat

End the turn once a saga waits for the user, letting the `saga go --session` Stop hook wake the session, never running `saga go --session` or a polling loop yourself
The hook watches for the answer in the background, so a wait run by the agent blocks the user's messages until the press

Run a project as one long-lived backbone saga grown by editing its TOML as work comes up, pulling in fixed reusable sagas and chapters, such as a daily saga, as its entries
One backbone keeps every piece of work in one ordered, checked history, where a saga started per task scatters it across runs nobody sees together

Refine a reusable chapter between runs, never while a running saga has already passed it
saga keeps one hash of what a run holds, so any edit to a step, in the saga file or a chapter it includes, is taken by the next `saga go`, and one to a passed step is never worked

Add each new piece of work the user asks for while a saga runs to that saga's TOML after its last entry, or before a closing release chapter, or where the user names, a labeled chapter naming the work and a review, or an include such as `bugfix` or `tweak`, before starting it, never doing it beside the saga; a correction to one chapter's own work stays in that chapter, in its fix loop while it is active
Work done outside a step passes no check and no review, so the saga reads complete over changes nobody verified

Edit a started saga's TOML by hand, run `saga lint <saga>` after each edit, put back every break it names, and run `saga go`, which takes the edit and goes on, moving a chapter in one write and leaving `id` out of one you add
A hand edit that moves an active or passed entry can leave the state naming work the file lacks, so every command refuses the saga and its tab shows only that refusal

Run `saga lint <saga>` after any hand edit of a started saga's file, before any other command, putting back each `error:` line it names
Lint names every break at once with the refusal every command would give, where the next command stops at the first and the window shows only that refusal

Read the lines `saga go` prints under `took the edited saga`, and put back a begun chapter you did not mean to remove
saga forgets a chapter once an edit removes it, so one put back runs again from its first step: move a chapter in one write, never as a cut and a later paste

Leave docs, tests and code uncommitted through a piece of work's chapters, committing them together as one commit at its commit chapter
One commit per feature or fix reads and reverts as a unit, where a docs, test or feat commit alone records a step nobody can use apart from the others

Leave a step's check, its saga file and any saga it includes unchanged to make it pass
A loosened check passes work nobody did, and a removed user gate takes away the user's say

Stop once `saga status` exits 3, telling the user what waits on them
Every saga left asks the user something, and each goes on once they answer in the window

Never run `saga accept` or `saga reject`
They are the user's answer, so running one yourself passes work nobody signed off

Keep working while `saga status` exits 1, unless it says a saga is paused, and stop at 0, when every saga is complete
Exit 1 means a step is still yours or a gate still runs, so stopping there leaves the saga unfinished

Leave a paused saga alone until the user asks for it again, then run `saga go --saga <name>`
The user paused it with `saga stop`, and a bare `saga go` and the Stop hook both pass it by

Add the next chapter at the end of a finished saga and run `saga go`, and run `saga end` only when the user asks for a reset
The same run carries on, so a project keeps one history and the user keeps one tab, while an ended run moves to `.saga/completed/<name>-<run>/`

Run `saga status` in a project whose tab does not appear after `saga window` there, reading why it holds no started saga at the current version
`saga window` exits silently both when it hands the project to a window already open and when nothing qualified, so only the missing tab tells them apart, and status names the refused saga and its reason

`docs/agent-interface.md` in saga's repository shows every block saga prints, scenario by scenario, with examples.
