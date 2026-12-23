# Architecture

How saga's code is divided, and where a new piece goes.

```text
crates/saga         the saga command
crates/saga_window  the window
crates/saga_format  what the two must agree on
```

saga is one Cargo workspace of these three crates, laid out as Zed lays out its own.

- `crates/saga` builds the `saga` CLI: every command, the saga file format, the state, the gates and the requests the user answers.
- `crates/saga_window` builds `saga-window`, the window, and `saga-window-preview`, which draws each of its components in every state from the same modules. Both draw with gpui, with fonts and icons from `assets/` and sounds from the crate's own `assets/sounds/`.
- `crates/saga_format` holds what both programs must agree on: where the project registry lives, which saga format version a saga file must declare, how a file change is heard, how a start reaches the window already open, and the lines of `saga watch`.

## The window and the CLI

The window never links the CLI's code. It runs the `saga` executable beside its own, or the one on the PATH, reads what `saga status` prints, and answers through `saga accept` and `saga reject`. So it shows exactly what the CLI reports and holds no second reading of saga's state.

A change to what those commands print is a change to the window's contract, so both sides change in the same commit.

The window's crate alone depends on gpui, so `cargo install --path crates/saga` builds the CLI without compiling a UI framework.

## Linux and Windows

- `linux.rs` and `windows.rs` of the window's crate hold the code that differs between the two. Both define the same functions, and a build compiles only its own platform's, as the module `system`.
- `wsl.rs` holds the words sent to WSL and read back. It holds no Windows call, so its tests run on Linux.

## Folders at the root

`assets/`, `scripts/` and `docs/` stay at the repository root. `scripts/` holds only what saga runs on itself, `check`, `screens`, `ci/` and `dev/`. The reviewer and builder scripts live in the global config's `scripts/` folder.

## Shared code

A pure function moves into a shared module only once more than one place calls it. One with a single caller stays beside it, since a helper holding one caller's logic sends the reader elsewhere for nothing.
