# Configuration

The settings saga reads, the two files it reads them from, and the agents and features they name.

## Recommended config

A saga config to start from, in the global `~/.config/saga/config.toml`, the reviewer and builder each run through a script in `~/.config/saga/scripts/`, with a second reviewer under a name for when the first stops answering; a project's `.saga/config.toml` overrides any of it, as [Where saga finds its config](#where-saga-finds-its-config) states:

```toml
[saga]
hooks.review = "sh scripts/review"
hooks.build = "sh scripts/build --conversation <id>"

[saga.agents]
fallback = "sh scripts/review --model <other model>"
```

The global `config.toml` sets the sound player under its top-level `[saga-window]`, one of:

```toml
sound_command = ["paplay"]                  # PulseAudio or PipeWire
sound_command = ["pw-play", "-"]            # PipeWire alone
sound_command = ["aplay", "-q"]             # ALSA
```

The same table turns the window's subpixel text smoothing off, drawing every glyph grayscale, for a display whose colored fringes show:

```toml
subpixel_text = false
```

The window opens with its keyboard shortcuts dialog shown until the same table turns that off:

```toml
shortcuts_on_start = false
```

## Where saga finds its config

saga's settings are the person's, not the project's, so no file in a project's tree names them, as git keeps `~/.gitconfig` and ssh `~/.ssh/config`:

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

- saga reads two files and no others: the global `$XDG_CONFIG_HOME/saga/config.toml`, or `$HOME/.config/saga/config.toml` when that variable is unset, and the project's own `.saga/config.toml`, uncommitted with the rest of `.saga/`; it never walks up the folders above the project, and reads no `tools.config.json`.
- The global file's top-level `[saga]` and `[saga-window]` tables are the person's defaults for every project.
- Its `[project."<path>"]` tables hold one project's settings, each with its own `saga` and `saga-window` tables: `<path>` is an absolute path or one starting `~/`, which names the user's home, and matches the project folder it names, or, ending `/**`, every project inside that folder; several matching tables apply from the least specific to the most, a longer path being more specific and an exact path more specific than a `/**` one.
- The project's `.saga/config.toml` holds the same `[saga]` and `[saga-window]` tables, and overrides the global file.
- The tables merge setting by setting within `saga` and within `saga-window`, each setting taking its whole value from the most specific place that sets it, in this order from least to most: the global top-level tables, each matching `[project]` table, then `.saga/config.toml`; so a project setting only `round_cap` still runs the reviewer the global file names, while an `agents`, `features`, `kinds` or `auto_accept` table is never merged inside; `hooks` merges hook by hook, as Hooks states.
- Every started saga of a project reads the same merged settings, so a project runs any number of sagas under one config.
- A file that is not valid TOML exits 2 at any command reading the config with `cannot read <path>: <reason>`, `<path>` naming the file, and each table is refused as the settings sections state, each refusal naming the file it is in; a `project` key that is not a table of tables, or a `<path>` that is neither absolute nor starting `~/`, exits 2 with `cannot read <path>: project.<key> is not an absolute or ~/ path`.
- `sound_command`, `subpixel_text` and `shortcuts_on_start` sit only in the global file's top-level `[saga-window]`, since which player a machine has, how its display draws text and whether the window greets them with its shortcuts are the person's; anywhere else, a `[project]` table or a project's `.saga/config.toml`, any of them exits 2 at any command reading the saga config with `cannot read <path>: saga-window.<key> is allowed only in the top-level [saga-window] of <global path>`.
- A command, `hooks.review`, `hooks.issues` or a `saga.agents` command, runs through `sh -c` in the project folder; a script it names by a path relative to the folder of the file that set it, `$XDG_CONFIG_HOME/saga/` for the global file, top-level or a `[project]` table, and the project folder for `.saga/config.toml`, is run from that folder, so `sh scripts/review` set globally runs `~/.config/saga/scripts/review` in every project, with no copy in any tree.
- `saga start <name>` and every include look for `sagas/<name>.toml` and `chapters/<name>.toml` in the project first, `.saga/sagas/` included for a saga and `.saga/chapters/` for a chapter, then in `$XDG_CONFIG_HOME/saga/`; only the project's `sagas/` and `.saga/sagas/`, or `chapters/` and `.saga/chapters/`, holding the same name exit 2, and a name found nowhere exits 2 naming every folder it looked in, as `saga start` states.
- A change to either config file applies at the next command, needing no Accept; `saga status --inputs` lists both config files, each whether or not it exists, so the window watches each.
- After its `state:` line, `saga start` prints one `config: <path>` line per config file it read, the global file first, and one `found: <path>` line per saga or chapter file read from the global folder, so the run shows where its settings came from.
- The window's saved tabs sit beside the global file in `tabs.toml`, as Window states, so `config.toml` holds only settings.
- saga writes into the project only: `saga init` writes only the project's `.saga/config.toml`, and never writes the global file.

