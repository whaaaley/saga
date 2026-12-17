# Architecture

saga is one Cargo workspace of three crates, laid out as Zed lays out its own.

- `crates/saga` builds the `saga` CLI: every command, the saga file format, the state, the gates and the trust records, and the library `saga init` copies from `chapters/` and `sagas/`, which `build.rs` embeds.
- `crates/saga_window` builds `saga-window`, the window, on gpui, with its bundled fonts and icons from `assets/` and its sounds from its own `assets/sounds/`.
- `crates/saga_format` holds the two facts both binaries read about files on disk: where the project registry lives and which saga format version a saga file must declare.

The window never links the CLI's code.
It runs the `saga` executable beside its own, or the one on the PATH, reads what `saga list`, `status` and `current` print, and presses through `saga decide`, so it shows exactly what the CLI reports and holds no second reading of saga's state.
A change to what those commands print is a change to the window's contract, so both sides change in the same commit.

The window's crate alone depends on gpui, so `cargo install --path crates/saga` builds the CLI without compiling a UI framework.

`assets/`, `chapters/`, `sagas/`, `scripts/` and `docs/` stay at the repository root, since projects copy `scripts/review` and `scripts/build` by path and `saga init` copies the library from there.

## Shared code

A pure function moves into a shared module only once more than one place calls it; one with a single caller stays beside it, since a helper holding one caller's logic sends the reader elsewhere for nothing.
