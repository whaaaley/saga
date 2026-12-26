# Development

How saga is built, tested, sized and released, for anyone changing it.

```sh
cargo build --release
scripts/check lint
scripts/check test
scripts/check cov
```

All three checks must pass before a commit.

## Background

Saga is a Rust CLI in `crates/saga/`, with an optional window, `saga-window`, in `crates/saga_window/`. [Architecture](architecture.md) says how the crates fit.

It holds no code for any one agent harness. It keeps its own state, runs each check itself, and reports through its exit codes, so any harness that can wait on a command can drive it.

### Prior art

- Vite+ plugs a project's formatter, linter, test runner and bundler into one entry point. Saga is a hub in the same way, for the tools agent work needs.
- GitHub Actions, whose jobs name the jobs they need, is the model for `needs`, the key by which a step or an included chapter names what must pass before it, as [Dependencies](sagas.md#dependencies) states.

### Size

<img src="../results-size.svg" width="100%" alt="Lines of code of saga, Conductor, Archon and Fabro">

`scripts/loc.sh` counts the lines of code in each program and writes the chart. It counts tests, but not blanks, comments or generated code.

- `saga` is `crates/saga` with `crates/saga_format` and `crates/lib`, which both programs use.
- `saga-window` is `crates/saga_window`.
- The other bars are the tools [the comparison](#the-comparison) names, each at its release's tag.

`scripts/check lint` fails when `results-size.svg` shows different line counts from the tracked files. Run `scripts/loc.sh` to draw it again.

### The comparison

`crates/saga/benches/compare.rs` runs saga beside Conductor, Archon and Fabro for the README's table and charts:

```sh
cargo bench -p saga --bench compare -- get ~/compared    # download the pinned releases, and build saga
cargo bench -p saga --bench compare -- table ~/compared  # try each row of the table
cargo bench -p saga --bench compare -- run ~/compared    # measure time and memory, and draw the charts
```

- Every step is a plain command, so no model is called and no key is needed. Each tool gets a home folder of its own inside the one you name.
- `run` has [hyperfine](https://github.com/sharkdp/hyperfine) start each tool once to warm up, then `BENCH_RUNS` times, 10 by default. It then measures memory in runs of its own, each in a systemd scope, since hyperfine reads none.
- Memory is the peak the kernel counts for the scope, which holds every process a tool starts and counts a page they share once. Fabro's server runs in its scope, and is already up when its time is taken. A program file that is already in the computer's file cache is not charged to the scope, so the figure is less than the sum of what each process maps. The timed runs come first, which puts every tool's program files there.
- `run` refuses to start while the one-minute load is above 1.5, unless `BENCH_ANY_LOAD=1` is set.
- `table` ends with an error when a tool starts no step of its trial, so a broken trial never reads as `no`.
- To move to newer releases, change the versions at its top and the tags in `scripts/loc.sh`, run all three, and update the README's numbers.

## Project structure

| Path | Holds |
| --- | --- |
| `Cargo.toml` | the workspace: its four crates and the dependencies, edition and version they share |
| `crates/saga/src/main.rs` | the CLI's entry, routing each command to its module |
| `crates/saga/src/commands/` | one module per command, such as `start`, `go`, `stop`, `accept` and `init` |
| `crates/saga/src/format/` | the saga file: reading it, splicing its includes and linting it |
| `crates/saga/src/requests/` | the user's requests and the saga's hash |
| `crates/saga/src/gates/` | the gates: command checks, reviews, builds and outcomes |
| `crates/saga/src/state/` | the state: its types, its store, progression through the steps, the runner record and the history log |
| `crates/saga/src/output/` | what commands print: the step, its hints and warnings |
| `crates/saga_window/src/` | the window, built as `saga-window`, with its reusable pieces in `crates/saga_window/src/components/` |
| `crates/saga_window/src/preview/` | the window preview, built as `saga-window-preview` from `window_preview.rs`: its component list, each component's states, and the made-up sagas they draw |
| `crates/saga_format/src/` | the facts both binaries read about files on disk: the project registry's path and the saga format version |
| `crates/lib/src/` | the parts that know nothing of saga, as [the architecture](architecture.md#code-that-knows-nothing-of-saga) lists |
| `assets/` | the window's bundled files: the Inter and JetBrains Mono fonts in `fonts/`, and Phosphor's icons in `icons/`, some moved by a fraction of a pixel to draw sharp, beside the spinner |
| `crates/saga_window/assets/sounds/` | the window's sounds |
| `library/` | the starter set of chapters and scripts a user copies, as [The starter set](sagas.md#the-starter-set) states, which saga itself never reads |
| `scripts/` | `check`, the format, lint and test gate; `ci/`, what CI runs; and `dev/`, tools for working on saga, such as `dev/sounds`, which writes the window's sounds with sox |
| `crates/saga/benches/compare.rs` | [the comparison](#the-comparison) with other runners |
| `crates/saga/tests/cli.rs` | the CLI tests, each running the built binary in its own temporary project |
| `crates/saga/tests/left/mod.rs` | what fails a test that leaves a process running in the folder it deletes at its end, and stops that process. It looks for 10 seconds, on Linux through `/proc` and on a Mac through `lsof` |
| `crates/saga_window/tests/window.rs` | the tests that run `saga-window` and `saga window` themselves, with no display. Every other test of the window sits in the file it tests |
| `crates/saga_window/tests/windows.rs` | the window on Windows with saga inside WSL, which [CI](#in-ci) runs |
| `rustfmt.toml` | the format settings, 240-column lines and two-space indents |
| `.saga/` | the running saga's state, its lock, and its working files, kept out of git |

`scripts/check test` runs the CLI's crate alone first and then the whole workspace, so the CLI never needs the window to build or pass.

## Testing instructions

| Run at the root | It |
| --- | --- |
| `cargo fmt --all --check` | lists any file that needs formatting |
| `cargo clippy --workspace --all-targets -- -D warnings` | checks the code, the window included |
| `scripts/check test` | runs every test |
| `scripts/check cov` | runs every test with [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov), and lists each changed line no test runs |

`scripts/check test` ends with `scripts/dev/starter`, which copies `library/` as a user does, has `saga lint` read each chapter, and runs its check script and its via targets against stand-in agents. It installs via with `go install`, so it needs Go, and the network the first time.

### In CI

- CI keeps the dependencies' build between runs, and runs every test each time, since Cargo keeps builds but no test results.
- The Mac job runs every test on an Apple processor too.
  A test that can only hold on Linux says why beside its `cfg`.
- The Windows job builds `saga-window.exe` and opens it with the `saga` of the same commit inside WSL, through `crates/saga_window/tests/windows.rs`, a test that runs only when asked for since it changes the WSL it finds. It checks that a project is read, a change is seen, `saga window` and a second start join, nothing runs while nothing changes, and closing it leaves nothing running. The run keeps its screenshots.

## Code style

An agent loads the skill for each kind of change, a file of rules kept in the maintainer's `agent-instructions` repository:

- `tools` for a command, flag or saga format setting.
- `test` for a test.
- `write-docs` for the README and the files in `docs/`.

## Releases

Every push to `main` publishes a release. The workflow, which can also be started by hand, runs these in order:

1. **The checks** of `check.yaml`. When one fails, nothing is published.
2. **The release job** runs cadence, `go run github.com/whaaaley/cadence@v0.2.26 release`, which tags and publishes the release on the commit the checks ran on.
   The new release holds no program yet, so the job then marks the one before as the latest again.
3. **The archive jobs** check out that tag, build both programs, start them, and upload `saga-linux-x86_64.tar.gz`, `saga-macos-aarch64.tar.gz` and `saga-window-windows-x86_64.zip`.
4. **The last job** waits for all three archives, then makes the release the latest one and moves the tag `v1` to it.

The version:

- Cadence numbers it from the Conventional Commits since the newest `vX.Y.Z` tag. Before 1.0.0 a `feat` or a breaking change raises the minor version and anything else the patch.
- The archive jobs build with `SAGA_VERSION` set to the tag, so each program prints that tag for `--version`. `Cargo.toml` keeps its workspace version, and no commit bumps it.

The archives:

- `scripts/ci/archive.sh` builds the Linux one in a Debian 12 container, so it runs wherever glibc is 2.36 or newer. It then starts both programs with `--version` in a clean Debian 12 and a clean Debian stable container, each holding only the libraries Install names, and fails before anything is uploaded when either does not start or prints another version.
- `scripts/ci/build-archive.sh` builds the Mac one on the runner itself.
  Rust signs a program for an Apple processor as it links it, and `curl` does not mark what it downloads as coming from the internet, so a Mac starts both programs as they are.
- The Windows one holds `saga-window.exe` beside the license files.
  Each archive carries four: saga's own, the two fonts' and the icons'.
- Each archive job keeps its `target` folder for the next release, so it compiles only what changed. A new Rust compiler starts it from nothing.

Running it again:

- A release's tag is never moved or reused.
  A rerun of a released commit prints the same tag and publishes nothing new.
- A rerun skips an archive already uploaded and replaces one left half uploaded, so it finishes the release, and a program and its release never name different tags.
- For the second or two between cadence's release and that mark, the README's install commands get a 404. `whaaaley/saga@v1` tries its download again and gets past it.
- When an archive fails, the latest release and `v1` stay at the one before.
  Rerun the failed job: once every archive is up, the last job moves both.
- When marking the release before failed too, the latest release is the new one, with a program missing, while `v1` stays at the one before.
  The same rerun mends it, since the last job also goes on when its own release is the latest already.
- A rerun of an older release moves neither, since a newer one is the latest.

Each commit message is checked by the `commit-msg` hook in `.hooks/`: one Conventional Commits subject line of at most 72 characters, with no `Co-Authored-By`, generated-by or session lines.
