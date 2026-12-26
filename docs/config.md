# Configuration

Saga's config holds the commands saga calls, its hooks, and your settings.
This page has one to start from, then every setting, and how the global file and a project's file combine.

```toml
[saga]
hooks.read = "via claude --read-only"
```

That one line, in `~/.config/saga/config.toml`, is enough for most projects.

## Recommended config

This global config has a reviewer and a builder, each a [via](https://github.com/whaaaley/via) target:

```toml
[saga]
hooks.read = { name = "Claude", run = "via claude --read-only" }
hooks.write = { name = "Codex", run = "via codex --write" }
```

The names are what the window shows beside each review and build.
A project's `.saga/config.toml` overrides any of it, as [Where saga finds its config](#where-saga-finds-its-config) states.

The window's own settings go in the same global file, under `[saga-window]`. Pick the line for your sound player:

```toml
[saga-window]
sound_command = ["paplay"]                  # PulseAudio or PipeWire
sound_command = ["pw-play", "-"]            # PipeWire alone
sound_command = ["aplay", "-q"]             # ALSA
sound_command = ["afplay"]                  # a Mac, and the default there
```

The same table can open the window with its keyboard shortcuts shown:

```toml
shortcuts_on_start = true
```

## Every setting

In `[saga]`:

| Key | Holds |
| --- | --- |
| `hooks.read`, `hooks.write`, `hooks.issues` | the commands saga runs for you, as [Hooks](#hooks) states |
| `round_cap` | how many failures a step may have before it is stuck, as [The round cap](commands.md#the-round-cap) states |
| `kinds` | the project's chapter kinds and their colors, as [Chapter kinds](#chapter-kinds) states |
| `features` | optional features turned on or off, as [Features](#features) states |
| `approve_for_me` | whether the reviewer answers a `user_review` step first, as [Approve for me](gates.md#approve-for-me) states; global file only, top-level or in a `[project."<path>"]` table; `false` unless set |

In `[saga-window]`:

| Key | Holds | Default |
| --- | --- | --- |
| `sidebar` | whether the window shows the run log | `true` |
| `sound` | whether it plays sounds for the project | `true` |
| `sound_command` | the sound player; global file only | `["paplay"]`, on a Mac `["afplay"]` |
| `subpixel_text` | whether text is drawn with subpixel smoothing; global file only | `true` |
| `shortcuts_on_start` | whether the window opens with its shortcuts shown; global file only | `false` |

The window accepts nothing for you: only a `user_review` step asks. You answer it, or your reviewer does once you set `approve_for_me`.

## Where saga finds its config

Saga's settings belong to the person, not the project, so no committed file of a project holds them. They live in your home folder, as git's do in `~/.gitconfig`, or in the project's uncommitted `.saga/`.
One global file can hold them all, a project's own included:

```toml
[saga]
hooks.read = "via claude --read-only"
round_cap = 5

[saga-window]
sound_command = ["pw-play", "-"]

[project."~/work/tooling/canon".saga]
hooks.read = "via claude --read-only --model <other model>"

[project."~/work/clients/**".saga]
round_cap = 3
```

Saga reads two files and no others:

| File | Holds |
| --- | --- |
| `$XDG_CONFIG_HOME/saga/config.toml`, or `$HOME/.config/saga/config.toml` when that variable is unset | your defaults for every project in the top-level `[saga]` and `[saga-window]`, and one project's settings in each `[project."<path>"]` |
| the project's own `.saga/config.toml`, uncommitted with the rest of `.saga/` | the same `[saga]` and `[saga-window]` tables, which override the global file |

- It never walks up the folders above the project, and reads no `tools.config.json`.
- `<path>` is an absolute path or one starting `~/`, which names the user's home. It matches the project folder it names, or, ending `/**`, every project inside that folder.
- Every started saga of a project reads the same merged settings.
- A change to either file applies at the next command, needing no Accept. `saga status --inputs` lists both, each whether or not it exists, so the window watches each.
- After its `state:` line, `saga start` prints one `config: <path>` line per config file it read, the global file first, and one `found: <path>` line per saga or chapter file read from the global folder, so the run shows where its settings came from.
- Saga writes to a config file only in `saga init`, and only the reviewer you give it when none is set.
- The window's saved tabs sit beside the global file in `tabs.toml`, as [What it remembers](window.md#what-it-remembers) states, so `config.toml` holds only settings.

### How the places combine

Each setting takes its whole value from the most specific place that sets it. From least to most specific:

1. the global file's top-level tables;
2. each matching `[project."<path>"]` table, a longer path being more specific, and an exact path more specific than a `/**` one;
3. the project's `.saga/config.toml`.

- So a project setting only `round_cap` still runs the reviewer the global file names.
- `hooks` merges hook by hook.
  A project setting only `hooks.write` still runs the global `hooks.read` and `hooks.issues`.
- A `features` or `kinds` table is never merged inside: the most specific one counts whole.

`approve_for_me` in a project's `.saga/config.toml` exits 2 at any command reading the config with `approve_for_me in <path> belongs in the global config`, so the file an agent works beside never turns it on. A value other than `true` or `false` exits 2 with `approve_for_me in <path> takes true or false`.

### Where a command's script is looked for

- A command, `hooks.read`, `hooks.write` or `hooks.issues`, runs through `sh -c` in the project folder.
- A script it names by a relative path is run from the folder of the file that set the command: `$XDG_CONFIG_HOME/saga/` for the global file, top-level or a `[project]` table, and the project folder for `.saga/config.toml`.
- So `sh scripts/issues.sh` set globally runs `~/.config/saga/scripts/issues.sh` in every project, with no copy in any tree.
- A command named without a `/`, such as `via`, is looked up on `PATH`, as in any shell.

### Where a saga or chapter is looked for

- `saga start <name>` looks in the project's `sagas/` and `.saga/sagas/`, then in `$XDG_CONFIG_HOME/saga/sagas/`.
- An include looks for a chapter first, in the project's `chapters/` and `.saga/chapters/`, then in `$XDG_CONFIG_HOME/saga/chapters/`. When there is none, it looks for a saga as `saga start` does.
- The same name in both of the project's folders exits 2. The same name in the project and the global folder does not: the project's counts.
- A name found nowhere exits 2 naming every folder it looked in, as [`saga start`](commands.md#saga-start) states.

### When a file is wrong

Each of these exits 2 at any command reading the config, `<path>` naming the file it is in:

| What is wrong | It prints |
| --- | --- |
| the file is not valid TOML | `cannot read <path>: <reason>` |
| a `project` key is not a table of tables, or its path is neither absolute nor starts `~/` | `cannot read <path>: project.<key> is not an absolute or ~/ path` |
| `sound_command`, `subpixel_text` or `shortcuts_on_start` is anywhere but the global file's top level | `cannot read <path>: saga-window.<key> is allowed only in the top-level [saga-window] of <global path>` |
| any other key is in `[saga-window]` | `cannot read <path>: saga-window.<key> is not a saga-window setting` |
| `sidebar`, `sound`, `subpixel_text` or `shortcuts_on_start` is not `true` or `false` | `cannot read <path>: saga-window.<key> takes true or false` |
| `saga-window` is not a table | `cannot read <path>: saga-window is not a table` |

The last three settings of `[saga-window]` are global only, since which player a machine has, how its display draws text and whether the window greets them with its shortcuts are the person's.

## Hooks

A hook is a named point at which saga runs one project command from the saga config, as git and Claude Code hooks are:

```toml
[saga.hooks]
read = "via claude --read-only"
write = "via codex --write"
issues = "sh scripts/issues.sh"
```

| Hook | When saga runs it | It reads | It answers with |
| --- | --- | --- | --- |
| `read` | an agent review gate | the brief on standard input | [its verdict line](gates.md#the-answer) |
| `read`, once more | that review left findings it called `likely` | those findings on standard input, as claims to judge | [its `judged` line](gates.md#asking-the-reviewer-again), and no verdict |
| `write` | an agent builder gate | its brief on standard input | its edits to the working tree |
| `issues` | [`saga issues`](commands.md#saga-issues) | nothing | one issue per line |

- `read` may read files and answers.
  `write` may read and change them, and a command then checks the edits.
- Each hook is one command. The agent, the model and the effort are in it, and saga hands it over without reading it, so every reviewer and builder is treated alike.
- `read` and `write` also take a table with a `name`, as `read = { name = "Claude", run = "via claude --read-only" }`.
  The name stands wherever saga or the window says who reviewed or built, and counts before a [model the agent names](gates.md#the-model).
  A plain command replaces a table whole, its name included.
- A table with no `run` exits 2 with `cannot read <path>: saga.hooks.<key> has no run`.
  A blank `name` exits 2 with `cannot read <path>: saga.hooks.<key> has a name that is not a nonempty string`.
  The name `unknown` stands for no name, so it exits 2 with `cannot read <path>: saga.hooks.<key> has the name unknown, which stands for no name`.
  Any other key exits 2 with `cannot read <path>: saga.hooks.<key> holds <other>, and takes only name and run`.
- A hook set to anything else, a list included, exits 2 with `cannot read <path>: saga.hooks.<key> is not a command`.
- Set in the global file, `issues` runs `~/.config/saga/scripts/issues.sh`, one script for every project.
- A check's `run` is not a hook. Saga runs it as a step's check and judges it by its exit status and, when the step sets `output`, its standard output.
- `saga.hooks` that is not a table exits 2 at any command reading the saga config with `cannot read <path>: saga.hooks is not a table`, and a key in it other than these three with `cannot read <path>: saga.hooks.<key> is not a hook`.
- `agents`, `agent_review`, `agent_build` and `issues` directly in `[saga]` are no saga setting, refused as any unknown key is.

## Chapter kinds

A kind is one word for the sort of work a chapter is, such as `feature` or `bugfix`.
Any word will do, beside the chapter's `label`.
Give a word a color in the config, so a long list is quick to read:

```toml
[saga]
kinds = { feature = "green", bugfix = "red", design = "blue" }
```

```toml
[[step]]
label = "Search command"
kind = "feature"
saga = "feature"
```

- Each kind is a name of lowercase letters and dashes mapped to one of `blue`, `green`, `red`, `amber` or `muted`, the window's own colors.
  A word the config does not name is drawn `muted`.
- `saga status` prints a labeled chapter with a kind as `chapter <k> / <kind> <color>: <label>`. A kind changes nothing but how its chapter is headed.
- A kind with anything but lowercase letters and dashes exits 2 at any command with `entry <id> in <path> has kind "<word>", which is not lowercase letters and dashes`.
  A `kind` on an entry with no `label` exits 2 with `entry <id> in <path> has a kind but no label`.

## Features

`saga.features` turns each optional feature on or off:

```toml
[saga]
features = { builder = false }
```

- There is one, `builder`, the agent builder gate, on by default. On, a run hands an `agent_build` step to the `hooks.write` command. Off, the working agent writes the step itself and a run starts only its check, as on a `command_succeed` step.
- A saga written with `agent_build` steps therefore runs either way without an edit. With `builder` off such a step reads in `saga status` and the window as a command step does, its gate and its `hint:` and `next:` lines included, and a run needs no `hooks.write` command set.
- Each feature's code sits in its own module behind one switch point, so a feature turned off runs none of its code.
- A feature name saga does not know exits 2 at any command reading the saga config with `unknown feature <name> in <path>; known: builder`, and a value other than `true` or `false` with `feature <name> in <path> takes true or false`.

The window has two switches for each project, in `[saga-window]`, as `sidebar = true` and `sound = false`:

- `sidebar` off, `saga status --saga <name> --agent-output` prints the one line `sidebar off` and exits 0 without reading the agent log. The window shows that project's sagas with no sidebar and no toggle, and Ctrl+R does nothing.
- `sound` off, the window plays none of its four sounds for that project, its toasts, bells and tab colors staying. When one read finds events in several projects, the window plays one sound, the first in the order [Sounds](window.md#sounds) gives, among the projects whose sound is on.

`saga status --features` prints one line for each and for `approve_for_me`, in name order, `approve_for_me`, `builder`, `sidebar` and `sound`, each `<name> on` or `<name> off`, and exits 0:

- The window reads each project's flags from it rather than from the saga config, each time it reads that project, and keeps the flags last read when it exits 2.
- Saga reads and validates every window setting, so the window reads no config itself but `sound_command`, `subpixel_text` and `shortcuts_on_start`.
- When the saga config cannot be read, the command prints that refusal and exits 2. With any other flag beside `--features` it prints the usage and exits 2.
