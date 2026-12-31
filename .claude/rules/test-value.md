---
paths:
  - "crates/**/tests/**"
  - "crates/**/*tests*.rs"
  - "crates/**/fixtures/**"
  - "tests/app/tests-plan.json"
  - "tests/app/lines-not-run.json"
  - "tests/**"
  - ".github/workflows/**"
  - "playwright.config.ts"
  - "vitest.config.mts"
---
# Rule: what earns a test, and what earns a CI job

A suite of 2,296 test files reached 17 minutes to green with nothing watching its cost: the web demo
job took CI past GitHub Free's job cap with no one deciding that, and seven jobs queued behind it. An
audit (`docs/audits/test-suite-audit.md`) found the suite was not padded. The waste was in structure,
and in a smaller set of tests that could not fail for the reason they exist: seven asserted their
own copy of the logic, and one of those still passed after production changed. This rule keeps both
from growing back.

## The rule

### The Rust app: a row, a test, a line

What the app does stands in `tests/app/tests-plan.json`, one row for each behavior: what a user loses when it breaks, the ways it can
fail, the level that shows it, and the tests that prove it.

- **A new behavior comes with its row and its test,** in the same change. A changed one changes its row.
  `node scripts/port-tests-plan.mjs find <words>` shows rows, `merge <file>` adds and changes them, and `check` says what is wrong.
- **Pick the lowest level that can fail for the reason the bug would.** `logic` is a function or a state machine with fakes.
  `crate` is a crate as others use it, with a real git, a real database, a real folder. `markup` is what a screen draws, with no
  browser. `container` is a real terminal, a mock agent, the end of a process. `screen` and `whole-program` play the
  page and the app in a browser. The lowest one has all cases. A higher one has one test that the parts are connected.
- **Each way to fail in the row gets a test that fails when it happens.** What no test can show stands in the row under `open` or
  `untested` with the reason. A row with `harm` never has either: a lost or wrong file, a text sent to an agent, an ended process,
  a secret, a way in for others.
- **A crate's tests are one program.** Every file below `tests/` is a module of `tests/main.rs`, because each program is linked by
  itself: a new file gets its `mod` line there. A test that sets something for the whole process, such as a language or a watcher,
  is a program of its own under `[[test]]`.
- **Each line is run by a test.** `node scripts/port-lines.mjs` counts. A line no test can run stands in
  `tests/app/lines-not-run.json` with its function (`*` for a whole file) and the reason. A line that is run is not yet a line that is checked. So a test
  that only runs lines does not get added. An `impl Debug` that lists its fields and decides nothing is left out, as a derived one is.
- **What can be foreseen has a test. Sentry is for the rest.** Each place that reports or handles an error is a failure somebody
  foresaw. Its test makes that failure, and checks what the user sees and what is kept.
- **A fault from a user's computer first gets a test that fails,** then its fix. The test and its row stay.
- **A recording stays** where the port has to answer as 0.74.0 did, also when no row names it. It is the proof that the app was
  replaced one to one.
- **Every git command has a test with a real git, and one where it fails.** An answer made up in a test shows what we think git
  says. Names with spaces, quotes and other alphabets belong to it.

### The tier in the Electron app's tests

Pick the lowest tier that can fail for the reason the bug would.

- **Unit (`tests/unit/`):** logic, parsers, stores, state machines, and repo conventions. This is the
  default. A test costs milliseconds and the tier has no flakes on record.
- **UI (`tests/ui/`):** what only a browser proves: layout, focus, keyboard, drag, portal clipping,
  and a visible state. Never a test whose whole body evaluates a store. A test that boots its own
  page pays that boot before its first assertion, so tests that boot the same seed and only read
  are one test with a `test.step` each, not one boot apiece.
- **E2E (`tests/e2e/`):** real wiring a mock cannot stand in for: a PTY, `fs.watch`, a restart, a kill,
  a real worktree. Name that wiring in the spec's header.
- **Demo (`tests/demo/`):** what only the built web bundle proves. See `web-demo-parity.md`.

A behavior belongs to one tier. The lower tier owns the logic, and a higher tier keeps one test that
proves the wiring, not a copy of the logic's cases.

### The tier of a test of the Rust app

The tiers above are those of the frozen Electron app. A test of the Rust app takes the first of these that can fail for
the reason the bug would. `docs/contributing/rust-app.md` says how to write each.

