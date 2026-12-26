# The window

`saga-window` shows your sagas as your agents work them, and it is where you answer a question a saga asks you.

Open it from a project's folder:

```sh
saga window
```

The first part of this page is a guide to using it.
The [Reference](#reference) after it holds the exact rules, for someone changing the window.

## Window

### Open it

| Command | Shows |
| --- | --- |
| `saga window` | the sagas of the project in the current folder |
| `saga window <project>...` | the sagas of each project named |
| `saga window -C <project>` | the same, written the way `git -C` takes a folder |
| `saga window --all` | every saga you have started on this machine |
| `saga window -a <project>...` | each project named, added to the window you used last |

Opening the same projects again brings no second window: the one already open takes the request.

On Wayland, the window opens once the desktop has said which keyboard layout is in use. When it has not yet, which is rare, the window opens at your next key press.

### What you see

Along the top, across the whole window, are `Log` and a **tab** for each started saga. Under its name a tab says [who works on it](#who-works-on-a-saga), such as `Working on step 12, 2m ago`.

The window opens on **the log**: what happened in every saga it reads, newest first. Click a line to go to that step, or a tab to see its saga. `Log` brings the log back.

A saga's tab shows:

- **A header** with the saga's name, how many steps have passed, and a progress bar with one segment for each chapter.
- **The step list**, each step under its chapter with an icon for how it stands and the gate it waits behind.
- **A band** under the list, with the active step's check and what comes next.
- **The run log** at the right: what the reviewer, the builder and each check print, as they print it.
- **Issues** at the left: your tracker's backlog, when the project's config sets [`saga.hooks.issues`](config.md#hooks).
- **A status bar** at the bottom, with who works on the saga and the last thing that happened. The button at its left end hides or shows the issues, and the one at its right end the run log.

Click an earlier step to read what its checks and reviews printed. Click the active step to go back to the live log.

### Answer a question

When a saga needs you, the log shows an amber line for it and its tab pulses. Click either one, and a dialog opens with the question and two buttons, such as Accept and Reject. If its tab already shows, the dialog opens by itself.

1. Look at the work. Pictures the step made are shown in the dialog, and a click opens one larger.
2. Press Accept to go on, or Reject to hand the step back to the agent.
3. After a Reject, tell your agent in the chat what to change. The window has no text field.

Esc closes the dialog without answering. The question keeps its buttons in the step's row, and Ctrl+Enter opens the dialog again.

### Keyboard

| Keys | What they do |
| --- | --- |
| Ctrl+? | list these shortcuts |
| Ctrl+Enter | open the dialog for what waits on you |
| Tab, Shift+Tab | move between buttons |
| Enter | press the button in focus |
| Esc | close a dialog |
| Up or K, Down or J | select the step above or below that ran |
| Ctrl+G | go to the active step |
| Ctrl+J | go to the newest line of the run log |
| Space, Shift+Space, PageDown, PageUp | scroll the list |
| Ctrl+H, Ctrl+L, Ctrl+PageUp, Ctrl+PageDown | show the tab to the left or right |
| Ctrl+Shift and one of those four | move the shown tab |
| Ctrl+1, Ctrl+9 | show the first or last tab |
| Ctrl+W | close the shown tab |
| Ctrl+P | switch to any saga in progress |
| Ctrl+B, Ctrl+R | hide or show the issues, or the run log |

### Settings

These go in the global `config.toml`, under `[saga-window]`. The window reads them once, as it opens.

| Key | Default | What it does |
| --- | --- | --- |
| `sound_command` | `["paplay"]`, on a Mac `["afplay"]` | the program that plays the window's sounds |
| `subpixel_text` | `true` | `false` draws text in grayscale |
| `shortcuts_on_start` | `false` | `true` opens the window with the list of shortcuts shown |

## Reference

The rest of this page states what the window does exactly, one rule to a line.
A name in capitals, such as `WATCH_SETTLE`, is a constant in the file the rule names.
A picture named `.saga/design/<name>.png` is the design that part was built to.

### Which projects a window shows

- `saga window [<project>...]`, or `saga-window` directly, shows the sagas running in each project. Each path is resolved from the current directory, and none means the current directory.
- A window shows the projects it was opened on, those [added to it](#adding-to-the-window-used-last) and no others, however many other projects run sagas.
- `-C <dir>` is the same as giving `<dir>` bare, and may repeat. A `-C` without its folder exits 2 with the usage.
- `--all` opens the one window for every project the registry lists, beside any given.
- It leaves out a listed project in a temporary folder, so that a test or a demo gets no tab: one under the system's own, `$TMPDIR` or `/tmp`, or in any folder named `tmp`. Naming such a project still shows it. A registry that is itself in a temporary folder shows all it lists.
- `saga window` runs the `saga-window` beside the `saga` executable, or else the one on the PATH, and exits as it does. When neither runs it exits 2 and prints one line on standard error: `saga: saga-window not found; install it with cargo install --path crates/saga_window`.
- With no window to join and neither `WAYLAND_DISPLAY` nor `DISPLAY` set, as over SSH, `saga-window` prints `no display to open a window on: WAYLAND_DISPLAY and DISPLAY are not set` and exits 2. It never listens on a socket unseen.
- The window checks its arguments before it opens, so a project that is not a directory prints a usage message and exits 2 with no display needed.

### One window for the same projects

- After checking every project, `saga-window` resolves each to an absolute path and sends them to the window already listening on its socket, then exits 0 without opening another. They go all at once, each ended by a NUL byte, which no path can hold.
- The sockets are in the folder `$XDG_RUNTIME_DIR` names.
  A Mac sets no such variable, so there `$TMPDIR` names the folder when it is unset: macOS gives each user one that nobody else can read.
- The `--all` window listens on `saga-window.sock` in that folder.
  Any other listens on `saga-window-<hash>.sock`.
- `<hash>` is sixteen hex digits of FNV-1a over the sorted absolute project paths, each ended by a NUL byte. The same projects in any order reach the same window, while another repository's window opens beside it.
- The window answers each request with one byte once its projects joined the list, and `saga-window` exits 0 only on that answer.
- A request closed unanswered or refused, as by a window restarting onto a new build, is sent again until `RESEND_FOR`, in `crates/saga_format/src/sockets.rs`, passes. No project sent during a restart is lost.
- The running window adds each sent project it does not already watch, with a tab for each started saga in it, and skips one it watches. Running `saga window` from several agents fills one window.
- `saga-window` opens a window only when none answers, and that window then listens on the socket.
- A socket left by a crashed window refuses the connection, so the new window removes it and listens in its place. It holds the lock file `saga-window.lock` beside the socket meanwhile, so two windows starting together never both listen.
- Any other file at the socket's path is left alone, and `saga-window` prints why and exits 2.
- Sharing holds within one such folder, so each user's session has its own window.
  With no folder named, by `$XDG_RUNTIME_DIR` or on a Mac by `$TMPDIR` either, every run opens its own window and listens on nothing, since no other folder holds the socket safely.

### Adding to the window used last

- `saga window -a [<project>...]` sends its projects to the window that had the keyboard focus last, whichever projects that window was opened on. No project named means the current directory. It exits 0 once the window has added them.
- The window shows the tab of the first project sent that has one, opening the tab again when you had closed it. When none has a started saga, the view stays as it is, and a tab comes once a saga starts there.
- The window is not brought to the front: a program on Wayland can't raise another program's window.
- A project the window already watches is not added twice.
- An added project stays until the window closes, also when the window restarts onto a new build. It then listens on the socket it had before, passed to the new build as `--socket <path>`, so `saga window` in the project it was opened on still finds it.
- Every window dates the lock file beside its socket when it starts to listen and each time it gets the focus.
  `-a` tries the sockets in that folder from the newest date to the oldest, and one a closed window left refuses at once.
- With no window to answer, `-a` opens one on its projects, as `saga window` does without it.
- `-C <dir>` names a project beside `-a` as it does without it.
- `-a` beside `--all`, `--tab`, `--show` or `--preview` exits 2 with the usage.
- To the [window on Windows](windows.md), `saga window -a` sends its projects as `saga window` does, and the view there stays as it is.

### The registry behind `--all`

- The registry is `$XDG_STATE_HOME/saga/projects`, or `$HOME/.local/state/saga/projects` when that variable is unset. It lists absolute project folders, each ended by a NUL byte.
- Every `saga` command that finds a started saga in its project adds the project when it is not listed, whatever the command's own outcome: `start` once it has written the state, and every other command once it has read one. Sagas started before the registry existed join on the next command run there.
- Adding a project takes the lock `projects.lock` beside the registry and drops listed projects whose `.saga/state` folder is gone. It replaces the file whole, through a temporary file renamed over it, so the window never reads a half-written list.
- A failure to update the registry adds one line to stderr starting `warning: `, after anything the command prints there itself. The command's own output and exit code stay the same. With neither `$XDG_STATE_HOME` nor `$HOME` set there is no registry, and nothing is added.
- The `--all` window reads the registry whenever its folder changes, and shows its projects beside those it was given or sent. A saga started in another project appears as soon as it is registered.
- It watches each listed project, and reads those whose `.saga/state` folder holds a started saga. It keeps the `.saga/` watches of the rest, so a saga started again there shows on that write.
- A listed project with no started saga left shows no tab, as after its last saga ends or its checkout is deleted. Its requests still show in the requests strip.
- A window without `--all` reads no registry, and no window ever writes it.

### When it reads a project

- It reads a project when the project joins and whenever a file it watches for that project changes; with nothing changing it runs no command at all, apart from the one below.
- While a saga stands at `agent` or `held`, the window runs `saga status --worked` in its project as the saga gets there and once each `WORKED_STEP`, in `crates/saga_window/src/glance.rs`, since an agent's edits change no file the window watches.
- A read runs `saga status --list` in the project, then `saga status --steps --saga <name>` and `saga status --saga <name>` for each saga listed. It runs off the window's own thread, and the window draws what they print.
- Several projects are each read on a thread of their own at once. Each project's tabs are drawn as soon as its own read ends, so a slow project never holds back another's.

It watches through one inotify descriptor, or on a Mac through one FSEvents stream for each folder, all of them read by one thread:

- for each project, `.saga/`, `.saga/state/`, `.saga/history/` and `.saga/agents/`;
- for each project, its unlock folder, where saga and other tools put their requests to the user, as [Requests](sagas.md#requests) states;
- for each saga listed, every path `saga status --saga <name> --inputs` prints, each through a watch on its folder that notes only that file's name;
- for the window, the registry's folder, and the folder holding the window's own executable.

How a change becomes a read:

- Changes are gathered for `WATCH_SETTLE`, in `crates/saga_format/src/watcher.rs`, so one command's several writes cause one read.
- A read never waits longer than `WATCH_SETTLE_LIMIT`, in the same file, after the first change. A gate that prints without pause therefore streams into the run log as it prints.
- Only the projects whose watched files changed are read. A kernel queue overflow reads every project.
- A watched folder that does not exist yet is watched through its nearest existing parent. One deleted, renamed or replaced falls back to that parent until it appears again.
- Each new watch is followed by one read of its project, so a change made while the watch was missing is never lost.
- A folder whose watch cannot be placed, as when the user's inotify watches run out, adds one line to stderr starting `warning: ` that names it. Every project reading that folder is then read every `UNWATCHED_REREAD`, in the same file, with the watch retried each time.
- The window reruns `--inputs` for a saga each time it reads that saga. A list it exits 0 after replaces the saga's input watches. A list it exits 2 after adds watches and keeps the earlier ones.
- So a file a saga newly includes is watched from the read that first sees the include, and a missing include is read once it is created.

### What it reads from saga

The window draws only what the CLI reports. It reads no saga's state or file itself, beyond each started saga's declared version and its history log.
It parses only these lines:

- `saga status --list`: one line per saga, its name, a space, `running`, `agent`, `user`, `paused`, `held` or `complete`, a space, and `run <id>`.
- `saga status --worked`: a line for each saga at `agent` or `held`, as [`--worked`](commands.md#--worked) states.
- `saga status --saga <name>`: the saga's short block, as [`saga status`](commands.md#saga-status) states, its first line, then its `running: `, `stop: `, `id: `, indented detail, `rejected: `, `prompt: `, `check: `, `finding: ` and `next: ` lines, or the single line `<Name>: complete`. It passes over the block's `skipped: ` and `second opinion failed: ` lines, since it draws both from `--steps`. A line indented two spaces right after `prompt: ` is a further line of the prompt.
- `saga status --days`: what the project's sagas have done and when, as [`--days`](commands.md#--days) states.
- `saga status --steps --saga <name>`: a first line holding the saga's name, then the lines below, then `complete` once the saga is complete.
  - Each step is two spaces, its label `passed`, `active`, `locked` or `skipped` padded to seven characters, a space, `<n>. ` and its title, ending ` (round <k>)` or ` (<k> rounds)`.
  - The fix, `stop` and `asks` lines come under the active step, and `    reason   <reason>` under a skipped one.
  - Each labeled chapter's steps are preceded by an unindented `chapter <k>: <label>` line, or `chapter <k> / <kind> <color>: <label>` for a chapter with a kind.
  - Each milestone's chapters are preceded by an unindented `milestone <k>: <label>` line.

The window reads no other tool's decided records, state folders or names.
It knows another tool only by the requests it files and the `accept` and `reject` commands each press runs, so a tool the user adds needs no change to the window.

### Commands that exist for the window

These flags of `saga status` print what the window draws from.

`saga status --saga <name> --inputs` prints each absolute path the saga reads, one per line:

- The order is the saga file, each included chapter file in splice order, the global config, then the project's `.saga/config.toml`.
- It exits 0 once every file spliced. A missing or invalid include is still listed, and then it exits 2 with the splice error, so a watcher can watch the file that is not there yet.

`saga status --saga <name> --agent-output` prints the saga's agent log as it stands:

- First comes the latest run's head line, `<agent> step <n>: <title>`, `<agent>` being `builder`, `reviewer` or `check`.
- Then comes `running <started>` while that run goes on, or `ended <started> <ended> <outcome>` once it is over, each time in epoch milliseconds. The outcome is as the run's record holds it.
- The outcome is left off when saga recorded none. That is a run whose saga command died, which ended at its log's last write.
- Then comes every line the agent printed. It exits 0.
- With no builder, reviewer or check run of the current run yet, it prints nothing and exits 0. With no saga of that name started it exits 2 as `status` does.

`saga status --saga <name> --agent-output --step <n>` prints step `<n>`'s kept runs in the same format and exits 0:

- It prints nothing for a step with no kept run, as one that ran before saga kept each step's runs.
- An `<n>` that names no step of the saga exits 2 with `no step <n> in <saga>`.
- Saga keeps each step's runs apart in `.saga/agents/<saga>/<entry>-<place>.log`, the step's entry id and its place in that entry. A further run of the step is appended, as the saga's log appends one.
- A step's runs therefore outlive the next step's run and a restart, and follow the step when steps are added or moved. `end` removes them with the saga's state.

`saga status --saga <name> --events-after <run>:<seq>` prints each event of run `<run>` numbered above `<seq>`:

- It prints one per line as `<seq> <epoch milliseconds> <event>`, in order, and exits as `saga status` does. `<run>:0` prints the whole run's events.
- A `<run>` that is not the saga's current run prints no event and exits 2 with `<name> was restarted since run <run>; it acts on no other run`.

### The history log

Each command records the events it causes in `.saga/history/<name>.log`, one line per event, `<run> <seq> <epoch milliseconds> <event>`.
`<run>` is the run id `saga status --list` prints, `<seq>` counts the run's events from 1, and any newline in the event is written as a space.

| Event | Written by |
| --- | --- |
| `Step <n> passed: <title>` | a run, or the user's Accept, for the step it passes. It ends ` (approved for the user)` when the reviewer approved a user gate, as [Approve for me](gates.md#approve-for-me) states |
| `Step <n> skipped: <title>: <reason>` | a run whose [`when`](sagas.md#when) had nothing to list, one for each step it skips |
| `Step <n> waits for the user: sign-off: <title>` | a run stopping at a `user_review` step for the user, once, also when an edit or a changed setting left the step to them. With `approve_for_me` set it is written when the reviewer leaves the step to the user, so nothing sounds or asks while the reviewer works |
| `Step <n> is stuck: <why>` | a review that escalates or gives no answer, or the round cap |
| `Review rejected on step <n>: <findings>` | an agent review gate's `reject` |
| `Rejected by the user on step <n>: <reason>` | the user's reject |
| `Check failed on step <n>: <reason>` | each failed check a run starts, a fix's and a `when` that fails included, `<reason>` as its stop gives it. For a command that exits with a failure it is the last line the command printed, or the command itself when it printed nothing, then the exit status, as `` `test -s notes.md` (exit status: 1, expected 0) ``. For a check that printed other output it is both outputs, as `expected output hello, got helo` |
| `Run ended on step <n>: <agent> <outcome> <duration ms> <lines> <new> <cached> <output> <calls> <cpu ms> <memory KiB>` | each builder, reviewer or check run as it ends, with the [tokens](gates.md#token-counts) it reported and [what its check used](commands.md#what-a-check-used), each 0 when there is none |
| `Chapter <k> passed: <label>` | the command that leaves every step of labeled chapter `<k>` passed or skipped, at least one of them passed |
| `Chapter <k> skipped: <label>` | the command that leaves every step of it skipped |
| `Milestone <k> passed: <label>` | the command that passes milestone `<k>`'s last entry, unless all its steps were skipped |
| `Findings answered on step <n>` | the `saga go` that closes the open findings of step `<n>`'s live round |
| `Paused at step <n>` | `saga stop`, once the pause takes hold |
| `Stopped by the user at step <n>` | `saga stop --hold`, once the stop takes hold |
| `Resumed at step <n>` | the `saga go` that lifts the pause, or a `saga resume` |
| `Went on to step <m> while step <n> waits for the user` | a run [going on past a question](sagas.md#going-on-past-a-question) |
| `Answered by the user: accepted step <n>` or `rejected step <n>: <reason>` | an answer to such a question, kept until the entry that went on has ended |
| `Saga complete` | any command that completes the saga |
| `Saga restarted: <name>` | any `start` that replaces a started saga of that name: `--force` over one not complete, or a plain `start` over a complete one |

- One command writes its events in this order: a rejected line before the `waits for the user` line of the same outcome; `Step <n> passed` or `skipped`, then `Chapter <k> passed` or `skipped`, then `Milestone <k> passed`, then `Saga complete`.
- In a `Run ended` line, `<agent>` and `<outcome>` are as the `run:` lines in the agent log name them, `<duration ms>` runs from the start to the end, and `<lines>` is how many lines the run printed. A run's numbers therefore outlast the agent log, which empties at the next step's run.
- A saga reopened on reading, as when steps are appended to a complete saga, writes no event, since reading never saves the state and so could not log it once.
- Only the command that caused an event records it, under the state lock. It numbers each event and keeps it in the same write as the state it caused, then appends it to the history, and clears it from the state in its next write.
- A command cut off between the two leaves the event in the state. The next command that takes the lock appends it once, never twice.
- Before appending, a command drops a last history line left without its newline, as an append cut off partway leaves. It appends only the run's events numbered above its last complete line, so a broken tail never hides or doubles an event.
- A failure to append adds one line to stderr starting `warning: `, after anything the command prints there itself. The command's own output, state and exit code stay the same, and the event stays in the state for the next command to append.
- `end` moves the saga's history away with its state, so a saga started again under the same name begins with none.

### The first read

- The window's first read since it opened counts reads, not projects. Each project's `saga status --list` is one read, and so is the first `saga status --steps` of each saga it lists, started as that list lands, so the total grows as lists land.
- A read that fails, exits 2 or times out counts as done, so no refusal leaves the count short. Its refusal shows as at any other time.
- While any of these reads still runs and there is nothing to draw, on the log no line and on a tab no tab, the window's body shows a centered bar. It is 240 pixels wide and 4 high on the palette's `LINE` track, filled in `BLUE` to the share of reads done, with `reading <k> of <n>` in the muted color under it. `<k>` is the reads done and `<n>` those started so far. `.saga/design/loading-progress.png` draws it on its left.
- The first line replaces the bar on the log. On a tab, the first tab of any kind does, as soon as its project's reads land: a usable saga, or a problem tab showing a refusal or a missing saga.
- Once every read is done and the log still has no line, it says why, as [When something is missing](#when-something-is-missing) states, or `nothing has happened yet` when nothing went wrong.
- Once a tab is drawn, nothing says that other projects are still being read: each tab simply appears. A later read of a changed project shows nothing either.

### The log

The window opens on the log, one list of what happened in every saga it reads, as `.saga/design/log-view.png` draws. Every sound has its line there.

Getting there and back:

- `Log` comes first in the tab bar, with a thin line between it and the tabs. It is drawn as a tab is: filled while the log shows, with no fill while it doesn't, and with a color of its own at no time.
- A click on `Log` shows the log. A click on it while the log shows goes back to the tab shown last, or to the first tab when none was. With no tab it stays on the log.
- A click on a tab, a key that shows a tab and the switcher each leave the log for that tab. Ctrl+H and Ctrl+L go to the left and right of the tab shown last.
- While the log shows, no tab is lit and none counts as shown. The header, step list, band, status bar with its two sidebar buttons, and both sidebars are hidden.
- The keys that act on the shown tab do nothing on the log. Those that scroll the list scroll the log.
- The requests strip stays at the log's foot, since it holds requests from every project.
- A window opened with `--tab` or `--preview` opens on that tab. One that restarts onto a new build opens on the log.

What gets a line:

| Event | Its text | Its mark |
| --- | --- | --- |
| `Step <n> passed` | the step's title, and ` (approved for the user)` when the reviewer answered a user gate | green check |
| `Chapter <k> passed`, `Milestone <k> passed` | the label, in bold | green disc with a check |
| `Step <n> skipped` | `Skipped: `, the step's title and the reason, muted | muted skip icon |
| `Saga complete` | `Saga complete`, in bold | green disc with a check |
| `Review rejected on step <n>` | `Review found something: ` and the first finding, without its number | red arrow back |
| `Findings answered on step <n>` | `Fixed what the review found` | blue arrow forward |
| `Step <n> waits for the user` | `Waits for you: ` and the step's title, in amber | amber clock |
| `Step <n> is stuck` | `Stuck: ` and why, in amber | amber clock |

- No other event has a line. A stuck step and a skipped one have no sound.
- Every saga the window reads is in the log, closed tabs and projects with their sound off included. A saga's events from before the window opened are listed too.
- A saga that is ended or started again keeps the lines the window has read until the window closes.
- The newest line is on top. Lines of the same moment in one saga keep their order, the later one on top.

How a line reads:

- It holds the time as `10:34:25`, the mark, the saga's name up to its first `: `, and the text.
- The text ends at its first sentence. What is still too long for the window fades out.
- Each hour's lines stand under a heading, `10:00`, with `<n> chapters, <m> steps` at its right for what passed in that hour. On an earlier day the heading reads `Dec 23, 10:00`.
- The top reads `Log`, and at its right `today: <n> chapters, <m> steps done`. Milestones are not counted. One is written `1 chapter` or `1 step`.
- New lines come in on top. A log scrolled down keeps the lines it shows where they are.

The list begins with [the grid of days](#the-grid-of-days), which scrolls away with it.

A click on a line:

- It shows that saga's tab, opening it again when it was closed, with the line's step in view. A chapter's or milestone's line goes to its last step, and `Saga complete` to the saga's last step.
- A hovered line lights its surface from the window's left edge to its right edge, at every size, to show it takes the click. The whole lit strip takes it. A line of a saga that is no longer started does neither.

In a window under 720 pixels wide each entry takes two lines, with the time, mark and saga's name on the first and the text at full width on the second. The side margins shrink too.

### The grid of days

At the top of the log, under its heading, stands one square for each day, as `.saga/design/grid-year-wide.png` draws. It shows at a glance when work got done.

- Each column is a week, from Sunday at the top to Saturday, with the months' names above. A wide window shows 53 weeks, and a small one about half a year.
- A day's square has one of four shades of blue, each a quarter of the busiest day there ever was. A day with nothing done has the gray of a track, and a day still to come has no square.
- Four buttons pick what is counted, each with its total: `Steps passed`, `Chapters passed`, `Commits` and `Sagas completed`. The window opens on steps.
- It counts every project the window reads, ended sagas included, by the computer's own time zone. The window reads a project with [`saga status --days`](commands.md#--days) on its first read, and again each time one of its sagas gets a line in the log.
- Commits are counted in each repository `.saga/repos` names, or without that list in the project's own. A commit in several folders of one repository counts once.

`Year` and `Week`, at the end of the buttons' row, switch between the days and the hours. A window opens on `Year`.

- `Week` shows this week, one row for each day and one square for each hour, as `.saga/design/grid-week-wide.png` draws. The squares keep their size, and the log below stays where it is. The dates of the week stand beside the switch.
- A click on a day in the year opens that day's week.
- An hour's shade is a quarter of the busiest hour there ever was, so two weeks compare.
- A click on an hour moves the log to that hour's newest line. An hour the log has no line for takes no click, as when its saga has ended.

Pointing at a square shows its day, or its day and hour, with its count and the four projects that did the most. `3 more` and a number sum the rest. For commits it also says that those made by hand count, since saga cannot tell who made one.

In a small window the buttons wrap onto a second line, the switch goes below them, and the squares shrink until a day's 24 hours fit.

### Who works on a saga

The saga's tab under its name, its newest line in the log at the right, and the status bar at the left all say the same words for where it stands:

| Words | The tab's icon | When |
| --- | --- | --- |
| `Checking step <n>`, `Reviewing step <n>` or `Building step <n>` | a spinner | Saga runs that gate. With no `running:` line, or `running: when`, it reads `On step <n>` |
| `Working on step <n>, 2m ago` | a robot in blue, still | the step is the agent's and its `<until>` in `saga status --worked` is still ahead. The time is since its `<at>`, and reads `just now` under a minute |
| `Quiet for 3h` | a robot, muted | that `<until>` has passed. The time is since its `<at>` |
| `On step <n>` | a robot, muted | the step is the agent's and no time for it has been read |
| `Waits for you` | a clock in amber | the saga waits on you, whatever it asks |
| `Paused` | two upright bars, muted | `saga stop` paused it |
| `Stopped by you, 5m ago` | two upright bars, muted | you stopped it. Nothing about it is amber or red, since it neither asks nor is stuck |

- The words are muted at all three places and in every state. The icon and the tab's fill carry the color.
- While a saga goes on past a question, its tab reads `Waits for you` and pulses, and its question can be answered as at any other time. The step stays amber in the list, and the active step is the one the agent works on. The band's last row, `meanwhile`, names the question. Once you have answered, it reads `step <n> was accepted, taken up once this chapter ends`, or `was rejected`, and the tab tells of the agent again.
- A log line that already begins with those words doesn't end in them too.
- A complete saga, a preview and one the window can't read have no such words. A tab with a bell keeps its bell.
- The words are looked at once a second. The tab bar is drawn again for them only when a tab's own words changed, so most seconds draw no tab.
- A step whose check is not met yet has not failed: the window calls it `not met yet`, muted, and the status bar's `Check failed on step <n>` reads `Check not met yet on step <n>`. Red is for a rejected review, one that escalated and a check that timed out.

### Tabs

- The tab bar always shows, across the whole window and above both sidebars, as `.saga/design/tab-bar-2.png` draws. So opening or closing a sidebar never moves a tab.
- It holds [`Log`](#the-log), then the tabs. There is a tab for each started saga, holding its state icon, the saga's `name`, and its project's folder name once more than one project is watched. The saga file's name stands in until the saga has been read, or when it cannot be read or its `name` is empty. A preview's tab keeps `preview: ` and the file's name. `--saga` and the saved tab order go by the file's name.
- The shown tab is filled `#1C1F23` and every other tab has no fill. A hovered tab is filled `#16191C`. Every tab's name is in the text color, and the line under it is smaller and muted, whatever the saga does. Only the icon and the fill tell one state from another. All names have one weight, so no tab changes width.
- A saga started while the window is open gains a tab on the next poll. Clicking a tab shows that saga.
- The X on a tab closes it for that window. It shows at all times: no button in the window hides until it is hovered. The last tab never closes, so it has none.
- No tab grows wider than 240px, so a long name fades out and leaves the others their room.
- Once the tabs are wider than the window, every tab shrinks to share the bar's width. Its name and folder name fade out at the tab's edge, while its icon and X keep their size.
- A tab keeps `TAB_NAME_MIN` for its name, in `crates/saga_window/src/components/tabs.rs`, so its start can be read. Once every tab is down to that, the tab bar scrolls sideways, so tabs never overlap. They fade out at an edge of the bar they run past: at the right until the last tab is in view, and at the left once the bar is scrolled.
- The bar scrolls to bring the shown tab whole into view when that tab becomes shown, moves or changes its width, or the bar does. Scrolling the bar by hand otherwise leaves it where you put it.
- The bar keeps 8px on every side of its 32px tabs.

A tab's background tells you about a saga you are not looking at:

| Background | Means | Stops |
| --- | --- | --- |
| pulses between its surface and dark amber `#6B5418` | the saga waits on you, whatever it asks, whether or not the tab is shown | once nothing waits on you |
| pulses between its surface and dark orange `#733D2E`, with a bell for its icon | the saga completed and you have not looked yet | once the tab is shown |
| turns dark blue `#25506E` at once, then fades over `DING_FADE`, in `crates/saga_window/src/animation.rs` | a step just passed, as its sound plays | by itself |

- The two pulses keep time with the progress bar's pulse.
- The shown tab never turns blue. A tab that also pulses shows the blue until it fades, then pulses again.
- A bell shows on a run a poll reads as complete after the window remembered it as not complete. A tab shown when that poll lands never gains one.
- A tab becomes shown by a click, a keyboard shortcut, the switcher, a click on a line of the log, or the window choosing it, as when the shown tab closes. None is shown while the log is.

### Header and progress bar

The header shows the saga's name, `<passed> OF <total> PASSED`, a bar, and the saga's state in the same small capitals as the count. A skipped step is in neither number, so one skip turns 12 of 40 into 12 of 39:

| Shows | When its state is |
| --- | --- |
| `IN PROGRESS` | `running` or `agent` |
| `WAITING ON YOU`, in amber | `user` |
| `PAUSED`, in the muted color | `paused` |
| `STOPPED BY YOU`, in the muted color | `held` |
| `COMPLETE`, in green | `complete` |

Beside the state stands one button, which stops the saga or lets it go on:

| Button | When | A press |
| --- | --- | --- |
| `Stop` | the saga goes and no gate runs | stops it at once |
| `Stop after this check`, `review` or `build` | Saga runs that gate | lets the gate finish, then stops |
| `Stopping after this check`, `review` or `build` | you pressed that | takes the stop back |
| `Resume` | you stopped it, or `saga stop` paused it | lets it go on, and wakes its agent |

- A saga that waits for you, a complete one and a preview have no such button.
- A press runs [`saga stop --hold`](commands.md#the-users-own-stop-saga-stop---hold) or [`saga resume`](commands.md#saga-resume). After a Resume the window carries on as after an Accept.
- An agent's `saga go` never lifts your stop. An agent in the middle of a step finishes its turn first, since nothing reaches it before.
- When no agent waits to be woken, a toast says so: `No agent is waiting to go on. Tell yours to run saga go.`
- A press that fails is told as a failed Accept is.

The bar itself:

- The bar has one segment for each chapter, as `.saga/design/progress-segments.png` draws. The steps before the first labeled chapter form one segment of their own. A chapter skipped as a whole has none.
- Each segment is a gray track that fills blue from the left by the share of its steps passed, skipped ones left out, then amber for a step waiting on the user. The fill of the chapter holding the active step pulses while saga runs that step's gate, and is still blue at any other time. Every track is full green once the saga is complete.
- Each milestone is a short upright tick after the last segment of its chapters, dim gray until they pass and blue after. It stands one 6px gap from the tracks beside it, the same gap as between segments.
- The bar folds each passed milestone's chapters into a short passed block ending at its tick, with a tick between neighbouring blocks, so the bar shows how many milestones are done.
- It folds only while every step before that tick is passed or skipped. An active or locked step before it keeps the bar unfolded.
- Every segment not folded takes an even share of the rest, so only finished work ever narrows.

### Step list

Each step's row shows its number, icon and title:

- Passed steps are marked done. One waiting on the user has an amber circle. The active one has its number highlighted and its title bold, and locked ones are dimmed.
- A skipped step is muted, with a skip icon and its reason under the title, never the green check.
- The steps sit one indent in from their chapter's header. A step's rounds and findings start under its title.
- A step shows no round beside its title, since the `round <k>` labels under the title name each round.
- While a fix runs, the fixes sit as a small cycle under the active row, the running fix highlighted.
- The rows sit with no gap between them, each holding its own space above and below as inner padding.
- The active step's icon is the one [its saga's tab](#who-works-on-a-saga) has, in the list, on its running fix and in the bottom panel. So a spinner turns only while saga runs that step's gate.
- The active step's row is drawn on a subtle background in the border color. It covers that padding and runs from the window's left edge to its right, tying the label, number, title and mark into one line.
- No other row is highlighted, waiting, rejected and failed rows included. An active row's fixes and findings sit below the highlight.
- Each row ends with a muted mark and its gate, read from `saga status --marks`, every mark lined up in one column wide enough for the longest. It tells you which kind of lock a step is behind and who holds its key.

| Mark | Gate | Steps |
| --- | --- | --- |
| a small terminal | `command gate` | `command_succeed`, `file_exists`, `file_updated` and `file_sections`, and `agent_build` with the `builder` feature off |
| a robot | `agent review gate` | `agent_review` |
| a robot | `agent builder gate` | `agent_build` |
| a person | `user gate` | `user_review` |

- While `saga status` prints a `running: check` or `running: review` line for a step, a shine walks along that row's gray gate label, `command gate` or `agent review gate`, one character at a time. It is five characters wide, white at its center and fading toward the gray at either edge. With `running: when` or no `running:` line the label stays plain, so a step that only waits reads apart from one that runs.

A chapter's header, as `.saga/design/shared-header-list.png` draws:

- It reads `CHAPTER <n>` in capitals, then a rule running right, then a time, with the chapter's label wrapping on the line below.
- A chapter with a kind adds a muted `/` and its kind in capitals in the kind's color after `CHAPTER <n>`, drawn as the sidebar's `Result / <verdict>` bar is, as `.saga/design/chapter-kinds.png` draws.
- The time is when the chapter's first step became active, with no word before it, once the chapter has begun, under way or finished. It is the `began <epoch ms>` line `saga status` prints under the chapter's line.
- That line names the chapter by its entry id, so it holds when steps are added or moved, and only a chapter not yet reached shows no time.
- The header and label are colored as the steps are: passed green, active white and the rest muted. The gap above each header is the same as above the sidebar's rounds.
- The chapter heading and the sidebar's round row are one header component drawn alike, in Inter at the secondary size.

A milestone's header:

- It sits above its first chapter's header and is drawn by the same component: `MILESTONE <k>` in capitals, the same rule, its label on the line below, and its first chapter's start time once that has begun.
- It is always muted, as the sidebar's round headings are, and set apart from the list above by twice a chapter header's gap, so the list divides where the progress bar's ticks do.
- Chapters before the first milestone draw no milestone header.

A chapter that needs others shows them in its heading line, after the rule and before the time, as `.saga/design/needs-in-heading.png` draws, so they take no row. They come from the `needs` line under the chapter's line:

- A muted `needs` comes first, then one chip for each named entry in the order written: a dot, then `<k>`, or `<id>` for an `id:` need. A chip has no outline or background, and is underlined while hovered.
- A chip is green with a filled dot once that entry's every step has passed. It is amber with a hollow dot, reading `<k> waits on you`, while one of its steps waits on the user. It is muted with a hollow dot while the entry is still to come.
- Chips wrap onto further lines within the heading when they run past its width. Once every one has passed they fold to one green dot and `needs <k>, <m>` in green.
- Hovering a chip shows a card under the pointer, as a tooltip, naming the entry, `chapter <k>, <label>` or `<id>`, with `waits on you` in amber under it for such a one.
- A click on a chip glides the list to that entry's first row, as Ctrl+G glides to the active step. That is its chapter header, or its first step for an entry before any chapter.

### Following the active step

- The list keeps the active step's own row, its number, icon and title without any fixes or findings, centered in its view. The scroll is clamped between the list's top and its end, so near either end the row sits as near the center as the list allows.
- A complete saga centers its last step's row.
- When a refresh passes or adds steps, the list glides there from where it was. Steps added below never push the active one off the top, and the list never jumps to its end first.
- A glide ends only once its goal keeps its place, so the list lands where it should however slow the computer draws. Rows that first come into view on the way are measured as they are drawn, which can move the goal.
- Opening the window, switching tabs, resizing the window and a restarted saga place it at once. Scroll position is not saved.
- While the active step's row lies out of view, a pill at the bottom center of the list shows an arrow toward it, `Active step <n>` and `Ctrl+G`. A click on it, or Ctrl+G, glides the list to center that row, and the pill goes once the row is in view.
- With no active step the pill names the row the list centers instead, `Step <n>` for the last step of a complete saga. A saga waiting to begin, whose list reads from the top, shows no pill.
- The pill is drawn by the same component as a tab, in the shown tab's surface, its arrow where a tab's state icon sits. Tab passes it by, since Ctrl+G already reaches it from the keyboard.
- A step heard passing in a poll, by its `Step <n> passed` event, pulses its row once on the shown tab, as `.saga/design/step-pass-pulse.png` draws. The row turns the ding's blue at full strength at once, with no fade in, then fades to the list's background over `DING_FADE`.
- A pass heard while another tab shows pulses nothing later, and the first sighting of a run, which hears no new event, pulses no row.
- While a row pulses its step number is in the text color, white, whatever its state, so it reads on the blue. It takes its state's color again after.

### Scrolling and drawing

- A mouse wheel scrolls the list and the band smoothly, a notch gliding to its place, and a trackpad scrolls them as it always does.
- A notch with Alt held glides `FAST_SCROLL` times as far, in `crates/saga_window/src/components/scroll.rs`, over the same glide. Shift and the wheel keep scrolling sideways, and a trackpad ignores Alt.
- A gradient shows over the top of the list while it is scrolled down, fading out as it returns to the top, and another over the top of the sidebar's log. Each is as tall as a quarter of the list's view, `FADE_SHARE` in `crates/saga_window/src/components/scroll_fade.rs`. One wrapper component around each scroll area draws it, apart from the scroll component, so both are the same height in pixels.
- The list lays out and paints only the rows inside its view and a margin around it, as a browser's `content-visibility: auto` skips offscreen content. Offscreen rows cost no layout or painting however many steps the saga holds.
- Each step's own row is one item. Its fixes, findings and a chapter's sign-off block are items after it.
- Each row keeps the height it was last measured at. Rows not yet measured take an estimate, which the scrollbar settles from as they come into view.
- A poll's changes keep the measured heights of the rows it did not change, though drawing the body again builds and lays out the rows in view.
- The spinners, on the tabs and the active step, and the active chapter's pulsing segment move on one shared clock, 60 frames a second at most. A display that is not a multiple of that shows them on the frames nearest to it, so 55 a second at 165 Hz. A spinner makes a whole turn a second.
- They are held to that because the drawing library draws the whole window again for each frame, however little moved. Scrolling, a dialog's fade and a ding still run at the display's own rate.
- They move so whenever the window can be seen, with or without the focus. A window the desktop hides gets no frames, so nothing in it moves until it shows again.
- The window asks for the next frame only while something moves. A window with nothing moving in view, or one the desktop hides, draws none.
- A sidebar or status bar that goes takes its moving marks with it.
- Such a frame draws those marks alone, with the issues, tabs, body, run log and status bar kept as they were last drawn. Each of those is drawn again when what it shows changes and while its ding fades.
- A spinner or the progress bar's pulse is drawn over what is kept. The pulse of a tab is drawn under it, so the tab's icon and name stay as they are, and the end of a name that is cut off fades into the pulse. The body, the run log and the status bar are also drawn once a second, for their times. A poll that finds nothing new draws nothing else.

### Text and colors

- The window draws its text in Inter. The agent's text and commands, saga's lines in the sidebar, diffs and stderr blocks are in JetBrains Mono. The fonts are both bundled inside `saga-window` and loaded at startup, so it looks the same whatever fonts the machine has.
- Every dimmed text takes the palette's muted color, `MUTED` in `crates/saga_window/src/style.rs`. Only a round's token count takes the faint color, one step dimmer.
- No text at rest is dimmed by opacity. Every dialog fades whole through the shared dialog component as it opens and closes, which is a transition and not a dimmed text.
- No two window components or helpers draw the same element or compute the same value. Each such pair is one shared component, an argument keeping each caller's look, as the milestone and chapter headings share one.
- A file name or path too long for its place, under a thumbnail or in the sign-off dialog, is cut with `…` at the middle of the width it has, as Finder cuts one, so as much of its start shows as of its ending.
- Text is drawn with the platform's smoothing, on Linux subpixel wherever the GPU supports it, unless `subpixel_text = false` draws every glyph of every label, list, run log and diff grayscale.

### A long step

A step's text longer than four lines shows its first three with `Show all` under them, in a window of any width, so the band's check and next action stay in view. A click opens it, and `Show less` closes it, in the list, the band and the run log's top apart from each other.

### In a small window

A window under 720 pixels wide, or a list under 600 beside an open sidebar, gives the text the room the columns took:

- A step's row keeps its number, state and check mark. Its text takes the rest, and the check's name is left out, since the band names it for the active step.
- Each row of the band puts its caption, mark and number on a line of their own, with its text under them at the full width.
- In a window of any width, a saga name too long for the header fades out before the state, which always shows whole.

### The band

The band under the list shows the active step's gate and check, a rejected review's open findings, and its `next:` line. In some states it shows something else:

| When | The band shows |
| --- | --- |
| the saga waits on the user, is paused or was stopped by them | its `stop:` line in place of the `next:` line |
| the saga is complete | `complete: all <total> steps passed`, or `complete: <n> steps passed, <k> skipped` |
| the step is stuck | a `stuck` row with the reason, and a `next` row saying the agent is to tell you and then try again |

The gate row takes the step's gate kind as its key, `command gate`, `agent review gate`, `agent builder gate` or `user gate`. The key column is wide enough for the longest. The gate's mark sits beside it at the band's own icon size, larger than the list's marks. Its text says only where the gate stands:

| Gate | Its text |
| --- | --- |
| command | `` `scripts/check lint` must pass ``, or `checking: <check>` while a run checks it |
| agent builder | `waiting, the run hands it to the builder` before the builder starts, `building, the builder writes the change` while it runs, and `checking: <check>` while its check runs, as `.saga/design/band-agent-builder-gate.png` draws |
| agent review | `waiting, the run hands it to the reviewer` whenever no review runs and no finding is open, `reviewing` while one runs, and `round <k> rejected, <n> findings open` once the latest verdict rejected it with findings still open, those findings listed under it |
| user | `waits for your sign-off, accept or reject`, or `reviewing for you` while the reviewer runs on it, with no buttons and no dialog |

While a [`when`](sagas.md#when) runs, the row reads `asking whether the step is needed`, whatever its gate.

An agent review gate waits both before its first review and again once a rejection is answered. An approval passes the step, so the band moves on.

### Run log

The run log is the sidebar at the window's right. It shows the shown saga's agent log, read with `saga status --saga <name> --agent-output` each time the window reads that saga, so a change to `.saga/agents/<saga>.log` shows within `WATCH_SETTLE`.
`.saga/design/sidebar-builder-streaming.png`, `sidebar-reviewer-streaming.png`, `sidebar-last-run-kept.png` and `sidebar-no-agent-yet.png` draw it.

Where it sits:

- Between the tab bar and the status bar, the left column holds the header with its progress bar, the step list, the requests strip, the band and the toasts. The run log runs beside it from one bar to the other, on the panel color `#0C0F11` with a 1px left border in the border color.
- It takes `AGENT_SIDEBAR_WIDTH` of the window's width, in `crates/saga_window/src/components/agent_output.rs`, and the left column takes the rest.
- Below `AGENT_SIDEBAR_MIN_WINDOW` wide, in the same file, the window shows no run log, so a narrow window keeps the list readable.
- A window too narrow for both sidebars closes the issues first. It keeps the run log while the window is at least `AGENT_SIDEBAR_MIN_WINDOW` wide.
- Its button is at the [status bar's](#status-bar) right end. A click on it or Ctrl+R hides or shows the run log for every tab. It starts shown each time the window opens.

What it shows:

- Its top bar reads `RUN LOG` in small capitals, since it shows every check, builder and reviewer run. The bar is as tall as the issues' own, so the two line up under the tab bar.
- Once an agent has run, the bar's right end shows a dot and a time taken from the output's second line. A blue dot and how long the run has gone, as `48s` or `2m 14s`, go with `running`. A green dot and `ended <n>m ago` go with `ended`.
- Under the top bar a row names the agent and the step, `Builder on step <n>` or `Reviewer on step <n>`, with the step's title under it. A long title folds as [a step's text](#a-long-step) does, so the output stays in view.
- The agent's lines run from the sidebar's foot upward in JetBrains Mono, each wrapped to the sidebar's width but for a diff's rows, which never wrap.
- A line starting `Read `, `Edit `, `Write ` or `Bash ` is in the text color. Every other line, the agent's prose and its commands' output, is muted.
- A review's JSON answer is never shown as printed. A reject lists the findings the reviewer gave, the worst harm first and numbered in that order: the place, then the problem ending `(harm: <harm>)`. A finding the answer gives no harm, which saga refuses, shows its problem alone.
- The newest line stays in view as lines arrive. Scrolling up holds the user's place, and scrolling back to the bottom follows the newest line again.
- Once the run ends its lines stay until the next builder or reviewer run of that saga replaces them. A footer reads `Run ended: <outcome>. Kept until the next agent run.`, or `Run ended. Kept until the next agent run.` when the output names no outcome. It sits above the status bar and is as tall, both `FOOT_HEIGHT` in `crates/saga_window/src/style.rs`.
- The footer's right end reads `Reviewer <model>`, as `.saga/design/reviewer-model.png` draws. It is the model of the newest review in the log, as that review [named it](gates.md#the-model), or `unknown` once it has ended and named none. The runs of the chapter's earlier steps count too, so the name stays while a check runs, or the next review until that names its own. With no review in the log the footer holds only its text.
  - A builder's model and a second opinion's are never shown there.
  - The name takes at most two thirds of the footer. The text at its left gives way first, and each fades out where it is cut.
- A line that names a model is never drawn, whichever agent printed it.
- With no log it reads `No agent has run yet. When a builder or reviewer works a step, its output streams here.` This is centered under its top bar in balanced lines of near equal width, as CSS's `text-wrap: balance` sets them. A tab that shows a refusal reads the same, so switching tabs never moves the list.
- An `--agent-output` read that exits 2 keeps the lines last read and shows the command's first line of stderr above them, as a failed read of the list keeps its last state.

Earlier runs of the same chapter:

- While it follows the run in progress, the log draws above it the kept runs of each earlier step of the same chapter that ran a builder, reviewer or check, oldest at the top. The log then reads as one history with the live run at full strength. Each run is drawn once: when the last run is also an earlier step's, as after a review that a user gate follows, only the last one is drawn.
- Each round's head row names its step after its kind, as `CHECK / step <n>` or `ROUND <k> / step <n>`, with no row above it, as `.saga/design/step-on-round-header.png` draws. Each run after the first is set apart by the gap a later round takes.
- They are drawn as a selected step's runs are, but with every plain text in the muted color: the agent's prose, saga's lines, a check's printed lines, a round head's words, and a finding's place and text.
- A command band's shell colors, a diff's colors, a bar's verdict color and a finding's red number keep their own. Nothing is drawn with opacity, as `.saga/design/consistency.png` draws.
- Each is read once with `saga status --saga <name> --agent-output --step <n>` and kept, since a passed step's runs never change. A step whose read exits 2 or prints nothing draws nothing.

Going back to the newest line:

- While the log is scrolled up from its newest line, a pill at its bottom center shows a down arrow, `Latest` and `Ctrl+J`. It is drawn by the same tab component as the list's pill, in the shown tab's surface, and Tab passes it by.
- A click on it, or Ctrl+J, glides the log to its newest line, and the log follows new lines again from there.
- The pill goes once the log follows its newest line again. Lines streaming in never bring it back, since only a scroll by the user stops the log following.

### Selecting an earlier step

- A click on an earlier step row that ran a builder, reviewer or command check selects it. The run log then shows that step's kept runs, read with `saga status --saga <name> --agent-output --step <n>` each time the window reads that saga.
- They are drawn exactly as a run in progress is, with nothing added, as `.saga/design/past-runs.png` draws. The selected row takes a lighter fill running edge to edge as the active row's does, with no border.
- A `file_exists`, `file_updated` or `file_sections` step runs no command and keeps no run, so it takes no click and the step keys pass it by.
- A selected step with no kept run shows one muted line, centered where the empty sidebar's text sits: `No run kept for step <n>: it ran before saga kept each step's run.`
- A `--step` read that exits 2 keeps the lines last read, with the command's first line of stderr above them.
- A click on the active step's row, a second click on the selected row, or Ctrl+G clears the selection, and the log follows the run in progress again.
- A selection is the window's alone and changes nothing in the saga. It is cleared when its step leaves the list.

By keyboard, while no dialog is open, as `.saga/design/step-keys.png` draws:

- Up or K selects the nearest step above the selected one that ran a builder, reviewer or check, or above the active step with no selection. It stays put on the first.
- Down or J selects the next such step below the selected one. Past the last such step above the active step it clears the selection.
- A complete saga has no active step, and walks the same way from below its last step. Up with no selection selects the last step that ran, and Down past that one clears the selection, so the log shows the latest run.
- The keys move only the shown tab's selection, and switching tabs keeps each tab's own, as a click's is.
- A step a key selects shows as a clicked one does. When its row lies out of view the list glides to center it, and a row already in view leaves the list where it is.
- A key with no step to move to leaves the selection as it was. The keys do nothing in raw mode, on a tab drawing no steps, or while a dialog is open, where Up and Down move the switcher's selection.

### Diffs

A unified diff among the agent's lines is drawn as a diff by the component in `crates/saga_window/src/components/diff.rs`, which every place the window shows a diff uses.

What counts as a diff:

- A diff starts at a line starting `diff --git `, at a line starting `--- ` directly followed by one starting `+++ `, or at a hunk header that parses, as an agent prints under its `Edit <path>` line with no file headers.
- The file headers match whatever paths or timestamps their two lines carry, so `--- src/a.rs` and `+++ src/a.rs\t2026-12-08 10:00` from plain `diff -u` match alike.
- It runs through its file headers and hunks until a line of no such form or the end of the output. The lines after it are prose again.
- Each hunk opens with a line `@@ -<old>[,<count>] +<new>[,<count>] @@`, any text after it, and holds lines starting ` `, `+`, `-` or `\`.
- A counted hunk runs only as many lines as its header counts, a `\ ` line right after the last one still belonging to it. A line after it reads as prose or a new hunk.
- A hunk header that does not parse, or a `+` or `-` line before any hunk header, leaves the lines as prose, so nothing that is not a diff is drawn as one.

How it is drawn:

- A diff's `diff --git `, `index `, `--- ` and `+++ ` lines are left out, since the agent's own `Edit <path>` line above already names the file.
- The block runs edge to edge across the sidebar, from just inside its left border to its right edge, with no side inset or rounded corners. It sits on the window's background `#101315`, ruled above and below in the border color, as `.saga/design/sidebar-diff.png` draws.
- Its text keeps the inset `EDGE` in `crates/saga_window/src/style.rs` sets for every bar and panel along the window's edges.
- Each hunk header is its own row in blue `#2AA4E0`. Each line under it is a row of two columns: its sign, ` `, `+` or `-`, in a column one character wide, and its text.
- An added line is green `#3DD68C` on a row of that green at 8 percent, and a removed one red `#F2555A` on a row of that red at 8 percent. A context line is muted.
- A `\ No newline at end of file` line is muted with no sign, belongs to the hunk above it, and counts toward neither side of its header.
- The whole block is drawn in the bundled JetBrains Mono with its ligatures off, so `!=` and `==` show as typed.
- Every row draws on one line and never wraps, so a long line never reads as two lines of the diff.

Scrolling a wide one sideways, as `.saga/design/diff-no-wrap.png` draws:

- A block whose widest row runs past the sidebar scrolls sideways as one, by a horizontal wheel, a trackpad swipe or Shift with the wheel. Every row moves together with its sign and tint, each tint as wide as the widest row. A plain wheel over the block still scrolls the sidebar up and down.
- While it runs past, a thumb 4 px tall, rounded, in the border color `#22272B`, draws along the block's bottom inside its lower rule, inset 4 px as the sidebar's own thumb is. Its length is the share of the block's width in view, and its place the share scrolled.
- A block whose rows all fit draws no thumb and has nothing to scroll.

Coloring its code, as `.saga/design/diff-highlight.png` draws:

- Each hunk line is colored by its file's language, read from the extension of the path on the agent's `Edit <path>` line above the block, or on its `+++ ` header when the agent printed one.
- The languages are `.rs` as Rust, `.ts`, `.mts` and `.cts` as TypeScript, `.tsx` as TSX, `.toml` as TOML and `.md` as Markdown. Each is parsed with its tree-sitter grammar compiled into `saga-window` and highlighted with tree-sitter-highlight through the highlight query its grammar crate bundles.
- Each capture name maps onto One Dark's syntax colors by its first part, as the table shows. Every other capture and uncaptured text is in the text color.
- An added or removed row keeps its tinted background and its sign keeps its green or red, so a line reads as added or removed first.

| Capture | Color |
| --- | --- |
| `keyword`, `storage` | purple `#C678DD` |
| `string` | green `#98C379` |
| `comment` | gray `#5C6370` |
| `number`, `constant`, `boolean` | orange `#D19A66` |
| `function` | blue `#61AFEF` |
| `type` | yellow `#E5C07B` |
| `punctuation`, `operator` | muted |

Where the colors come from:

- The path is the text after `Edit ` or after `+++ ` with a leading `b/` dropped, up to a tab. It resolves against the shown tab's project folder.
- When it names an existing regular file inside that folder, the window reads that whole file and highlights it once. A path through `..`, an absolute path elsewhere and a symlink resolving outside the folder count as no file.
- Each added and context line takes its colors from the file's line at that line's new-side number, when the two lines read the same. A line inside a block comment or string is therefore colored as the whole file parses it.
- Every other line is highlighted from the hunk's own lines on its side: a removed line, a line the file no longer holds as printed, and every line of a file it cannot read.
- A path with no extension the window knows, or none, leaves the lines' code in their plain colors.

### Issues sidebar

The issues sidebar at the window's left shows the shown project's backlog, as `.saga/design/issues-sidebar.png` draws the whole window.

- Opened, it stays open on every tab. For a project whose saga config sets no `saga.hooks.issues` it lists no issue, so switching tabs never moves the list.
- Its button is at the [status bar's](#status-bar) left end. A click on it or Ctrl+B hides or shows the sidebar for every tab. It starts shown each time the window opens.
- It runs from the tab bar to the status bar on the panel color with a 1px right border in the border color. Its top bar, as tall as the tab bar, reads `ISSUES` in small capitals and `<n> open` at its right, `<n>` counting the issues not closed.
- It reads `saga issues` in the shown tab's project when the window reads that project, at most once per `ISSUES_INTERVAL`, in `crates/saga_window/src/tabs.rs`, so a tracker queried over the network runs no more often than that. The read runs beside every other read, so a slow tracker never holds up a press or a change to a saga.
- A read inside the interval keeps the backlog last read. The interval passing reads nothing by itself; the next read of the project reads the backlog again.
- It lists in-progress issues under `ACTIVE` and open ones under `NEXT`, and leaves closed ones out, as `.saga/design/issues-states.png` draws. Each group is sorted by priority, an issue with none after those with one, then by id. A group with no issue is left out.
- Each issue shows its state icon at the step icons' size: a blue spinner for `in_progress`, a muted open circle for `open`, or a muted lock for an open issue any of whose `deps` is not closed.
- Its title follows, in the text color or muted when locked. Under it come its id, `P<n>` when it has a priority, and its labels joined by `, ` when it has any, muted and joined by a muted ` / `.
- A click on an issue with a `link` opens it with `xdg-open`, on a Mac with `open`, its arguments passed directly, never through a shell.
- When `saga issues` prints `issues off`, the sidebar lists no issue for that project, its button and Ctrl+B working as on any project.
- A read that exits 2 keeps the backlog last read and shows the command's first line of stderr above it.

An issue's dependencies, as `.saga/design/issues-deps-nested.png` draws three:

- Each dependency an issue's `deps` names draws under it as one muted line: its state icon at the findings' icon size, a green check once closed, then its id and title.
- Its own `deps` draw under it one indent further, every level shown.
- A dependency the backlog does not list draws as its id alone after a muted open circle.
- An issue already shown in the same row, above it in its chain or under another dependency, is drawn again without its own dependencies, so a cycle or a shared dependency ends.
- One issue draws at most `DEP_CAP` dependency lines, set in `crates/saga_window/src/issues.rs`, the lines past it left out.

### Requests from other tools

Other tools can ask for an Accept or Reject in the same window, as [Requests](sagas.md#requests) states. Their requests show in a strip between the step list and the band.

- Whenever the window reads a project it also reads every `<id>.toml` under `<unlock folder>/<project>/<tool>/`, for each open project and each project the registry lists, with a started saga or none. The strip shows requests from every watched project, whichever tab is shown.
- Its top edge is a 1px line in the border color. When the shown tab draws no band the strip sits at the foot of the body above the status bar.
- The header and the list's top rows never move when a request comes or goes. The list shortens from its bottom instead, as `.saga/design/requests-strip-above-band.png` draws.
- Each request is one line naming the tool, then the project's folder name for a project not shown, then its title, cut off at the line's end. Its detail shows only under the title in its sign-off dialog, as `left to the user: <reason>` does on a step the reviewer left to the user.
- The strip grows at most a few lines tall and scrolls past that, so any number of requests leaves the saga in view.
- Accept and Reject run that tool's `accept` or `reject`. The tool's first output line shows when it exits non-zero.
- Each strip line, stopped row and sign-off dialog is bound to the tool, project and request id it shows. Its buttons answer that request alone, and a dialog stays bound to its request while the strip below it changes.

Saga's own sign-off never shows there, only on its step's row.

Several requests of one kind, as `.saga/design/accept-all-strip.png` draws:

- Two or more requests from one project with the same tool and kind fold into one line, `<tool>: <n> <title of the first>`, with Accept all and Reject all. A tool and kind with one request keeps its own line.
- Accept all or Reject all opens the sign-off dialog for the folded line, as `.saga/design/accept-all-dialog.png` draws. It is titled `<n> REQUESTS FROM <TOOL>` over the first request's title and a scrolling list of every request's title. Enter and a click press the focused or clicked button as every dialog does.
- A batch runs `<tool> accept --id <id>` or `<tool> reject --id <id> <reason>` once per request, in the order the strip lists them, one after another and never two at once.
- While it runs, its line reads `, <accepting|rejecting> <k> of <n>` after its title, and every strip button dims and takes no clicks, as `.saga/design/accept-all-running.png` draws.
- It stops at the first press that exits non-zero, showing that press's failed toast. The requests after it keep waiting and stay on the line. The window rereads the requests once the batch ends either way.

### Pictures

- The row of a step waiting on the user lists the designs and screenshots `saga status --saga <name> --screens <n>` prints for it, read each time the window reads that saga. They are thumbnails under a muted `screens` label, each named by its file name, as `.saga/design/screens-under-step.png` draws.
- A thumbnail is scaled down to the pixels it covers with every one of its own pixels counted, so small text stays smooth. A click opens it in the viewer.
- A step with no such file lists none, and a read that exits 2 lists none.
- A passed `user_review` step keeps the pictures its sign-off showed, listed by the same command, as a strip under its row after its rounds.
- The window reads a passed step's listing once per run once its chapter has passed. It reads every other listing each time it reads that saga.
- Active steps and passed steps of any other gate show none.
- Thumbnails are decoded once per file, kept at twice their width, and decoded again whenever the file changes. The viewer reads a picture whole when it opens.
- The sign-off dialog of a step shows the same row under the title, above Reject and Accept, scrolling when it runs past the dialog's height. A click on one opens it in the viewer over the dialog.
- A file the window cannot decode as a PNG shows `cannot show <file>` in muted text in place of its thumbnail.

The viewer:

- It covers the window with the step's pictures one at a time, opening on the one clicked, whole and centered and never larger than its own size. A bar holds its file name, `<k> of <n>` when the step has several, and a close button.
- It opens at once on the picture's thumbnail and sharpens when the whole picture has been read and fitted to the window. Both happen in the background, so nothing waits on them.
- Scrolling zooms in and out around the pointer, from the whole picture to `FURTHEST_ZOOM` times its own size, in `crates/saga_window/src/components/viewer.rs`.
- A drag moves a zoomed picture no further than its edges. The pointer is an open hand over a picture larger than the view, and a closed one while it drags.
- A button at each side, or Left and Right, shows the previous or next one whole. Each side's button is gone at that end of the list.
- Esc, the close button or a click beside the picture closes it, leaving a sign-off dialog under it open as it was.
- No other shortcut acts while it is open, so Enter never presses a button it covers.

### Where the buttons sit

The band never holds a button. Whenever the shown saga waits on the user, its buttons sit on what they decide, Accept on the left and Reject on the right, so one Tab reaches Accept first.
Each runs `saga accept --id <id>` or `saga reject --id <id> <reason>` in the saga's project, with the `id:` its last read printed.

| The saga | What the window shows |
| --- | --- |
| waits for a sign-off | Accept and Reject under the title in the step's own row |
| has a stuck step | the step's chapter label, number and title in red with a red warning circle, and no button, since the agent goes on from it |
| is complete | `COMPLETE` in the header and no button, since it waits for its next chapter |

- A complete saga keeps its place and its tab. A step added at its end carries on in the same run, and only `saga end` takes it away.
- A saga whose file `saga status` refuses, its read exiting 2, keeps its tab, shows only the refusal, a line saying that the tab shows the saga once its file is right, and a `Close the tab` button when the window has another tab. It draws no steps.

### What a press does

- Accept runs its command at the click, with no dialog, since the click is the sign-off. That holds wherever it sits: a stopped step's row or the requests strip.
- Once an Accept has passed its step, the window runs `saga go --saga <name> --carry-on` in the background, so the saga goes on at once, whether or not an agent is there. It keeps no output of that run and shows how it goes as it shows any other.
- Reject runs its command at one press too, sending the reason `ask the user in the chat what to change`. The window holds buttons only and no text field, so the user tells the agent the rest in the chat.
- The window runs each command directly, in the saga's project folder. The saga's name, its run id, the request's id and the reason are each passed as one argument, never through a shell.
- A step the user rejected is the agent's again. It draws as any active step does, with the reason as its open finding.
- While a button's command runs, every sign-off button of that saga shows busy and takes no clicks: on the stopped step's row and in the sign-off dialog. Enter does nothing for that saga, and Ctrl+Enter passes it over.
- A busy button is drawn on the quiet `LINE` fill with its label in the muted color, with no opacity and no spinner, as `.saga/design/consistency.png` draws.
- The command stays bound to the project, saga, run and step it was started for, whichever tab is shown meanwhile.
- The buttons return once the command exits and the next poll of that saga finishes, so they act on what that poll shows.
- A command that exits 2 refusing a stale or missing question changes nothing.
- When one exits otherwise than 0 the band shows the command's first line of stderr, or of its output when stderr is empty, until the saga's next poll, which shows what the saga now asks.

### The sign-off dialog

When it opens:

- The window opens the dialog by itself once for each question, known by its id, or a strip request's by its project, tool and id.
- It remembers each one a dialog opened for or a press answered until the run or project it belongs to leaves the window. Neither a read begun before the press nor an older question returning unanswered opens it again.
- It opens for a step waiting on the user, on the tab that shows it.
- While the log shows, no dialog opens by itself, since the amber line says which saga waits. Going from the log to a saga's tab opens the dialog for what that saga asks, once for each question, one that waited since before the window opened included.
- A question of another saga or tool that came up while the log showed opens no dialog on that tab. A saga's opens once you go to its own tab, and a tool's waits in the requests strip.
- A new row in the requests strip opens the same dialog for that row. One that arrives while another dialog is open waits until that one closes.
- Requests already waiting when the window opens open no dialog.
- A press of the user's that fails shows its failed toast and leaves the question its buttons, with no second dialog.
- Ctrl+Enter opens the dialog for the question the shown saga asks.
- When the shown saga asks nothing, or the log shows, Ctrl+Enter shows the first tab from the left whose saga waits on the user, and opens its dialog.

What it holds:

- It is the same card as the switcher and shortcuts dialogs, naming what its buttons act on above the same two labels the pressed site shows:

| For | Its title and text | Its buttons |
| --- | --- | --- |
| a step's sign-off | `STEP <n>` and its title | Accept and Reject |
| another tool's request | `REQUEST FROM <TOOL>` and the request's title | the request's own labels |

- A muted line under the title names where the request comes from: `<folder> / <saga>` for a saga's sign-off, and `<folder> / <tool>` for another tool's request. `<folder>` is the name of the project's folder as the tab switcher names it. A saga or tool named as its project's folder is named once, as `canon` for the `canon` saga of the `canon` folder.
- Its hint reads `Tab and Shift+Tab choose, Enter presses <focused label>, Esc closes`.

How it is answered:

- The button on the left is focused as it opens: Accept. Tab and Shift+Tab move the focus ring between the two, wrapping at either end.
- Enter runs the focused button's command, and a click runs the clicked button's, whichever is focused. The command is bound to the question the dialog was opened for, and the dialog closes.
- Esc closes it without answering. The target keeps waiting on its row, whose buttons still run at the click, and the dialog does not open by itself again for the same target.
- While it is open no other shortcut acts.
- A target whose buttons are dimmed, because a command of that saga or the strip runs, opens no dialog.
- A dialog whose target is gone before Enter, as a request another press answered, closes on the next read without running anything.

A user gate step in a labeled chapter opens the dialog as that chapter's sign-off instead. It reads `SIGN OFF ON CHAPTER <n>` over the chapter's label, the step as `Step <n>: <title>` in muted text beneath, then one row edge to edge for each fact below, left out when it has nothing to say. The buttons, keys and hint stay those of any step.

| Row | Holds |
| --- | --- |
| `Changed` | the project's uncommitted change as `<files> files, +<added> -<removed>`: tracked changes from `git diff --shortstat HEAD`, and each untracked file from `git ls-files --others --exclude-standard` as one file of its lines added |
| `Reviews` | the chapter's passed reviewer steps and its resolved findings, as `<n> passed, <k> findings resolved` |
| `Screenshot`, `Design` | the newest file in `.saga/screens/` and in `.saga/design/` written since the project's last commit |
| `On accept` | the title of the step after it, or `the saga is complete` after the last |

Each `Screenshot` or `Design` file is a PNG or JPEG of at most 64 MiB. A click opens a checked copy of it in the temporary folder with `xdg-open`, on a Mac with `open`, once the file is still a regular file starting with that format's bytes.

### Every dialog

- The sign-off, shortcuts and switcher dialogs each have a close button in the top right corner, which does what Esc does: it closes the dialog and answers nothing, so a request it showed keeps waiting.

The shortcuts dialog, opened by Ctrl+?, lists the shortcuts over the dimmed window:

- The dimmed window takes no clicks or scrolling while it is open.
- Esc closes it. Ctrl+P and Ctrl+Enter open their own dialog in its place. No other shortcut acts, so Tab and Enter never reach a button behind it.
- It lists the shortcuts in two columns, read down the left one first, then a legend naming the three gates and what opens each, then `Esc closes this`.
- Its rows include Ctrl+G, then `Up or K`, `Select the step above that ran`, then `Down or J`, `Select the step below that ran`, and Ctrl+J and Ctrl+P.
- With `shortcuts_on_start = true` the window opens with it shown from its first frame, over the first read's bar and every tab that lands behind it. Shown on start or by Ctrl+?, it is the same and closes the same way. Ctrl+? only opens it.
- A sign-off that starts waiting after the first read settles opens its dialog in the place of this one.

The switcher, opened by Ctrl+P:

- It lists every saga in progress in the projects the window watches, closed tabs' sagas included, one row each with the icon its tab has, or would have, its name and its project's folder name, sorted by project folder and then name. With none it reads `no saga in progress`.
- The shown tab's saga is selected when it is listed, and the first row otherwise, as on the log. Up and Down move the selection one row, staying put at either end.
- Enter shows the selected saga's tab, opening it again when it was closed and saving that, then closes the switcher. Esc or Ctrl+P closes it unchanged. While it is open no other shortcut acts.

### Keys and focus

- The keys act while the window is focused.
- Ctrl+H and Ctrl+L show the tab to the left and right, and with Shift move the shown tab, each wrapping from one end of the bar to the other as tmux does. A move across the end swaps the shown tab with the one there.
- Ctrl+PageUp and Ctrl+PageDown do the same as Ctrl+H and Ctrl+L, with Shift too, and Ctrl+1 and Ctrl+9 show the first and last tab, all as Chrome's tab keys do. Ctrl+W closes the shown tab as its X does.
- Space and Shift+Space, or PageDown and PageUp, glide the list down and up by the part of the view below its top gradient, its height less the gradient's, stopping at either end.
- With no dialog open, Tab and Shift+Tab move a focus ring through every button in the window, top to bottom, wrapping at either end: the stopped row's pair, then the requests strip's pairs. The tab bar takes no focus, and the list glides so the ringed button stays in view.
- The ring is two pixels wide and three out from its button, in the color of the primary button of its pair: amber beside an amber Accept and blue beside a blue one, on both buttons of that pair. The dialog's ring follows the same rule.
- Enter runs the ringed button exactly as its click does.
- A click anywhere, a read that removes the ringed button, a tab switch, a new run or a new decision at the ringed place clears the ring until the next Tab. Enter therefore never presses a sign-off the ring was not placed on.

### Raw mode

A `RAW` toggle at the status bar's right swaps the step list and band for the plain text the agent reads, as `.saga/design/raw-mode.png` draws.

- The toggle is a rounded rectangle like a tab that fits the bar, so the bar keeps its height, and is lit while on. A click on it turns raw mode off again.
- The mode holds for every tab, and starts off each time the window opens. The tabs, header, requests strip, sidebar and status bar stay as they are.
- Turning it on clears any selected step, so the run output, and the sidebar, show the live run.
- Under a muted `SAGA STATUS` label it shows the shown saga's `saga status --saga <name>` output exactly as printed.
- Under a muted `RUN OUTPUT` label it shows the same runs the sidebar shows, as `.saga/design/raw-run-history.png` draws. First come the kept runs of each earlier step of the same chapter that ran a builder, reviewer or check, oldest first, each as `saga status --saga <name> --agent-output --step <n>` printed it. Then come the lines `--agent-output` prints for the live run.
- Every line's prefix is included and nothing is added between runs, since each run's own head line names its step. A step that ran no command adds nothing, and a new chapter starts the history over. With the sidebar off for the project `RUN OUTPUT` stays empty.
- All of it is in JetBrains Mono, top to bottom with the newest line at the foot.
- The view follows the newest line while it sits at most one pixel above its foot, one pixel itself included. An earlier step's runs read after the live one insert above it, and the view stays at the foot.
- Scrolled further up than that, the view keeps the line it shows as lines arrive below it, as an earlier step's runs insert above it, and as the `SAGA STATUS` block above changes length.
- The raw view and the sidebar draw their rows through one log component that owns this following and keeping.

### Status bar

- It is `FOOT_HEIGHT` tall along the foot of the whole window, on the band's darker shade, as `.saga/design/tab-bar-2.png` draws.
- The issues button is at its left end, and the run log button at its right end, after `RAW`. Each is a Phosphor sidebar icon. It is filled and lit while its sidebar shows, and outlined and muted in the same place while it does not.
- In a window too narrow for a sidebar its button is muted too. A press on it, or its key, then opens the sidebar once the window is wide enough.
- A project with its run log off, and a preview, show no run log button.
- It shows the last line of the shown saga's history, so it shows events from while the window was closed. After it comes `just now`, `<n>m ago`, `<n>h ago` or `<n>d ago` from its time. In a narrow window the line fades out where it is cut, and the time and the buttons stay whole. A saga with no history shows `No events yet`.
- The last event stays while a project shows stderr or `Saga not found`.

### When something is missing

- The window shows a command's stderr whenever that command exits 2, and `Saga not found` when neither the `saga` beside its own executable nor one on the PATH runs.
- Each is centered in place of the header, list and band. The tab bar and status bar stay.
- On the log, a project that can't be read keeps the lines the log has, and its tab shows its icon for a problem. With no line at all, the log shows the refusal or `Saga not found` itself, centered the same way. What keeps the window from running `saga` at all, as on Windows with no WSL, shows in place of the log.
- A stderr of more than one line shows its first line centered as the message. The lines after it are one block beneath, left-aligned as the command printed them in the bundled JetBrains Mono, so a parse error's pointer stays under the column it marks.

### What it remembers

- The window saves its tab order and closed tabs whenever a tab is moved or closed, to `$XDG_CONFIG_HOME/saga/tabs.toml`, or `$HOME/.config/saga/tabs.toml` when that variable is unset. The file sits beside the global config and is its own, so `config.toml` holds only settings.
- Each tab is named by its project's absolute path and saga name. The file is written through a temporary file renamed over it. A tab keeps its place until its saga is ended, so one that cannot be read for a while returns where it was.
- It restores both when it opens: saved tabs in their saved order, then any new tab in poll order.
- A closed tab is saved with its run's id from `saga status --list`, and stays closed until that shows another run or the saga is ended. A saga ended, or started again whether the window was open or closed, therefore shows its tab again. The window saves its settings again without that closure once it sees the run gone.
- A tab of a registered project that stops being watched keeps its place in the saved order, and returns there when the project is watched again.
- A `tabs.toml` that is unreadable, invalid or not valid TOML opens the window in its default tab order with saving off for that run, and is left as it is. With neither variable set nothing is saved.

For each saga run, known by its project, saga name and run id, the window also remembers the last state a poll read whole and the number of the last event it heard, read with `saga status --events-after`:

- A poll whose `saga status --list`, `saga status` or events read fails, exits 2 or prints a line that is not `<seq> <epoch milliseconds> <event>` leaves that memory as it was, so the next good poll hears what was missed. A run first seen in such a poll stays unseen rather than taking that read as its starting point.
- A run first seen only sets the memory to its latest event and plays no sound. That is so when the window opens, a project is sent to it, or a saga is started again under a new run id.
- A run gone from `saga status --list`, ended or restarted, is forgotten with any bell it had.

### Sounds

The window plays four sounds, shown tab or not, each from the events a poll hears, so what happens is heard as well as seen:

| Sound | Plays for | File |
| --- | --- | --- |
| Saga | `Saga complete` | `saga.wav`, 0.8 seconds, a pickup G into a held C, then E, G and a high C that rings |
| waiting | `Step <n> waits for the user` | `waiting.wav`, 0.4 seconds, two notes falling E to C played twice, a call for the user |
| chapter | `Chapter <k> passed` | `chapter.wav`, 0.4 seconds, three quick notes rising C, E and G |
| step | `Step <n> passed`, `Review rejected on step <n>` or `Findings answered on step <n>` | `step.wav`, 0.2 seconds, one low G |

- A poll plays at most one sound across every run in every project it read, the first of the table's order that applies. Two cues never overlap however many runs or events arrived at once.
- The sounds are bundled inside `saga-window` from `crates/saga_window/assets/sounds/`. All are soft sine notes from C major played one after another, never two at once, which `scripts/dev/sounds` writes with sox.
- Each plays by running the `sound_command` of the global `config.toml`'s top-level `[saga-window]` table, with the sound's WAV bytes on its standard input, writing no file, off the window's thread.
  Only `["afplay"]` on a Mac is different, since it reads no input: each sound is written to a new file in the temporary folder, passed as the last argument and removed once it has played.
- `sound_command` is a list of strings, as `sound_command = ["paplay"]`, the player first and its arguments after, run directly, never through a shell.
  [Recommended config](config.md#recommended-config) shows players for other systems.
- A player that is missing or fails plays nothing and changes nothing else.

### Settings, exactly

- The window reads `sound_command`, `subpixel_text` and `shortcuts_on_start` itself from the top-level `[saga-window]` of the global `config.toml`, once as it opens and before any project is read. A change shows at its next start.
- With no file or no `sound_command` it runs `paplay`, on a Mac `afplay`.
  One that is not a nonempty list of nonempty strings runs that player too, and adds one line to stderr starting `warning: ` naming the file.
  A `config.toml` that is not valid TOML plays through it as well.
- A `subpixel_text` other than `true` or `false` keeps the platform's smoothing and adds one line to stderr: `warning: subpixel_text in <path> is not true or false; text keeps the platform's smoothing`.
- A `shortcuts_on_start` other than `true` or `false` opens the window without the dialog and prints `warning: shortcuts_on_start in <path> is not true or false; the window opens without the shortcuts` on stderr.
- So a typo never stops the window, while every saga command reading the config refuses it, as [Features](config.md#features) states.
- `subpixel_text` is no feature flag, so `saga status --features` does not list it, since it is no per-project setting.

### Updating while it runs

- Whenever its executable's folder changes, the window checks by inode whether the file at its own executable's path is still the one it started from. Once a different regular file stands there, as `cargo install` renames a new build over it, the window saves its tab order and closed tabs and replaces itself with that file, opened on the log with the same projects and with `--all` when it had it, so a running window never shows an old version.
- The new window is given every project the old one watched, those it was started with and those sent to it since. It finds the registry's projects again as the old one did.
- While any button's command runs, the window waits to restart until every such command has exited and the poll after it has finished, so no command's result is lost.
- A path with no file at that moment, as mid-install, or an executable whose file could not be read at start, never restarts the window.
- A replacement that fails to start leaves the window running as it was and adds one line to its stderr starting `warning: `. The window tries again only once yet another file stands at the path.

## Notices

A toast is a small card that shows at the list's right edge for a moment.

- A saga on any tab but the shown one raises a toast when a step waits for the user (`Step waiting for you`), when a chapter is done (`Chapter done`) and when the saga completes (`Saga complete`). Each names the project's folder and the saga, as `<folder>: <saga>`, or the folder alone when the saga is named as it. A step passing raises none.
- A failed press shows a red toast titled `<label> failed` with `<project>: <error>`, naming no tool. An error that opens with `<tool>: ` loses that opening, so no toast opens with `saga, ` or any other tool's name.
- The window decides on `Step waiting for you`, `Chapter done` and `Saga complete` by comparing what it reads with its own last successful poll of that saga. The first poll of a saga, after the window opens or a new run starts, only notes what it finds and raises nothing. A poll that fails changes nothing: the next is compared with the last successful one.
- Several chapters done between two polls raise one `Chapter done` toast naming the last. A saga that completes in that poll raises `Saga complete` alone.
- While the log shows, none of these three raises a toast, since the log's new line says it.
- A click on a `Step waiting for you` toast shows the tab of the saga it names, opening it again when it was closed, and glides the list to that saga's stopped step, as Ctrl+G does, so the step's Accept and Reject are in view. The toast closes on that click.
- A hovered `Step waiting for you` toast lights its surface to show it takes the click. The other toasts take no click but their close button.
- Every toast fades on its own `TOAST_FADE`, in `crates/saga_window/src/toasts.rs`, after it shows, the window waking for it even while nothing else changes. Its close button takes it down sooner.

Where toasts sit:

- They pin to the left column's right edge, just left of the sidebar, inside the step list's own area just under the header. The stack is clipped at the list's bottom edge, so a toast never covers a header, strip or band button.
- The newest sits on top and the oldest fades first. When the window is short or several stack, a toast past the list's bottom is cut off and can fade without being seen whole.
- An activity toast's news still shows in the step list, the tab's ring and sound or the status bar. The error of a strip press the user made also shows in red under the strip's lines.
- A failed press's toast can be the only place its error shows. Cut off, it can fade before its error is read, the request still waiting with its buttons.

Every toast, sound, bell and tab ding comes from one `notice` in `crates/saga_window/src/notices.rs`, so they never disagree about what happened:

- It takes either a poll or a press's result, with what the window saw before.
- A poll answers its activity toasts, its one sound and the tabs it rings or dings together. A press whose command failed answers its `<label> failed` toast and nothing else.
- `sound.rs` only plays a sound, and `toasts.rs` only shapes and fades toasts.

## Window preview

`saga-window-preview`, built beside `saga-window`, shows each of the window's components in every state it can take, on made-up sagas in the shapes `saga` prints. A design is judged there without a running saga in that state.

| Command | What it does |
| --- | --- |
| `saga-window-preview [<component>]` | opens on the component named, or the first; the list at the left chooses another by a click or the arrow keys |
| `saga-window-preview --list` | prints every component's name |
| `saga-window-preview --measure <component> <seconds>` | scrolls a Stress page that long, prints the middle, 95th percentile and worst time a frame took, and quits |
| `scripts/dev/preview [<component>]` | opens the preview and keeps it current as the window's sources change |
| `scripts/dev/preview-screens [<component>...]` | writes `.saga/screens/<component>.png` for each component named, or every one |
| `scripts/dev/preview-stress [<component>...]` | measures each Stress page from a release build |

- A component name it does not hold exits 2.
- It draws through the window's own component functions and palette, never a copy.
- Its tests fail when a component file has no page, when a color is written outside `crates/saga_window/src/style.rs`, when a mix of two colors is not the mix the Palette page says, or when one of that file's colors is missing from the Palette page.
- `scripts/dev/preview` builds a release binary at low priority on each change and restarts the open preview on the component it showed. A failed build keeps the last one open.
- `scripts/dev/preview-screens` and `scripts/dev/preview-stress` each draw on a headless display of their own, so the user's screen is never touched. Both need `sway`, and the first `grim` too. With no component named, `preview-screens` also writes `component-list.png`, the last component opened in a window too short for the list.

The Stress pages hold more than any real saga, each several times the largest one:

- a saga of 2,000 steps, a run log of about 110,000 lines, the same log in the raw view, and a backlog of 2,000 issues, one page for each and one for the saga and the log at once;
- a button that scrolls them end to end, and one that adds lines to the log as a running check does;
- a line saying how long a frame took to draw and how many were drawn a second over the last two seconds.

The preview draws at the display's full rate even without focus, as `saga-window` does.
