# Saga compared with others

## Conductor, Archon and Fabro

[Conductor](https://github.com/microsoft/conductor), [Archon](https://github.com/coleam00/Archon) and [Fabro](https://github.com/fabro-sh/fabro) also take coding agents through a file of steps, with commands that check the work and questions for you.
They start the agents themselves, one for each step that needs one. Saga leads the agent you already talk to, and gives it one step at a time.

Conductor, the closest of the three, runs a team of agents. Saga keeps your own agent honest.

| | Saga | Conductor | Archon | Fabro |
| --- | --- | --- | --- | --- |
| Stops when a command step fails | yes | yes | yes | not always |
| Takes up again at the step that failed | yes | yes | yes | not in its local sandbox |
| Waits for approval with nothing left running | yes | no | yes | no |
| Runs command steps side by side | no | no | yes | yes |
| Picks the next step by the last one's result | yes | yes | yes | yes |

### Where they differ

A step's `when` command is how saga picks the next one: it can skip a step.

Saga needs nothing running to keep a question open. With [the stop hook](../README.md#let-saga-wake-your-agent), `saga go` waits beside your agent so that it can wake it when you answer.

Conductor runs agent steps side by side, but refuses command steps there.
Fabro stops at a failed command step only when the workflow routes around it.
Fabro's server holds its questions: stop it, and the waiting run fails until you resume it.
Choose one of them for branches, or for many agents at once.

`cargo bench -p saga --bench compare -- table <folder>` tries every row on all four, with Conductor v0.1.59, Archon v0.21.2 and Fabro v0.254.0.

## Goose

[Goose](https://github.com/aaif-goose/goose) is an agent itself, and saga holds an agent to its steps, so the two can work together.
A Goose recipe is the nearest thing it has to a saga:

| | Saga | Goose recipe |
| --- | --- | --- |
| Holds | many steps, each with a check | one session with an agent |
| Runs the agent for you | no, you bring your own | yes |
| When a check fails | the step stays shut until it passes | restarts up to your limit, then fails |

Choose a recipe to share one task that Goose does from start to finish.
`cargo bench -p saga --bench compare -- table <folder>` tries the last row on both, with Goose v1.64.0.

## Telemetry

Saga collects nothing about you or your work, as [the README](../README.md#no-telemetry) says.
Archon reports usage to its makers unless you opt out: workflow outcomes, models, token totals and cost, with a random id for your install. Its README says it never sends code, prompts or messages.
