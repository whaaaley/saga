# Configuration

saga's config names your reviewer and holds your settings.
This page has one to start from, then every setting, and how the global file and a project's file combine.

```toml
[saga]
hooks.review = "sh scripts/review claude"
```

That one line, in `~/.config/saga/config.toml`, is enough for most projects.

## Recommended config

This global config has a reviewer and a builder, each run through a script in `~/.config/saga/scripts/`, and a second reviewer under a name for when the first stops answering:

```toml
[saga]
hooks.review = "sh scripts/review"
hooks.build = "sh scripts/build --conversation <id>"

[saga.agents]
fallback = "sh scripts/review --model <other model>"
```

A project's `.saga/config.toml` overrides any of it, as [Where saga finds its config](#where-saga-finds-its-config) states.

The window's own settings go in the same global file, under `[saga-window]`. Pick the line for your sound player:

```toml
[saga-window]
sound_command = ["paplay"]                  # PulseAudio or PipeWire
sound_command = ["pw-play", "-"]            # PipeWire alone
sound_command = ["aplay", "-q"]             # ALSA
```

The window opens with its keyboard shortcuts shown until the same table turns that off:

```toml
shortcuts_on_start = false
```

## Every setting

In `[saga]`:

| Key | Holds |
| --- | --- |
| `hooks.review`, `hooks.build`, `hooks.issues` | the commands saga runs for you, as [Hooks](#hooks) states |
| `agents` | more reviewers and builders by name, as [Named agents](#named-agents) states |
| `round_cap` | how many failures a step may have before it stops for you, as [The round cap](commands.md#the-round-cap) states |
| `kinds` | the project's chapter kinds and their colors, as [Chapter kinds](#chapter-kinds) states |
| `features` | optional features turned on or off, as [Features](#features) states |

In `[saga-window]`:

| Key | Holds | Default |
| --- | --- | --- |
| `sidebar` | whether the window shows the run log | `true` |
| `sound` | whether it plays sounds for the project | `true` |
| `auto_accept` | which kinds of request it accepts for you, as [Accepting by itself](#accepting-by-itself) states | none |
| `sound_command` | the sound player; global file only | `["paplay"]` |
| `subpixel_text` | whether text is drawn with subpixel smoothing; global file only | `true` |
| `shortcuts_on_start` | whether the window opens with its shortcuts shown; global file only | `true` |

## Where saga finds its config

saga's settings belong to the person, not the project, so no committed file of a project holds them. They live in your home folder, as git's do in `~/.gitconfig`, or in the project's uncommitted `.saga/`.
One global file can hold them all, a project's own included:

```toml
[saga]
hooks.review = "sh scripts/review"
round_cap = 5

[saga-window]
sound_command = ["pw-play", "-"]

[project."~/work/tooling/canon".saga]
hooks.review = "sh scripts/review --model <other model>"

[project."~/work/clients/**".saga]
round_cap = 3
```

saga reads two files and no others:

| File | Holds |
| --- | --- |
| `$XDG_CONFIG_HOME/saga/config.toml`, or `$HOME/.config/saga/config.toml` when that variable is unset | your defaults for every project in the top-level `[saga]` and `[saga-window]`, and one project's settings in each `[project."<path>"]` |
| the project's own `.saga/config.toml`, uncommitted with the rest of `.saga/` | the same `[saga]` and `[saga-window]` tables, which override the global file |

- It never walks up the folders above the project, and reads no `tools.config.json`.
- `<path>` is an absolute path or one starting `~/`, which names the user's home. It matches the project folder it names, or, ending `/**`, every project inside that folder.
- Every started saga of a project reads the same merged settings, so a project runs any number of sagas under one config.
- A change to either file applies at the next command, needing no Accept. `saga status --inputs` lists both, each whether or not it exists, so the window watches each.
- After its `state:` line, `saga start` prints one `config: <path>` line per config file it read, the global file first, and one `found: <path>` line per saga or chapter file read from the global folder, so the run shows where its settings came from.
- saga writes into the project only: `saga init` writes only the project's `.saga/config.toml`, and never the global file.
- The window's saved tabs sit beside the global file in `tabs.toml`, as [What it remembers](window.md#what-it-remembers) states, so `config.toml` holds only settings.

### How the places combine

Each setting takes its whole value from the most specific place that sets it. From least to most specific:

1. the global file's top-level tables;
2. each matching `[project."<path>"]` table, a longer path being more specific, and an exact path more specific than a `/**` one;
3. the project's `.saga/config.toml`.

- So a project setting only `round_cap` still runs the reviewer the global file names.
- `hooks` merges hook by hook. A project setting only `hooks.build` still runs the global `hooks.review` and `hooks.issues`.
- An `agents`, `features`, `kinds` or `auto_accept` table is never merged inside: the most specific one counts whole.

### Where a command's script is looked for

- A command, `hooks.review`, `hooks.build`, `hooks.issues` or a `saga.agents` command, runs through `sh -c` in the project folder.
- A script it names by a relative path is run from the folder of the file that set the command: `$XDG_CONFIG_HOME/saga/` for the global file, top-level or a `[project]` table, and the project folder for `.saga/config.toml`.
- So `sh scripts/review` set globally runs `~/.config/saga/scripts/review` in every project, with no copy in any tree.
- A command named without a `/`, such as `via`, is looked up on `PATH`, as in any shell.

### Where a saga or chapter is looked for

- `saga start <name>` and every include look in the project first: `sagas/<name>.toml` and `.saga/sagas/` for a saga, `chapters/<name>.toml` and `.saga/chapters/` for a chapter. Then they look in `$XDG_CONFIG_HOME/saga/`.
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
review = "sh scripts/review"
build = "sh scripts/build --conversation <id>"
issues = "sh scripts/issues.sh"
```

| Hook | When saga runs it | It reads | It answers with |
| --- | --- | --- | --- |
| `review` | an agent review gate | the brief on standard input | [its verdict line](gates.md#the-answer) |
| `build` | an agent builder gate | its brief on standard input | its edits to the working tree |
| `issues` | [`saga issues`](commands.md#saga-issues) | nothing | one issue per line |

- `review` takes a command or a list of commands, each one reviewer, as [Several reviewers](gates.md#several-reviewers) states. `build` and `issues` take one command.
- Set in the global file, `issues` runs `~/.config/saga/scripts/issues.sh`, one script for every project.
- A check's `run` is not a hook. saga runs it as a step's check and judges it by its exit status and, when the step sets `output`, its standard output.
- `saga.hooks` that is not a table exits 2 at any command reading the saga config with `cannot read <path>: saga.hooks is not a table`, and a key in it other than these three with `cannot read <path>: saga.hooks.<key> is not a hook`.
- `agent_review`, `agent_build` and `issues` directly in `[saga]` are no saga setting, refused as any unknown key is.

## Named agents

You can name as many agents as you like in `saga.agents`, and a review or build step names the one it hands to:

```toml
[saga]
hooks.review = "sh scripts/review"

[saga.agents]
panel = ["sh scripts/review", "sh scripts/review --model <other model>"]
local = "sh scripts/build --conversation <id>"
```

```toml
[[step]]
goal = "Review the change"
check = { gate = "agent_review" }
agent = "panel"
```

- saga hardcodes no agent. The gate says what saga does with the agent's work, a verdict it parses or a check it runs after, and the name says which agent does it.
- A named agent reviews or builds exactly as `hooks.review` or `hooks.build` does, a list reviewing as an `agent_review` list does.
- A step naming no agent hands to `hooks.review` or `hooks.build`. A step naming one needs neither key set.
- A step's `agent` is part of the saga's hash, as [Noticing an edit](sagas.md#noticing-an-edit) states, so pointing a step at another agent is an edit `saga go` takes and records.
- The agent log and the sidebar name a run by its role, `builder` or `reviewer`, never by the agent's name.

What is refused, with exit 2:

| When | It prints |
| --- | --- |
| a name is not of lowercase letters, digits and dashes | `cannot read <path>: saga.agents.<name> is not a name of lowercase letters, digits and dashes` |
| a value is neither a nonblank string nor a list of them, or is an empty list | `cannot read <path>: saga.agents.<name> must name at least one command` |
| `agents` is not a table | `cannot read <path>: saga.agents is not a table` |
| a step's `agent` is not in `saga.agents` | `step <n> of <path> names agent <name>, which saga.agents in the saga config does not name` |
| an `agent_build` step names a list, since one check decides a build | `step <n> of <path> names agent <name>, a list, which only an agent_review step takes` |
| `agent` is on any other gate | `agent is allowed only on an agent_review or agent_build step, in <path>` |

## Chapter kinds

A kind marks what sort of work a chapter is, in a color, so a long list is quick to read. Name yours in the config, then use them beside a chapter's `label`:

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

- Each kind is a name of lowercase letters and dashes mapped to one of `blue`, `green`, `red`, `amber` or `muted`, the window's own colors. saga ships no kinds, so a project without `saga.kinds` has none.
- `saga status` prints a labeled chapter with a kind as `chapter <k> / <kind> <color>: <label>`. A kind changes nothing but how its chapter is headed.
- A kind the config does not name exits 2 at any command with `entry <id> in <path> has kind <name>, which saga.kinds in the saga config does not name`. A `kind` on an entry with no `label` exits 2 with `entry <id> in <path> has a kind but no label`.

## Features

`saga.features` turns each optional feature on or off:

```toml
[saga]
features = { builder = false }
```

- There is one, `builder`, the agent builder gate, on by default. On, a run hands an `agent_build` step to the `hooks.build` command. Off, the working agent writes the step itself and a run starts only its check, as on a `command_succeed` step.
- A saga written with `agent_build` steps therefore runs either way without an edit. With `builder` off such a step reads in `saga status` as a command step does, its `hint:` and `next:` lines included, and a run needs no `hooks.build` command set.
- Each feature's code sits in its own module behind one switch point, so a feature turned off runs none of its code.
- A feature name saga does not know exits 2 at any command reading the saga config with `unknown feature <name> in <path>; known: builder`, and a value other than `true` or `false` with `feature <name> in <path> takes true or false`.

The window has two switches for each project, in `[saga-window]`, as `sidebar = true` and `sound = false`:

- `sidebar` off, `saga status --saga <name> --agent-output` prints the one line `sidebar off` and exits 0 without reading the agent log. The window shows that project's sagas with no sidebar and no toggle, and Ctrl+R does nothing.
- `sound` off, the window plays none of its four sounds for that project, its toasts, bells and tab colors staying. When one read finds events in several projects, the window plays one sound, the first in the order [Sounds](window.md#sounds) gives, among the projects whose sound is on.

`saga status --features` prints one line for each, in name order, `builder`, `sidebar` and `sound`, each `<name> on` or `<name> off`, and exits 0:

- The window reads each project's flags from it rather than from the saga config, each time it reads that project, and keeps the flags last read when it exits 2.
- saga reads and validates every window setting, so the window reads no config itself but `sound_command`, `subpixel_text` and `shortcuts_on_start`.
- When the saga config cannot be read, the command prints that refusal and exits 2. With any other flag beside `--features` it prints the usage and exits 2.

### Accepting by itself

`auto_accept` tells the window which kinds of request to accept for you, from saga or any other tool:

```toml
[saga-window]
auto_accept = { "saga:begin" = "always", "other:changed" = "always" }
```

- `saga-window.auto_accept` maps each `<tool>:<kind>`, as a request file names its `tool` and `kind`, to `always` or `ask`. A kind left out reads `ask`.
- Any kind may be set, saga's own among them. Each question kind [Stops](commands.md#stops) lists is its own key, so `"saga:sign-off" = "always"` never passes an escalated review, which only `"saga:escalated"` does.

How the window uses it:

- It reads `saga status --auto-accept` each time it reads a project. That prints one line per key whose value is `always`, in key order, `<tool>:<kind> always`, leaving out every `ask` key, and exits 0, printing nothing when no key is `always`. Any other flag beside it exits 2 with the usage.
- For each request whose `<tool>:<kind>` that prints, it reads the list again just before the press, and presses nothing when the kind is no longer there.
- It runs `<tool> accept --id <id>` once, as the user's Accept would, one press at a time, opening no dialog for it, and writes the press to [the press stream](commands.md#the-press-stream) with the answer `auto-accept`.
- When that command exits non-zero, the window shows an error notice and leaves the request waiting with its buttons for the user. It does not accept that request by itself again until the request is replaced, and opens its dialog once if it still stands, since none has shown it yet. When the user's own press fails, no dialog opens again.

What is refused, with exit 2 at any command reading the saga config:

| When | It prints |
| --- | --- |
| a key is not two nonempty parts joined by one `:`, each only printable ASCII other than space and `:` | `cannot read <path>: saga-window.auto_accept key <key> is not <tool>:<kind>` |
| a value is neither `always` nor `ask` | `cannot read <path>: saga-window.auto_accept.<key> takes always or ask` |
| `auto_accept` is not a table | `cannot read <path>: saga-window.auto_accept is not a table` |
