# Sagas

A saga is a file that lists the steps of a piece of work and the check each step must pass.
This page says how to write one, how to build it from chapters, and what happens when you edit one that is running.

```toml
version = 1
name = "Feature"

[[step]]
prompt = "Write tests for the behavior, which fail until it exists"
check = { gate = "command_succeed", run = "! cargo test" }

[[step]]
prompt = "Review the tests. They must fail until the behavior exists, and test nothing else"
check = { gate = "agent_review" }
```

Save it as `sagas/feature.toml` in your project and start it with `saga start feature`.

A step has three keys:

| Key | What it holds |
| --- | --- |
| `label` | a short title, for you: the window and the history show it |
| `prompt` | the instructions, for whoever does the step: the agent, the reviewer, the builder or you |
| `check` | what must pass before the next step |

- A step without a `label` is titled by the first line of its `prompt`.
- A prompt is written in the step and nowhere else. Saga has no key for a prompt file or a skill, so one file holds the whole piece of work.
- A longer prompt goes between `"""` lines, one instruction a line. Keep it to one precise thing, since the check says whether it was done.

## What saga is

Saga is a software factory for coding agents.
You lay out the assembly line: the order of the work, and the gate each step must clear.
Saga runs the plumbing. It holds the agent to one step, runs each check itself, hands work to a reviewer, and stops for your sign-off.

- A saga is a series of chapters. Each chapter is a labeled set of steps. Each step is a prompt and a gate.
- A gate opens when its check passes: a command succeeds, a reviewer approves, or you sign off. Only then does the agent get the next step.
- When a check does not pass, the run stops, and nothing after it runs. The stop names who answers it: the agent, for work it can fix, or you, for a sign-off.
- Starting one saga sets up a whole plan, not a single to-do.
- Sagas compose. A project writes its own, or builds one from others by including them, so a team shapes how its work gets made without rebuilding what keeps an agent on it.
- Saga is a hub for agent work. The builder, reviewer and tracker a project already uses plug in through its saga config, and its checks through the steps of its sagas.

It runs from the root of the project it works on:

| Folder | Holds |
| --- | --- |
| `sagas/` | the project's reusable sagas, started or included by name |
| `chapters/` | its reusable chapters, included by name |
| `.saga/sagas/`, `.saga/chapters/` | sagas and chapters kept out of git, such as one for a single task |
| `.saga/` | the state of its running sagas |
| `~/.config/saga/` | your own chapters and scripts, for every project |

