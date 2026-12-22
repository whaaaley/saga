# Architecture

saga is one Cargo workspace of three crates, laid out as Zed lays out its own.

- `crates/saga` builds the `saga` CLI: every command, the saga file format, the state, the gates and the requests the user answers.
- `crates/saga_window` builds `saga-window`, the window, and `saga-window-preview`, which draws each of its components in every state from the same modules, on gpui, with its bundled fonts and icons from `assets/` and its sounds from its own `assets/sounds/`.
- `crates/saga_format` holds the two facts both binaries read about files on disk: where the project registry lives and which saga format version a saga file must declare.

The window never links the CLI's code.
It runs the `saga` executable beside its own, or the one on the PATH, reads what `saga status` prints, and answers through `saga accept` and `saga reject`, so it shows exactly what the CLI reports and holds no second reading of saga's state.
A change to what those commands print is a change to the window's contract, so both sides change in the same commit.

The window's crate alone depends on gpui, so `cargo install --path crates/saga` builds the CLI without compiling a UI framework.

`assets/`, `scripts/` and `docs/` stay at the repository root; `scripts/` holds only what saga runs on itself, `check`, `screens`, `ci/` and `dev/`, while the reviewer and builder scripts live in the global config's `scripts/` folder.

## Shared code

A pure function moves into a shared module only once more than one place calls it; one with a single caller stays beside it, since a helper holding one caller's logic sends the reader elsewhere for nothing.