## Hooks

A hook is a named point at which saga runs one project command from the saga config, as git and Claude Code hooks are: `[saga.hooks]` holds `review`, the reviewer an agent review gate hands to, `build`, the builder an agent builder gate hands to, and `issues`, the backlog command `saga issues` runs.

```toml
[saga.hooks]
review = "sh scripts/review"
build = "sh scripts/build --conversation <id>"
issues = "sh scripts/issues.sh"
```

Set in the global `~/.config/saga/config.toml`, `issues` runs `~/.config/saga/scripts/issues.sh`, one script for every project, since a command set in the global config runs in the project folder with that script named by its path.

- saga defines each hook's point, its input and its output: `review` reads the brief on standard input and answers with its verdict line, `build` reads its brief and answers with its edits to the working tree, and `issues` reads nothing and prints one issue per line.
- A check's `run` is not a hook: saga runs it as a step's check and judges it by its exit status and, when the step sets `output`, its standard output.
- The hooks merge one by one, as settings do: each of `review`, `build` and `issues` takes its whole value from the most specific place that sets it, as [Where saga finds its config](#where-saga-finds-its-config) states, so a project setting only `hooks.build` still runs the global `hooks.review` and `hooks.issues`.
- `review` takes a command or a list of commands, each one reviewer, as the agent review gate states; `build` and `issues` take one command.
- `saga.hooks` that is not a table exits 2 at any command reading the saga config with `cannot read <path>: saga.hooks is not a table`, and a key in it other than `review`, `build` and `issues` with `cannot read <path>: saga.hooks.<key> is not a hook`.
- `agent_review`, `agent_build` and `issues` directly in `[saga]` are no saga setting, refused as any unknown key is.

## Named agents

saga hardcodes no agent: the user names as many agents as they like in `saga.agents`, and a review or build step names the one it hands to.

```toml
[saga]
hooks.review = "sh scripts/review"

[saga.agents]
panel = ["sh scripts/review", "sh scripts/review --model <other model>"]
local = "sh scripts/build --conversation <id>"
```

- `saga.agents` maps each name, of lowercase letters, digits and dashes, to a command or a list of commands, each read and refused as `hooks.review`'s is; a name of any other form exits 2 at any command reading the saga config with `cannot read <path>: saga.agents.<name> is not a name of lowercase letters, digits and dashes`, a value that is neither a nonblank string nor a list of them, or an empty list, with `cannot read <path>: saga.agents.<name> must name at least one command`, and an `agents` that is not a table with `cannot read <path>: saga.agents is not a table`.
- An `agent_review` or `agent_build` step names one beside its check, as `agent = "panel"`, the way it holds `brief`; the gate says what saga does with the agent's work, a verdict it parses or a check it runs after, and the name says which agent does it, so a named agent reviews or builds exactly as `hooks.review` or `hooks.build` does, a list reviewing as an `agent_review` list does.
- A step naming no agent hands to `saga.hooks.review` or `saga.hooks.build`, as before, while a step naming one needs neither key set.
- An `agent` that `saga.agents` does not name exits 2 at any command with `step <n> of <path> names agent <name>, which saga.agents in the saga config does not name`, and an `agent_build` step naming a list with `step <n> of <path> names agent <name>, a list, which only an agent_review step takes`, since one check decides a build, and `agent` on any other gate with `agent is allowed only on an agent_review or agent_build step, in <path>`.
- A step's `agent` is part of the saga's hash, as Noticing an edit states, so pointing a step at another agent is an edit `saga go` takes and records.
- The agent log and the sidebar name a run by its role, `builder` or `reviewer`, as before, never by the agent's name.

## Features

- `saga.kinds` in the saga config names the project's chapter kinds, as `kinds = { feature = "green", bugfix = "red", design = "blue" }` in `[saga]`, each a name of lowercase letters and dashes mapped to one of `blue`, `green`, `red`, `amber` or `muted`, the window's own colors; saga ships no kinds, so a project without `saga.kinds` has none.
- A top-level entry takes its kind as `kind = "<name>"` beside its `label`; a kind the saga config does not name exits 2 at any command with `entry <id> in <path> has kind <name>, which saga.kinds in the saga config does not name`, a `kind` on an entry with no `label` exits 2 with `entry <id> in <path> has a kind but no label`, and `saga status` prints a labeled chapter with a kind as `chapter <k> / <kind> <color>: <label>`, one without as before, so a kind changes nothing but how its chapter is headed.
- `saga.features` in the saga config turns each optional feature on or off outright, as `features = { builder = false }` in `[saga]`, and each feature's code sits in its own module behind one switch point, so a feature turned off runs none of its code.
- `builder`, on by default, turns on the agent builder gate: on, a run hands an `agent_build` step to the `hooks.build` command as above; off, the working agent writes the step itself and a run starts only its check, as on a `command_succeed` step, so a saga written with `agent_build` steps runs either way without an edit.
- With `builder` off, an `agent_build` step reads in `saga status` as a command step does, its `hint:` and `next:` lines included, and a run needs no `hooks.build` command set.
- A feature name saga does not know exits 2 at any command reading the saga config with `unknown feature <name> in <path>; known: builder`, and a value other than `true` or `false` with `feature <name> in <path> takes true or false`.
- The window's own settings sit in the `[saga-window]` table of the saga config, beside `[saga]`, as `sidebar = true` and `sound = false`, which saga reads and validates, so the window reads no config itself but the sound player, `sound_command`, its text smoothing, `subpixel_text`, and whether it opens with its shortcuts, `shortcuts_on_start`, all in the global file's top-level `[saga-window]`, as [Where saga finds its config](#where-saga-finds-its-config) states; a key there other than `sidebar`, `sound`, `auto_accept`, `sound_command`, `subpixel_text` and `shortcuts_on_start` exits 2 at any command reading the saga config with `cannot read <path>: saga-window.<key> is not a saga-window setting`, a `sidebar`, `sound`, `subpixel_text` or `shortcuts_on_start` value other than `true` or `false` with `cannot read <path>: saga-window.<key> takes true or false`, and a `saga-window` that is not a table with `cannot read <path>: saga-window is not a table`.
- `saga-window.sidebar`, on by default, turns on the window's agent output sidebar, its toggle and Ctrl+R; off, `saga status --saga <name> --agent-output` prints the one line `sidebar off` and exits 0 without reading the agent log, and the window shows that project's sagas with no sidebar, no toggle, and Ctrl+R doing nothing.
- `saga-window.sound`, on by default, turns on the window's four sounds for the project; off, the window plays none of them for that project, its toasts, bells and tab colors staying, and a poll hearing events in several projects plays the one sound the ranking picks among the projects whose sound is on.
- `saga status --features` prints one line per known feature and per-project window flag, in name order, `builder`, `sidebar` and `sound`, each `<name> on` or `<name> off`, and exits 0, the window reading each project's flags from it rather than from the saga config, each time it reads that project, and keeping the flags last read when it exits 2; a saga config refused as unreadable exits 2 with that refusal, and any other flag beside it exits 2 with the usage.
- `saga-window.auto_accept` maps request kinds of any tool to `always` or `ask`, each key `<tool>:<kind>` as a request file names its `tool` and `kind`, as `auto_accept = { "saga:begin" = "always", "other:changed" = "always" }` in `[saga-window]`, a kind left out reading `ask`; any kind may be set, saga's own among them, each question kind [Stops](commands.md#stops) lists being its own key, so `"saga:sign-off" = "always"` never passes an escalated review, which only `"saga:escalated"` does.
- A key that is not two nonempty parts joined by one `:`, each only printable ASCII other than space and `:`, exits 2 at any command reading the saga config with `cannot read <path>: saga-window.auto_accept key <key> is not <tool>:<kind>`, a value other than `always` or `ask` with `cannot read <path>: saga-window.auto_accept.<key> takes always or ask`, and an `auto_accept` that is not a table with `cannot read <path>: saga-window.auto_accept is not a table`.
- `saga status --auto-accept` prints one line per key of the `auto_accept` map whose value is `always`, in key order, `<tool>:<kind> always`, leaving out every `ask` key, and exits 0, printing nothing when no key is `always`; a saga config the refusals above name exits 2 as at every command, and any other flag beside it exits 2 with the usage.
- The window reads `saga status --auto-accept` each time it reads a project and, for each request it reads whose `<tool>:<kind>` that prints, reads `saga status --auto-accept` again just before the press, pressing nothing when the kind is no longer listed, and runs `<tool> accept --id <id>` once, as the user's Accept would, one press at a time, opening no dialog for it, and appends the press to the press stream with the answer `auto-accept`; a press that exits non-zero shows its failed toast and leaves the request waiting with its buttons for the user, never pressed again until it is replaced, and opens its dialog once if it still stands, since no dialog has shown it yet; a failed press of the user's own opens none again, as [Window](window.md#window) states.
