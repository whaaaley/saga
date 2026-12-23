# Development

How saga is built, tested, sized and released.

## Background

saga is a Rust CLI in `crates/saga/`, with an optional window, `saga-window`, in `crates/saga_window/`, two crates of one Cargo workspace whose `docs/architecture.md` says how they fit.
It holds no code for any one agent harness: it keeps its own state, runs each check itself, and reports through its exit codes, so any harness that can wait on a command drives it.

### Prior art

- Vite+, which plugs a project's formatter, linter, test runner and bundler into one entry point and runs them together, is the inspiration for saga as a hub that plugs in the tools agent work needs.
- GitHub Actions, whose jobs name the jobs they need, is the model for an entry's `needs`.

### Size

<img src="../results-size.svg" width="100%" alt="Lines of code of saga">

`scripts/loc.sh` counts the lines of Rust in each program, tests included, without blanks, comments or generated code, and writes the chart: `saga` is `crates/saga` with `crates/saga_format`, which both programs use, and `saga-window` is `crates/saga_window`.
`scripts/check lint` fails when `results-size.svg` shows different line counts from the tracked files; run `scripts/loc.sh` to draw it again.

## Project structure

- `Cargo.toml`: The workspace: its three crates and the dependencies, edition and version they share.
- `crates/saga/src/main.rs`: The CLI's entry, routing each command to its module.
- `crates/saga/src/commands/`: One module per command, such as `start`, `go`, `stop`, `accept` and `init`.
- `crates/saga/src/format/`: The saga file: reading it, splicing its includes and linting it.
- `crates/saga/src/requests/`: The user's requests and the saga's hash.
- `crates/saga/src/gates/`: The gates: command checks, reviews, builds and outcomes.
- `crates/saga/src/state/`: The state: its types, its store, progression through the steps, the runner record and the history log.
- `crates/saga/src/output/`: What commands print: the step, its hints and warnings.
- `crates/saga_window/src/`: The window, built as `saga-window`, with its reusable pieces in `crates/saga_window/src/components/`.
- `crates/saga_window/src/preview/`: The window preview, built as `saga-window-preview` from `window_preview.rs`: its component list, each component's states, and the made-up sagas they draw.
- `crates/saga_format/src/`: The facts both binaries read about files on disk: the project registry's path and the saga format version.
- `assets/`: The window's bundled files: the Inter and JetBrains Mono fonts in `fonts/` and the icons in `icons/`, the sounds living in the window crate's own `crates/saga_window/assets/sounds/`, Phosphor's own files copied unchanged beside the spinner.
- `library/`: The starter set of chapters and scripts a user copies, as [The starter set](sagas.md#the-starter-set) states, which saga itself never reads.
- `scripts/`: `check`, the project's format, lint and test gate, whose test phase runs the CLI's crate alone, so the CLI never needs the window to build or pass, and then the whole workspace, and `sounds`, which writes the window's sounds into `crates/saga_window/assets/sounds/` with sox.
- `crates/saga/tests/cli.rs`: The CLI tests, each running the built binary in its own temporary project.
- `crates/saga_window/tests/window.rs`: The window tests that need no display, and `saga window`'s.
- `rustfmt.toml`: The format settings, 240-column lines and two-space indents.
- `.saga/`: The running saga's state, its lock, and its working files, kept out of git.

## Testing instructions

- `cargo fmt --all --check` at the root lists any file that needs formatting.
- `cargo clippy --workspace --all-targets -- -D warnings` at the root checks the code, the window included.
- `scripts/check test` runs the tests, and `cargo test --workspace` at the root runs them without a cache.
- `scripts/tests.py`, which `scripts/check test` and `scripts/check cov` share, runs each test program once, all side by side, and skips one that already passed as it stands, printing `(cached)` beside it.
    - A program passed as it stands when nothing it depends on differs by content: the program itself, its crate's binaries, what `[workspace.metadata.tests]` in `Cargo.toml` declares it reads and starts, the toolchain and the script.
    - A test that starts reading another file or calling another tool needs that added there, or a later change to it could be missed. A file outside the project is named by its absolute path. A program the table leaves out always runs.
    - A failure is never kept, so a failing program runs again each time. `scripts/tests.py --fresh` runs everything. A library's documentation tests run every time.
    - Each pass keeps the coverage it counted, so `scripts/check cov` after `scripts/check test` runs nothing again.
    - It is the same file in each of our Rust projects, and parity holds them to it; the table is each project's own.
- CI keeps the dependencies' build and the passes between runs, so a run tests only what differs from one that passed.
- CI's Windows job builds `saga-window.exe` and opens it with the `saga` of the same commit inside WSL: `scripts/ci/windows.py` checks that a project is read, a change is seen, `saga window` and a second start join, nothing runs while nothing changes, and closing it leaves nothing running. The run keeps its screenshots.
- `scripts/dev/starter`, which `scripts/check test` ends with, copies `library/` as a user does, has `saga lint` read each chapter and runs its two scripts.

## Code style

Load the skill for each kind of change:

- `tools` for a command, flag or saga format setting.
- `test` for a test.
- `write-docs` for the README and the files in `docs/`.

## Releases

- The release workflow runs on each push to `main` and on a manual dispatch, and its release job runs only once the checks of `check.yaml` pass, so a run whose checks fail publishes nothing.
- The release job runs cadence, `go run github.com/whaaaley/cadence@v0.2.20 release`, which tags and publishes the release on the commit the checks ran on, numbered from the Conventional Commits since the newest `vX.Y.Z` tag: before 1.0.0 a `feat` or a breaking change raises the minor version and anything else the patch.
- The archive job builds both binaries with `SAGA_VERSION` set to the tag the release job made, so each prints that tag for `--version`, as `saga --version` states; `Cargo.toml` keeps its workspace version, and no commit bumps it.
- `scripts/ci/archive.sh` builds the archive in a Debian 12 container, so it runs wherever glibc is 2.36 or newer, then starts both binaries with `--version` in a clean Debian 12 and a clean Debian stable container, each holding only the libraries Install names, and fails before anything is uploaded when either does not start or prints another version.
- A second archive job builds `saga-window.exe` on Windows the same way and uploads `saga-window-windows-x86_64.zip`, which holds it beside the same four licenses.
- A tag is never moved or reused, and a rerun of a released commit prints the same tag and publishes nothing new, so the release workflow never cancels a run in progress, since a run cut short between the tag and the release would leave a tag with no release.
- Each commit message is checked by the `commit-msg` hook in `.hooks/`: one Conventional Commits subject line of at most 72 characters, with no `Co-Authored-By`, generated-by or session lines.
- The release job hands its tag to the archive job, which checks out that tag, builds and starts `saga` and `saga-window`, and uploads `saga-linux-x86_64.tar.gz` to the release, skipping an archive already uploaded and replacing one left half uploaded, so a rerun finishes the release and a binary and its release never name different tags.
