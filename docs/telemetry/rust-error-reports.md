---
type: Reference
title: Error reports of the Rust app
description: "How a failure of the Rust app becomes a report: which program writes what down and where, how the core sends it, what each kind of failure arrives as, what is never in a report, the limits against a flood, the switches, the files that turn addresses into names, and how to try it against a stand-in server."
tags: [sentry, crashes, rust, privacy]
sources:
  - resource: crates/main/crash-reports/src/lib.rs
  - resource: crates/main/crash-reports/src/panics.rs
  - resource: crates/main/crash-reports/src/native.rs
  - resource: crates/main/crash-reports/src/dump.rs
  - resource: crates/main/crash-reports/src/record.rs
  - resource: crates/main/crash-reports/src/release.rs
  - resource: crates/main/crash-reports/src/spool.rs
  - resource: crates/main/crash-reports/src/switches.rs
  - resource: crates/main/error-sender/src/courier.rs
  - resource: crates/main/error-sender/src/events.rs
  - resource: crates/main/error-sender/src/flood.rs
  - resource: crates/main/error-sender/src/post.rs
  - resource: crates/main/error-sender/src/unsent.rs
  - resource: crates/main/error-sender/src/words.rs
  - resource: crates/shared/error-reporting/src/switch.rs
  - resource: crates/main/program/src/failures.rs
  - resource: crates/main/program/src/failures/on_purpose.rs
  - resource: crates/app/src/window/page_recovery.rs
  - resource: crates/app/src/window/crashes.rs
  - resource: crates/main/core/src/reports.rs
  - resource: crates/main/retrieval/index/src/worker/retrieval_client/reports.rs
  - resource: crates/main/ipc/handlers/src/register_all/message_failures.rs
  - resource: crates/main/ipc/handlers/src/sessions/reported_starts.rs
  - resource: crates/app/src/screen/reports.rs
  - resource: crates/libraries/page/src/faults.rs
  - resource: crates/app/src/tooling/package/names.rs
  - resource: crates/port-tools/symbols/src/main.rs
  - resource: scripts/port-symbols.mjs
  - resource: scripts/port-dropped.mjs
---
# Error reports of the Rust app

What is reported, what is skipped and how a report is grouped is decided as in 0.74.0, and [Error reporting](error-reporting.md) has it. The code of
those decisions is `crates/main/analytics`. This page is about what is different: the app is several programs, most of them
without a network, and a panic or a crash ends one of them.

## From a failure to the server

1. **Each program writes down how it failed.** Its first act is to install a hook (`crates/main/crash-reports`). A panic becomes a small JSON file in
   `crash-records/` of the data folder. A crash below Rust becomes one with a dump beside it.
2. **The core sends.** `crates/main/error-sender` holds the Sentry SDK, and no other code of the app speaks to that server. It starts with the services, after
   the board can be used. When a record of an earlier run waits, it starts at once on a thread of its own. So a crash during
   the start arrives with the next one.
3. **The file goes when the server has taken it.** Each report is on the disk before it is sent and keeps its id, so a second try is no second report. What
   the server did not take waits there, at most 30 of them, and is tried again each minute. A refusal deletes it. A time-out (408) or a server in
   trouble (429, 5xx) does not. The app keeps a pause that the server asks for, for a day at most.

A failure that the code caught skips the first step. It goes from `Log` in `core/src/outside.rs` to the core's one `ErrorReporting`. What came before that one
has started waits in a list, and is sent with the time it happened.

Once the server has taken the report of a crash, the main window says so, one time in a run. A window that was open before the report left hears of it too.

The end of the app waits for no server that does not answer. It cuts off the report that is under way, which goes out with the next start. A panic of
the core waits 3 s before it is sent, because only then it is clear whether it ended the core. When it did, the next start sends it.

A core that crashes in its first minute, twice in a row, waits up to 3 s at its next start for the reports to go out. Otherwise nobody would hear of a
core that never lives long enough to send.

## What each failure arrives as

| Failure | Message | Level | Tags |
|---|---|---|---|
| A panic in any program | `Panicked at <file>:<line>` | fatal when it ends the program, else error | `program`, `thread`, `part` |
| A crash below Rust | none, the server names it after the dump | fatal | `program`, `exit.code`, `event.environment` = `native` |
| A program that ended and could not say why | `The program <name> ended with code <code>` | fatal | `program` |
| A panic of the page | `Panicked at <file>:<line>` | fatal | `part` |
| An error in the page that nothing caught | `An error in the page that nothing caught` | error | |
| A part of the page that failed and was replaced | `Handled render failure: <Name>` | error | `boundary`, `panel` |
| The process of the app's page crashed | `'renderer' process crashed` | fatal | `exit.reason` |
| That process ended in another way | `'renderer' process exited with '<reason>'` | fatal, and warning for `abnormal-exit` | `exit.reason` |
| A page of a Browser pane crashed | `A Browser pane page crashed` | warning | `exit.reason` |
| A failure that the code handled | `Handled <source> failure: <Name>` | as in 0.74.0, but for the warnings below | as in 0.74.0 |
| A fault of a part that stands in for a library | `Handled <part>_<fault> failure: Error` | error | `area` = the part, `op` = the fault |

