---
name: test-local
description: Rebase the task branch onto local main, run its tests on this computer, fix what fails, commit locally, then stop. No column runs it any more. The Testing column runs /pull-request. For a test run that fixes nothing, use /test.
allowed-tools: Read, Glob, Grep, Edit, Write, Bash(git:*), Bash(npm:*), Bash(npx:*), Bash(node:*), Bash(cargo:*), Agent
---

# Test Local

**Out of use.** The Testing column runs `/pull-request`. This one stays until two cards went through pull requests.

Get a task's branch passing on this computer, on top of the current local `main`. This is the
**Testing column** skill. Nothing leaves the machine: no push, no fetch, no PR.

A run that passes ends on the line `Tests: passed`, and the Testing column's "On to Merge" turn-end
automation (`kangentic.json`) reads that line and moves the task to Merge, where `/land-local` lands
it. Moving a card into Testing is the user's go-ahead to run these tests, fix failures and commit
locally, so do not ask.

**Usage:** `/test-local`

## Pre-flight Checks

All commands run from the **current working directory**, one command per Bash call. A stop here is a
hold: report it and end on `Needs owner: <what it needs>`.

1. CWD must contain `.kangentic/worktrees/`. If it does not, stop: this skill runs in a task's
   worktree.
2. `<branch>` is `git rev-parse --abbrev-ref HEAD`. If it prints `HEAD` (detached), stop.
3. `<base>` is `git config kangentic.baseBranch`, or `main` when that is empty or
   `git show-ref --verify --quiet refs/heads/<base>` fails.
4. Run `git status --porcelain`. The worktree belongs to this task alone, so commit what it lists with
   `/commit`, a fix Code Review left uncommitted included. Leave out a `package-lock.json` this task
   did not mean to change (`git checkout -- package-lock.json`).

**Always use the local `<base>`, never `origin/<base>`.** Tasks land on the local one, so `origin/<base>` can be
behind.

## Step 1 - Rebase onto the local base

Look first whether another task is about to land: `kangentic_list_tasks` with the column `Merge`. A rebase before that landing has to
be done again, and the whole check with it. While a task is there, wait up to 10 minutes for `<base>` to move, with a background
command of the PowerShell tool and your turn open: `$at = git rev-parse <base>; $end = (Get-Date).AddMinutes(10);
while ((git rev-parse <base>) -eq $at -and (Get-Date) -lt $end) { Start-Sleep 15 }`. Then go on, whatever happened.

Run `git merge-base --is-ancestor <base> HEAD`. Exit 0 means the branch already sits on `<base>`, so
go on. Exit 1 means `<base>` moved: run `git rebase <base>`.

Resolve conflicts yourself. Keep both changes when they can both stand. When they cannot, what already
landed on `<base>` wins, and you rework this branch's change to fit it. Name each such choice in your
report. Never leave a half-finished rebase.

