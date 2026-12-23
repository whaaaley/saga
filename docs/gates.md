# Gates

How each gate opens, what the reviewer and builder are handed and must answer, and how each run is recorded and shown.

Every step is a gate: a lock that opens only on its key, and only the gate's opener can produce that key.
A step names its gate as `check = { gate = "<name>", ... }`, one of seven, and every gate opens only when its condition holds, never on a failure.
All gates share one lock interface, read from one gate router in `crates/saga/src/gates/`, so each is as hard to get past as the others:

| Gate | Opened by | Key | How the key reaches the lock |
| --- | --- | --- | --- |
| command gate | saga | a one-time unlock id issued to the check's runner | the runner presents it when the check exits 0 |
| agent review gate | the reviewer the user's saga config names | a one-time unlock id saga holds while the reviewer runs | saga presents it with the JSON line the reviewer ends its reply with |
| agent builder gate | saga, once the builder the user's saga config names has run | a one-time unlock id issued to the check's runner | the runner presents it when the step's check exits 0 after the builder |
| user gate | the user | the id of the question the stop asks | the window's Accept or Reject runs `saga accept --id <id>` or `saga reject --id <id> <reason>` |

Every gate goes through the same steps: saga takes the gate's lock and issues a one-time id, storing only its hash; the opener presents the id through one unlock function; the outcome is applied in one state write; and the lock is released.
While a check or review runs, every command that would change its entry exits 2 naming it, as One entry at a time states, and `status` and the window read on.
The agent never sees a gate's id, which is not the id of a question for the user: saga prints none where the agent works and keeps only hashes in `.saga/`.

A command gate is a `command_succeed`, `file_exists`, `file_updated` or `file_sections` step, and the same step shape covers each kind of proof:

```toml
check = { gate = "command_succeed", run = "cargo fmt --check" }                       # format
check = { gate = "command_succeed", run = "scripts/check test" }                      # tests pass
check = { gate = "command_succeed", run = "! scripts/check test" }                    # tests fail first
check = { gate = "command_succeed", run = "grep -c TODO src/main.rs; test $? -le 1", output = "0" }  # a count is zero
check = { gate = "file_exists", path = ".saga/probe.md" }                             # a file is there
check = { gate = "file_updated", path = ".saga/decisions.md" }                        # a file was written this step
check = { gate = "file_sections", path = "README.md", sections = ["## Install", "## Usage"] }  # a file holds each heading
check = { gate = "agent_review" }                                                     # the reviewer approves
check = { gate = "agent_build", run = "scripts/check lint && scripts/check test" }    # the builder writes, the check decides
check = { gate = "user_review" }                                                      # the user signs off
```

