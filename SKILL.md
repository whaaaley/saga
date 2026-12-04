---
name: saga
description: "Runs a saga, an ordered list of chapters each passed by a check, from the project's root: reading the active chapter with saga current, working toward its goal, passing it with saga advance, handing verdict chapters to a reviewer, and stopping only when held chapters wait on the user. Use when working a saga or epic, running saga current, advance, verdict, status or init, or when a chapter is blocked."
---

Run every saga command yourself, never handing one to the user
Saga exists so an agent works the loop unattended, and a handed-off command stops it

Run each command from the project's root, the folder holding `sagas/` and `.saga/`
Saga resolves saga names, includes and its state from the working directory, so another folder reads another project or none

Start a project's library with `saga init`, then `saga start <saga>`
`init` copies the library into `sagas/` and never overwrites a saga already there

Add work as one labelled chapter naming it, then the library saga carrying its method, as `saga add --after 4 '{ label = "Search", goal = "Write search into README.md as the contract", check = { kind = "command", run = "test README.md -nt \"$SAGA_STATE\"" } }'`, its review with `saga add --after 5 '{ goal = "Review the search contract with one reviewer, back and forth, until it comes back clean", check = { kind = "verdict" } }'`, then `saga add --after 6 '{ saga = "tdd" }'`
A library saga's goals are generic, so a bare list of to-dos names the work but drops the failing tests and reviewer loops the include brings

Pick the included saga by the kind of work, from the names in `sagas/`: `feature` or `tdd` after a contract for new behavior, `bugfix` for a reported bug, `tweak` for a small change, `ui-feature` or `ui-tweak` for work the user sees, `plan` for a design decision
Each one encodes the order and reviews its kind of work needs, so a hand-written sequence skips the step that kind most often gets wrong

Add a review chapter, `check = { kind = "verdict" }`, after any hand-written chapter the library does not cover
Only a reviewer's verdict catches what a check cannot run, so work with no review passes on the agent's word alone

Gate a chapter on a command that proves its goal, adding `output` where what it prints is the proof, as `check = { kind = "command", run = "grep -c TODO src/main.rs", expect = "fail", output = "0" }`
A command saga runs itself passes only on real work, where a goal checked by the agent's word passes on a claim

Gate a review on the agent gate, `check = { kind = "command", run = "scripts/review", output = "approve" }`, once the project holds its own `scripts/review` copied from saga's and adapted
The script hands the work to a reviewer agent and prints approve or its findings, so no one relays a verdict, and without the script every advance fails

Write a reusable saga as `sagas/<name>.toml` holding `name` and one `[[chapter]]` table per chapter, each a `goal` and `check` or only `saga = "<name>"` to include one, and start a one-off saga by its path
`start` resolves a bare name to `sagas/<name>.toml` and anything else as a path, so a one-off never joins the library

Read the active chapter with `saga current`, work toward its goal, then run `saga advance`
Only `advance` runs the check that passes a chapter, and the `next:` line says what to do after

Follow each `next:` line exactly as printed, `--saga <name>` included
It is written for the chapter's state, and the flag keeps the command from refusing when several sagas run

Hand a verdict chapter to its reviewer and let the reviewer run `saga verdict`, never recording one yourself unless the user tells you to
A verdict recorded by the agent it judges passes work no one reviewed

Ask the reviewer to number each finding in a dirty verdict, `1.`, `2.` and on, and to open each with the path and line it concerns, as `src/main.rs:604`
Numbered findings become subtasks the worker resolves one by one, and a path:line takes the worker straight to the spot

Address a dirty verdict's reason, then ask the reviewer to review again before the next `saga advance`, on a chapter with no fix steps
The reason is the reviewer's finding, and advancing past it unread only fails again

Run `saga advance` on a dirty verdict when the chapter holds `on_dirty`, then work and advance each fix step it prints until the `next:` line asks for review again
The advance that reads the dirty verdict starts the steps, and asking for a clean verdict first ends them before the fix is proven

Let saga hold a chapter it cannot pass, `by = "user"` or failed too often, and work on from the next chapter it prints
Held chapters exist so a loop never waits on the user, and stopping to ask stalls every chapter after it

Skip a chapter blocked on the user's decision by running `saga advance` until saga holds it
The hold sets it aside for the user without anyone passing work that was not done

Add each new piece of work the user asks for while a saga runs to that saga with `saga add` after the active entry, a labeled chapter naming the work and a review, or an include such as `bugfix` or `tweak`, before starting it, never doing it beside the saga; a correction to the active chapter's own work stays in that chapter's fix loop
Work done outside a chapter passes no check and no review, so the saga reads complete over changes nobody verified

Leave docs, tests and code uncommitted through a piece of work's chapters, committing them together as one commit at its commit chapter
One commit per feature or fix reads and reverts as a unit, where a docs, test or feat commit alone records a step nobody can use apart from the others

Leave a chapter's check, its saga file and any saga it includes unchanged to make it pass
Passed work is fingerprinted, so an edit refuses the whole saga, and a loosened check passes work nobody did

Run `saga accept --yes` only once the user approves that change in chat, telling them which edit to passed work needs it
Accepting your own edit to work already passed on your own judgment undoes the check that the work was done

Stop once `saga status` exits 3, telling the user which held chapters wait on them
Only held chapters are left, and each clears on the user's sign-off, given with the window's buttons or in chat

Pass a held chapter with `saga verdict --chapter <n> clean` or `saga advance --chapter <n>` only once the user approves that chapter in chat
The user's approval is the sign-off, so running it without one passes work nobody signed off

Keep working while `saga status` exits 1, and stop at 0, when every saga is complete
Exit 1 means an active chapter remains, so stopping there leaves the saga unfinished
