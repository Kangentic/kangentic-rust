---
paths:
  - "crates/app/**"
  - "crates/main/browser/window-panes/**"
  - "crates/main/core/**"
  - "crates/main/pty/session-access/**"
  - "crates/main/remote/live/**"
  - "crates/main/window/**"
  - "crates/main/window-link/**"
  - "crates/shared/app-link/**"
---

# Rule: nothing makes the start longer

The target is less than one second from opening the program until the board can be used, for the
whole app. Each change that joins something adds a little, and no single one looks slow.

## The rule

`crates/shared/app-link/src/start_list.rs` says what may run before the board can be used. All else begins after it.

- **A service** (git, agent search, search, watchers, updates, usage) is a line in `SERVICES` of
  `core/src/startup/services.rs`. Its `start` returns at once and works in a task or on a thread of its own. It starts when
  the page says that its board can be used, or after 5 s without a window that says so.
- **Making a service does no work.** `new` reads no file, starts no program and waits for nothing. An answer that
  needs a service which has not started yet waits for it, and does not start it early.
- **A message of the page** needs nothing. `page/first_link.rs` holds it until the board is on the screen, until a
  person clicks or types, or for 3 s, and then sends all of them in their order. A store asks as it always does.
- **A message the first drawing cannot do without** goes in `FIRST_BOARD`, and its answer in `core/src/ipc/first_board.rs`. Its
  parameters are the same on every start. It only reads the databases. Measure before and after.
- **Before the databases are open** the core does only what they need. A repair or a clean-up is a service.
- **One browser draws everything:** each window and each pane is a page of the one `AppChromium` (`crates/main/browser/chromium`), which `own_browser.rs` starts
  before the window. A second one would take 250 to 500 ms and cannot use the same folder. A switch of the browser is one of the start too.
- **The window shows before its browser is there** (Windows). So its place, size and color are right when it is made
  (`first_look.rs`, `at_once` in `window.rs`), because a change afterwards would be seen.
- **One window waits for the next start** (Windows, `crates/main/window/src/waiting_window.rs`), hidden, with its page loaded and not begun. Until
  it opens, its page reads no setting and asks the core nothing. What a page or a browser is made with, and a setting can change,
  belongs in `Look` there or is read again in `show` of `window/waiting.rs`. Else the next start shows the old one.
- **What a start and the first openings call is compiled ahead.** `crates/app/first-functions.txt` names the functions. Every other one is compiled at its first
  call, on the thread that draws. After a larger change of the first screen `node scripts/port-first-functions.mjs --check` says how many
  are late, and without `--check` it records the list again.
- **A large board draws the cards that fit first** (`first_cards.rs` of `ui-board`), at a start, when the project changes and after the Backlog.
  A count, an order or a drag list comes from the tasks, never from the cards in the page.
- **Prove a change of the start** by the parts of one start, in turns with the program from before it, because the load of
  the computer moves whole starts by hundreds of ms:
  `node scripts/port-bench.mjs --start --runs 10 --program port:<before.exe> --program port:<after.exe>`

## Enforcement (self-maintaining)

- **Test:** `cargo test -p kangentic-core` fails when the app starts work that is not in `start_list.rs`, and when the first
  board's message lacks a listed answer. `cargo test -p kangentic-app` fails when a message that is not listed goes to the core
  before the board.
- **Gap:** no test sees a slow `new` (the bench does), another crate's thread or program, or a topic followed early.

## Scope

`crates/app`, `crates/main/core` and `crates/shared/app-link`, and what they make when the app starts.
