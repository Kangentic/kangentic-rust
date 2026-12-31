---
name: test
description: Run the tests of the Rust app, find what no test covers, or write the missing tests. Also runs the frozen Electron tests by hand
allowed-tools: Read, Glob, Grep, Task, Bash(node:*), Bash(cargo:*), Bash(npm:*), Bash(npx:*), Bash(git:*)
argument-hint: [quick|crate <name>|lines <crate>|screens|end-to-end|specs <files>|box <crate>|electron|audit|write]
---

# Test

Runs tests and reports. It fixes nothing: `/pull-request` does that in the Testing column. Finding gaps and writing
tests goes to the `test-builder` agent, which knows how a test is written here. What earns a test is in
`.claude/rules/test-value.md`.

**Usage:** `/test [mode]`

| Argument | What it runs |
|----------|--------------|
| *(none)* | `node scripts/port-check.mjs main`: format, test markers, clippy, tests, the rows of the plan, new lines without a test, type check, recordings, licenses, coverage |
| `quick` | format, then the tests and clippy of the changed crates alone |
| `crate <name>` | `cargo test -p kangentic-<name>` |
| `screens` | `npm run test:screens`: every screen test, in a browser |
| `end-to-end` | `npm run test:end-to-end`: every test of the whole program, in the container |
| `specs <files or group>` | some of those two |
| `box <crate>` | the tests that start agents or end processes, in the container |
| `electron` | the tests of the frozen Electron app |
| `lines <crate>` | `node scripts/port-lines.mjs run kangentic-<crate>`, then `--missing <folder>`: the lines no test runs |
| `audit` | what no test covers. Runs nothing |
| `write` | the missing tests |

**Selected mode:** $ARGUMENTS

## Never

- **Never pass `--ignored` or `--include-ignored` to `cargo test`.** Those tests end processes, and the user's agents
  run here. The container has them.
- Never run the whole of a tier while you work on something. This skill may, and GitHub does for each pull request.
- Never stop another card's build or container. Wait for it.
- One command per Bash call. Start what takes longer than 10 minutes in the background.

## Full (`/test`)

1. `node scripts/port-check.mjs main` in the background. Use the base of the card when it is another one
   (`git config kangentic.baseBranch`). It covers each crate the branch changed and each crate that uses one. The last
   line is the result, the reasons are right above it, and `target/port-check.log` has the rest.
2. A crate with `#[ignore]` tests that the branch changed: commit, then `node scripts/port-box.mjs ignored <crate>`. The
   container plays the last commit, never your open files.
3. The coverage audit, below.

## Quick (`/test quick`)

1. `node scripts/port-format.mjs`
2. `git diff --name-only main...HEAD` and `git status --porcelain` give the changed crates.
3. `cargo test -p <crate> -p <crate>`
4. `cargo clippy --all-targets -p <crate> -p <crate>`. For a crate that a page uses, once more with
   `--target wasm32-unknown-unknown`.

This says nothing about the crates that use yours.

## Screens and end to end

`npm run test:screens` plays all of `crates/port-tools/screen-tests/` and `tests/app/screens/` again, whatever was played before, and fails when a chosen case was
not played. It takes longer than 10 minutes, so start it in the background. `npm run test:end-to-end` plays
`crates/port-tools/screen-tests/tests/end_to_end/` and `tests/app/end-to-end/` in the container, so commit first. After `-- --original` either plays the kept files on 0.74.0.
Where a new test goes and how it is written: `docs/contributing/rust-app.md`.

## Specs (`/test specs <files>`)

`node scripts/port-spec.mjs <files> --workers 2` plays files of `crates/port-tools/screen-tests/` and `tests/app/screens/` against the Rust page.
Play a file whose case fails once more with `--original`, to see whether that case passes there. A group is a name in
`tests/app/checks.json`, and `--changed` picks the files that look at what the branch changed. Files that start agents or a shell go to
the container: `node scripts/port-box.mjs specs <files>`.

## Electron (`/test electron`)

`src/` never changes, so these find nothing on a port card. Run them when a test, a script or a setting of the
original changed, or to see how the original answers.

1. `npm run typecheck`. Stop when it fails.
2. `npm run build`, `npx vitest run tests/unit` and `npx playwright test --project=ui`, side by side.
3. `npx playwright test --project=electron` after the build. It opens windows on the user's screen, so ask first.

The web demo has its own: `npm run build:demo`, then `npm run test:demo`.

## Audit and write

1. `git diff main...HEAD`, `git diff` and `git status --porcelain`, each in a call of its own.
2. One `test-builder` agent, with that and one of these:
   - Audit: "Audit-only mode. Read each changed file, say which behavior no test would notice, and return the Coverage
     Gaps report. Do NOT write any tests."
   - Write: "Write mode. Find the gaps, then write the missing tests. Take the expected values from the original, see
     each test fail once, and report the tier of each, the files, and what you ran."
3. Give its report on as it is. After an audit with gaps, end on `Run /test write to implement these.` Without gaps:
   `No coverage gaps - all changes are tested or trivial.`

## Report

No emojis, they break in a terminal.

```
## Test results

| What | Status | Passed | Failed | Duration |
|------|--------|--------|--------|----------|
| Rust checks | PASS | 1204 | 0 | 12m |
| Container, kangentic-pty-host | PASS | 14 | 0 | 6m |

All green. No regressions.
```

Only what ran is in it, with `PASS`, `FAIL` or `skipped`. For each failure add the test, its message, the likely cause and
where to look. Name every `#[ignore]` test that did not run, and everything that only Windows can show.
