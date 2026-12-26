# Architecture

How saga's code is divided, and where a new piece goes.

```text
crates/saga         the saga command
crates/saga_window  the window
crates/saga_format  what the two must agree on
crates/lib          what knows nothing of saga
```

Saga is one Cargo workspace of these four crates, laid out as Zed lays out its own.

- `crates/saga` builds the `saga` CLI: every command, the saga file format, the state, the gates and the requests the user answers.
- `crates/saga_window` builds `saga-window`, the window, and `saga-window-preview`, which draws each of its components in every state from the same modules. Both draw with gpui, with fonts and icons from `assets/` and sounds from the crate's own `assets/sounds/`.
- `crates/saga_format` holds what both programs must agree on: where the project registry lives, which saga format version a saga file must declare, how a file change is heard, how a start reaches the window already open, and the lines of `saga watch`.
- `crates/lib` holds code that would serve another program as it stands, as [Code that knows nothing of saga](#code-that-knows-nothing-of-saga) lists.

## The window and the CLI

The window never links the CLI's code. It runs the `saga` executable beside its own, or the one on the PATH, reads what `saga status` prints, and answers through `saga accept` and `saga reject`. So it shows exactly what the CLI reports and holds no second reading of saga's state.

A change to what those commands print is a change to the window's contract, so both sides change in the same commit.

The window's crate alone depends on gpui, so `cargo install --path crates/saga` builds the CLI without compiling a UI framework.

## Code that knows nothing of saga

Each module of `crates/lib` has one subject. None names a saga, a step or a file of saga's, and none depends on another crate of this workspace or on gpui, so the CLI still builds without a UI framework.

| Module | What it is for | What it leaves out |
| --- | --- | --- |
| `process` | telling one process from a later one with the same id, seeing that a child has exited, reaping it with the CPU time and memory it used, and stopping its group | which processes to keep track of, and where that is written down |
| `spawn` | running a shell command in a process group of its own, at once or only when released, and waiting for it within a time limit, after which all it started is stopped | what the command prints, and what its exit means |
| `local_time` | a moment as a local time and day, on Linux, a Mac and Windows, and the weekday and week of a day | other time zones, and reading a time from text |
| `folders` | telling when something in a folder changes, on Linux through inotify and on a Mac through FSEvents | which folders to watch, and what a change means |
| `counts` | a large number in short, such as `48k` or `1.8M` | units, and numbers below zero |

`process`, `spawn` and `folders` are for Linux and a Mac.
What differs between the two in `process` and `folders` stands in `linux.rs` and `mac.rs` in the folder of that name, which define the same functions, and a build compiles only its own.

Code moves here once it has a subject of its own and nothing of saga in it. `watcher.rs` stays in `crates/saga_format`, since it knows where saga keeps its agent logs.

## Linux, Mac and Windows

- `linux.rs` and `windows.rs` of the window's crate hold the code that differs between Windows and the rest.
  Both define the same functions, and a build compiles only its own platform's, as the module `system`.
- `linux.rs` serves a Mac too.
  The little that differs there, such as how a sound is played or a link opened, stands in `desktop/linux.rs` and `desktop/mac.rs`.
- `wsl.rs` holds the words sent to WSL and read back. It holds no Windows call, so its tests run on Linux.

## Folders at the root

`assets/`, `scripts/` and `docs/` stay at the repository root. `scripts/` holds only what saga runs on itself, `check`, `screens`, `ci/` and `dev/`. The reviewer and builder scripts live in the global config's `scripts/` folder.

## Shared code

A pure function moves into a shared module only once more than one place calls it. One with a single caller stays beside it, since a helper holding one caller's logic sends the reader elsewhere for nothing.