`part` is the crate that the place lies in. A panic is grouped by its place. In 0.74.0 the parts of the app that are a crate here were
one bundle, so a report could not name one.

A program that ended because the app asked it to is no failure, and neither is one that ended with the app. That holds for the browser of the panes on Linux and
macOS too. When that browser ends while no pane is open, nobody hears of it, and the next pane starts another one.

**After a panic the page is dead,** because WebAssembly cannot go on. The window loads itself again and opens where it was: the same project, view and
windows (`screen/place_again.rs`). When it fails twice in a minute it stays as it is, and a dialog of the system says to restart the app. Text that was typed
and not saved is lost. In 0.74.0 React kept the rest of the window alive.

**A question of the page that the core could not answer is reported by the core,** with the source `ipc_handler`, as 0.74.0 does. The answer
says so to the page (`SeenByCore`), which then sends no second report, also when nothing in the page catches the failure. The error has no
stack of the place it was made at, so such a report is grouped by the name of its message. A failure of the computer, with an error code of the
system or of SQLite, is grouped by its name and code, as in 0.74.0. A start of an agent that was reported as
`agent_launch` is not reported again as the message that asked for it (`ipc/handlers/src/sessions/reported_starts.rs`). A message that only this app has is not among them, and the page reports its failure.

## Warnings that are errors in 0.74.0

An error is for what somebody has to mend, or what a person noticed. What the machine stopped for a moment while nobody waited is a warning. Its
fingerprint ends in `warning`, so the two never share a group.

- **A pass of the search worker.** `BACKGROUND_METHODS` in `retrieval_client/reports.rs` lists the calls that only the app's own passes make: indexing, the archive, the
  upkeep of the files, embedding, writing summaries and naming regions of the map. Such a pass runs again by itself. When SQLite stopped one with a lock, a full disk or a
  file that would not open, the report is a warning. A call that is not on the list has somebody waiting for it and stays an error. So does a mistake of the code: a
  panic, wrong SQL, or a row that a constraint refused (`is_statement_defect` in `crates/main/db/database/src/error.rs`).
- **The library for vectors that came late.** When it was loaded in the end, search by meaning works and the report is a warning. Each code is sent once in a
  run for this and once for a load that failed for good. Otherwise the first would silence the second after a restart of the worker. The library is part of
  the program here, so it never comes late and the worker of this app sends no such report. The app would take one.
- **The size of a terminal.** The app keeps it for the next start of the session. A write that finds the database busy is tried once more after 750 ms, and that try
  waits 100 ms for the lock. A newer size takes the place of the one that waits. A second failure is one warning with the code `SQLITE_BUSY`. Any other failure of the machine is a
  warning at once, and wrong SQL an error (`level_of_background_write` in `crates/main/ipc/task-handlers/src/app.rs`).
- **What a running session has used.** It is written every 45 seconds, so the next one has the same figures. In 0.74.0 each failure that came from the
  database was a warning. Here wrong SQL is an error, because it fails every time.

**An answer with nothing in it is no report at all.** When `gh` or `az` ends well and prints nothing where JSON should be, the app says that it answered with nothing
and keeps the link to the pull request. Text that is there and cannot be read is still reported (`is_empty_cli_answer` in
`crates/main/boards/shared/src/shared/unclassified_defect.rs`).

A project's database that would not open adds the tag `db_file_exists`. `no` means that the file was gone, or in a folder the worker may not read. `yes` means that it was there, and
it or a file beside it would not open. The worker only looks whether it is there. To open and close it once more would drop the worker's locks on macOS and Linux.

## The parts that stand in for a library

The terminal, the diff viewer, the charts, the graph, the canvas of a workflow, the dragging and the long lists are code of this repo, where 0.74.0 has a
library. Each says when something in it went wrong that should not happen, such as letters that the browser did not hand to the graphics card, and goes on. It
knows nothing of the app. It hands the name of the part and one fixed word to `Faults` (`crates/libraries/page`) or to whoever uses it, and the window makes a
report of it, once for each word in a run.

| Part | Words |
|---|---|
| `terminal_view` | `glyphs_refused`, `frame_not_drawn`, `no_canvas_left`, `not_restyled` |
| `diff_editor` | `place_not_measured`, `sash_not_shown` |
| `graph_view` | `shader_refused`, `not_rebuilt`, `numbers_refused` |
| `charts` | `text_not_measured`, `bar_not_finite` |
| `flow_canvas` | `card_without_name`, `place_not_finite` |
| `drag` | `transform_unreadable` |
| `virtual_list` | `height_unknown` |

The server for the agents' tools is the eighth. A request with an address that nobody can read arrives as `mcp_request`, as in 0.74.0.

## A failure that is passed over

Where the code goes on after a failure and reports nothing, a comment beside it says why. `node scripts/port-dropped.mjs` finds `let _ =`, `.ok();`, an
empty `Err` arm and a dropped `.send(..)`, and fails on one without a comment. It does not see an error that becomes a default, such as in `if let Ok`. A few kinds need none, such as a message to a listener that has left. `--count` shows how many there are of each kind.