- **In its crate:** logic, a store, a parser, the markup of a component. Most tests are here.
- **`crates/port-tools/screen-tests/`:** what only a page in a browser shows: focus, keys, dragging, clipping, what is drawn when.
  `tests/app/screens/` has the one that has not moved to Rust, of the canvas's own page. A new one is never TypeScript.
- **`crates/port-tools/screen-tests/tests/demo/`:** what only the built web demo shows. See `web-demo-parity.md`.
- **`crates/port-tools/screen-tests/tests/end_to_end/`:** the whole program with a mock agent: a terminal, a restart, a kill, a real work tree.
  `tests/app/end-to-end/` has what plays on 0.74.0 alone or asks for the tools for developers. A new one is never TypeScript.
- **`crates/app/drive*.mjs`:** the real window: a second start, a window of its own, a Browser pane, the installed program.

The tests there play on both programs. One for what 0.74.0 does not have ends in `_rust_only.rs`. A file of `tests/ui/` or
`tests/e2e/` belongs to the Electron app, and `tests/app/tests-plan-old-tests.json` says for each what covers it in the Rust app.

### The bar for a test

- **Say what a user or a rule loses if it goes.** A test nobody can name that for does not get added.
- **Run the real code.** A test never asserts its own copy of the logic. A copy passes whatever
  production does. If the logic is trapped in a hook or a component, extract it and import it.
- **Read source text only to check a convention across files,** or where the file cannot be imported
  (`src/main/index.ts`, `scripts/dev.js`). A pin of one importable file's literal code is a behavior
  test waiting to be written.
- **Assert behavior, not a re-statement of the code.** Google's name for the failure is a brittle test
  that over-specifies its outcome: it breaks on a harmless refactor and catches nothing.
- **Never remove a test only because it has not failed.** Risk outranks catch rate. A rarely red test
  stays when a miss is expensive, such as a reader that decides which process to kill. To remove one,
  name what else asserts the behavior, and read that test.
- **A flake is fixed, rewritten or removed.** No quarantine lane, and no per-spec `retries`:
  `--fail-on-flaky-tests` makes a pass on retry a failure anyway. The one exception is a race that
  exists only on Windows, whose local runs have no retry. That one is gated on `process.platform`.
- **A UI spec runs on a bundle on CI.** It reaches the app through `window.__zustandStores` and
  `window.__kangenticTestModules`, never `import('/src/renderer/...')` in the page, which only the
  Vite dev server answers. A spec that needs the dev server itself loads from `DEV_SERVER_URL`
  (`tests/ui/dev-server.ts`). Either other shape passes locally and fails on CI.

### The bar for a CI job or workflow

`rust-ci.yml` is the workflow of this repo, and `docs/contributing/github-checks.md` says how it is built.
The numbers and the other workflows named here are those of the Electron app's CI. The points below hold for both.

- **Cost is slots, not minutes.** The repo is public, so standard runners are free. What is scarce is
  60 concurrent jobs and 5 macOS jobs for the whole account. Spend one by giving one up.
- **A check that is not required still costs a PR.** `/pull-request` waits on every check and fixes
  anything red. A path-filtered check that flakes costs an unrelated PR a fix round, and a slow one
  sets its time to green. Count both.
- **Name what it catches that nothing else can.** A new workflow says so in its header, along with
  what it costs and why it is not required.
- **Filter on the lockfile, not `package.json`.** `npm ci` fails when they disagree, so `package.json`
  alone adds only scripts-only edits.
- **A PR-gated workflow on `push` carries the `tested-tree` gate.** A merged PR lands the tree its head
  passed on, so a second run can only find a flake. A direct push still runs everything.
- **A check off the PR path fails loudly somewhere.** A nightly leg is read by `/release` before a tag.
- **`--only-changed` and `--changed` never gate a PR.** Playwright documents the first as a heuristic
  to run ahead of a full run. UI specs reach the app through a browser, so its import graph
  cannot see a source change. Vitest's graph cannot see the tests that read source as text.
- **`rust-ci.yml` leaves out what a change cannot break,** and that is no heuristic. `scripts/port-ci/plan.mjs` follows what Cargo builds from
  what, reads the paths by which a test reaches into another crate, and plays everything when in doubt. Nobody adds a name or a path
  to it by hand. `main` gets the whole check each night.
- **Size the tiers to finish together.** A PR waits for its slowest job, so a slot belongs to the
  tier that is the pole and a tier far under it gives one up. The UI shards are cut by measured
  time (`scripts/ui-shard-plan.mjs` over `tests/ui/shard-timings.json`), never by Playwright's
  equal-count `--shard`. Refresh the timings with `node scripts/ui-shard-timings.mjs <run-id>` when
  one UI shard runs about 25% past the average, and split a spec that outweighs an average shard.
