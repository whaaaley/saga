# Running a saga in CI

A CI job can run a saga from its first step to its last, and pass only when every step has passed.
This page shows how in GitHub Actions and in Azure DevOps.

`saga` runs on Linux, on a Mac with an Apple processor, and on Windows only inside WSL, so give the job a Linux or a Mac runner.
The examples use Linux.
A job needs no `saga-window`.
That runs on Linux, on a Mac with an Apple processor and on Windows itself.
The examples run this saga, saved as `sagas/release.toml`:

```toml
version = 1
name = "Release"

[[step]]
prompt = "Make the tests pass"
check = { gate = "command_succeed", run = "sh scripts/test" }

[[step]]
prompt = "Build the release notes"
check = { gate = "command_succeed", run = "sh scripts/notes" }
```

## The three commands

Every job runs the same three commands, in this order:

```sh
saga start release
saga go
saga status
```

1. `saga start` starts the saga at its first step.
2. `saga go` runs every check it can, and stops at the first one that fails.
3. `saga status` decides whether the job passes. Always end with it: `saga go` exits 0 when a step waits for a person, and `saga status` does not.

## What each exit code means for a job

| Exit code | From | What it means | The job |
| --- | --- | --- | --- |
| 0 | `saga status` | every step has passed | passes |
| 0 | `saga go` | nothing failed, but a step may still wait for a person | is not decided yet, so run `saga status` |
| 1 | `saga status` | the saga is not finished: a check failed, or `saga go` was never run | fails |
| 2 | `saga go` | a check failed or a reviewer rejected the work, and the lines above say why | fails |
| 2 | any command | the command was refused, such as for a saga file with a mistake in it | fails |
| 3 | `saga status` | a step waits for a person | fails, unless you handle it as [below](#when-a-step-waits-for-a-person) |

## GitHub Actions

Name saga's action and the saga to run:

```yaml
- uses: whaaaley/saga@v1
  with:
    saga: release
```

It installs the newest release of `saga` and runs the three commands, so the job passes or fails as the table above says.
Saved as `.github/workflows/saga.yaml`, this is a whole workflow, which you start from the repository's Actions tab:

```yaml
name: Saga
on: workflow_dispatch

permissions:
  contents: read

jobs:
  saga:
    runs-on: ubuntu-24.04
    steps:
      - uses: actions/checkout@v7
      - uses: whaaaley/saga@v1
        with:
          saga: release
```

- It runs on Linux with an x86-64 processor and on a Mac with an Apple processor, such as GitHub's `ubuntu-24.04` and `macos-latest`, the two it was tried on.
  On any other runner it fails and says so.
- Later steps of the job can run `saga` too.
- `v1` stands on the newest release, and moves with each new one.
  To stay on one release, use the workflow below, and write `releases/download/v0.23.0` in its URL in place of `releases/latest/download`.

### Without the action

The same job with the commands written out, for a repository that doesn't allow saga's action, or a job that needs a step between the commands:

```yaml
name: Saga
on: workflow_dispatch

permissions:
  contents: read

jobs:
  saga:
    runs-on: ubuntu-24.04
    steps:
      - uses: actions/checkout@v7
      - name: Install saga
        run: curl -sSfL https://github.com/whaaaley/saga/releases/latest/download/saga-linux-x86_64.tar.gz | sudo tar -xz -C /usr/local/bin saga
      - name: Run the saga
        run: |
          saga start release
          saga go
          saga status
```

GitHub stops a `run` block at the first command that fails, so a failed check ends the job at `saga go`.

## Azure DevOps

We have not tried this example on Azure DevOps.
Save it as `azure-pipelines.yml`:

```yaml
trigger: none

pool:
  vmImage: ubuntu-24.04

steps:
  - checkout: self
  - bash: curl -sSfL https://github.com/whaaaley/saga/releases/latest/download/saga-linux-x86_64.tar.gz | sudo tar -xz -C /usr/local/bin saga
    displayName: Install saga
  - bash: |
      set -e
      saga start release
      saga go
      saga status
    displayName: Run the saga
```

Keep the `set -e` line. Without it, Azure DevOps runs every command and looks only at the last one.

## When a step waits for a person

A `user_review` step asks a person to press Accept, and a CI machine has nobody to press it.
`saga go` stops there, and `saga status` exits 3, so the job fails rather than passing work that nobody approved.

With `approve_for_me` in the machine's global config, your reviewer answers first, and only a step it leaves to a person stops the job.

The simplest answer is to leave `user_review` steps out of a saga you run in CI.

To keep one, split the work into two jobs and let your CI ask the person.
The first job runs up to the question, then saves the saga's state, `.saga/state/`, and the saga's own file, `sagas/release.toml`.
The second job starts only once a person approves it, then answers the question and goes on.

In GitHub Actions, first create an environment named `release` in the repository's settings, and give it required reviewers.
Without them the second job approves the work by itself.
Then replace the `jobs` part of the workflow:

```yaml
jobs:
  work:
    runs-on: ubuntu-24.04
    steps:
      - uses: actions/checkout@v7
      - name: Install saga
        run: curl -sSfL https://github.com/whaaaley/saga/releases/latest/download/saga-linux-x86_64.tar.gz | sudo tar -xz -C /usr/local/bin saga
      - name: Run the saga up to the question
        run: |
          saga start release
          saga go
          code=0
          saga status || code=$?
          test "$code" -eq 3
      - uses: actions/upload-artifact@v7
        with:
          name: saga-state
          path: |
            .saga/state/
            sagas/release.toml
          include-hidden-files: true

  approved:
    needs: work
    environment: release
    runs-on: ubuntu-24.04
    steps:
      - uses: actions/checkout@v7
      - name: Install saga
        run: curl -sSfL https://github.com/whaaaley/saga/releases/latest/download/saga-linux-x86_64.tar.gz | sudo tar -xz -C /usr/local/bin saga
      - uses: actions/download-artifact@v8
        with:
          name: saga-state
          path: .
      - name: Accept, and run the rest
        run: |
          saga accept
          saga go
          saga status
```

- The second job starts from a fresh checkout. If later steps need files the first job made, upload and download those too.
- `saga start` writes an id into `sagas/release.toml` for each step, and the state names the steps by those ids. A fresh checkout has the file without the ids, so without the saved copy the second job would start again from step 1.
- This handles one question. A saga with two needs a third job.
- In a public repository anyone who is signed in can download the saved state, which holds the titles of your steps and the results of each check.

In Azure DevOps, a deployment job whose environment has an approval does the same. We have not tried that either.

## Running an agent in the job

The jobs above only check work that is already there.
To have an agent fix what a check finds, replace the `saga go` and `saga status` lines with these, where `your-agent` is the command that starts your agent with a prompt:

```sh
for round in 1 2 3 4 5; do
  if saga go; then break; fi
  your-agent "Run saga status, fix what it names, and stop. Never run saga accept or saga reject."
done
saga go
saga status
```

The loop gives the agent up to five tries. The `saga go` after it checks the fifth one, and the job fails if the work is still not done.
Your agent also needs a key in the job, and permission to edit files.
Block it from running `saga accept` and `saga reject`, as [the README shows](../README.md#keep-the-buttons-yours), so that it cannot approve its own work.
A saga with an `agent_review` step also needs a reviewer in the job, as [Add a reviewer](../README.md#add-a-reviewer) shows.

## What has been tried

| Example | Tried |
| --- | --- |
| The GitHub Actions workflow with saga's action | on GitHub, on Linux and on a Mac, with saga v0.23.0 and the action's own files from a branch, since `v1` came later: it passed, failed with exit code 2 on a failing check and on a saga that isn't there, and failed with exit code 3 on a `user_review` step |
| The GitHub Actions workflow without the action | on GitHub, with saga v0.3.0: it passed, failed with exit code 2 on a failing check, and failed with exit code 3 on a `user_review` step |
| The two jobs with a question between them | on GitHub, with saga v0.3.0, with no `environment` line, so nobody was asked to approve: the second job went on from the question to the end |
| The agent loop | with a small script in place of an agent: on GitHub where its first fix was right, and on our own machine where only its fifth was, and where none was |
| Azure DevOps | not tried |