`saga` carries no library of its own. `start` reads the project's files, then `~/.config/saga/`, as [Where saga finds its config](config.md#where-saga-finds-its-config) states. The chapters to build from come from this repository's [starter set](#the-starter-set).

## How is this different from a to-do list?

A to-do list records what is left, and trusts whoever works it to decide when an item is done.
An agent working a list checks off its own items, so a test that never ran, a review that never happened, or a step skipped to finish sooner all look the same as finished work.

Saga changes who decides that a step is done:

- **The agent sees one step.** `saga status` prints only the active step. The agent cannot reorder the work, skip ahead to an easier item, or start the implementation before the tests exist.
- **A check decides, not the agent.** A step unlocks only when its check passes: a command's exit status, a file's presence, a reviewer's answer, or your own press. An agent cannot mark its own step done, since no command it runs does that.
- **Reviews loop until clean.** A review step passes only when its reviewer approves. A rejection's findings come back to the agent as its next work, so review and fix repeat instead of happening once, until the round cap leaves the step stuck and the agent asks you in the chat.
- **The order is the method.** A saga such as `feature` encodes a way of working: contract, failing tests, implementation, each reviewed. Every feature runs the same loop rather than whatever order the agent chose that day.
- **Saga moves itself.** `saga go` goes on through every gate that passes, until a check fails, a review rejects or a `user_review` step asks you. The harness runs `saga go --session <id>` each time the agent stops, which wakes the agent only with a stop it answers.
- **A sign-off stops the run.** Only a `user_review` step asks you, and `saga status` exits 3, so the agent stops rather than loops. The work goes on once you answer.
- **Each step says what to do next.** Every printed step ends with a `next:` line, so an agent resuming after a restart or a compaction picks up the exact action, not a list to reread.

A to-do list still has its place: ideas not yet shaped into a saga belong in one.

## Composing work

A saga is composed rather than written out step by step.
For each piece of work, name it and include the chapter that carries its method:

```toml
[[step]]
label = "Search command"
saga = "feature"
```

The chapters' prompts are generic on purpose. The label says what is being built, and the include says how every piece of that kind is built and checked.
To say more, add a `prompt` beside `saga`: it opens the prompt of every step the include adds, so the agent, the builder and the reviewer all read it.

Pick the include by the kind of work:

| Include | For |
| --- | --- |
| `feature` | a whole feature with its contract and commit |
| `tdd` | the work after a contract you wrote |
| `bugfix` | a reported bug |
| `tweak` | a small change |
| `feature-ui` and `tweak-ui` | a feature or a small change the user sees, with their sign-off on a picture |
| `plan` | a design decision |

[The starter set](#the-starter-set) holds the first three. The rest are chapters you write.

- You can also write the first step yourself: one labeled step that writes the contract, then `{ saga = "tdd" }`, which lays down the failing tests, their review, the implementation and its review.
- Steps you write by hand, rather than including a chapter, bring no review with them. Add an `agent_review` step after them.

### The starter set

`library/` holds a small set of chapters and two scripts to start from, laid out as `~/.config/saga/` is. These commands put it in place from a clone's root, `-n` keeping every file already there:

```sh
config="${XDG_CONFIG_HOME:-$HOME/.config}/saga"
mkdir -p "$config"
cp -rn library/. "$config/"
```

Saga never reads `library/` itself and `saga init` copies none of it, so a copy is yours to change.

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

- No chapter in it holds a `user_review` step: a command or a reviewer opens each gate. Add a sign-off of your own where you want one.
- A gate waiting for a failing test stays shut when the test command itself cannot run, its exit status 126 or 127.
- `commit` opens once nothing in the tree is left uncommitted, new files included. It stays shut while unfinished files of other work sit in the same tree, so work one saga in a tree at a time, or give each its own git worktree.

Its other two files, and how to use them:

- `library/via.toml` holds the targets [Gates](gates.md#reviewers-that-work) describes.
- `library/scripts/check` is a template a project copies to its own `scripts/check`. It holds `lint`, `test` and `cov`, each one line reading `unfilled` until the project puts its own command there. A project without a linter or a coverage tool puts `true` in `lint` or `cov`.
- `test` needs a real command, since `tdd`, `bugfix` and `prove` wait for a test that fails. It must exit 0 when it finds no test to run, which some runners do not, pytest exiting 5.
- While any phase reads `unfilled`, every phase runs nothing, prints `scripts/check: replace each unfilled line in scripts/check with this project's own command` on standard error and exits 2. A chapter's first `scripts/check lint` so stays shut until the template is filled in, and a step waiting for a failing test never takes the refusal for one.

### How saga builds itself

Saga's own work runs from the maintainer's global chapters in `~/.config/saga/chapters/`, so this repository holds no `sagas/` or `chapters/` of its own. They are an example of chapters written for one project's needs:

- every kind of work runs one reusable chapter, `check`, so a check added there reaches every kind at once. It holds one command gate per check, in order: `scripts/check lint`, `scripts/check test` and `scripts/check cov`.
- The kinds are `feature`, `bugfix`, `tweak`, `feature-ui` and `tweak-ui`, each including `check` after its implementation step. Their work steps are written as `agent_build`, so the `builder` feature alone decides who writes them.
- A review step may hold `on_dirty = "<chapter>"`, naming the chapter that runs when the review rejects. `tdd`'s implementation review holds `on_dirty = "prove"`. First `prove` has the agent reproduce each finding in a test and name each test in `.saga/prove.md`. This first step's check passes once the suite fails, or at once when the file says `none: <why>`, as a style finding needs none. Then the agent fixes each finding until format, lint and tests pass.
- The tests review carries no `on_dirty`, since its tests are meant to fail until the implementation exists, so a failing test proves nothing there.
- `tweak-ui` and `feature-ui` also hold a step after `check` whose prompt is to drive each key binding or control the work changed in the running release build, built at low priority, never a debug build. Sign-off still waits on the user.

`scripts/check cov` runs every test with cargo-llvm-cov and reads the coverage it counted:

- It fails, naming each `<path>:<line>`, when a line the working tree adds or changes against `HEAD` under a crate's `src/` runs in no test. It passes when no such line changed.
- `scripts/check` lists the files no test can run, such as a program's startup wiring, as `glue`. Changed lines in those files are not counted, so keep any choice out of them and in a tested function beside them.
- It needs cargo-llvm-cov, which `cargo install cargo-llvm-cov` puts in place.

## What a check holds

Each step's `check` names one of seven gates in `gate`. [Gates](gates.md) says how each opens.

| Gate | Opens when | Its keys |
| --- | --- | --- |
| `command_succeed` | `run`, run with `sh -c`, exits 0 | `run`, and optionally `output` and `cwd` |
| `file_exists` | a regular file exists at `path`, never a folder | `path`, and optionally `cwd` |
| `file_updated` | `path` was written since the step's work began, and is not empty | `path`, and optionally `cwd` |
| `file_sections` | the file at `path` holds each heading `sections` lists | `path` and `sections`, and optionally `cwd` |
| `agent_review` | your reviewer approves | none |
| `agent_build` | `run` exits 0 after your builder has worked the step | `run`, and optionally `output` and `cwd` |
| `user_review` | you press Accept, or your reviewer approves for you, as [Approve for me](gates.md#approve-for-me) states | optionally `user_only` |

A key on any other gate makes the saga invalid, as any unknown field does.
Paths and commands resolve from the directory saga runs in, never from the saga file's folder.

### `run`

- A step that wants a failure, such as tests that fail first, writes `!` in `run`, as `! cargo test`.
- A step that needs one exit code says so in `run`, as `grep -q TODO src; test $? -eq 1`.

### `output`

```toml
check = { gate = "command_succeed", run = "grep -c TODO src/main.rs; test $? -le 1", output = "0" }
```

- The gate then opens only when `run` exits 0 and its standard output, with trailing whitespace removed, equals `output` exactly.
- A check with `output` keeps the command's standard output out of the terminal.
- A failed check's stop prints `expected output <output>, got <actual>` beneath the usual failure line, the actual output trimmed of trailing whitespace and shown whole.

### `path`

- A `file_updated` `path` ending in `/` names a folder. It opens once a file in it is not empty and was written since the step's work began, as `.saga/screens/` for a screenshot step.

### `sections`

```toml
check = { gate = "file_sections", path = "README.md", sections = ["## Install", "## Usage"] }
```

- Each text listed needs a line that reads exactly that text with trailing whitespace ignored, so a line that only mentions a heading never counts.
- A failed check's stop prints `<path> lacks <heading>, <heading>`, naming every missing heading in list order, or `<path> does not exist` when no regular file is there. It counts one failure as any failed check does.
- An empty list exits 2 at any command with `sections in <path> must list at least one heading`. An item that is blank or holds a newline exits 2 with `section <k> in <path> must be one nonblank line`, `<k>` counting from 1.
- The step's `check:` line reads `` `<path>` must hold <n> sections ``, or `1 section` for one heading.

### `cwd`

```toml
check = { gate = "command_succeed", run = "cargo test", cwd = "../components" }
```

- `cwd` names the folder the check runs in, so a chapter checks the files of another repository beside the project. A command check runs with it as its working directory, and a file check reads its `path` from it.
- It resolves from the folder saga runs in, never from the saga file's folder, and may be absolute or lie outside the project.
- The step's `check:` line ends ` in <cwd>`, as `` command `cargo test` must pass in ../components ``. The agent log's `tool:` line stays the command alone.
- A blank one exits 2 at any command with `cwd in <path> must name a folder`.
- One that names no folder when the check runs fails it with `not yet: working folder <cwd> does not exist`, running nothing and counting one failure as any failed check does.

### `SAGA_STATE`

- Every `command_succeed` and `agent_build` check runs with `SAGA_STATE` set to the path of a file written as the step's current work began. A check such as `test PLAN.md -nt $SAGA_STATE` so passes only on a file written since then. `file_updated` compares against the same file.
- That file is the saga's current work checkpoint, under `.saga/checkpoints/`. Saga selects a fresh one whenever the work changes: a new active step, fix, review round, start or restart. It never does for a check's own attempt. The one it replaces is removed, and the last one goes when the run ends. A restored run gets a fresh one. In a `when` it is an earlier date, as [`when`](#when) states.
- An edit to the saga selects a new checkpoint only when it removes the active entry, so a file written before any other edit still counts.
- It stays an absolute path in every folder. A `file_updated` check with `cwd` compares against the project's own checkpoint, so a file in that folder written before the step began fails and one written during it passes.

## `when`

A step, or an entry that includes a saga, may hold `when`: a command that lists what there is to do. Without anything to do, saga skips it.

```toml
[[step]]
label = "Benchmarks"
saga = "bench"
when = "find src -newer \"$SAGA_STATE\""
```

Saga runs the command when it reaches the step, before any agent, check, reviewer or question to the user:

| The command | What happens |
| --- | --- |
| exits 0 and prints something | the step runs |
| exits 0 and prints nothing, or only blank lines | the step is skipped, and its reason reads `nothing from: <when>` |
| exits with anything else, or runs longer than a check may | the run stops for the agent with `stop: when failed: <why>` and the last 40 lines printed. It counts as a failed check, and the next `saga go` runs the command again |

- Only standard output counts as printing something. What the command writes to standard error shows only when it fails.
- On an entry that includes a saga, `when` is asked once and skips every step of that saga.
- An included file may hold a `when` too. When several begin at the same step, the outermost is asked first.
- An answer is kept. A step that has begun is not asked again, and a skipped one stays skipped, also after an edit of its `when`. `saga start` begins with no answers.
- To run a skipped step after all, add its chapter again below the active step, as an entry of its own without `when`. Everything that passed stays passed.
- `needs` on a skipped entry counts as met.
- The command runs in the folder saga runs in, with `SAGA_CHECK` set as in a check, and it reads no input.
- Saga does not write what it printed to the agent log, or measure what it used.

### `SAGA_STATE` in a `when`

In a check, `$SAGA_STATE` is dated when the step began. In a `when` that would always be now, so there it is dated when the work before it began:

| `when` on | `$SAGA_STATE` is dated |
| --- | --- |
| a step further down an entry | when that entry began |
| an entry, or the first step of one | when the entry it `needs` began, the earliest of them if it needs several |
| an entry that needs nothing | when the saga began |

- An entry that writes no `needs` needs the one above it, as [Dependencies](#dependencies) states. To look further back, name the entry: `needs = ["audit"]`.
- An entry skipped as a whole has no work of its own, so its place is taken by what it needs in turn. Two skippable chapters in a row so both ask about the work before the first.

### What to ask

| To run | `when` |
| --- | --- |
| benchmarks, or the full tests, after code changed | `find src -newer "$SAGA_STATE"` |
| a migration, after the schema changed | `find schema.sql -newer "$SAGA_STATE"` |
| a security review, after dependencies changed | `find go.mod go.sum -newer "$SAGA_STATE"` |
| a sign-off, only when something was found | `cat .saga/found.txt` |

- `find` on a folder also lists the folder when a file in it was removed.
- `git diff HEAD` lists nothing once the work is committed, so it suits this less.
- `grep` exits 1 when it finds nothing. End a list made with it in `|| [ $? = 1 ]`.
- On a chapter that only reviews, ask `find` directly rather than a script of the project, which the agent under review could edit.

### Where `when` is refused

Each of these exits 2, at `start` or at any later command:

| `when` | Refused with |
| --- | --- |
| on an `agent_review` or `user_review` step | `step <n> of <path>: when is not allowed on an agent_review step: put it on the chapter`, naming the gate |
| with no words | `step <n> of <path>: when must name a command` |
| in a chapter that `on_dirty` names | ``the fix `<title>` in <path> holds when, which a fix does not take`` |

So a review never drops out of a chapter whose work was done. It is skipped with its whole chapter, or not at all.
No command takes a `when`, so an agent can't skip a step by asking.

## Including a saga

A step may instead hold `saga = "<name>"`, which splices in every step of that saga at its place:

```toml
name = "Window"

[[step]]
saga = "plan"

[[step]]
saga = "feature"
```

Where a name is looked for:

- A name holding no `/` and not ending in `.toml` resolves to the first of `chapters/<name>.toml` in the project, `.saga/chapters/<name>.toml` in the project, and `chapters/<name>.toml` in the global folder. That folder is `$XDG_CONFIG_HOME/saga/` when that variable is set and not empty, or `~/.config/saga/` otherwise.
- When no chapter of that name is in any of the three, it resolves to a saga: the first of `sagas/<name>.toml`, `.saga/sagas/<name>.toml` and the global folder's `sagas/<name>.toml`. So `saga = "release"` adds a whole ready-made saga, and a chapter anywhere always comes before a saga of the same name.
- Anything else is read as a path, whichever folder it names. An agent can so write a one-off saga or chapter anywhere and start or include it by path.
- Every include at any depth resolves from the directory saga runs in, never from the including file's folder. An `on_dirty` name resolves exactly as an include does, refusals included.

| When | It exits 2 with |
| --- | --- |
| a name is in both `chapters/` and `.saga/chapters/` | `<name> is in both chapters/ and .saga/chapters/: rename one`, at every command reading the saga |
| a saga's name is in both `sagas/` and `.saga/sagas/` | `<name> is in both sagas/ and .saga/sagas/: rename one` |
| a name is in none of the six | `no chapter or saga <name>: looked in chapters, .saga/chapters, <global>/chapters, sagas, .saga/sagas, <global>/sagas`, `<global>` the global folder's path, naming every folder searched in order |
| a path cannot be read | `cannot read <path>: <reason>` |

How it is spliced:

- The included saga's own `name` never replaces the including saga's heading and labels nothing.
- An included saga may include others, nesting at most 64 deep. One saga may be included more than once where that forms no cycle.
- A `prompt` beside `saga` goes before each spliced step's own prompt, on lines of its own. The entry holds no `check`, since every spliced step has its own.
- Every command counts the spliced steps as one list, so `step <n> of <total>` and `saga status` number them in order.

## Chapters and milestones

A top-level entry may hold `label = "<text>"`, which starts a chapter:

- An include holding `label` is a chapter labeled by it. Includes nested inside it stay in its chapter, so chapters never nest.
- An include without one starts no chapter, its steps staying in the chapter around it, since an included saga such as `tdd` is a way of working, not a part of the plan.
- A step entry holding `label` starts a chapter running to the next labeled entry or include. In an included file a step's `label` starts none and is that step's title.
- A labeled entry may also hold `kind`, one word for the sort of work, such as `feature` or `bugfix`.
  Any word of lowercase letters and dashes will do.
  [Chapter kinds](config.md#chapter-kinds) gives a word its color, and one without a color is drawn `muted`.
- The steps before any label form an unlabeled chapter, which `status` heads with no `chapter` line.
- Labeled chapters are numbered 1, 2, 3 in file order, in plain digits. The unlabeled chapter takes no number, so the first labeled chapter is chapter 1 whether or not steps come before it.

A milestone is a collection of chapters, such as a release and the chapters leading to it, so one long saga holds several releases:

```toml
[[step]]
milestone = "0.4"
```

- An entry holding only `milestone = "<label>"` starts one. It holds every entry after it up to the next milestone entry or the end of the saga, and passes when the last of them is passed.
- A milestone entry has no steps, needs or id of its own and no chapter number.
- A saga with no milestone entry has no milestones, so its progress bar in the window draws no milestone mark and folds no steps away.

| A milestone entry that | Exits 2 with |
| --- | --- |
| holds any other key | `a milestone entry holds only its label` |
| has an empty label | `a milestone needs a label` |
| has no entry after it before the next milestone or the end | `milestone <label> holds no chapters` |
| is in an included file | `milestone in <path> is allowed only in the started saga file` |
| is written `milestone = true`, the old flag | `milestone is a label now: write milestone = "<label>" on its own entry before the chapters it holds` |

### Ids

A top-level entry may also hold `id = "<slug>"`, which saga writes when an entry has none, as [Editing a saga](#editing-a-saga) states.

- An entry saga has written no id for, as in a saga started from the global folder, is known by its position among the top-level entries other than milestone entries, `@1` for the first, so the state can name it.
- Two top-level entries sharing an id, and an id starting with `@`, exit 2 at any command.
- So does an id holding anything but ASCII letters, digits, `_` and `-`, such as `phase.one`, since the id becomes part of the name of a file saga writes, as [Requests](#requests) states, and must never reach outside that file's folder.

## What makes a saga invalid

Each of these exits 2, at `start` or at any later command:

- an unknown key, a kind with anything but lowercase letters and dashes, or a saga with no steps;
- a step holding `saga` beside `check`, a step holding no `saga` that lacks `prompt` or `check`, or a prompt with no words;
- an included saga that cannot be read, is invalid, or has no steps;
- a saga that includes itself through any chain, the same file however it is named, and includes nested deeper than 64;
- a saga name or label holding a control character, such as a newline, a carriage return or a NUL, in the started file or any file it includes, since `status` prints each on one line the window reads. A prompt may hold line breaks and tabs, and no other control character.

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

- `needs = ["<id>", ...]` names earlier top-level entries by their written ids, and `needs = []` needs nothing.
- An entry without `needs` needs the entry before it in file order. That is derived from the file on every read, so inserting an entry between two makes it the later one's need.
- A written `needs` lets an entry go on while an earlier one waits for the user, as below. Otherwise neither form changes the order the run takes.
- `needs` is part of the saga's hash, as [Noticing an edit](#noticing-an-edit) states.

The order of the work:

- A run takes the first entry in file order that has not passed. It skips one only when its [`when`](#when) says there is nothing to do, and goes on past one only while it waits for the user. An entry has passed once every step of it has passed or was skipped, and a saga is complete only when every entry has passed.
- Apart from a question the run went on past, everything before the active entry has passed. An entry's needs name only earlier ones, so they have passed by the time the run reaches it.
- The run still checks an entry's needs as the entry starts. Should one not have passed, it stops there for the agent with `stop: entry <id> needs <name>, which has not passed`. It starts no gate, counts no failure and never moves past the entry, and `saga go` checks the needs again.

### Going on past a question

A step for the user can wait for hours. Work that has nothing to do with it needn't:

```toml
[[step]]
id = "pictures"
label = "Show the pictures"
saga = "demo"

[[step]]
label = "Faster start"
saga = "performance"
needs = []
```

- While a `user_review` step waits, the run goes on with the first later entry that writes a `needs` of its own whose entries have all passed. One that writes none waits, so a saga without `needs` runs as it always did.
- The question stays open for the user the whole time, and the agent still has one step at a time. Its block names the question in a `meanwhile:` line.
- An `accept` or `reject` given meanwhile is kept, and taken up once the entry that went on has ended. With no answer by then, the run goes on with the next free entry, or else stops at the question again.
- Only one question is passed at a time. A second one, a failed check, a rejected review, `saga stop` and the user's own stop all stop the run as ever.
- Files may change while the user looks at them, so commit the work before the step that asks. `saga lint` warns when an entry would go on past a question before the commit that follows it.
- `SAGA_STATE` goes by the entries' order in the file and by their needs, whichever ran first.

What is refused, with exit 2:

| When | It prints |
| --- | --- |
| a `needs` names no entry, a later entry, the entry itself, or a position such as `@1` rather than a written id | `entry <id> in <path> needs <name>, which is no earlier entry's id` |
| `needs` is in an included saga file | `needs in <path> is allowed only in the started saga file` |
| an edit puts unfinished work before work that has begun, whatever `needs` says | `entry <id> has begun, so <name> cannot go before it: put <name> after it`, `<id>` being the first passed or active entry with unfinished work before it and `<name>` the first such unfinished entry |
| an edit appends steps to a passed entry once a later one has begun | `entry <id> has passed: put the new steps in an entry of their own after the active one`, or `after the last one that passed` when no entry is active |

### One entry at a time

- A saga has at most one active entry and one active step in it, one gate running and one question for the user, so the agent always works a single step.
- While a gate runs, `start` over that saga and `end` exit 2 with `a check of step <n> is running; wait for it to finish`, or `a review of step <n>` or `a build of step <n>`.

## Editing a saga

The agent changes a saga by editing its TOML, the saga file or a chapter it includes. That covers adding, removing, moving or renaming a step, a chapter or a milestone, and saga has no command that edits one:

1. Edit the file. A move belongs in one write of the file, since a `saga go` can land between two.
2. Run `saga lint <saga>`, which names every entry the edit breaks.
3. Run `saga go`, which takes the edit and goes on.

Nothing asks the user. Saga reads the saga file again on every command, so an edit takes effect at the next one:

- Adding, removing or reordering entries after the active one takes effect at once. The active step stays the one the agent is on wherever entries move.
- A complete saga that gains a top-level entry after its last passed one becomes active again at that entry's first step.
- Steps appended to the end of a passed entry reopen it at the first new step, as long as no entry after it has begun. No other work moves.
- An edit to a step waiting on the user is an edit like any other: the question stands as long as the step is still there and still asks the user.
- An edit saga refuses, and a saga file that is gone or invalid, exit 2, naming the entry or file to fix.

### The steps being worked

Steps inside an entry have no ids, so saga knows the active step by its place in its entry. An edit may not disturb what comes before it:

- Any step may be reworded, a passed one too, while its entry keeps as many steps as it had: the active step keeps its place, and a passed step stays passed.
- Steps after the active one may be added, removed or moved.
- An edit that changes how many steps the entry has must leave the steps before the active one as they were when it became active. When it doesn't, every command that reads the saga exits 2 with `step <n> is being worked: put back the steps before it in <title>`.
- When the active step, or any step after it, is alike a step before it in every field, such an edit gives nothing to tell the two apart by. Every command that reads the saga then exits 2 with `<title> repeats a step, so its steps cannot change until it is done`.
- The same holds for the fixes before a running fix, by how many fixes there are.

### Removing

- An edit may remove an entry whatever its state, one with a user gate included, since user gates are saga's only permission check.
- When it held the active step the run goes on at the first entry that has not passed, a question that step had asked going with it, or the saga is complete when none is left.
- The steps after it are renumbered, since a number is a step's place in the file. The work it left in the tree stays as it is.
- Saga forgets a removed entry once a command keeps the edit. An entry put back after that, or a new one under the same id, starts at its first step. To move an entry, make the edit in one write.

### Renaming

- Renaming changes the words a user reads: a step's `label`, an entry's `label` or the saga's `name`.
- The file's own name is the run's name in every command and in the saved tab order, while a tab shows the saga's `name`. Once a started saga's file is renamed, every command that reads it, `status`, `go`, `stop`, `accept` and `reject`, exits 2 with `cannot read <path>` until its name is put back.
- Meanwhile `saga status --list` leaves the saga out, and `saga end` still ends the run, its missing file named in `kept.toml`.

### The ids saga writes

- `saga start` writes `id = "c<n>"`, `<n>` the first free number from 1, into each top-level entry of the started file that has none, a milestone entry aside. It uses toml_edit, which keeps the file's comments, spacing and order.
- `saga start` and the command that keeps an edit do the same for entries added since, so an entry inserted above worked steps never moves what passed onto other work.
- No other command writes a saga file, and an included file is never written. Until then `status` shows a new entry without an id, and the agent leaves `id` out of one it adds.
- A saga started from the global folder is never written, since every project reads it, so its run takes no edit to that file. Every command that reads the saga exits 2 with `<path> is shared by every project: copy it into this project to edit it`, until the edit is put back or the run is ended. An edit to a shared chapter that a project's saga includes is taken like any other.

### Noticing an edit

- `saga start` records one SHA-256 of the saga as it runs, with every include spliced in: every step's prompt, check and `when`, and every entry's id, label, kind, milestone and `needs`. Each field goes in after its length.
- A comment or spacing edit so changes nothing, while any edit to what runs changes the hash, in the saga file or a chapter it includes. That covers every key of a check, such as `run`, `path`, `sections` and `cwd`. A `next` text is left out, so a change to guidance alone is no edit.
- Every command that reads the saga compares the hash. When it differs, saga works from the edited saga at once: `status` shows its steps and numbers without writing anything, and the next command that writes the run keeps the edit.
- Keeping an edit records the new hash and leaves every entry the edit kept as it was: passed steps stay passed, the active step stays active, and round counts and findings stay.
- An edit put back before any such command leaves nothing behind.

The command that keeps an edit prints `took the edited saga` before anything else, and `saga go` does it before it runs any gate. Under it comes one line, indented by two spaces, for each begun entry that lost something, in the order the entries began, and none when nothing did:

| Line | For an entry that |
| --- | --- |
| `removes <title>: passed`, `removes <title>: skipped`, `removes <title>: in progress` or `removes <title>: waiting on you` | is gone, by its passed, skipped or active state, `waiting on you` when its active step had asked the user something |
| `shortens <title>: <n> steps, was <m>` | has fewer steps left, as when a step leaves the chapter it includes, `step` when `<n>` is 1 |

- `<title>` is the entry's label, or its first step's title, and `<m>` its steps, as saga recorded them in the state when the entry began or when it last took an edit that kept it, so an entry is named after its text is gone.
- The history records it as one event, `Took the edited saga: ` and those lines joined by `; `, or `Took the edited saga` when there are none.

### Editing while a gate runs

- The edit is taken once that gate ends.
- The gate's outcome is dropped only when its own step's prompt, check or `when` changed, or the reviewer command differs from the one the attempt started under. It then counts nothing, and the run decides again, so an edit made mid-review never passes unreviewed.
- An edit to a later step, to `round_cap`, or only to `next` texts cancels nothing. The outcome stands, and the next step it prints reads the new wording.
- A reviewer command changed while its review runs cancels that review, printing `the reviewer command changed while the review ran`, and the run reviews again with the new command. Any other config change cancels nothing.

## Requests

Saga asks the user one thing, the sign-off of a `user_review` step, as [Stops](commands.md#stops) states. It files each as a request, so the window can show it, and any other tool can file its own the same way.

Saga holds no trust model: it signs no record and keys no request.
Trust moves to a separate tool, as PLAN.md records. Until then the deny rules in [Prevention](#prevention) keep the agent from answering a question meant for the user.

- Saga writes `<unlock folder>/<project>/saga/<id>.toml` holding `tool = "saga"`, `project`, `kind`, `title` and `detail`, to a temporary name renamed into place. The unlock folder is `$XDG_STATE_HOME/saga/unlock`, or `$HOME/.local/state/saga/unlock`.
- `<id>` is worked out from the run, the kind, what is asked and how many answers the user has given in this run, so `saga status` prints it with nothing written first. Asking something else gives a new id, and so does asking the same thing again after a reject.
- A press whose question has since gone exits 2 with `request <id> is stale: the window shows the current one`, changing nothing.
- A command that takes saga's lock writes a missing request file again and removes those of questions that have gone. When the folder cannot be created or written it adds one `warning: ` line to stderr and the question stands, since `saga status` shows it either way.

In the window:

- Saga's own sign-off shows on its step's row. Any other tool's requests for the project are listed, with Accept and Reject, Accept first so one Tab reaches it.
- A press runs `<tool> accept --id <id>` or `<tool> reject --id <id> <reason>` with its working directory set to the request's `project` and its arguments passed directly, never through a shell.

### Prevention

With no key, nothing in saga keeps an agent from answering a request itself. Install these deny rules in each agent harness, such as a `permissions.deny` list in its settings, and the window's buttons stay the only place a request is answered:

- `Bash(saga accept:*)`;
- `Bash(saga reject:*)`.

## What saga keeps

- Each saga's state lives in `.saga/state/<name>.toml`:
  - the saga file's path and the saga's hash;
  - each passed step's entry id and place in that entry, and its round count above 1;
  - each skipped step's entry id, place in that entry and reason;
  - the active entry's id, the active step's place in it, its failure count, its round and any fix it is on;
  - its stop, who answers it and any question it asks, whether it is paused, and how many answers the user has given;
  - the one running gate with its id's hash and the identities that prove it alive.
- A passed or skipped step is found again by its entry id and its place among that entry's steps. Each round count is saved the same way.
- A running fix clears when its step passes or the saga starts over, while a step returning from its fixes to its review keeps its round.
- Every command that writes a saga's state takes the lock `.saga/lock` for one short read, check and write, never across a check's run or a wait on a reviewer or the user. Concurrent commands take turns, and none waits on another's gate.
- `saga start` writes `.saga/.gitignore` holding `*`, so the folder stays out of the project's git without an edit to its own `.gitignore`.

## Other tools

Saga never chooses a tool for the user. Every outside program the binary runs is one the user named, and it runs none it picked itself, as it would by calling `curl` rather than whatever the user prefers.

- Saga states the work, calls a hook and checks the result. Which agent runs, on which model, is inside `hooks.read` and `hooks.write`, which saga hands over without reading. Each check comes from its saga file's `run`. All run through `sh -c` in the project folder.
- Beyond `sh`, the CLI runs only itself, the `saga-window` installed beside it, and `git` to read the changes a reviewer is given ([The changes file](gates.md#the-changes-file)), so a test names every program it spawns.
- Saga names no other tool, reads no other tool's state or requests, and assumes nothing else is installed.
