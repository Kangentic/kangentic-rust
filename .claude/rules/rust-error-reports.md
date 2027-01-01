---
paths:
  - "crates/main/analytics/**"
  - "crates/main/crash-reports/**"
  - "crates/main/error-sender/**"
  - "crates/port-tools/symbols/**"
  - "crates/main/program/src/failures.rs"
  - "crates/main/program/src/failures/**"
  - "crates/app/src/tooling/package.rs"
  - "crates/app/src/tooling/package/**"
  - "crates/app/src/window/page_recovery.rs"
  - "crates/app/src/window/crashes.rs"
  - "crates/main/core/src/outside.rs"
  - "crates/main/core/src/reports.rs"
  - "crates/main/core/src/reports/**"
  - "crates/app/src/screen/reports.rs"
  - "crates/shared/error-reporting/src/**"
  - "**/src/main.rs"
  - "**/src/bin/**"
  - "crates/main/ipc/handlers/src/register_all/message_failures.rs"
  - "crates/main/ipc/handlers/src/sessions/reported_starts.rs"
  - "crates/libraries/page/src/faults.rs"
  - "scripts/port-symbols.mjs"
---
# Rule: every program of the Rust app says how it failed, and nothing about the user

The app is several programs, and only one of them, the core, can reach the server. A program that keeps its failure to itself leaves an
app that "just closed". A report that says too much sends a title or a path of the user. What a report may hold is decided in
`error-reporting.md`, and holds here. How it all works: [docs/telemetry/rust-error-reports.md](../../docs/telemetry/rust-error-reports.md).

## The rule

**Written down by all, sent by one.**

- A new program installs the hook as its first act: `failures::hear` in the app, `Hook::of_small_program` in a program beside it.
  One that cannot goes on the list in the test with its reason.
- Only `crates/main/error-sender` speaks to a server, and only the core uses it. A program writes a `Record` into the spool of the
  data folder. No program but the core waits for a network.
- The hook is the only one that reports a panic. Whoever catches a panic, or sees a program end, does not report it a second time.
  The terminals name their own panic with `PANIC` of `pty-host`'s `protocol.rs`, and the core reports any other failure of theirs.
- The core's parts report through `Log` or `LogUntilQuit` of `core/src/outside.rs`. Never hand a part a sink of its own that drops
  what it gets. `report_handled_error` answers whether a report was made, never `true` because a line was logged.

- **A part that stands in for a library says when it went wrong,** where the original's library would have thrown or logged. It takes
  `Faults::here()` of `crates/libraries/page`, or tells its user through an event, and gives two fixed words: its name and the fault. A fault is what should never happen.
  What also happens when a window closes is none. Keep all parts together under 25 faults, the number of different reports that a window sends.
- **A question of the page that failed is reported by the core** (`ipc/handlers/src/register_all/message_failures.rs`), and the answer carries `SeenByCore`, so that the page
  does not report it again. Its report is the one that has the message's name in its fingerprint, against `error-reporting.md`, because its
  error has no frame that tells two apart. The page reports the failure of a message that only this app has.

**Nothing of the user.**

- The words of a panic, of an error and of an uncaught error in the page are never sent. The place in the code is, with a fixed sentence.
- `error-sender/src/words.rs` lets out only a message that begins with words the app wrote, and replaces every other. A new
  message of ours gets its beginning on that list, and never one that is followed by a text of the user, the system or a server.
- A frame names a file only when it is one of the app or of a library. What a worker printed is only counted.
- A dump is built anew from a list of allowed parts (`crash-reports/src/dump.rs`). Never add a part of the raw one to it without a test
  that puts a user's text there. A process that holds pages of a Browser pane writes no dump.

**Off is off.** Without an address in the build, or with `KANGENTIC_TELEMETRY` or `KANGENTIC_ERROR_REPORTING` off, there is no hook, thread, folder or dump.
The address comes from whoever builds a release. Only a stand-in on `127.0.0.1` can be named while the app runs, in a
build with `devtools` or in the test container.

**A flood is one report and a count.** The limits are constants in `error-sender/src/flood.rs` and `crash-reports/src/spool.rs`. A new way to report goes
through them.

**A release keeps its names.** `package` writes the files that turn addresses into names to `target/ship/symbols/` and none into
the installer. A new program that people install gets a line in `NEEDED` of `scripts/port-symbols.mjs`, and the script fails without its file. It
also fails when a program names the home folder of its builder, so a new compiler gets its flag in `package/names.rs`.

## Enforcement (self-maintaining)

- **Test:** `crates/app/tests/rules.rs` fails on a program that hears none of its panics, and on a command of the window that its
  page may not call. The page says with one that it panicked, and a refused command is silent.
- **Test:** `error-sender/tests/sending.rs` reads what arrives at a stand-in server for each kind of report, and searches it for a marker.
  `crash-reports/src/dump/tests.rs` does so with a dump that has the user's texts in every place.
- **Test (container):** `crates/port-tools/running-agent/tests/running_agent/failures.rs` crashes the core and the terminals of a running app, and plays a
  day of failures in which every title, path, branch and host holds a marker that may not arrive.
  `node scripts/port-box.mjs ignored running-agent --devtools` plays it. GitHub plays only the crashes, because its build has no tools for
  developers. So a change of what a report holds runs this command before its pull request.
- **Test:** `crates/port-tools/screen-tests/tests/screens/parts_tell_faults_rust_only.rs` makes the browser refuse what a part asks, and looks for one report. The faults
  of `virtual_list`, and `bar_not_finite`, `place_not_finite` and `numbers_refused`, come from numbers and are held by the tests of their crates.
- **Script:** `node scripts/port-symbols.mjs check` runs at the end of `package`. `tests/unit/port-symbols.test.ts` holds what it refuses.
- **Gap:** no test sees a part that is given a sink of its own, or a tag that holds free text. `/code-review` reads for both.

## Scope

The Rust programs that people install, and what builds them. The program for an SSH host writes its last words there, as 0.74.0's
does.
