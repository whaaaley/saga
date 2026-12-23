# Sagas

How a saga is written, what each check holds, how entries depend on each other, and what happens when a saga is edited.

## What saga is

saga is a software factory harness for coding agents.
You lay out the assembly line, the order of the work and the gate each step must clear, and saga runs the plumbing: it holds the agent to one step, runs each check itself, hands work to reviewers and stops for your sign-off.
The line is yours to build from reusable, composable sagas, so a team shapes how its work gets made without rebuilding what keeps an agent on it.
saga is a hub for agent work: the builders, reviewers and tracker a project already uses plug in through its saga config, its checks through the steps of its sagas, and saga runs them together as one line.

A saga is a series of chapters. Each chapter is a labeled set of steps. Each step is a goal and a gate. The agent moves to the next step only once the gate opens. A gate opens when its check passes: a command succeeds, a reviewer approves, or the user signs off. A step waiting on the user stops the saga until the user answers it. Starting one saga sets up a whole plan, not a single to-do.
Sagas compose: a project writes its own, or builds one from others by including them, and the chapters and sagas to build from, with the scripts they run, come from this repository's `library/`, copied into the project or into `~/.config/saga/`, as [The starter set](#the-starter-set) states.
saga then holds the agent to the active step alone and unlocks the next only once its check passes. When a check does not pass, the run stops, and the stop names who answers it: the agent, for work it can fix, or the user, for a sign-off or a step that failed too often. Nothing after it runs until then.