- **Measure a CI change by paired runs.** Identical code has spread 231-357s. Use at least three runs
  against the same commit, decide on max per-shard aggregate test-seconds, and discard a run with
  over 20s of queue, since the cap is account-wide.

## Enforcement (self-maintaining)

- **CI (the Rust app):** the pull request fails when a row has no test, when a test that a row names is gone, when a
  row with `harm` leaves a failure open, and, in its job `New Lines`, when no test runs a line that the branch changed. Rows with `waits` came before their test,
  and the task `test-rest` gives them one. A new row cannot wait, and neither can one that lost its test. It also fails on a row that is
  gone, and on one whose tests all carry `#[ignore]` at a level that runs here.
- **Gap (the Rust app):** a test of another crate that ran a line and is gone is not noticed until that line's crate is counted again.
- **Script (the Rust app):** `cargo tools safety` fails on a file below `tests/` that no program has, because its tests would never run.
- **Gap (the Rust app):** the page has no counters. So new lines of a crate that draws a screen are not held, and the tests of the
  screens have to show them. Lines of `crates/libraries/` are held by
  `node scripts/port-own-parts.mjs`, which counts the tests in a part's page too.
- **Gap (the Rust app):** a new function that no run compiled is named and does not fail, because it may be for another system or for
  the tools of developers. A generic one that nobody uses looks the same.
- **By hand (the Rust app):** `node scripts/port-box.mjs mutants <crate>` breaks the code in the container, one place at a time, and
  names each break that no test noticed. It is the answer to "does this test check anything", and too slow for every card.
- **Test (mechanical, CI):** `tests/unit/test-value-budget.test.ts` fails when `ci.yml`'s concurrent
  jobs plus the CLA check pass 21, the limit of its own time, when the workflows one lockfile edit starts on a PR take more than
  5 macOS jobs, when a PR-gated workflow runs on `push` to main without the `tested-tree` gate or an
  allowlisted reason, when a spec sets `retries` other than on Windows, and when `test-builder`'s
  worker counts stop matching `playwright.config.ts`. Each case mutates a real workflow in memory, so
  a collector that stopped matching fails rather than passes.
- **Test (mechanical, CI):** `tests/unit/port-ci.test.ts` counts the jobs that a pull request starts in `rust-ci.yml` and compares them
  with the numbers in its head. It also fails when the last job does not wait for every other one. `tests/unit/port-workflow-computers.test.ts`
  fails when any workflow runs on something other than a standard computer, which is free in a public repo.
- **Test (mechanical, CI):** `tests/unit/port-ci-plan.test.ts` holds what each kind of change plays. `port-ci.test.ts` fails when the last job
  takes a job for passed that was asked for and skipped.
- **Test (mechanical, CI):** `tests/unit/tested-tree.test.ts` runs the gate's decision through every
  way it must keep running the tests, and fails on a job in a gated workflow that does not answer to
  it. `tests/unit/ci-workflow-hygiene.test.ts` pins `--fail-on-flaky-tests` and the path filters.
- **Test (mechanical, CI):** `tests/unit/ui-shard-plan.test.ts` fails when a UI spec on disk is in
  no shard or in two, and when the installed
  Playwright stops reading the demo's shard weights. The `checks` job then proves the plan against
  Playwright's own listing (`node scripts/ui-shard-plan.mjs --verify`), since a `--test-list` line
  that matches no file is not an error. `tests/unit/ui-bundle.test.ts` fails a UI spec that imports
  or routes a source path without loading from `DEV_SERVER_URL`, and a bundle build that would
  drop the test hooks.
- **Review:** `/code-review` judges what no scan can: whether a test can fail for the reason it
  exists, whether a new test is a mirror or a literal pin, and whether a job names what only it
  catches. Mutation testing settles a disputed removal: run StrykerJS with `mutate` on the shared code
  and `testFiles` with and without the cluster, and compare kills (`docs/audits/test-suite-audit.md`).
- **Gap:** nothing stops a mirror test mechanically, since a test with a local copy looks like any
  other test.

## Scope

Tests under `crates/` and `tests/`, `.github/workflows/`, and the two runner configs. Existing tests are not
findings: the audit classified the ones of the Electron app, and a test kept there needs no new justification. Marketing
captures under `tests/captures/` are not tests of behavior and are out of scope.