## What no program can catch in itself

- On Windows `abort`, which is also how Rust ends when there is no memory left. Whoever started the program sees its exit code and
  writes the record. For the window's own process nobody does.
- On Linux an end by the system for lack of memory. 0.74.0 does not hear of that one either.

## What is never in a report

- **The words of a panic or of an error.** They can quote a title or a path. The place in the code is sent instead.
- **A message that the app did not write.** 0.74.0 sends the message of some errors as the system or a server worded it: a terminal that did not
  start, an update, a database. Here `words.rs` has a list of how the app's own messages begin. Every other becomes
  `Handled <source> failure: <Name>`, with its stack.
- **What a worker printed before it ended.** The report has the number of lines.
- **The name of a file that is not the app's.** A frame in one is called `elsewhere`. A dump and the stack of a panic name a loaded file only when it has
  the number its maker gave it for debugging, or is the program itself.
- **The memory of the program.** `dump.rs` writes a new dump and copies only what is on its list: the registers, the loaded files by name, and stacks in which each word
  that is no address became `0defaced0defaced`. The command line and the environment, which Linux puts into a dump, are not on it.
- **A page of a Browser pane.** Chromium's processes write no dump, because their memory holds the user's pages.
- **The computer's name, the user's name and any folder.** Project folders are replaced as in 0.74.0.

## A flood

One failure a thousand times is one report, and a second one with the tag `repeated` that has the count. The count goes out with the next start.
A crash with a dump is always a report of its own, because each dump can show another place.
A run sends 100 reports. After them comes one that says how many more there were. A program writes down 100 records and 10 dumps, and
30 kinds of panics.

## Switches

Nothing is sent, and no hook, folder or dump is made, unless the build was given an address. `KANGENTIC_TELEMETRY=0` and
`KANGENTIC_ERROR_REPORTING=0` turn all of it off, and what already waited is deleted. A build that is no release reports only with
`KANGENTIC_ERROR_REPORTING=1` or `KANGENTIC_TELEMETRY=1`. A release is what the release workflow built with the released names (`is_release` in `crates/main/crash-reports/src/release.rs`).
In 0.74.0 every packaged copy was one, also one that somebody built for themselves. The same answer puts `production` or `development` on a report.

Whoever builds a release gives the address in `KANGENTIC_ERROR_REPORT_ADDRESS`. `package` adds the commit by itself. An empty address is none. With a
wrong one `package` fails before it builds. With an address it also fails when the page was built without its number, because nobody could find the
names for its reports.

## The names of a release

A report holds addresses and no names. `package` puts the files with the names into `target/ship/symbols/<version>-<commit>/`:

| Program | What is kept |
|---|---|
| Windows | a Breakpad symbol file (`.sym`), made of the list that the linker writes with `/MAP` |
| Linux | the table of functions, taken out of the program with `objcopy --only-keep-debug` |
| macOS | the program itself, which has its table of functions |
| The page | the page with the names of its functions |

The numbers that tie each to its program stand in `symbols.json` there. Keep that folder for as long as people use the release.

**A report names functions and no lines.** `[profile.ship]` makes no debug info, because the build of the app's program then took over 34 GB of memory. So a
function that the compiler put into another one shows as that other one. A panic still says its file and line, because Rust writes those into the program.

- `node scripts/port-symbols.mjs check [folder]` fails when a program of this system has no functions there, or those of another build. It also fails
  when a program or the page holds the home folder of whoever built it, because that has the name of a person in it. `package` tells every compiler to
  leave that folder and the checkout out. Dioxus writes the path of each picture into the page all the same, so the
  step that divides the page writes over the home folder there. The page of the artifact viewer gets the same flags, and the check does not read it.
- `node scripts/port-symbols.mjs names <report> [folder]` turns a report into functions on this computer, and into lines when a build has them. It takes a saved
  event or a dump.
- `node scripts/port-symbols.mjs upload [folder]` sends the files to the server of the reports, after the same checks as `check`. It refuses to run without
  `KANGENTIC_SENTRY_UPLOAD=1`, `KANGENTIC_SENTRY_TOKEN`, `KANGENTIC_SENTRY_ORG` and `KANGENTIC_SENTRY_PROJECT`, or when a file is missing.

WebKit, which draws the page on macOS outside of a package, gives the number of a function and no address. The server cannot name those. `names` can.

## Trying it

A build with `devtools` can be told to send to a server on this computer, and to fail on purpose:

1. Start any server on `127.0.0.1` that answers Sentry's envelopes with `{"id": "..."}`.
2. `node scripts/port-preview.mjs --env KANGENTIC_ERROR_REPORTING=1 --env KANGENTIC_ERROR_REPORT_STAND_IN=http://<32 hex digits>@127.0.0.1:<port>/1`
3. Write one word into `fail-now/<program>` of the preview's data folder: `panic`, `a-thousand-panics`, `access`, `full-stack`, `abort` or `exit`.
   The programs and the ways are in `crates/main/program/src/failures/on_purpose.rs`. The page panics on the window's event `kangentic-fail-now`.

`crates/port-tools/running-agent/tests/running_agent/failures.rs` does the same in the test container.