It runs from the root of the project it works on, which holds that project's reusable sagas in `sagas/`, the chapters they include in `chapters/`, and its running saga's state in `.saga/`; `saga` carries no library of its own, and `start` reads the project's files, then `~/.config/saga/`, as [Where saga finds its config](config.md#where-saga-finds-its-config) states.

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
To add a piece of work, write one labelled step that starts its chapter and names it, such as the contract for a search command, and an agent step reviewing it, then include the chapter that carries its method, such as `{ saga = "tdd" }`, which lays down the failing tests, their review, the implementation and its review.
The chapters' goals are generic on purpose: the labelled step says what is being built, and the include says how every piece of that kind is built and checked.
Pick the include by the kind of work: `feature` for a whole feature with its contract and commit, `tdd` after a contract you wrote, `bugfix` for a reported bug, `tweak` for a small change, `feature-ui` and `tweak-ui` for work the user sees, and `plan` for a design decision; [the starter set](#the-starter-set) holds the first three, and the rest are chapters you write.
Writing the same work as a list of hand-made steps drops the reviews, so add an agent step after any step its chapters do not cover.

saga's own work runs from the user's global chapters in `~/.config/saga/chapters/`, as [Where saga finds its config](config.md#where-saga-finds-its-config) states, so this repository holds no `sagas/` or `chapters/` of its own; every kind of work runs one reusable chapter, `check`, so a check added there reaches every kind at once:

- `check` holds one command gate per check, in order: `scripts/check lint` for format and lint, `scripts/check test` for the tests, and `scripts/check cov` for coverage.
- `scripts/check cov` takes the coverage `scripts/tests.py` counted, as [Testing instructions](development.md#testing-instructions) states, and fails, naming each `<path>:<line>`, when a line the working tree adds or changes against `HEAD` under a crate's `src/` runs in no test; a line in a file it reads as glue a test cannot mount, listed in `scripts/check`, counts for nothing, so a choice made there belongs in a tested function beside it.
- `scripts/check cov` exits 2 with `llvm-profdata is not installed: rustup component add llvm-tools` when the tool is missing, and passes when no such line changed.
- The kinds are `feature`, `bugfix`, `tweak`, `feature-ui` and `tweak-ui`, each including `check` after its implementation step, their work steps written as `agent_build` so the `builder` feature alone decides who writes them.
- `tdd`'s implementation review carries `on_dirty = "prove"`, so a rejected implementation runs `prove` as its fixes: first reproduce each finding in a test and name each test in `.saga/prove.md`, whose check passes once the suite fails, or at once when that file says `none: <why>`, as a style finding needs none; then fix each finding until format, lint and tests pass.
- The tests review carries no `on_dirty`, since its tests are meant to fail until the implementation exists, so a failing test proves nothing there.
- `tweak-ui` and `feature-ui` also hold, after `check`, a step whose goal is to drive each key binding or control the work changed in the running release build, built at low priority, never a debug build, sign-off waiting on the user as before.

### The starter set

`library/` holds a small set of chapters and two scripts to start from, laid out as `~/.config/saga/` is, so these commands put it in place from a clone's root, `-n` keeping every file already there:

```sh
config="${XDG_CONFIG_HOME:-$HOME/.config}/saga"
mkdir -p "$config"
cp -rn library/. "$config/"
```

saga never reads `library/` itself and `saga init` copies none of it, so a copy is the user's to change.

| Chapter | Holds |
| --- | --- |
| `feature` | `decisions`, `contract`, `tdd` and `commit` |
| `bugfix` | `decisions`, a failing test for the bug, its review, the fix, `check`, the fix's review, a rejection running `prove`, and `commit` |
| `tdd` | failing tests, their review, the code, `check`, and the code's review, a rejection running `prove` |
| `prove` | a failing test for each finding, or a line saying why none can show it, then the fix, passing every check |
| `check` | `scripts/check lint`, `scripts/check test` and `scripts/check cov`, one step each |
| `contract` | the change stated in `README.md`, then its review |
| `decisions` | the settled decisions the work must follow, written into `.saga/decisions.md` |
| `commit` | the work committed, with nothing in the tree left uncommitted |
| `reader` | someone new to the project reading `README.md` and each changed page of `docs/`, until they read it through |

- A gate waiting for a failing test stays shut when the test command itself cannot run, its exit status 126 or 127.
- `commit` opens once nothing in the tree is left uncommitted, new files included, and stays shut while unfinished files of other work sit in the same tree, so work one saga in a tree at a time, or give each its own git worktree.
- No chapter in it holds a `user_review` step: a command or a reviewer opens each gate, and a user adds a sign-off of their own where they want one.
- `reader` goes after any chapter that writes a page people read. Its reader is an agent named `reader`, which must start each reading in a conversation of its own, so add it to the config before you include the chapter: under `[saga.agents]`, `reader = "sh scripts/review claude --new"`.
- `library/scripts/check` is a template a project copies to its own `scripts/check`, holding `lint`, `test` and `cov`, each one line reading `unfilled` until the project puts its own command there, or `true` in `lint` or `cov` for a project without a linter or a coverage tool; `test` needs a real command, since `tdd`, `bugfix` and `prove` wait for a test that fails, and must exit 0 when it finds no test to run, which some runners do not, pytest exiting 5.
- While any phase reads `unfilled`, every phase runs nothing, prints `scripts/check: replace each unfilled line in scripts/check with this project's own command` on standard error and exits 2, so a chapter's first `scripts/check lint` stays shut until the template is filled in, and a step waiting for a failing test never takes the refusal for one.
- `library/scripts/review` is the reviewer script [Gates](gates.md) describes.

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
- A `file_sections` step's `check:` line reads `` `<path>` must hold <n> sections ``, and its `path` and `sections` are part of the saga's hash, so editing either changes the saga, as editing a `run` does.
- A `command_succeed`, `hooks.build`, `file_exists`, `file_updated` or `file_sections` check may name `cwd`, the folder it runs in, as `{ gate = "command_succeed", run = "cargo test", cwd = "../components" }`, so a chapter checks the files of another repository beside the project: `cwd` resolves from the folder saga runs in, never from the saga file's folder, and may be absolute or lie outside the project; a command check runs with it as its working directory, and a file check reads its `path` from it.
- `SAGA_STATE` stays an absolute path in every folder, and a `file_updated` check with `cwd` compares its file against the project's own work checkpoint, so a file in that folder written before the step began fails and one written during it passes.
- A check with `cwd` ends its `check:` line ` in <cwd>`, as `` command `cargo test` must pass in ../components ``, while the agent log's `tool:` line stays the command alone; `cwd` is part of the saga's hash, so pointing a step's check at another folder is an edit to the saga.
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
The hash covers every field of every spliced step, each after its length, but never its `next` texts, so a change to guidance alone is no edit; a passed step is found again by its entry id and its place among that entry's steps, so an edit to the steps before the one being worked is refused, as Editing a saga states.
An edit to a step waiting on the user is an edit like any other: the step's question stands as long as the step is still there and still asks the user.
Every command that writes a saga's state takes the lock `.saga/lock` for one short read, check and write, never across a check's run or a wait on a reviewer or the user, so concurrent commands take turns and none waits on another's gate.
Every `command_succeed` and `agent_build` check runs with `SAGA_STATE` set to the path of its saga's current work checkpoint, a file under `.saga/checkpoints/` saga selects afresh whenever the work changes, a new active step, fix, review round, start or restart, and never for a check's own attempt, so a check such as `test PLAN.md -nt $SAGA_STATE` passes only on a file written since the step began, and an edit selects a new checkpoint only when it removes the active entry, so a file written before any other edit still counts.
`saga start` writes `.saga/.gitignore` holding `*`, so the folder stays out of the project's git without an edit to its own `.gitignore`.
saga reads the saga file again on every command, so an edit to a running saga takes effect at the next one, as Noticing an edit states:

- Adding, removing or reordering entries after the active one takes effect at once, and the active step stays the one the agent is on wherever entries move.
- A complete saga that gains a top-level entry after its last passed one becomes active again at that entry's first step.
- When steps are only appended to the end of a passed entry that may reopen, as Dependencies states, that entry is no longer passed, and the run takes it up at its first new step. No entry after it has begun, so no other work moves.
- An edit that Editing a saga or Dependencies refuses, and a saga file that is gone or invalid exit 2, naming the entry or file to fix.
- Each round count is saved with its entry's id, the step's place in it and the count.
- An attempt whose step's goal, check, agent or brief, or whose reviewer command, changed while it ran is cancelled in its outcome write, counting nothing, and the run decides again, so an edit made mid-review never passes unreviewed, except an edit only to `next` texts, which is no change to the work, so the outcome stands and the next step it prints reads the new wording.
- A running fix clears when its step passes or the saga starts over, while a step returning from its fixes to its review keeps its round.
- A reviewer command changed while its review runs cancels that review, printing `the reviewer command changed while the review ran`, and the run reviews again with the new command; any other config change cancels nothing.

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
- While a gate runs, `start` over that saga and `end` exit 2 with `a check of step <n> is running; wait for it to finish`, or `a review of step <n>` or `a build of step <n>`.
- An outcome cancels its attempt only when its own step's goal, check, agent or brief changed, or the reviewer command differs from the one the attempt started under; an edit to a later step or to `round_cap` cancels nothing.

## Requests

saga holds no trust model: it signs no record and keys no request.
Trust moves to a separate tool, as PLAN.md records; until then the deny rules in Prevention keep the agent from answering a question meant for the user.

Every decision only the user makes is a question, of one of the kinds [Stops](commands.md#stops) lists.

- saga writes `<unlock folder>/<project>/saga/<id>.toml` holding `tool = "saga"`, `project`, `kind`, `title` and `detail`, to a temporary name renamed into place; the unlock folder is `$XDG_STATE_HOME/saga/unlock`, or `$HOME/.local/state/saga/unlock`.
- `<id>` is worked out from the run, the kind, what is asked and how many answers the user has given in this run, so `saga status` prints it with nothing written first, asking something else gives a new id, and so does asking the same thing again after a reject.
- A press whose question has since gone exits 2 with `request <id> is stale: the window shows the current one`, changing nothing.
- A command that takes saga's lock writes a missing request file again and removes those of questions that have gone. When the folder cannot be created or written it adds one `warning: ` line to stderr and the question stands, since `saga status` shows it either way.
- The window shows each question where it applies, a sign-off on its step's row, an end on the saga's header, and Begin beside WAITING, and lists any other tool's requests for the project, with Accept and Reject, Accept first so one Tab reaches it.
- A request whose `<tool>:<kind>` the user's `saga-window.auto_accept` map marks `always` is accepted by the window for the user, as Features states, so the user decides once, in their own config, which kinds no longer wait on them.
- A press runs `<tool> accept --id <id>` or `<tool> reject --id <id> <reason>` with its working directory set to the request's `project` and its arguments passed directly, never through a shell.

### Noticing an edit

- `saga start` records one SHA-256 of the saga as it runs, every step's goal, check, any `agent` and any `brief` and every entry's id, label, kind, milestone and `needs`, with every include spliced in, so a comment or spacing edit changes nothing while any edit to what runs, in the saga file or a chapter it includes, changes the hash.
- Every command that reads the saga compares the hash. When it differs, saga works from the edited saga at once: `status` shows its steps and numbers without writing anything, and the next command that writes the run keeps the edit, so nothing asks the user and nothing extra is run.
- That command prints `took the edited saga`, then the lines Editing a saga lists, before anything else, and `saga go` does it before it runs any gate. The history records it as one event, `Took the edited saga: ` and those lines joined by `; `, or `Took the edited saga` when there are none.
- Keeping an edit records the new hash and leaves every entry the edit kept as it was: passed steps stay passed, the active step stays active, and round counts and findings stay. An edit put back before any such command leaves nothing behind.
- An edit made while a gate runs is taken once that gate ends; the gate's outcome is dropped only when its own step's goal, check, agent or brief changed.

### Editing a saga

The agent changes a saga by editing its TOML, the saga file or a chapter it includes, whether it adds, removes, moves or renames a step, a chapter or a milestone; saga has no command that edits one.

- The agent edits the file, runs `saga lint <saga>`, which names every entry the edit breaks, and runs `saga go`, which takes the edit as Noticing an edit states. A move belongs in one write of the file, since a `saga go` can land between two.
- `saga start` writes `id = "c<n>"`, `<n>` the first free number from 1, into each top-level entry of the started file that has none, a milestone entry aside, keeping the file's comments, spacing and order, and Begin and the command that keeps an edit do the same for entries added since, so an entry inserted above worked steps never moves what passed onto other work; no other command writes a saga file, and an included file is never written. Until then `status` shows a new entry without an id, and the agent leaves `id` out of one it adds.
- A saga started from the global folder is never written, since every project reads it, so its run takes no edit to that file: every command that reads the saga exits 2 with `<path> is shared by every project: copy it into this project to edit it`, until the edit is put back or the run is ended. An edit to a shared chapter that a project's saga includes is taken like any other.
- An edit may remove an entry whatever its state, one with a user gate included, since user gates are saga's only permission check. When it held the active step the run goes on at the first entry that has not passed, a question that step had asked going with it, or the saga is complete when none is left; the steps after it are renumbered, since a number is a step's place in the file, and the work it left in the tree stays as it is.
- saga keeps a removed entry's record, its passed steps, round counts and findings by round, until the run ends. An entry that comes back under its id gets that record back, except that a step that was being worked starts again from its beginning. Its id stays taken, so no new entry is ever given it.
- Under `took the edited saga` saga prints one line, indented by two spaces, for each begun entry that lost something or came back, in the order the entries began, and none when nothing did:
  - `removes <title>: passed`, `removes <title>: in progress` or `removes <title>: waiting on you` for an entry that is gone, by its passed or active state, `waiting on you` when its active step had asked the user something;
  - `shortens <title>: <n> steps, was <m>` for an entry left with fewer steps, as when a step leaves the chapter it includes, `step` when `<n>` is 1;
  - `returns <title>: <p> of <n> steps passed` for a removed entry that is back under its id, `step` when `<n>` is 1.
- `<title>` is the entry's label, or its first step's goal, and `<m>` its steps, as saga recorded them in the state when the entry began or when it last took an edit that kept it, so an entry is named after its text is gone.
- Steps inside an entry have no ids, so saga knows the active step by its place in its entry, and an edit may not disturb what comes before it: each time a step becomes active saga records one hash of the entry's steps before it, over the same fields the saga's hash covers, and every command that reads the saga exits 2 with `step <n> is being worked: put back the steps before it in <title>` when they differ.
- An entry whose active step, or any step after it, is alike a step before it in every field gives an edit nothing to tell the two apart by, so while it is being worked every command that reads the saga after an edit to its steps exits 2 with `<title> repeats a step, so its steps cannot change until it is done`.
- Both rules cover the fixes before a running fix as they cover the steps before an active one; otherwise the active step itself may be reworded and any step after it added, removed or moved.
- Renaming changes the words a user reads, a step's `goal`, an entry's `label` or the saga's `name`; the file's own name is the run's name in every command and tab, so once a started saga's file is renamed, every command that reads it, `status`, `go`, `stop`, `accept` and `reject`, exits 2 with `cannot read <path>` until its name is put back, while `saga status --list` leaves the saga out and `saga end` still ends the run, its missing file named in `kept.toml`.

### Other tools

saga never chooses a tool for the user: the binary runs no outside program it picked itself, as it would by calling `curl` rather than whatever the user prefers, so every outside program it runs is one the user named.

- The agents come from the saga config, `hooks.review` and `hooks.build`, and each check comes from its saga file's `run`, all run through `sh -c` in the project folder.
- Beyond `sh`, the CLI runs only itself and the `saga-window` installed beside it, so a test names every program it spawns.
- saga names no other tool, reads no other tool's state or requests, and assumes nothing else is installed.

### Prevention

With no key, nothing in saga keeps an agent from answering a request itself, so the user installs these deny rules in each agent harness, such as a `permissions.deny` list in its settings, and the window's buttons stay the only place a request is answered:

- `Bash(saga accept:*)`;
- `Bash(saga reject:*)`.
