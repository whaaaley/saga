<h1 align="center"><img src="assets/saga-logo.svg" width="120" alt=""><br>saga</h1>

<p align="center">
  <a href="https://github.com/whaaaley/saga/actions/workflows/release.yaml"><img src="https://github.com/whaaaley/saga/actions/workflows/release.yaml/badge.svg" alt="Release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="License: MIT"></a>
</p>

saga is a software factory harness for coding agents.
You write down the steps of a piece of work and the check each one must pass, and saga holds your agent to one step at a time until they all have.
It runs each check itself, hands work to reviewers, and stops for you only where you asked it to.

![The saga window: a CSV export saga in its second review, with the findings of the first round answered and the reviewer's output in the sidebar](assets/window.png)

- [Background](#background)
- [Install](#install)
- [Usage](#usage)
- [What it does](#what-it-does)
- [Documentation](#documentation)

## Background

A to-do list records what is left, and trusts whoever works it to decide when an item is done.
An agent working a list checks off its own items, so a test that never ran, a review that never happened, or a step skipped to finish sooner all look the same as finished work.

saga changes who decides that a step is done:

- **The agent sees one step.** It cannot reorder the work, skip ahead to an easier item, or start building before the tests exist.
- **A check decides, not the agent.** A step passes only when a command succeeds, a file holds what it must, a reviewer approves, or you press Accept.
- **Reviews loop until clean.** A reviewer's findings come back to the agent as its next work, and the next review starts once it has answered them.
- **Findings come with evidence.** A reviewer quotes the lines it means and says how sure it is. saga checks that the lines are in the file, and asks a second reviewer about anything the first one only thought likely.
- **saga moves itself.** It goes on through every check that passes, and wakes the agent only when there is something to fix.
- **A question for you stops the run.** The agent waits rather than guessing, and the work goes on once you answer.

[docs/sagas.md](docs/sagas.md#how-is-this-different-from-a-to-do-list) compares the two in full.

## Install

Each [release](https://github.com/whaaaley/saga/releases) holds `saga-linux-x86_64.tar.gz`, with both binaries for 64-bit x86 Linux:

1. Unpack it and put `saga` and `saga-window` together in a folder on your `PATH`.
2. From the release after v0.2.0 it runs on any distribution with glibc 2.36 or newer, such as Debian 12, Ubuntu 24.04 and Fedora 37; in v0.2.0 and v0.1.54 `saga-window` needs glibc 2.43, so it does not start on Debian 13.
3. `saga-window` also needs a Wayland or X11 session and four libraries, on Debian and Ubuntu `sudo apt install libxcb1 libxcb-xkb1 libxkbcommon0 libxkbcommon-x11-0`.

To build it instead, as on an older system, you need a Rust toolchain with Cargo:

1. Run `cargo install --path crates/saga` from a clone's root for the CLI alone.
2. Run `cargo install --path crates/saga_window` as well to add `saga-window`, which on Linux links libxcb, libxcb-xkb, libxkbcommon and libxkbcommon-x11, and runs in a Wayland or X11 session.

### Windows with WSL

`saga` runs on Linux, and on Windows it runs inside WSL. The window can run on Windows itself and use the `saga` inside WSL:

1. Install `saga` inside WSL, as above.
2. Download `saga-window-windows-x86_64.zip` from the same release, unpack `saga-window.exe` on Windows and double-click it.

It opens on every saga you have started in WSL. If WSL or `saga` is missing, it says so and what to do.
[docs/windows.md](docs/windows.md) holds the rest: its options, each message, and how it reaches WSL.

## Usage

A saga is a TOML file.
Save this one as `sagas/greeting.toml` in a project of yours:

```toml
version = 1
name = "Greeting"

[[step]]
label = "Say hello"
goal = "Write greet.sh, which prints hello"
check = { gate = "command_succeed", run = "sh greet.sh", output = "hello" }

[[step]]
goal = "Show the user the script's output"
check = { gate = "user_review" }
```

1. Start it from the project's folder with `saga start greeting`.
2. Open the window with `saga window` and press Begin.
3. Ask your agent to run `saga status` and work the step it prints.
4. When the agent has written the script it runs `saga go`, which runs the check and moves on to the second step.
5. Press Accept in the window, and the saga is complete.

If the check fails, `saga go` prints why and the step stays where it is:

```text
$ saga go
Greeting: stopped at step 1 of 2, for the agent
stop: check failed: `sh greet.sh` printed other output
  expected output hello, got hi
  (full output in the agent log and the window's sidebar)
goal: Write greet.sh, which prints hello
check: command `sh greet.sh` must pass and print hello

hint: saga runs this check again when you go
skill: read saga's SKILL.md before acting on this output
next: fix what failed, then run saga go
```

### Let saga wake your agent

With a hook on your harness's stop event, you never have to tell the agent to go on.
The hook runs this in the background each time the agent stops:

```sh
saga go --session <id>
```

It runs every check it can, waits while a question is yours, and wakes the agent only with something to fix.
[docs/harness.md](docs/harness.md) holds the hooks for Claude Code, and what any other harness has to run.

### Keep the buttons yours

Add these two rules to your agent's deny list, so only you can answer a question meant for you:

- `Bash(saga accept:*)`
- `Bash(saga reject:*)`

### Add a reviewer

A review step hands the work to a reviewer you choose, never to the agent that wrote it.
saga's starter set has a script that starts Claude Code or Codex read-only, and [docs/setup.md](docs/setup.md#the-starter-sets-reviewer) says what holds each one to that.
saga confines no reviewer itself, so a script of your own sets its own limits.

From a clone of this repository, copy the set; a file you already have, such as your own `scripts/review`, stays as it is:

```sh
config="${XDG_CONFIG_HOME:-$HOME/.config}/saga"
mkdir -p "$config"
cp -rn library/. "$config/"
```

That folder is `~/.config/saga/` unless `XDG_CONFIG_HOME` names another place.
Name the reviewer once in the `config.toml` in it, for every project:

```toml
[saga]
hooks.review = "sh scripts/review claude"
```

Then any saga can hold a review step:

```toml
[[step]]
goal = "Review greet.sh with the reviewer agent until it comes back clean"
check = { gate = "agent_review" }
```

### Build a whole feature

The set's chapters carry a way of working, so one step is enough for a feature: its contract, failing tests, the code and a commit, each reviewed or checked.
They run your project's own checks through `scripts/check`, so copy that template in and put your lint, test and coverage commands in it:

```sh
mkdir -p scripts
cp -n "${XDG_CONFIG_HOME:-$HOME/.config}/saga/scripts/check" scripts/check
```

Then a saga names the work and includes the chapter:

```toml
version = 1
name = "Search"

[[step]]
label = "Search command"
saga = "feature"
```

## What it does

A saga is a series of chapters.
Each chapter is a labeled set of steps.
Each step is a goal and a gate, and the agent moves to the next step only once the gate opens.

### Gates

A gate opens only when its condition holds, never on a failure, and the agent holds the key to none of them:

| Gate | Opens when |
| --- | --- |
| `command_succeed` | a command exits 0, and prints the `output` the step names when it names one |
| `file_exists` | a file is there |
| `file_updated` | a file was written since the step began |
| `file_sections` | a file holds each heading the step lists |
| `agent_review` | your reviewer, or every reviewer of a list, approves, or you accept a review it handed to you |
| `agent_build` | the step's check passes after a builder agent has run |
| `user_review` | you press Accept |

To approve something before the agent goes on, put a `user_review` step there.

[docs/gates.md](docs/gates.md) says how each one opens, and what a reviewer is sent and must answer.

### Going and stopping

A run only goes or stops, and each stop names who answers it:

- **A stop for the agent** is a failed check, a rejected review or your own Reject. The agent fixes what the stop names and runs `saga go`.
- **A stop for you** is one question with two buttons. Accept goes on, and Reject hands the stop to the agent.
- **A step that fails too often** becomes a stop for you, so an agent never loops on it.

### Reusing work

Sagas compose, so a team writes its way of working once and includes it everywhere:

```toml
[[step]]
label = "Search command"
goal = "Write the contract for the search command into README.md"
check = { gate = "file_updated", path = "README.md" }

[[step]]
saga = "tdd"
```

Here `tdd` is a chapter that lays down the failing tests, their review, the implementation and its review.
A bare name is looked for in the project's `sagas/` and `chapters/`, then in your config folder, `~/.config/saga/`, and `saga` carries no library of its own.
The [starter set](docs/sagas.md#the-starter-set) in `library/` holds `feature`, `tdd`, `bugfix` and the chapters they include.

A saga can change while it runs: the agent edits the file, `saga lint` names anything the edit breaks, and the next `saga go` takes the change and goes on.
Nothing asks you about it. To approve changes to a file that matters, a saga's own TOML among them, [guard it with countersign](docs/setup.md#countersign-for-files-that-matter), which asks in the same window.

### Commands

| Command | What it does |
| --- | --- |
| `saga init` | asks for your reviewer command and saves it |
| `saga start <saga>` | starts a saga, which waits for you to begin it |
| `saga status` | prints the step or the question each saga is at |
| `saga go` | runs every gate it can, until one needs the agent or you |
| `saga stop` | pauses a saga until `saga go --saga <name>` |
| `saga lint <saga>` | names weak checks and edits that would break a run |
| `saga end --reason <text> <name>` | finishes a saga for good, keeping its record |
| `saga restore <name>` | asks to bring an ended saga back |
| `saga issues` | prints your tracker's backlog for the window |
| `saga window` | opens the window |
| `saga accept`, `saga reject` | answer a question, as the window's buttons do |

[docs/commands.md](docs/commands.md) holds every flag, printed line and exit code.

### The window

`saga window` shows the sagas of the project you are in, and `saga window --all` those of every project on your machine.

- Every step is listed under its chapter with its gate, and with each round of findings a review gave.
- A question opens one dialog with two buttons, Accept and Reject. After a Reject, you tell your agent in the chat what to change.
- The sidebar shows what the reviewer, the builder and each check print, as they print it.
- Designs and screenshots a step made open beside its sign-off, so you judge the picture rather than a description.
- Ctrl+? lists the keyboard shortcuts.

[docs/window.md](docs/window.md) describes all of it.

## Documentation

| Read | For |
| --- | --- |
| [docs/sagas.md](docs/sagas.md) | writing a saga, its checks, the needs between entries, and editing one that is running |
| [docs/gates.md](docs/gates.md) | how each gate opens, and what a reviewer or builder is sent and must answer |
| [docs/config.md](docs/config.md) | a config to start from, the settings, and choosing reviewers, builders and other agents |
| [docs/commands.md](docs/commands.md) | every command with its output and exit codes, and how stops, reviews and findings work |
| [docs/window.md](docs/window.md) | the window, its dialogs, keys and notices |
| [docs/windows.md](docs/windows.md) | the window on Windows, with saga inside WSL |
| [docs/harness.md](docs/harness.md) | the hooks that drive saga from Claude Code or another harness |
| [docs/setup.md](docs/setup.md) | the setup we run on Linux, and what each tool does and does not confine |
| [docs/agent-interface.md](docs/agent-interface.md) | every block of text saga prints for an agent, byte for byte |
| [docs/architecture.md](docs/architecture.md) | how the crates fit together |
| [docs/development.md](docs/development.md) | what each file holds, building, testing, code style and releases |

Agents working on this repository start at [AGENTS.md](AGENTS.md).

## Project structure

- `crates/saga/` is the CLI, and `crates/saga_window/` the window.
- `crates/saga_format/` holds what both read about files on disk.
- `library/` is the starter set to copy.
- `docs/` states every rule the code keeps, and `scripts/` the checks and CI scripts.

## Testing instructions

- `scripts/check lint` checks the format, the lints and the size chart.
- `scripts/check test` checks that the CLI builds without the window, then runs each test program once, skipping one that already passed as it stands.
- `scripts/check cov` fails when a changed line has no test.

## Code style

Rust is formatted by `rustfmt.toml` and holds no comments but links upstream.
Each commit message is one [Conventional Commits](https://www.conventionalcommits.org) line.

## Unsupported

Nothing has been proposed and declined yet.

## Common issues

- **The window does not start.** Install the four libraries [Install](#install) names, and take a release after v0.2.0.
- **The agent stops and nothing goes on.** The stop hook is missing: [docs/harness.md](docs/harness.md) has it.

## Size

<img src="results-size.svg" width="100%" alt="Lines of code of saga">

`scripts/loc.sh` counts saga's lines of Rust, tests included, without blanks, comments or generated code, and writes the chart.

## License

saga is released under the [MIT license](LICENSE), copyright 2026 Dustin Dowell.

The window bundles the Inter typeface, copyright 2016 The Inter Project Authors, under the SIL Open Font License 1.1, in [assets/fonts/OFL.txt](assets/fonts/OFL.txt), the JetBrains Mono typeface, copyright 2020 The JetBrains Mono Project Authors, under the SIL Open Font License 1.1, in [assets/fonts/JetBrainsMono-OFL.txt](assets/fonts/JetBrainsMono-OFL.txt), and Phosphor's icons, copyright 2023 Phosphor Icons, under the MIT License, in [assets/icons/LICENSE](assets/icons/LICENSE), each copied into `assets/icons/`, where `scripts/dev/align-icons.py` shifts an icon by the eighth-pixel offset that renders it sharpest at the size the window draws it, wrapping its shapes in a `translate` and changing nothing else; every release archive carries `LICENSE`, `OFL.txt`, `JetBrainsMono-OFL.txt` and `PHOSPHOR-LICENSE` beside `saga` and `saga-window`, so the licenses travel with the binaries that embed the fonts and icons.
