# Working on saga

saga is a Rust CLI, `crates/saga`, with an optional window, `crates/saga_window`, that holds a coding agent to one step at a time.
[README.md](README.md) introduces it to someone new, and the files in `docs/` are its contract: each states rules the code and the tests keep.

Before changing a behavior, read the file that states it, and change that file in the same commit:

| Read | Before you change |
| --- | --- |
| [docs/sagas.md](docs/sagas.md) | the saga format, a check, `needs`, the requests, or how an edit to a running saga is noticed |
| [docs/gates.md](docs/gates.md) | a gate, the brief a reviewer or builder is sent, its answer, or the agent log |
| [docs/config.md](docs/config.md) | a setting, a hook, a named agent, a feature switch, or where a file is looked for |
| [docs/commands.md](docs/commands.md) | a command, its output or exit code, or how stops, reviews, findings and ending work |
| [docs/window.md](docs/window.md) | anything the window draws, a dialog, a key, a notice, or the component preview |
| [docs/windows.md](docs/windows.md) | how the window runs on Windows, or how it reaches WSL |
| [docs/harness.md](docs/harness.md) | what a harness runs, or the Claude Code hooks |
| [docs/agent-interface.md](docs/agent-interface.md) | any line saga prints for an agent, since the tests hold each block to it byte for byte |
| [docs/architecture.md](docs/architecture.md) | how the crates and modules fit, or where a shared function goes |
| [docs/ci.md](docs/ci.md) | an exit code, or what `start`, `accept`, `go` or `status` does in a script with nobody at the window |
| [docs/setup.md](docs/setup.md) | a claim about what an agent tool confines |
| [docs/development.md](docs/development.md) | the checks, the code style, the project structure or a release; read it before your first change |

- `scripts/check lint`, `scripts/check test` and `scripts/check cov` are the checks, and all three must pass.
- Rules the user has settled are in `.canon/canon.toml`: `canon show <path>` prints the ones a file falls under, and `canon check` holds the files to them.
- `Bash(saga accept:*)` and `Bash(saga reject:*)` belong to the user: never run either on a real project.
- Each commit message is one Conventional Commits line of at most 72 characters.
