---
type: Guide
title: Checks on GitHub
description: How the workflow that checks the Rust app on GitHub is built, how it chooses the jobs and crates that a pull request needs, what each of its jobs runs and how to run the same job on your own computer, how the screen tests are split by measured seconds, what the caches hold and who may write them, how to start only a part by hand, and what to keep when you change it.
tags: [contributing, testing, github, ci]
sources:
  - resource: .github/workflows/rust-ci.yml
  - resource: .github/actions/rust-setup/action.yml
  - resource: scripts/port-ci.mjs
  - resource: scripts/port-ci/steps.mjs
  - resource: scripts/port-ci/gate.mjs
  - resource: scripts/port-ci/plan.mjs
  - resource: scripts/port-ci/screens.mjs
  - resource: scripts/port-ci/libraries.mjs
  - resource: scripts/port-ci/only-libraries.rs
  - resource: scripts/port-ci/desktop.mjs
  - resource: scripts/port-ci/meter.mjs
  - resource: scripts/port-ci/watch.mjs
  - resource: .claude/skills/run-on-github/SKILL.md
---
# Checks on GitHub

`.github/workflows/rust-ci.yml` checks each pull request for all that its change can break, and the whole Rust app each night. On a push to
`main` it fills the caches, and it tests again only when no pull request tested the same files. The [board test gate](board-test-gate.md) says who opens the
pull request and who merges it.

The file says where a job runs and what it waits for. What the job does is one command of `scripts/port-ci.mjs` or
`scripts/port-box.mjs`, and that command does the same on your computer.

## The jobs

| Job | Command | Waits for |
|---|---|---|
| What to play | `node scripts/port-ci/plan.mjs` | |
| Format, licenses, scripts and docs | `node scripts/port-ci.mjs checks`, then `desktop` | |
| Clippy | `node scripts/port-ci.mjs clippy` | |
| Tests, two groups on Linux and on Windows | `node scripts/port-ci.mjs tests screens`, or `core` | |
| Page of the screen tests | `node scripts/port-ci.mjs page` | |
| Pages of the app | `node scripts/port-ci.mjs app-page` | |
| Container, tests that start agents | `node scripts/port-box.mjs ignored` | |
| Screens, in parts | `node scripts/port-ci.mjs screens 1/6` | the page |
| Container, end to end | `node scripts/port-box.mjs specs end-to-end` | the pages of the app |
| Rust app | `node scripts/port-ci/gate.mjs` | all |

`page` and `app-page` need Linux, because their tools are fetched for Linux. On another system `node scripts/port-spec.mjs <file>`
and `cargo run -p kangentic-app -- screens` build the same pages.

- **`Rust app` is the one check a merge needs.** It asks each job how it ended. A job that `What to play` asked for and that was skipped
  is red, because GitHub itself counts a skipped job as passed. Keep the name: the skills and `scripts/tested-tree.mjs` look for it.
- **A step that fails does not hide the next one.** Each job ends on the names of the tests that failed, and says
  why in an annotation. `gh run view <run-id>` prints those as soon as the job has ended, and the log only once the whole run has. Each job
  then says the memory, disk and minutes it used. A computer of GitHub has 4 processors, 16 GB of memory and at least 80 GB of free disk.
- **Tests that start agents or end processes run in the container only,** on GitHub as anywhere else. No command of `port-ci.mjs`
  passes `--ignored` on.
- **The recordings of the original are played again on Windows only,** by the job of the group `screens`. They were made there, and the
  original answers some questions differently on Linux. The tests of the crates compare with the recordings on both.
- **The merge with the desktop repo never fails.** It warns with the names of the files in conflict.
- **No test gets a second try.**
- **`node scripts/port-ci/watch.mjs pr <number>` waits for the checks,** and `run <run-id>` for one run. It says each result once and ends on
  `Checks: green`, `Checks: red` or `Checks: still running`.

## What a pull request plays

`What to play` reads the changed files and gives one of three answers. Its log says which one, and why.

| Answer | When | What runs |
|---|---|---|
| Documents | Only documents changed, and no crate compiles one of them in | The small checks |
| Crates | Only files of crates changed | Clippy and tests for those crates and for all that is built from them. The screens when the page is built from a changed crate. The container and end to end when the app is |
| Everything | All else: the lockfile, a script, a workflow, a spec. Any doubt and any error too | All jobs |

- **No list is kept by hand.** Cargo says what is built from what. What Cargo does not know, such as a test that reads a file of another
  crate, is read from the paths in the source. A crate that no other is built from is started by some script, so it plays all levels.
- **Two states count as good:** `main`, and the pull request at its last green check. The one that leaves less to play decides. So a pull
  request that only caught up plays what `main` brought. `Rust app` keeps the name of the commit it was green on as the name of an
  artifact, `tested-<commit>`, and the next run reads it.
- **The whole check runs on `main` each night.** When it finds what a pull request let through, mend the choice in the same change.

## Which crate is in which group

`GROUPS` in `scripts/port-ci/steps.mjs` names folders. A crate goes to the group with the longest folder that holds it, and to `core`
when none does, so a new crate needs no entry. Each job compiles its own group: with the outside libraries from the cache that is less
work than one job that compiles everything and hands gigabytes of test programs to the others.

## How the screen tests are split

By seconds and not by number of files, with the cut of `scripts/ui-shard-plan.mjs`. The seconds are in `scripts/port-ci/seconds.json`. They
come from a computer of a person until there is a run on GitHub. Replace them then, because another computer gets the proportions
wrong. Each screen job keeps its times for a week as
`screens-<n>`. Get all their `cases.jsonl` files and write the list anew, in a shell that fills in the `*`, such as Bash:

```
node scripts/port-ci.mjs seconds screens-*/cases.jsonl
```

Do that when one part takes a quarter longer than the others. A file that the list does not know is weighed by its number of cases.

## The caches

- **Only a push to `main` saves one.** The job `libraries` does, on Linux and on Windows. A pull request cannot read what another one
  saved, so a cache saved there would only take room of the 10 GB.
- **It holds the outside libraries and none of our crates.** A stand-in for the compiler refuses our crates
  (`scripts/port-ci/only-libraries.rs`), so Cargo builds what lies below them and nothing else.
- **Its name has the system, its version, the lockfile and the scripts that say how to build.** With another lockfile a job begins with
  the newest one of `main` and compiles what differs.

## Starting a part by hand

`/run-on-github` does this from a branch without a pull request, waits for the run and says what failed.

The workflow takes `run` (`everything`, `crates`, `screens`, `container` or `end-to-end`), `names` for the crates or files, and
`system` for crates. A word in `id` names the run, and runs of one branch with different words go side by side. `crates` and `screens` need at least one name, and for the others no name means all. A run by hand ends on the
check `Everything, by hand` or `Chosen part only`, so it can never pass for the check of a pull request.

## Changing it

`tests/unit/port-ci.test.ts` holds what is easy to break: actions of others by their full hash, a token that only reads, no text
of a person inside a command, every job in the last one, and the same cache name on both sides. `actionlint` finds mistakes in the file
itself. It is not part of the check, so run it by hand after a change.

The head of the workflow says how many jobs a pull request starts and how many the account runs at once. Before you add a job, measure
what the slowest one spends its time on: that job alone decides how long a pull request waits. A job runs on a standard computer, by its
plain name. A larger one costs money in a public repo too, and `tests/unit/port-workflow-computers.test.ts` refuses it.
