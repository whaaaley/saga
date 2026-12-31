<h1 align="center"><img src="assets/saga-logo.svg" width="120" alt=""><br>saga</h1>

<p align="center">
  <a href="https://github.com/whaaaley/saga/actions/workflows/release.yaml"><img src="https://github.com/whaaaley/saga/actions/workflows/release.yaml/badge.svg" alt="Release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="License: MIT"></a>
</p>

**Your agent says it's done. Saga checks.**

You build a saga: a list of steps, each with a check your agent must pass.
Your agent works on one step at a time, and moves on only when that step's check passes.
Saga runs the checks itself, and hands the work to a reviewer, which is a second agent that looks for what is wrong with it.
It asks you only where you said so.

![The saga window: five sagas in the tab bar, one of them waiting for you, and a CSV export saga in its second review with the first round's findings answered](assets/window.png)

A light alternative to the bigger runners. Microsoft's [Conductor], [Archon] and [Fabro] start agents for you and run a whole workflow. Saga guides the agent you already talk to, and nothing has to run while it waits for you.

**It catches what the agent missed.** Here the agent reported a greeting done, with a typo in it:

```text
Greeting: stopped at step 1 of 2, for the agent
stop: check failed: exit status: 1, expected 0
  1c1
  < hello
  ---
  > helo
```

**And it's fast.** Saga runs twenty steps in 95 ms, 4 to 40 times faster than [the runners we compared it with](#performance).

<img src="assets/results-time.svg" width="100%" alt="Time of saga, Conductor, Archon and Fabro to run twenty command steps">

### The window at a glance

**Every project in one log.** You see each step as it passes, what a review found, and what waits for you.

![The log of the saga window: lines of five sagas in five projects, newest first, with an amber line for the one that waits for you](assets/window-log.png)

**Your issues beside the work.** The list comes from the tracker you use, and a lock marks each issue that has to wait until another one is closed.

![The saga window with the issues open at its left: one in progress and six to come, beside the steps of the CSV export saga](assets/window-issues.png)

## Quick start

### Install

On Linux, or in [WSL](https://learn.microsoft.com/windows/wsl/install) on Windows, run:

```sh
data="${XDG_DATA_HOME:-$HOME/.local/share}"
mkdir -p ~/.local/bin "$data"
curl -fsSL https://github.com/whaaaley/saga/releases/latest/download/saga-linux-x86_64.tar.gz | tar -xz -C ~/.local/bin saga saga-window -C "$data" applications icons
touch "$data/icons/hicolor"
saga --version
```

If the last line says `command not found`, open a new terminal, or log out and in once.

On a Mac with an Apple processor, run this. The third line lets your terminal find the folder:

```sh
mkdir -p ~/.local/bin
curl -fsSL https://github.com/whaaaley/saga/releases/latest/download/saga-macos-aarch64.tar.gz | tar -xz -C ~/.local/bin saga saga-window
printf '\nexport PATH="$HOME/.local/bin:$PATH"\n' >> ~/.zprofile && . ~/.zprofile
saga --version
```

Each installs `saga`, the command, and `saga-window`, its window.
On Linux both need an x86_64 processor and glibc 2.36 or newer, as in Debian 12, Ubuntu 24.04 and Fedora 37; on an older system, [build from source](#build-from-source).
There the window also needs a Wayland or X11 session and [four libraries](#the-window-does-not-start) most desktops have.
A Mac with an Intel processor has no download, so [build from source](#build-from-source) there too.
On Windows, download the window by itself, as [Windows with WSL](#windows-with-wsl) shows.

### First run

**1. Write your first saga.** Save this as `sagas/greeting.toml` in your project's folder:

```toml
version = 1
name = "Greeting"

[[step]]
prompt = "Write greeting.txt, which says hello"
check = { gate = "command_succeed", run = "echo hello | diff - greeting.txt" }

[[step]]
prompt = "Show the user greeting.txt"
check = { gate = "user_review" }
```

The first step passes when the file really says `hello`. The second passes when you say so.

**2. Start it.** In that folder, run `saga init`, press Enter once, then `saga start greeting`.

**3. Tell your agent:** "Run `saga status`, do the step it prints, then run `saga go`. Repeat until it is complete."

**4. Answer it.** Once a step waits for you, run `saga window`, click the amber line and press Accept. That finishes the saga, and your agent adds your next piece of work at its end.

### Build from source

You need Rust with Cargo. From a clone's root, run `cargo install --path crates/saga` for the CLI, and `cargo install --path crates/saga_window` for the window.

### Windows with WSL

`saga` runs on Linux and on a Mac, and on Windows it runs inside WSL. The window can run on Windows itself and use the `saga` inside WSL:

1. Install `saga` inside WSL, as above.
2. Download [saga-window-windows-x86_64.zip](https://github.com/whaaaley/saga/releases/latest/download/saga-window-windows-x86_64.zip), unpack it into a folder of yours and double-click `saga-window.exe`. [docs/windows.md](docs/windows.md) holds the rest.

## Background

An agent working a to-do list checks off its own items, so a test that never ran, a review that never happened or a skipped step looks like finished work.
Saga changes who decides:

- **A check decides, not the agent.** A step passes only when a command succeeds, a reviewer approves, or you press Accept.
- **The agent sees one step.** It cannot reorder the work, skip to an easier item, or build before the tests.
- **Reviews loop until clean.** Every finding quotes the lines it means, and comes back to the agent as its next work, in the order of the code.
- **It waits as long as you need.** A question is kept in a file, so you can close your agent, answer tomorrow, and go on from the same step.
- **It stands alone.** One small command and a window: no server, no runtime, no account and [no telemetry](#no-telemetry).

Saga builds itself: its own changes go through the same checks and reviews.

## Usage

When a check fails, as at the typo at the top of this page, saga sends the agent back to fix it. Then it checks again, and the work moves on:

```text
passed step 1
Greeting: stopped at step 2 of 2, for the user
```

### Let saga wake your agent

The program that runs your agent, such as Claude Code, can run a command each time the agent stops, called a stop hook.
Let it run this in the background, and you never have to say "go on":

```sh
saga go --session <id>
```

[docs/harness.md](docs/harness.md) has the hooks for Claude Code ready to paste, and what any other program runs.

### Keep the buttons yours

Accept, Reject, Pause and Resume are also commands, `saga accept`, `saga reject`, `saga pause` and `saga resume`, so block your agent from running them, or the agent could answer in your place.
In Claude Code, add these four rules to `permissions.deny` in the project's `.claude/settings.json`:

- `Bash(saga accept:*)`
- `Bash(saga pause:*)`
- `Bash(saga resume:*)`
- `Bash(saga reject:*)`

### Add a reviewer

A review step hands the work to a reviewer you choose, never to the agent that wrote it.
The starter set, this repository's `library/` folder, holds a config for [via](https://github.com/whaaaley/via), a separate tool that starts Claude Code, Codex or Antigravity with one set of flags.
Install via and `jq`. Then copy the set from a clone, which overwrites none of your files:

```sh
config="${XDG_CONFIG_HOME:-$HOME/.config}/saga"
mkdir -p "$config" ~/.config/via
cp -rn library/. "$config/"
cp -n library/via.toml ~/.config/via/
```

If you had a `~/.config/via/via.toml`, add the targets of `library/via.toml` to it by hand.
Then run `saga init` and give it your reviewer, `via claude --read-only`. It saves that for every project, and any saga can now hold a review step:

```toml
[[step]]
prompt = "Review greeting.txt. It must say hello and nothing else"
check = { gate = "agent_review" }
```

Saga does nothing to keep a reviewer read-only, so a command of your own must do it. [docs/setup.md](docs/setup.md#the-starter-sets-agents) says how `--read-only` holds each agent.

### Build a whole feature

The starter set also holds chapters, files of steps made to be included in a saga.
Its `feature` chapter has the agent describe the feature in your README, write failing tests, write the code and commit, each step reviewed or checked.
It runs your project's own checks through a script of yours: copy `~/.config/saga/scripts/check` to `scripts/check`, and put your lint, test and coverage commands in it.
Then write a saga with one step, which names the feature and includes the chapter:

```toml
version = 1
name = "Search"

[[step]]
label = "Search command"
kind = "feature"
saga = "feature"
```

### Run a saga in GitHub Actions

The action [Run a saga](https://github.com/marketplace/actions/run-a-saga) runs one as a workflow step. [docs/ci.md](docs/ci.md#github-actions) shows how.

## What it does

A saga is a list of steps. Each has a prompt, which holds the instructions, and a check, which decides when the step is done.
A step can also include a chapter, a file of steps your team wrote once: `saga = "tdd"` puts the steps of `tdd` in its place.

### Gates

A check that fails or cannot run leaves the gate shut, and the agent has no way to open it by itself:

```
command_succeed  a command exits 0
agent_review     the reviewer you set up approves
agent_build      a second agent has done the work, and the step's command then succeeds
user_review      you press Accept, or your reviewer approves for you
```

[docs/gates.md](docs/gates.md) says how each opens, and [Approve for me](docs/gates.md#approve-for-me) how your reviewer answers while you are away.

### Going and stopping

A run only goes or stops, and each stop names who answers it:

- **The agent**, after a failed check, a rejected review or your own Reject. It fixes what the stop names and runs `saga go`.
- **You**, at a question with two buttons. Accept goes on, and Reject hands it to the agent.
- **You, in the chat**, when a step keeps failing. The agent stops and asks what to do, so that it never loops.

### Changing the plan

A project has one saga, and new work goes to its end, also while it runs. The agent edits the file, and the next `saga go` takes it without asking you.
A step can be skipped when [a command says there is nothing to do](docs/sagas.md#when), or wait [until a certain time](docs/sagas.md#not_before).
To approve edits to certain files, [set up countersign](docs/setup.md#countersign-for-files-that-matter), a separate tool whose questions appear in the saga window.

### Commands

```
saga init                        asks for your reviewer command and saves it for every project
saga start <saga>                starts the project's saga, and refuses a second one
saga status                      prints the step each saga is at, and all of them with --steps
saga go                          runs every gate it can, until one needs the agent or you
saga pause, saga resume          pauses a saga and lets it go on, as the window's button does
saga accept, saga reject         answers a sign-off, as the window's buttons do
saga lint <saga>                 names checks that could pass without the work being done
saga end --reason <text> <name>  finishes a saga for good, keeping its record
saga window                      opens the window
```

[docs/commands.md](docs/commands.md) holds the rest, and every flag, printed line and exit code.

### The window

`saga window` shows every saga you have started, of all your projects.

- It opens on the log, newest first. Click a line to go to that step.
- Each saga has a tab, where every step stands under its chapter with its gate and each round of findings.
- A question opens one dialog with two buttons, Accept and Reject, next to the designs or screenshots the step produced.
- The sidebar shows what the reviewer, the builder and each check print, as they print it.
- Ctrl+? lists the keyboard shortcuts.

[docs/window.md](docs/window.md) describes the rest.

## Performance

In the charts, each tool runs the same twenty small command steps. No model is called, so this is what the runner itself adds.
Saga 0.30.0 takes 95 ms, Fabro 0.254.0 390 ms, Archon 0.20.2 2,869 ms and Conductor 0.1.57 3,821 ms, each the median of 10 runs on December 28, 2026, on an Intel Core i7-8700K with 64-bit Linux.

<img src="assets/results-memory.svg" width="100%" alt="Peak memory of saga, Conductor, Archon and Fabro while running twenty command steps">

Memory is what each tool and all it starts take for themselves, without their program files and without saga's window.

<img src="assets/results-size.svg" width="100%" alt="Lines of code of saga, its window, Conductor, Archon and Fabro">

No tests, blanks, comments or generated code are counted. `saga` holds the crates both programs share, and the others are counted whole, each with its web page.
[docs/development.md](docs/development.md#the-comparison) says how to run all of it again.

## Compared with others

[Conductor], [Archon] and [Fabro] also take coding agents through a file of steps, with commands that check the work and questions for you.
They start the agents themselves, while saga leads the agent you already talk to.

[Conductor]: https://github.com/microsoft/conductor
[Archon]: https://github.com/coleam00/Archon
[Fabro]: https://github.com/fabro-sh/fabro

```
                                              Saga  Conductor  Archon  Fabro
Stops when a command step fails               yes   yes        yes     not always
Takes up again at the step that failed        yes   yes        yes     not in its local sandbox
Waits for approval with nothing left running  yes   no         yes     no
Runs command steps side by side               no    no         yes     yes
Picks the next step by the last one's result  yes   yes        yes     yes
```

Choose one of them for branches, or for many agents at once.
[docs/compared.md](docs/compared.md) explains each row, and compares saga with Goose.

### No telemetry

Saga collects nothing about you or your work: no usage reports, no install id, no account, and so no setting to turn any of it off.
Your sagas, logs and answers stay on your computer, in plain files that you can read.
A reviewer you choose, such as Claude Code, sends what it reads to its maker, as it does without saga.

## Documentation

Start with [docs/sagas.md](docs/sagas.md), on writing a saga, and [docs/config.md](docs/config.md), on the settings.
[docs/setup.md](docs/setup.md) shows our own setup, [docs/ci.md](docs/ci.md) saga in a workflow, and [docs/compared.md](docs/compared.md) saga beside other tools.
To work on saga itself, read [docs/development.md](docs/development.md), [docs/architecture.md](docs/architecture.md) and [docs/agent-interface.md](docs/agent-interface.md).

## Project structure

```
crates/
  saga/             the CLI in src/, and tests/ runs the built program
  saga_window/      the window, with its pieces in src/components/
  saga_format/      what the CLI and the window both read from disk
  lib/              parts that know nothing of saga, such as a command with a time limit
docs/               the documentation, which the code and the tests must match
library/            the starter set
  chapters/         feature, tdd, bugfix and the chapters they include
  scripts/          the check template to fill in
  prompts.toml      every word saga sends an agent
  via.toml          how via starts each agent
assets/             the logo, the charts above, and the fonts and icons the window bundles
scripts/
  check             runs the format, lint, test and coverage checks
  screens           builds the window and takes pictures of it
  loc.sh            counts the lines of code and draws the charts
  ci/               builds the release archives
  dev/              previews the components, takes the pictures above, and makes the sounds
SKILL.md            the agent skill for working a saga
AGENTS.md           where a coding agent working on saga starts, and CLAUDE.md for Claude Code
.canon/             saga's rules, which canon tests the repository against
.canon-shared/      the canon rules shared word for word with the sibling projects
.hooks/             the maintainer's Git hooks
.parity/            the files kept in step with our other projects, which parity compares
countersign.toml    the checks and hooks only the maintainer may approve changes to
.github/workflows/  the checks, and the release of main once they pass
action.yaml         the action a GitHub workflow runs a saga with
Cargo.toml          the workspace and its dependencies
Cargo.lock          the version of each dependency
charts.json         the numbers the charts are drawn from
```

## Testing instructions

```sh
scripts/check lint  # the format, the lints and the charts
scripts/check test  # that the CLI builds without the window, then every test
scripts/check cov   # that a test runs every changed line
```

## Releases

Each push to `main` runs `.github/workflows/release.yaml`, which releases saga with [cadence](https://github.com/whaaaley/cadence), at the version the workflow pins, once the checks pass.

## Code style

Rust is formatted by `rustfmt.toml`, and the only comments allowed in it are links to issues or code in other projects.
Each commit message is one [Conventional Commits](https://www.conventionalcommits.org) line.

## Unsupported

This section lists features that were asked for and turned down. There are none yet.

## Common issues

### The window does not start

```
saga-window: error while loading shared libraries: libxcb.so.1: cannot open shared object file: No such file or directory
```

**Why:** The window uses four libraries of the system, and this one is missing.

**Fix:** On Debian and Ubuntu, install all four:

```sh
sudo apt install libxcb1 libxcb-xkb1 libxkbcommon0 libxkbcommon-x11-0
```

### The agent stops and nothing goes on

**Why:** Nothing tells your agent to go on when it stops, since the stop hook is missing.

**Fix:** Add the hook for your agent, which [docs/harness.md](docs/harness.md) has ready to paste.

## License

Saga is released under the [MIT license](LICENSE), copyright 2026 Dustin Dowell.

The window bundles [Inter](https://github.com/rsms/inter) ([OFL-1.1](assets/fonts/OFL.txt)), [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) ([OFL-1.1](assets/fonts/JetBrainsMono-OFL.txt)) and the icons of [Phosphor](https://github.com/phosphor-icons/core) ([MIT](assets/icons/LICENSE)), some moved a little to draw sharp.
Every release archive carries these licenses.
