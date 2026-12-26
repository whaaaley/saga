<h1 align="center"><img src="assets/saga-logo.svg" width="120" alt=""><br>saga</h1>

<p align="center">
  <a href="https://github.com/whaaaley/saga/actions/workflows/release.yaml"><img src="https://github.com/whaaaley/saga/actions/workflows/release.yaml/badge.svg" alt="Release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="License: MIT"></a>
</p>

<p align="center">
  <a href="https://zed-industries.github.io/awesome-gpui/"><img src="https://img.shields.io/badge/dynamic/regex?url=https%3A%2F%2Fraw.githubusercontent.com%2Fzed-industries%2Fawesome-gpui%2Fmain%2Fprojects%2Fsaga.json&amp;search=whaaaley/saga&amp;replace=listed&amp;label=awesome-gpui&amp;color=brightgreen" alt="Whether awesome-gpui lists saga"></a>
</p>

**Your agent says it's done. Saga checks.**

You build a saga: a list of steps, each with a check your agent must pass.
Your agent works on one step at a time, and moves on only when that step's check passes.
Saga runs the checks itself, and hands the work to a reviewer, which is a second agent that looks for what is wrong with it.
It stops for you only where you asked it to.

![The saga window: five sagas in the tab bar, one of them waiting for you, and a CSV export saga in its second review with the first round's findings answered](assets/window.png)

**It catches what the agent missed.** Here the agent reported a script done, with a typo in it:

```text
Greeting: stopped at step 1 of 2, for the agent
stop: check failed: printed other output
  expected output hello, got helo
```

**And it's fast.** Saga runs twenty steps in 119 ms, 3 to 35 times faster than [the runners we compared it with](#time).

<img src="results-time.svg" width="100%" alt="Time of saga, Conductor, Archon and Fabro to run twenty command steps">

### The window at a glance

**Every project in one log.** You see each step as it passes, what a review found, and what waits for you.

![The log of the saga window: lines of five sagas in five projects, newest first, with an amber line for the one that waits for you](assets/window-log.png)

**Your issues beside the work.** The list comes from the tracker you already use, and a lock marks an issue that waits for another.

![The saga window with the issues open at its left: one in progress and six to come, beside the steps of the CSV export saga](assets/window-issues.png)

## Quick start

### Install

On Linux, or in [WSL](https://learn.microsoft.com/windows/wsl/install) on Windows, run:

```sh
mkdir -p ~/.local/bin && curl -fsSL https://github.com/whaaaley/saga/releases/latest/download/saga-linux-x86_64.tar.gz | tar -xz -C ~/.local/bin saga saga-window
saga --version
```

If the second line says `command not found`, open a new terminal, or log out and in once.

On a Mac with an Apple processor, run this.
It asks for your password, since the folder belongs to the system:

```sh
sudo mkdir -p /usr/local/bin && curl -fsSL https://github.com/whaaaley/saga/releases/latest/download/saga-macos-aarch64.tar.gz | sudo tar -xz -C /usr/local/bin saga saga-window
saga --version
```

Each installs `saga`, the command, and `saga-window`, the window that shows its progress.
On Linux both need an x86_64 processor and glibc 2.36 or newer, as in Debian 12, Ubuntu 24.04 and Fedora 37; on an older system, [build from source](#build-from-source).
There the window also needs a Wayland or X11 session and four libraries.
On Debian and Ubuntu:

```sh
sudo apt install libxcb1 libxcb-xkb1 libxkbcommon0 libxkbcommon-x11-0
```

On Windows, download the window by itself, as [Windows with WSL](#windows-with-wsl) shows.

A Mac with an Intel processor has no download.
There, [build from source](#build-from-source) too.

### First run

**1. Write your first saga.** Save this as `sagas/greeting.toml` in your project's folder:

```toml
version = 1
name = "Greeting"

[[step]]
prompt = "Write greet.sh, which prints hello"
check = { gate = "command_succeed", run = "sh greet.sh", output = "hello" }

[[step]]
prompt = "Show the user the output of greet.sh"
check = { gate = "user_review" }
```

The first step passes when the script really prints `hello`. The second passes when you say so.

**2. Start it.** In that folder, run `saga start greeting`, then `saga window`.

**3. Tell your agent:** "Run `saga status`, do the step it prints, then run `saga go`. Repeat until the saga is complete."

**4. Click the amber line** the window shows once a step waits for you, and press Accept. That finishes the saga. It keeps its place and its tab, so your agent adds your next piece of work at its end and carries on.

### Build from source

To build saga from source, such as when your system's glibc is older than 2.36 or your Mac has an Intel processor, you need Rust with Cargo:

1. Run `cargo install --path crates/saga` from a clone's root for the CLI alone.
2. Run `cargo install --path crates/saga_window` as well to add `saga-window`, which on Linux links the same four libraries.

### Windows with WSL

`saga` runs on Linux and on a Mac, and on Windows it runs inside WSL. The window can run on Windows itself and use the `saga` inside WSL:

1. Install `saga` inside WSL, as above.
2. Download [saga-window-windows-x86_64.zip](https://github.com/whaaaley/saga/releases/latest/download/saga-window-windows-x86_64.zip), unpack `saga-window.exe` on Windows and double-click it.

The window opens showing every saga you have started in WSL. If WSL or `saga` is missing, it says so and what to do.
[docs/windows.md](docs/windows.md) holds the rest: its options, each message, and how it reaches WSL.

## Background

A to-do list trusts whoever works it to decide when an item is done.
An agent working a list checks off its own items, so a test that never ran, a review that never happened, or a step skipped to finish sooner all look like finished work.

Saga changes who decides:

- **A check decides, not the agent.** A step passes only when a command succeeds, a file holds what it must, a reviewer approves, or you press Accept.
- **The agent sees one step.** It cannot reorder the work, skip ahead to an easier item, or build before the tests exist.
- **Reviews loop until clean.** Every finding quotes the lines it means, and says how much harm the problem would do.
  It comes back to the agent as its next work, the worst first.
  Saga checks that the lines are in the file, and asks the reviewer again about anything it only thought likely.
- **Saga moves itself.** It goes on through every check that passes, and wakes the agent only when there is something to fix.
- **It waits as long as you need.** A question is kept in a file, so you can close your agent, answer tomorrow, and go on from the same step.
- **It stands alone.** One small command, and a window to watch it from: no server, no runtime to install, no account and [no telemetry](#no-telemetry).

Saga builds itself: its own to-do list is a saga, and its own changes go through the same checks and reviews.
[docs/sagas.md](docs/sagas.md#how-is-this-different-from-a-to-do-list) compares a saga with a to-do list in full.

## Usage

When a check fails, as at the typo at the top of this page, saga sends the agent back to fix it. Then it checks again, and the work moves on:

```text
passed step 1
Greeting: stopped at step 2 of 2, for the user
```

### Run a step only when it is needed

Some work is worth doing only when something changed, such as slow benchmarks after a round of review. Give the step, or a whole chapter, a `when`: a command that lists what there is to do.

```toml
[[step]]
label = "Benchmarks"
saga = "bench"
when = "find src -newer \"$SAGA_STATE\""
```

Saga runs it on reaching the chapter. If it prints something, the chapter runs. If it prints nothing, saga says so, skips the chapter and goes on:

```text
skipped steps 12 to 15: nothing from: find src -newer "$SAGA_STATE"
```

A command that fails skips nothing. Saga stops for the agent, as it does at a failed check:

```text
stop: when failed: `find scr -newer "$SAGA_STATE"` exited with exit status: 1, expected 0
  find: 'scr': No such file or directory
```

A skipped step is marked as skipped wherever saga shows it, with the reason, and never counts as passed.
[docs/sagas.md](docs/sagas.md#when) says what `$SAGA_STATE` stands for here, and which steps can't take a `when`.

### Let saga wake your agent

The program that runs your agent, such as Claude Code, can run a command each time the agent stops, called a stop hook.
Set the stop hook to run this command in the background, and you never have to tell the agent to go on:

```sh
saga go --session <id>
```

`<id>` is the session id that program passes to the hook.
Saga then runs every check it can, waits while a question needs your answer, and wakes the agent only when there is something for it to fix.
[docs/harness.md](docs/harness.md) has the hooks for Claude Code ready to paste, and says what to run from any other program.

### Keep the buttons yours

Accept, Reject and Resume are also commands, `saga accept`, `saga reject` and `saga resume`, so block your agent from running them, or the agent could answer in your place.
In Claude Code, add these three rules to `permissions.deny` in the project's `.claude/settings.json`:

- `Bash(saga accept:*)`
- `Bash(saga resume:*)`
- `Bash(saga reject:*)`

### Add a reviewer

A review step hands the work to a reviewer you choose, never to the agent that wrote it.
The starter set, this repository's `library/` folder, holds a config for [via](https://github.com/whaaaley/via), a separate tool that starts Claude Code, Codex or Antigravity with one set of flags.
[docs/setup.md](docs/setup.md#the-starter-sets-agents) says how `--read-only` holds each one.
Saga does nothing to keep a reviewer read-only, so a reviewer command of your own must do it.

Install via and `jq` first. Then, from a clone of this repository, copy the set. This overwrites none of your files:

```sh
config="${XDG_CONFIG_HOME:-$HOME/.config}/saga"
mkdir -p "$config"
cp -rn library/. "$config/"
mkdir -p ~/.config/via
cp -n library/via.toml ~/.config/via/
```

If you already have a `~/.config/via/via.toml`, add the targets of `library/via.toml` to it by hand.

Then run `saga init` and give it your reviewer, `via claude --read-only`. It writes this to saga's config, `~/.config/saga/config.toml`, or under `XDG_CONFIG_HOME` if you set it. One entry there serves every project:

```toml
[saga]
hooks.read = "via claude --read-only"
```

Any saga can now hold a review step:

```toml
[[step]]
prompt = "Review greet.sh. It must print hello and nothing else"
check = { gate = "agent_review" }
```

### Build a whole feature

The starter set also holds chapters, which are files of steps made to be included in a saga.
Its `feature` chapter holds the steps for a whole feature: describe its behavior, write failing tests, write the code, and commit. Every one of those steps is reviewed or checked.
Your own saga then needs only one step, which includes the chapter.
The chapters run your project's own checks through a script of yours, `scripts/check`. Copy the set's template and put your lint, test and coverage commands in it:

```sh
mkdir -p scripts
cp -n "${XDG_CONFIG_HOME:-$HOME/.config}/saga/scripts/check" scripts/check
```

Then write a saga with that one step: its `label` names the feature, and `saga = "feature"` includes the chapter, which has the agent describe the feature in your README before it writes any test or code.

```toml
version = 1
name = "Search"

[[step]]
label = "Search command"
saga = "feature"
```

## What it does

A saga is a list of steps, and a step can include a chapter, which adds that chapter's steps in its place.
Each step has a prompt, which holds the instructions for whoever does it, and a check, which names the gate that decides when it is done. A `label` gives it a short title.
The agent moves to the next step only once the gate opens.

### Gates

A gate opens only when its condition holds. A check that fails or cannot run leaves it shut, and the agent has no way to open one by itself:

| Gate | Opens when |
| --- | --- |
| `command_succeed` | a command exits 0, and prints the `output` the step names when it names one |
| `file_exists` | a file is there |
| `file_updated` | a file was written since the step began |
| `file_sections` | a file holds each heading the step lists |
| `agent_review` | the reviewer you set up approves |
| `agent_build` | a builder, a second agent you set up to do the step's work, has run and the command the step names then succeeds |
| `user_review` | you press Accept, or your reviewer approves for you |

To approve a step's work yourself before the agent goes on, put a `user_review` step right after that step.

[docs/gates.md](docs/gates.md) says how each one opens, and what a reviewer is sent and must answer.

### Going and stopping

A run only goes or stops, and each stop names who answers it:

- **A stop for the agent** is a failed check, a rejected review or your own Reject. The agent fixes what the stop names and runs `saga go`.
- **A stop for you** is one question with two buttons. Accept goes on, and Reject hands the stop to the agent.
- **A step that keeps failing**, or that a reviewer cannot decide, is stuck: the agent stops and asks you in the chat, so it never loops.

While you are away, `approve_for_me = true` in your global config sends each question to your reviewer first. It approves for you, sends the work back with findings, or leaves the question to you, as [Approve for me](docs/gates.md#approve-for-me) states.

### Reusing work

Sagas compose, so a team writes its way of working once and includes it everywhere:

```toml
[[step]]
label = "Search command"
prompt = "Write the contract for the search command into README.md"
check = { gate = "file_updated", path = "README.md" }

[[step]]
saga = "tdd"
```

Here `saga = "tdd"` includes the file named `tdd`, a chapter that lays down the failing tests, their review, the implementation and its review.
Saga looks for a chapter of that name in the project's `chapters/`, then in your config folder, `~/.config/saga/`. When there is none, it looks for a saga the same way, so one line can add a whole ready-made saga.
No chapter is built into `saga`, so `tdd` is found once you have copied the [starter set](docs/sagas.md#the-starter-set), which holds `feature`, `tdd`, `bugfix` and the chapters they include.

A saga can change while it runs: the agent edits the file, `saga lint` names anything the edit breaks, and the next `saga go` takes the change and goes on.
Saga does not ask you before it takes a change.

A project has one saga, and new work goes to its end. A finished one waits for more. It keeps its tab, and a step added at its end carries on in the same run. Only `saga end` takes it away, keeping its record.

To approve edits to certain files, such as a saga's own TOML, [set up countersign](docs/setup.md#countersign-for-files-that-matter), a separate tool whose questions appear in the saga window.

### Commands

| Command | What it does |
| --- | --- |
| `saga init` | asks for your reviewer command, saves it for every project, and shows the stop hook to set |
| `saga start <saga>` | starts the project's saga at its first step, and refuses a second one |
| `saga status` | prints the step each saga is at |
| `saga status --costs` | lists what costs the most time, tokens, CPU and memory, across all your projects |
| `saga go` | runs every gate it can, until one needs the agent or you |
| `saga stop` | pauses a saga until `saga go --saga <name>` |
| `saga lint <saga>` | names checks that could pass without the work being done, and edits that would break a run |
| `saga end --reason <text> <name>` | finishes a saga for good, keeping its record |
| `saga restore <name>` | brings an ended saga back |
| `saga issues` | prints the open issues from your issue tracker, which the window lists; you set the command that fetches them |
| `saga window` | opens the window |
| `saga accept`, `saga reject` | answer a sign-off, as the window's buttons do |
| `saga resume` | let a saga go on that you stopped in the window |

[docs/commands.md](docs/commands.md) holds every flag, printed line and exit code.

### The window

`saga window` shows the sagas of the project you are in, and `saga window --all` those of all your projects.
`saga window -a <project>` adds a project to the window you used last.

- It opens on the log, newest first. Click a line to go to that step.
- Each saga has a tab, where every step is listed under its chapter with its gate, and with each round of findings a review gave.
- A question opens one dialog with two buttons, Accept and Reject. From the log, click its amber line or press Ctrl+Enter. After a Reject, you tell your agent in the chat what to change.
- The sidebar shows what the reviewer, the builder and each check print, as they print it. Its foot names the model that reviews, once the reviewer has said which one it is.
- The issues at the left come from a command you name, as [`saga issues`](docs/commands.md#saga-issues) states. Ctrl+B hides or shows them.
- When a step produces designs or screenshots, they open next to its Accept and Reject buttons, so you judge the picture rather than a description.
- Ctrl+? lists the keyboard shortcuts.

[docs/window.md](docs/window.md) describes all of it.

## Performance

### Time

The chart is at the top of this page. Each tool runs the same twenty small command steps, one after another, from start to finish. No model is called, so this is the time the runner itself adds.
Saga takes 119 ms, Fabro 406 ms, Archon 2,923 ms and Conductor 4,136 ms, each the median of 10 runs.
The saga measured is built from this repository, 17 commits after 0.3.0, and quicker than that release, which waited up to 20 ms to notice that a check had ended.
Next to the minutes an agent works on a step, all four are small.

### Memory

<img src="results-memory.svg" width="100%" alt="Peak memory of saga, Conductor, Archon and Fabro while running twenty command steps">

Saga peaks at 3.3 MiB, against 180.3 MiB for Fabro with the server it needs, 242.1 MiB for Conductor and 359.3 MiB for Archon.
This is the memory each tool, and all it starts, takes for itself, without its program files.
Saga's window is a separate program and is not in this figure.

[docs/development.md](docs/development.md#the-comparison) says how to run both again.

### Size

<img src="results-size.svg" width="100%" alt="Lines of code of saga, Conductor, Archon and Fabro">

In the chart, `saga` counts the CLI plus the small crate both programs share, and `saga-window` counts the window.
The others are counted whole, each with its web page.
`scripts/loc.sh` counts the lines of code, tests included, without blanks, comments or generated code, and draws the chart.

## Compared with other tools

[Conductor](https://github.com/microsoft/conductor), [Archon](https://github.com/coleam00/Archon) and [Fabro](https://github.com/fabro-sh/fabro) also take coding agents through a file of steps, with commands that check the work and questions for you.
They start the agents themselves, one for each step that needs one. Saga leads the agent you already talk to, and gives it one step at a time.

Conductor, the closest of the three, runs a team of agents. Saga keeps your own agent honest.

| | Saga | Conductor | Archon | Fabro |
| --- | --- | --- | --- | --- |
| Stops when a command step fails | yes | yes | yes | only when the workflow routes around it |
| Takes up again at the step that failed | yes | yes | yes | not in its local sandbox |
| Waits for your approval with nothing left running | yes | no | yes | no |
| Runs command steps side by side | no | no | yes | yes |
| Picks the next step by the last one's result | yes, a step's `when` command can skip it | yes | yes | yes |

Saga needs nothing running to keep a question open. With [the stop hook](#let-saga-wake-your-agent), `saga go` waits beside your agent so that it can wake it when you answer.
Conductor runs agent steps side by side, but refuses command steps there.
Fabro's server holds its questions: stop it, and the waiting run fails until you resume it.
Choose one of the others when your work needs branches, or many agents at once.

`cargo bench -p saga --bench compare -- table <folder>` tries every row on all four, with Conductor v0.1.57, Archon v0.20.2 and Fabro v0.254.0.

### Goose

[Goose](https://github.com/aaif-goose/goose) is an agent itself, and saga holds an agent to its steps, so the two can work together.
A Goose recipe is the nearest thing it has to a saga:

| | Saga | Goose recipe |
| --- | --- | --- |
| Holds | many steps, each with a check | one session with an agent |
| Runs the agent for you | no, you bring your own | yes |
| When a check fails | the step stays shut until the work passes | starts the session again, up to a limit you set, then fails |

Choose a recipe to share one task that Goose does from start to finish.
`cargo bench -p saga --bench compare -- table <folder>` tries the last row on both, with Goose v1.64.0.

### No telemetry

Saga collects nothing about you or your work. It has no usage reports, no install id and no account, and there is no setting to turn off because there is nothing to turn off.
Your sagas, logs and answers stay in files on your computer.

The agents and scripts you choose are your own: a reviewer such as Claude Code sends what it reads to its maker, as it does without saga.

Archon reports usage to its makers unless you opt out: workflow outcomes, models, token totals and cost, with a random id for your install. Its README says it never sends code, prompts or messages.

## Documentation

**Use saga**

| Read | For |
| --- | --- |
| [docs/sagas.md](docs/sagas.md) | writing a saga and its checks, making one chapter wait for another, and editing a saga that is running |
| [docs/gates.md](docs/gates.md) | how each gate opens, and what a reviewer or builder is sent and must answer |
| [docs/config.md](docs/config.md) | a config to start from, the settings, and choosing the reviewer and the builder |
| [docs/commands.md](docs/commands.md) | every command with its output and exit codes, and how stops, reviews and findings work |
| [docs/window.md](docs/window.md) | the window, its dialogs, keys and notices |

**Set it up somewhere**

| Read | For |
| --- | --- |
| [docs/setup.md](docs/setup.md) | the setup we run on Linux, and what each tool in it does and does not stop an agent from doing |
| [docs/windows.md](docs/windows.md) | the window on Windows, with saga inside WSL |
| [docs/harness.md](docs/harness.md) | the hooks that drive saga from Claude Code or another program that runs an agent, called a harness |
| [docs/ci.md](docs/ci.md) | running a saga in GitHub Actions or Azure DevOps |

**Work on saga itself**

| Read | For |
| --- | --- |
| [docs/development.md](docs/development.md) | what each file holds, building, testing, code style and releases |
| [docs/architecture.md](docs/architecture.md) | how the crates fit together |
| [docs/agent-interface.md](docs/agent-interface.md) | every block of text saga prints for an agent, byte for byte |

Agents working on this repository start at [AGENTS.md](AGENTS.md).

## Project structure

```
crates/
  saga/                       the CLI: src/ holds its commands, gates and state, and tests/ runs the built program
  saga_window/                the window: src/components/ holds its pieces, and src/preview/ draws each one by itself
  saga_format/                what the CLI and the window both read from disk
  lib/                        parts that know nothing of saga, such as running a command within a time limit
docs/                         the documentation, which the code and the tests must match
library/                      the starter set
  chapters/                   feature, tdd, bugfix and the chapters they include
  scripts/                    the check template to fill in
  via.toml                    how via starts each agent
assets/                       the logo, and the fonts and icons the window bundles
scripts/
  check                       runs the format, lint, test and coverage checks
  screens                     builds the window and takes pictures of it
  loc.sh                      draws results-size.svg
  ci/                         builds the release archives
  dev/                        previews the window's components, takes the pictures above, and makes its sounds
SKILL.md                      the agent skill for working a saga
AGENTS.md, CLAUDE.md          where a coding agent working on saga starts
.canon/                       saga's rules, checked by canon, a separate tool that tests a repository against written rules
.canon-shared/                the canon rules shared word for word with the sibling projects
.hooks/                       the maintainer's Git hooks
.parity/                      which files match our other projects, checked by parity, a separate tool that compares them
countersign.toml              the checks and hooks only the maintainer may approve changes to
.github/workflows/            check.yaml runs the checks, and release.yaml releases main once they pass
action.yaml                   the action a GitHub workflow runs a saga with
Cargo.toml, Cargo.lock        the workspace and its dependencies
rustfmt.toml                  the format settings
tools.config.json             the target length of a file
results-size.svg              the lines-of-code chart, written by scripts/loc.sh
results.json                  the times and memory the comparison measured
results-time.svg, results-memory.svg
                              their charts
```

## Testing instructions

- `scripts/check lint` checks the format, the lints and the size chart.
- `scripts/check test` checks that the CLI builds without the window, then runs every test with `cargo test`.
- `scripts/check cov` fails when a changed line has no test.

## Releases

Each push to `main` runs `.github/workflows/release.yaml`, which releases saga with [cadence](https://github.com/whaaaley/cadence), at the version the workflow pins, once the checks pass.

## Code style

Rust is formatted by `rustfmt.toml`, and the only comments allowed in it are links to issues or code in other projects.
Each commit message is one [Conventional Commits](https://www.conventionalcommits.org) line.

## Unsupported

This section lists features that were asked for and turned down. There are none yet.

## Common issues

- **The window does not start.** Install the four libraries [Install](#install) names, and take v0.2.1 or newer.
- **The agent stops and nothing goes on.** The stop hook is missing: [docs/harness.md](docs/harness.md) has it.

## License

Saga is released under the [MIT license](LICENSE), copyright 2026 Dustin Dowell.

The window bundles these fonts and icons, each under its own license, which every release archive carries:

- [Inter](https://github.com/rsms/inter) copyright 2016 The Inter Project Authors ([OFL-1.1](assets/fonts/OFL.txt)): the window's text
- [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) copyright 2020 The JetBrains Mono Project Authors ([OFL-1.1](assets/fonts/JetBrainsMono-OFL.txt)): code and output
- [Phosphor](https://github.com/phosphor-icons/core) copyright 2023 Phosphor Icons ([MIT](assets/icons/LICENSE)): the icons, some moved by a fraction of a pixel to draw sharp