A run, as [`saga go`](commands.md#saga-go) states, runs the check itself, under the gate's lock for the whole run, as its own process group bounded by `CHECK_TIMEOUT`, set in `crates/saga/src/main.rs`; every result, pass or fail, goes through the unlock, and a timed-out check rejects with `check timed out` rather than counting as a failing exit.
A check ends when its command exits: saga stops any process the command left running in its group, so a background process never holds the check open.
A check can read saga but never change it: every command that writes a saga exits 2 with `a check cannot change a saga` from inside a check.

A user gate is a `user_review` step, `check = { gate = "user_review" }`: a run reaching it stops with a `sign-off` question, which the user answers with Accept or Reject as [Stops](commands.md#stops) states.

An agent review gate is an `agent_review` step, `check = { gate = "agent_review" }`.
A run hands the work to the reviewer the user names in their saga config, so the working agent never picks its own reviewer:

```toml
[saga]
hooks.review = "sh scripts/review"
```

- The saga config is the person's, read from the global `config.toml` and the project's `.saga/config.toml` as [Where saga finds its config](config.md#where-saga-finds-its-config) states, whose `[saga]` table holds `hooks.review`, the agent review command saga runs through `sh -c` in the project folder, so the person's own config chooses the command a run starts.
- `hooks.review` names a command, never a reviewer session: a run starts it with `SAGA_REVIEW_DIR` set to `review/<saga>/` in saga's own state folder for the project, `$XDG_STATE_HOME/saga/<project>/` as Sign names it, outside the project the agent writes, which saga creates and clears whenever the saga starts over, where a reviewer may keep files of its own.
- A configured command, `hooks.review`, `hooks.build`, each command of `saga.agents` and `hooks.issues`, may hold saga's own placeholders, each the lowercased name of a `SAGA_*` variable that command's run is given, written in braces: `{review_dir}` in a review command and `{build_dir}` in a build command, so a command can pass the folder as an argument.
- Every command reading the saga config, `saga init` and `saga issues` included, reads each configured command as written, its placeholders unexpanded, since their values differ by saga and reviewer.
- Only as a run starts does saga expand each placeholder to its run's own value, `review/<saga>/` or `review/<saga>/<k>/` for a reviewer `<k>` of a list, and `.saga/build/<saga>/`, each written single-quoted as one word, then run the command through `sh -c` as before.
- Any other `{<name>}` exits 2 at any command reading the saga config with `cannot read <path>: saga.<key> uses {<name>}, which is not <names>`, `<key>` being `hooks.review`, `hooks.build`, `hooks.issues` or `agents.<name>`, and `<names>` the bare names that key takes joined by ` or `, as `review_dir`, or `nothing` for `hooks.issues`; each command of `saga.agents`, a single command or a list item alike, takes `review_dir` or `build_dir`.
- A placeholder must stand as a whole word of its own outside every quote, since saga writes its value single-quoted as one word; one inside quotes or a larger word, as `"{review_dir}"` or `--dir={build_dir}`, exits 2 at any command reading the saga config with `cannot read <path>: saga.<key> uses {<name>} inside quotes or a larger word, which saga writes only as a whole word`.
- A step naming an agent whose command uses the other gate's placeholder, `{build_dir}` on an `agent_review` step or `{review_dir}` on an `agent_build` step, exits 2 at any command with `step <n> of <path> names agent <name>, whose command uses {<placeholder>}, which an <gate> step does not give`.
- The [Recommended config](config.md#recommended-config) section holds a saga config to start from.
- `SAGA_REVIEW_DIR` sits outside the project rather than in the tree the agent under review edits, so the agent never writes the reviewer's session.
- saga reads the reviewer from the saga config alone, the most specific `hooks.review` as [Where saga finds its config](config.md#where-saga-finds-its-config) states: a saga file holding `reviewer` is invalid as any unknown key is, and no environment variable names one.
- `hooks.review` may instead be a list of commands, as `["sh scripts/review", "sh scripts/review --model <other model>"]`, each one reviewer, `<k>` its place in the list from 1; a single string is one reviewer, as before.
- A run starts every reviewer of a list on the same brief, all at once, each with its own one-time unlock id and its own `SAGA_REVIEW_DIR`, `review/<saga>/<k>/` in saga's state folder for the project, so no reviewer resumes another's thread; with a single string `SAGA_REVIEW_DIR` stays `review/<saga>/`.
- A reviewer's answer, the JSON line it ends with, records that reviewer's verdict and changes nothing else; once the last reviewer has answered or given none, saga applies one outcome in one state write: any `escalate` stops the run for the user with each escalating reviewer's reason, as `[<k>] <reason>` joined by `; `; else the findings of every rejecting reviewer that stand, as [Which findings stand](#which-findings-stand) states, reject the step, each opened by `[<k>] `, numbered from 1 across the list in list order; else nothing stands against the step and it passes.
- A reviewer that gives no answer counts as `escalate` with `the reviewer gave no answer`, so one silent reviewer never lets a step pass.
- A reviewer of a list whose last line is no answer gets its follow-up as soon as it exits, while the others still run, so a slow reviewer never delays another's follow-up.
- `REVIEW_TIMEOUT` bounds the whole review, from the first reviewer's start to the last one's answer, and stops every reviewer still running when it passes, each rejecting with `review timed out` as a single reviewer does.
- A review cancelled while a list runs stops every reviewer's process group; a run whose process dies leaves its reviewers running, and the next command that takes the lock takes the review over, as Reviews states.
- Each reviewer of a list writes its output as it arrives into its own part log, `.saga/agents/<saga>.<k>.part`, and once it ends saga appends its whole run to the agent log in one write, headed `reviewer <k> step <n>: <goal>` with its own `run:` lines, in the order the reviewers end, so two reviewers' lines never interleave; `--agent-output` prints that head when it is the latest run's, a single reviewer's head stays `reviewer step <n>: <goal>` and its lines stream into the agent log as before, and saga removes each part log once its run is appended.
- While a list review runs, `--agent-output` prints the latest appended run, so the sidebar shows each reviewer's run once it ends.
- A list that is empty, or holds an item that is not a string or holds only whitespace, exits 2 at any command reading the saga config with `cannot read <path>: saga.hooks.review must name at least one command`, before any reviewer runs.
- An `agent_review` step may hold `brief`, a text saga places in the brief after its fixed opening, the line naming the step, the saga, the project and the goal and the lines telling the reviewer to find and read the step's changes in the working tree, what a finding holds and what each level means, which always stay; saga then writes the settled decisions, the verdict instruction and `unlock id: <id>` after it, so a template only adds what to read and how to judge.
- The brief names no place for the reviewer to start reading, such as `git diff --stat`: three reviews of one passed step's brief in fresh sessions with such a line took a median of 90,197 input tokens, new and cached together, against 67,400 for three without it, so it was left out.
- `brief` fills `{goal}` with the step's goal, `{project}` with the project's absolute path, `{saga}` with the saga's TOML name and `{step}` with the step's number; any other `{<name>}` exits 2 at any command with `brief in <path> uses {<name>}, which is not goal, project, saga or step`, a `brief` on any other gate with `brief is allowed only on an agent_review step`, and one holding only whitespace with `brief in <path> is empty`.
- The reviewer reads its brief on standard input, the brief's last line reading `unlock id: <id>`, and prints its reply on standard output, ending with one JSON line, its only way to answer, its last line that is not blank, which saga parses with serde_json against one schema:

  ```json
  {"verdict": "reject", "id": "<id>", "findings": [{"rule": "A second start never loses a project", "at": "src/a.rs:3", "lines": "let _ = sent;", "problem": "a failed send is dropped", "level": "certain"}]}
  ```

  - `verdict` is `approve`, `reject` or `escalate`, and `id` is the unlock id the brief named;
  - `findings`, a list, goes with `reject`, each finding an object holding the five strings `rule`, `at`, `lines`, `problem` and `level`, none of them blank, as [What a finding holds](#what-a-finding-holds) states;
  - `reason`, a string, goes with `escalate`, the reason only the user can decide;
  - every key is required for its verdict and no other key is allowed, so `approve` holds `verdict` and `id` alone, `reject` those and `findings`, and `escalate` those and `reason`;
  - a `reject` left with no finding is presented as `escalate` with `the reviewer rejected without findings`, so a reject never records a blank finding.
- Any other last line, such as text, a JSON line that does not parse, one naming another id, a verdict or level saga does not know, a missing key or an extra one, or a finding with a blank part, is no answer, so JSON quoted earlier in the reply never counts and only the line the reviewer ends with does; when it exits, saga reads that line once its output ends, or `OUTPUT_GRACE`, set in `crates/saga/src/gates/check.rs`, after the exit when a child it left still holds the output open, and when the line is no answer saga runs the same `hooks.review` command once more, so a reviewer that resumes its own thread answers in the same session, with a follow-up on standard input showing the JSON line it expects with the same id and asking it to resend its review, and reads that reply's last line the same way; only when the follow-up also gives no answer, or `REVIEW_TIMEOUT`, in `crates/saga/src/gates/check.rs`, passes first, does saga present `escalate` with `the reviewer gave no answer`.
- Each of these reviewers reads the brief on standard input and prints its reply:
  - Claude Code: `claude -p`.
  - Claude Code or Codex through the starter set's `library/scripts/review`, copied into `~/.config/saga/scripts/` and named in the global config as `sh scripts/review claude` or `sh scripts/review codex`, or into a project's own tree for a project's `.saga/config.toml`, as [Where saga finds its config](config.md#where-saga-finds-its-config) states, either agent held read-only, its shell included.
    It keeps one conversation per agent and saga run: when `$SAGA_REVIEW_DIR/<agent>` is missing it starts a new one, and otherwise resumes the one whose id that file holds, so each reviewer keeps one thread for the life of the run, every step and round of it, while other runs, other sagas and the other reviewers of a list, each given its own `SAGA_REVIEW_DIR`, never read it.
    It writes that id once a review ends with exit status 0, and removes the file when one does not, so a conversation the agent no longer has never blocks the next review.
    saga clears `SAGA_REVIEW_DIR` whenever the saga starts over, so a new run starts a new conversation, and no session id sits in the saga config.
    `--new`, right after the agent's name, starts a conversation of its own for each review and leaves the kept one alone, going on with it only when saga asks again within the same review. It passes every other argument after the agent's name on to that agent, such as `--model`, and prints no token line; with no agent, or one it does not know, it prints `usage: review claude|codex [--new] [<flag>...]` on standard error and exits 2.
  - Gemini CLI, which answers once and exits when its input is piped: `gemini`.
  - opencode, handed the brief as its message by a project script holding `opencode run "$(cat)"`, named as `sh <script>`, or set as `hooks.review` itself.
- A run reaching an agent review step naming no agent stops before issuing any id with `no agent review set: run saga init or add saga.hooks.review to <path>` when no config file sets `hooks.review` or it holds only whitespace; with `cannot read <path>: <reason>` when a config file cannot be read for any other reason, is not valid TOML, or holds a `saga` that is not a table, a key in `saga` other than `hooks`, `agents`, `round_cap`, `features` and `kinds`, `agent_review`, `agent_build` and `issues` included, named as `saga.<key> is not a saga setting`, or a `hooks.review` that is neither a string nor a list, named as `saga.hooks.review is neither a command nor a list of commands`, and with `cannot read <path>: saga.hooks.review must name at least one command` for a list that is empty or holds an item that is not a string or holds only whitespace.

### What a finding holds

A reviewer shows its evidence, so a finding that cites a line that is not there, or that its own author could not confirm, never costs a round:

| Part | What it holds |
| --- | --- |
| `rule` | what the lines break, in the reviewer's words: a rule of the project by its title, the step's goal, or, for a bug, what the code must do |
| `at` | the file, then `:` and the line or `<first>-<last>`, as `src/a.rs:3`; the path is read from the project folder, or as it stands when absolute |
| `lines` | the lines of that file the finding rests on, copied as they stand |
| `problem` | what is wrong with them |
| `level` | how sure the reviewer is, never how much the finding matters |

| Level | When the reviewer picks it |
| --- | --- |
| `certain` | the quoted lines alone show it, to anyone reading them beside the rule |
| `likely` | it follows from the quoted lines and something else the reviewer read or worked out |
| `doubtful` | the reviewer could not confirm it: a guess, a question or a taste |

- The brief states both tables in a few lines, so every reviewer learns them from saga, and says that a finding about something missing quotes the lines where it belongs and is `likely` at most.
- saga writes a finding as one line wherever it shows one, `<at>: <problem> (rule: <rule>)`, a newline inside a part joined into a space.

### Which findings stand

Only findings that stand reach the agent. saga decides on each in this order:

1. A `doubtful` one is skipped, its reason `doubtful`.
2. saga looks for the quoted lines in the file `at` names: the same lines in the same order, one after the other, comparing each without the spaces at its start and end and passing over blank lines on both sides. The line number is not compared, since it may be off.
3. A quote it cannot find sends the review back to the same reviewer, by the same `hooks.review` command, with a follow-up naming each such finding. The answer to it replaces the first one whole. A finding whose quote is still not found is skipped, its reason `the quoted lines are not in <file>`; when the follow-up gives no answer, the first answer counts and its findings with no quote found are skipped so.
4. A `certain` one left stands.
5. A `likely` one left goes to a second opinion, and stands unless that finds it wrong.

- A reviewer is sent back at most once for its quotes and at most once for a reply saga cannot read, both within the one `REVIEW_TIMEOUT` of its review.
- A step none of whose findings stand passes, as an approval does, and the output says how many were skipped.
- `review timed out` and `review interrupted` are saga's own words, not a reviewer's finding, so they always stand.
- A review another command takes over, as [Reviews](commands.md#reviews) states, skips only `doubtful` findings and those already skipped: nobody is left to ask about a quote or a `likely` finding, so each of those stands.

### The second opinion

- It is one more run of the same `hooks.review` command, the first of a list, started once every reviewer has answered, on every `likely` finding left of all of them. No run starts when there is none, or when any reviewer escalated.
- Its `SAGA_REVIEW_DIR` is `review/<saga>/second/` in saga's state folder for the project, emptied before each run, so it shares no conversation with the reviewer.
- Its brief names the step, then lists each finding's rule, place, lines and problem, numbered from 1, as a claim to test in the files. It names neither the level nor that a reviewer made the claim.
- It ends its reply with one JSON line, read as a reviewer's is:

  ```json
  {"id": "<id>", "judged": [{"finding": 1, "stands": true}, {"finding": 2, "stands": false, "reason": "line 40 checks it first"}]}
  ```

- `reason` goes with `stands` false and is left out with true. A finding judged false is skipped, its reason `the second reviewer: <reason>`; one the answer leaves out stands.
- Any other last line, a finding number that was not listed or is given twice, a run that exits without an answer, or one still running after `REVIEW_TIMEOUT` of its own, judges nothing: every finding stands, and the round says `second opinion failed: <why>`, `<why>` being `it gave no answer`, `it timed out` or `could not start`. It gets no follow-up. So a failed second opinion never skips anything.
- Its id opens no gate: it only ties the answer to this run.
- It is part of the same round, so it adds nothing to the round count.
- The agent log heads it `second-opinion step <n>: <goal>` and `run: started <epoch ms> second-opinion round <r>`, with the model as a reviewer's line has it, and its tokens count in that round. The sidebar draws it in the round of the reviewers it follows, named `second opinion`, with its own bar reading `second opinion / <s> of <n> stand` and, under it, each finding it found wrong with its reason; its JSON line is never drawn as text.
- Under the output of the run that decided it, saga writes one line for each skipped finding, `saga: skipped: <finding>: <reason>`, and `saga: second opinion failed: <why>` when it failed. The reviewer's own answer above keeps each finding whole.

An agent builder gate is an `agent_build` step, `check = { gate = "agent_build", run = "<command>" }`, whose work goes to a builder agent the user names beside the reviewer, so the agent working the saga manages it while another agent, such as a local model, writes the code:

```toml
[saga]
hooks.review = "sh scripts/review"
hooks.build = 'opencode run "$(cat)"'
```

- A run reaching an `agent_build` step, or on a running fix of one, hands the step to the `hooks.build` command before running its check, as a run hands an agent review gate to the reviewer, so the working agent never writes that step's code itself; the command runs through `sh -c` in the project folder with `SAGA_BUILD_DIR` set to `.saga/build/<saga>/`, which saga creates and clears whenever the saga starts over, so a builder keeps its own session there as a reviewer does in `SAGA_REVIEW_DIR`.
- The builder reads its brief on standard input: the step's goal, its chapter's label when it has one, its check as the `check:` line words it, and each line of `.saga/decisions.md` when that file exists.
- While the builder runs, `saga status` prints `running: build` for the step, and every command that would change its entry exits 2 with `a build of step <n> is running; wait for it to finish`, as a running check refuses.
- The builder's work comes back as its edits to the working tree, never as a verdict: once the builder exits, saga runs `run` under the gate's lock and the gate opens only when it exits 0, a builder that exits non-zero still having its check run, since the check alone decides; a failed check stops the run with `stop: build failed: <reason>` and counts one failure as any failed check does, and `saga go` hands the step to the builder again.
- A builder that runs past `BUILD_TIMEOUT`, in `crates/saga/src/gates/build.rs`, is stopped with its process group, and the run stops with `stop: build failed: builder timed out`, counting one failure and running no check.
- Every builder and reviewer run saga starts, a follow-up included, writes its standard output and standard error as they arrive into the agent log `.saga/agents/<saga>.log`, which saga heads with one line `<agent> step <n>: <goal>`, `<agent>` being `builder` or `reviewer`, as the run starts, appending each line the agent prints as it prints it; a run of the same step as the last run, as a later review round or a follow-up, adds a blank line and its own head line after what the log holds, so every round of a step stays in the log, and so does a `command_succeed` check a run went on to after a pass, so every command check of such a chain stays in the log, while a `file_exists`, `file_updated` or `file_sections` check of the chain writes nothing to it, as such a check never does, its `passed step <n>` line in the terminal its only record, while any other run of another step empties it first; a saga started over or ended removes its log.
- Beside the log saga keeps the run's record, `.saga/agents/<saga>.run`, holding when the run started and, once it ends, when it ended and its outcome: a review's `approved`, `rejected`, `escalated`, `cancelled` or `interrupted`, a reviewer run saga could not read `no verdict`, one sent back for its quotes `sent back`, a second opinion `<s> of <n> stand` or `no verdict`, and a build's `check passed`, `check failed`, `builder timed out` or `cancelled` once the check after it decides.
- Under each run's head line saga writes `run: started <epoch ms> <agent>`, `<agent>` being `builder`, `reviewer` or `check` as in the head line, so each round keeps its own kind, every reviewer, each of a list writing `reviewer <k> <name>` and a single one `reviewer <name>` as the next point names it, and as the run ends it writes `run: ended <epoch ms> <outcome>` after the run's last line, the outcome being the one the run record holds, so every round in the log carries its own start, end and outcome.
- Every head line also carries the round of the step it belongs to, from the state, as ` round <r>` after the agent, a follow-up writing the round of the review it follows up and a check or builder of a step with no review `round 1`; a reviewer's head line names it by the word after `--agent` in its command, else the file name of the script it runs, as `review` for `sh scripts/review`, and adds ` model <m>` when the command holds `--model <m>`, a single reviewer written with no place, so the sidebar groups every launch of one round, follow-ups included, under one `ROUND <r>` head by that field rather than by counting launches, and its head row names each reviewer as `<name> (<model>)`, or `<name>` alone when its command names no model.
- The window shows the agent's and the tools' text exactly as printed, never rewording, joining or trimming it, and drops only the prefixes saga and the script add and any terminal escape sequence or other control character but a tab, as a colored `cargo fmt --check` diff prints, which it never draws as text; the agent's text and saga's lines wrap as the sidebar's prose does, a unified diff among them drawing its rows unwrapped and scrolling sideways as the diff rules below state, while a command line too long for the sidebar is cut off on screen alone.
- The window's sidebar starts each round with a row holding `ROUND <r>` in capitals, `<r>` the `round <r>` field of its head lines, so every launch of one round, a follow-up included, stays under its round's one row, a rule running right and the round's start time at its end, from its `run: started` line, shown alike while the round runs and once it ends, with no word before it, as `.saga/design/round-times.png` draws, drawn in the same Inter at the same secondary size and weight by the same header component as the list's chapter headings, as `.saga/design/shared-header-sidebar.png` draws; the round's commands draw as one full-width band with no gap between them, each command after a `$` with its further lines under it and `exit <code>` in red at the right of one that failed.
- A command band's command after `$` is colored as shell, by syntect's bundled shell syntax rather than tree-sitter, each scope mapped onto the same One Dark colors by its first part as a diff's captures are, its further lines and `exit <code>` drawn as before; the agent's prose, saga's lines and a check's printed lines are never colored, so no line of the agent's text is read as code.
- A round's `saga: ` lines draw under a bar reading `Result / <verdict>`, the verdict from the round's `run: ended` outcome, red when rejected or escalated and green when approved, with the round's tokens and then its duration at the bar's right; the tokens line and the `run:` lines are not drawn as text, and a round still running has no bar.
- A review by several reviewers draws as one round, as `.saga/design/reviewers-per-round.png` and `reviewers-approved.png` draw: its head row reads `ROUND <n> / <names>`, each reviewer's name from its `run: started <epoch ms> reviewer <k> <name>` line joined by `, ` in list order, and each reviewer's output ends with its own bar in place of `Result`, `<name> / <verdict>`, the verdict from its `run: ended` outcome, green when approved, red when rejected or escalated and amber `no answer` when it gave none, its tokens and duration at the bar's right and its findings or reason under it; a reviewer line with no name draws `reviewer <k>` in its place, and a round of one reviewer keeps its `Result / <verdict>` bar.
- A reviewer round's verdict line, any line of its output that is a JSON object with a `verdict` of `approve`, `reject` or `escalate`, is never drawn as text, however many times the round printed it; under the round's bar the sidebar draws the last such line's answer, as `.saga/design/verdict-findings.png` draws: for `reject` each finding on its own, its number and `.` in red, then its `at` in the text color on its own line and its `problem` muted under it, each wrapped to the sidebar's width; for `escalate` its `reason` as one muted line; and for `approve` nothing; a line that does not parse as such an object draws as the agent's text, and a round with no such line draws nothing under its bar.
- Every other line draws as the agent's text, and consecutive rounds sit further apart than the lines within a round.
- Every check a step runs, a `command_succeed` or `agent_build` check a run starts, writes into the same agent log through the same path as an agent run, so the sidebar shows it as it shows a builder or reviewer: saga heads it `check step <n>: <goal>` and `run: started <epoch ms> check text round <r>`, the round field after the agent and its `text` as on every head line, writes the check as one command line `tool: <run>`, each line the check prints to standard output or standard error as `tool+ <line>` as it arrives, `tool exit <code>` when it exits non-zero, and `run: ended <epoch ms> <outcome>`, the outcome `check passed`, `check failed` or `check timed out`.
- A check after a builder run is no run of its own: it writes no head or `run:` lines, only its `tool:`, `tool+` and `tool exit` lines after the builder's last line and before the builder's `run: ended` line, so the builder's round holds the check that decided it, its outcome and duration staying the build's as the run record holds them.
- A round whose `run: started` line names `check` draws its head row reading `CHECK` in place of `ROUND <n>`, each round by its own kind, so a reviewer round before a check keeps `ROUND <n>`, its command band holding the check's command alone, then the lines it printed in muted text on the sidebar's own background at its edge padding, and its `Result / <outcome>` bar, green when passed and red otherwise, with its duration at the bar's right.
- A check with `output` still keeps its standard output out of the terminal, as Gates states, while the log and the sidebar carry it; a `file_exists`, `file_updated` or `file_sections` check runs no command and writes nothing to the log.
- The agent's text draws as the lines it printed, in JetBrains Mono, never reworded or restyled, except that a unified diff among them draws as a diff, as below.
- The agent's lines between two command bands form one run, and a diff is found within a run, so a diff never reaches across a command band.
- A blank line among the agent's text draws at half a line's height, so a paragraph break spaces the text without spending a whole line, while blank lines before its first line or after its last draw nothing, so the text sits as far from a band above or below it as any other.
- A line an agent run prints that is one JSON object, `{"tokens": {"new": <new>, "cached": <cached>}}`, which saga parses with serde_json against one schema as it parses the reviewer's verdict line, `tokens` holding exactly the keys `new` and `cached`, each a whole number of at least 0, and the object no other key, adds them to the token count of its step's round under way, the round `saga status` prints, which saga keeps in the saga's state for every run and follow-up of that round and never empties, a check or builder run of a step with no review counting as round 1; any other line, a malformed one or one failing the schema included, is only logged.
- A token line is one launch's cost: each run saga starts prints at most one, counting only what that run spent, never a session's running total, so a round's count is the sum of its launches and a resumed session's earlier launches are never counted again.
- `saga status --saga <name> --tokens` keeps each round's count apart, printing one line per round that reported tokens, `<n> <round> <new> <cached>`, in step order and then round order, so a passed step keeps every round's count, and nothing for a saga none of whose runs reported tokens, exiting as `saga status` does; it takes no other flag beside `--saga`, and a bare `--tokens` exits 2 with the usage.
- The window's step list shows each round's count beside that round's `round <k>` label under the step's goal, as the findings section states, as `<new> new, <cached> cached` in the palette's faint color, one step dimmer than the label's muted color and never faded by opacity, each written in thousands as `84k`, millions as `1.2M` past a million, or billions as `1.2B` past a billion, and a round that reported none shows no count.
- Once a builder or reviewer exits, saga waits at most `OUTPUT_GRACE` for the output it printed to reach the log before the run reads as ended, so a descendant that left the run's process group and keeps its output open never holds the command, and nothing that descendant prints later reaches the log.
- The log is a record for the user to read and decides nothing: the agent's answer still reaches saga only as Gates states, and the unlock id saga hands the reviewer is written as `<id>` in place of every place it appears, so the log never shows a key.
- A log saga cannot create or write adds one line to stderr starting `warning: ` and changes nothing else, the run and its outcome going on as without it.
- saga feeds the brief on standard input to both `hooks.review` and `hooks.build`, so a command that keeps one session across steps reads it from there.
- A builder briefed on a fix step reads that fix's findings under `Findings to fix:`, one `<k>. <finding>` per open finding of the review the fix answers, so the findings reach the builder the same way.
- A builder script, as `scripts/build` named as `sh scripts/build --conversation <id>` in the global config's `scripts/` folder, hands the brief to `agy -p` with every argument it is given, so the builder resumes that conversation; saga ships none, and a person writes one to fit their agent.
- Each of these agents keeps one session across steps when the command names it:
  - Claude Code: `claude -p --resume <session id>`, reading the brief on standard input.
    Start the session once with `claude -p --session-id <uuid>`, choosing the uuid yourself, or copy the id `/status` shows in an interactive session.
  - Codex: `codex exec resume <session id> -c 'sandbox_mode="workspace-write"' -` for a builder, or `sandbox_mode="read-only"` for a reviewer, where `-` reads the brief from standard input.
    `codex exec` prints the session id in its header when the session starts, and `codex exec resume --last -` resumes the newest one instead.
  - Antigravity CLI: `agy -p "$(cat)" --conversation <id> --settings .saga/agy-settings.json`, handed the brief as its prompt.
    `agy conversations list` shows each saved conversation's id.
    The `--settings` file is a JSON object of `settings.json` keys for that session only, never saved, and must allow every command a headless build runs, such as `scripts/check`, since no one is there to approve a prompt.
- A run reaching an `agent_build` step naming no agent stops before running anything with `no agent build set: add saga.hooks.build to <path>` when the saga config names none or `agent_build` holds only whitespace, and with `cannot read <path>: <reason>` for an unreadable config or an `agent_build` that is not a string.