When `Cargo.lock` conflicts, never merge it by hand. Run `git checkout --ours -- Cargo.lock` (in a
rebase, that is `<base>`'s copy), then `cargo metadata --format-version 1`, which adds this branch's
crates, then `git add Cargo.lock` and `git -c core.editor=true rebase --continue`.

## Step 2 - Run the port's checks

Run `node scripts/port-check.mjs <base>` in the background, because a foreground call stops at 10
minutes. Do not end your turn while it runs: when memory is short, Claude Code stops the background
commands of a session whose turn has ended. Wait with `node scripts/port-wait.mjs <output file> "Rust checks:"`,
again after each 10 minutes. The check goes on after an error and names it only at the end. So start a second wait beside it, in the
background too, and mend a failure as soon as it names one, while the rest still runs:
`node scripts/port-wait.mjs target/port-check.log '\.\.\. FAILED$|^error(\[|:)|^Rust checks:' 60 --new`.
It ends on the check's result when nothing failed. The check refuses to test while a test that could start or end a process is not marked, then runs
format, clippy, the tests of every crate this branch touches, the recordings, the licenses and the
coverage claims. It also fails when a row of `tests/app/tests-plan.json` names a test that is gone, when a new row has no test, and
when no test runs a line this branch added. Write that test, with the `test-builder` agent when it is more than one.
`.claude/rules/test-value.md` says what earns one, and `tests/app/lines-not-run.json` is only for a line no test can run. When it passed in this worktree before, it looks only at what changed since, which is
enough after a rebase too, so do not add `--again`. For changed rules, skills, docs and port scripts it
runs the few unit tests that read them. Its last two lines are the result:

- `Rust checks: passed` or `Rust checks: nothing to check` is a pass. `Rust checks: failed` goes to
  Step 4, and this step runs again after the fix. When only tests failed, that run takes their crates
  and what the fix changed. The reasons are printed right above it, and
  `target/port-check.log` has all output.
- `Electron tiers: not needed` is what almost every card gets. Once the Rust checks pass, play the screens below, then go to Step 5.
  `Electron tiers: needed (<file>)` means Step 3 runs too.

### The screens the card changed

`port-check.mjs` drives no page, so this part does. `/land-local` leaves it out. Skip it too when `git diff --name-only <base>...HEAD` has nothing below
`crates/app/`, `crates/renderer/`, `crates/libraries/`, `crates/shared/` or `tests/app/`.

1. Run `node scripts/port-spec.mjs --changed` in the background, and wait as above. It builds the page, picks the files of
   `tests/app/screens/` that look at what changed, and says at the end what failed. A run that stopped goes on where it was.
2. Run the files of `tests/app/screens/` that this branch added or changed by name, when that list did not have them. Give
   `--devtools` too: the terminal files and the `devtools-*` files need a development page, which a run by name does not build by itself.
3. A changed file of `tests/app/end-to-end/`, and a change of how a terminal, a session or a worktree works, needs the
   container: `node scripts/port-box.mjs specs <files>`. It plays the last commit. When another card has the container, wait.
4. A case that fails is played once more with `--original`. When it fails there too, the case is wrong. When it passes there, the app is.

Where a new case goes and how it is written: "Screen tests and end to end tests" in `docs/contributing/rust-app.md`. The
whole of `npm run test:screens` is for `/test`, never for a card.

## Step 3 - Check the Electron code, when Step 2 asks for it

The Electron app is a frozen reference: `src/` never changes, so its UI and E2E tests have nothing to
find on a card and never run here. `/test` runs them by hand. What is left is for a card that changed a
test, a script or a config of the original:

1. Run `node scripts/verify-node-modules.js`. On any other exit than 0 run `npm install`, never
   `npm ci`: a worktree's `node_modules` can be a link into the main checkout, and `npm ci` through it
   empties the main checkout's tree. When the install changed `package-lock.json` and this task did not
   mean to, run `git checkout -- package-lock.json`.
2. Run `npm run typecheck`. The rest is wasted when it fails.
3. Run `npm run lint` and the unit tests in two halves, all three at the same time and in the background:
   `npx vitest run tests/unit --shard=1/2 --maxWorkers=6 --testTimeout=30000 --hookTimeout=60000 --reporter=dot`
   and the same with `2/2`. The longer limits are for tests that run real git beside other busy agents. A
   test that still times out has failed.

**Never pass `--ignored` or `--include-ignored` to `cargo test`.** A Rust test that starts a real
agent or kills processes carries `#[ignore]` and never runs directly on this computer (`AGENTS.md`). A test left
for the VM is not a failure and not a reason to stop. Name it in the report.

## Step 4 - Fix what fails

Fix every failure here, including one that was already on `<base>`. Find the cause first. Change the
code when the code is wrong, and the test when the test is wrong. Never skip, delete or loosen a test
to get a pass. For a flaky test, or a new test, use the `test-builder` agent.

**A crashed worker is not a failed test.** On Windows a test worker sometimes dies with exit code
3221226505 (also printed as -1073740791 or `0xC0000409`), on a different file each run. Vitest then
exits 1 with "Worker exited unexpectedly" and names the file. Run each named file on its own three times. When all three pass, count that file as passed,
change nothing, do not rerun the tier, and name the file in the report. When one of the three fails or
crashes, it is a real failure. A run that died before any test started is not a result, so start it
again. This covers that exit code only, never an assertion or a timeout.

**A frozen Electron test that fails once is not this branch's failure.** `src/` never changes here, so
a test of it can only break through something this branch did change. When the branch changed neither the
test nor anything it imports or reads, run that file on its own three times. When all three pass, change
nothing, count it as passed, and name it in the report with its error. When one fails only on a time limit, run the file once
more with `--maxWorkers=1 --testTimeout=120000 --hookTimeout=120000`. A time limit again, one inside the code it tests included, is the load of the computer: name the file
and its error in the report, do not call it passed, and go on. Never wait for a quiet computer. Any other failure is a real one.
This never covers a Rust test, or a test this branch added or changed.

Rerun the failing file on its own until it passes, commit the fix with `/commit`, then rerun Step 2.
Its last run has to be on the code you end with, and so has the last typecheck and lint of Step 3. Of the screens
only the files that failed and what the fix changed run again.

**The unit halves of Step 3 run whole once.** They take some 20 minutes, so after a fix or a rebase run only what the
change can reach. `git diff --name-only <commit of the whole run> HEAD -- . ':(exclude)crates'`
lists what changed. Run the unit test files in that list, and those that name a file of the list
(`git grep -l <file name> -- tests/unit`), in one `npx vitest run <files>` with the limits of Step 3. The halves run whole
again only when the list has `package.json`, `package-lock.json`, a config of vitest or TypeScript, or a helper that
tests import. Name in the report which commit the whole run was on.

When the same test still fails after three fixes aimed at it, stop and end on `Needs owner:`
with that test and what you tried.

## Step 5 - Report

1. Confirm `git status --porcelain` is empty, and read the commit with `git rev-parse HEAD`.
2. Summarize each tier with its passed and failed counts, name any tier you skipped and why, and list
   the fixes you committed.
3. Write `Tested commit: <full sha>` on its own line. `/land-local` compares it with the branch before
   it lands anything.
4. End on the line `Tests: passed`, alone.

## Outcome line

The Testing column's "On to Merge" row is a Text match on the last line of your final message. This
section and that row change together (`tests/unit/board-turn-end-contracts.test.ts` fails when they
drift).

- `Tests: passed` comes only from Step 5, and only when the Rust checks, the screens of Step 2 and every tier
  Step 3 chose passed on the commit you name, the unit halves as Step 4 says, and the worktree is clean. A tier whose only fault was a crashed worker counts as passed
  once its files pass alone, as Step 4 says.
- Every other stop ends on `Needs owner: <the question>`, which the row does not match, so the card
  stays in Testing and the board marks it stopped.

## Rules

- Never push, fetch, or open a PR.
- Never report a tier as passed when it did not run to the end.
- One command per Bash call. Conventional commit messages, in the style of
  `.claude/rules/writing-style.md`.
