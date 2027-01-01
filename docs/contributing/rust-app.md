---
type: Guide
title: Working on the Rust app
description: How to build, run, preview, inspect and test the Rust app from a clean checkout, how to work in it all day while merges come in, what live updates keep and what they do not, where its data goes and what it refuses to open, what a preview may start, what runs in the test container only, and how to get the disk back from old builds.
tags: [contributing, rust, preview, testing]
sources:
  - resource: crates/app/src/command.rs
  - resource: crates/main/core/src/agent/may_start.rs
  - resource: crates/main/program/src/place.rs
  - resource: crates/app/src/tooling/live.rs
  - resource: crates/app/src/tooling/page_linker.rs
  - resource: crates/app/src/tooling/preview.rs
  - resource: crates/app/src/tooling/preview/updates.rs
  - resource: crates/port-tools/preview/src/markup.rs
  - resource: crates/app/src/tooling/preview/stale.rs
  - resource: crates/port-tools/preview/src/follow.rs
  - resource: crates/app/src/tooling/preview/window.rs
  - resource: scripts/port-bench/test-project.mjs
  - resource: scripts/port-preview.mjs
  - resource: scripts/port-libraries.mjs
  - resource: crates/port-tools/repo-tools/src/libraries.rs
  - resource: crates/app/src/tooling/clean.rs
  - resource: crates/shared/run-guard/src/lib.rs
  - resource: crates/libraries/browser-page/src/lib.rs
  - resource: crates/port-tools/screen-tests/tests/app.rs
  - resource: crates/port-tools/screen-tests/tests/counted.rs
  - resource: crates/port-tools/screen-tests/tests/end_to_end/agents.rs
  - resource: crates/port-tools/screen-tests/tests/end_to_end/folders.rs
  - resource: crates/port-tools/screen-tests/tests/end_to_end/main.rs
  - resource: crates/port-tools/screen-tests/tests/end_to_end/program.rs
  - resource: crates/port-tools/screen-tests/tests/end_to_end/recorder.rs
  - resource: crates/port-tools/screen-tests/tests/expect.rs
  - resource: crates/port-tools/screen-tests/tests/one_agent.rs
  - resource: crates/port-tools/screen-tests/tests/runner.rs
  - resource: crates/port-tools/screen-tests/tests/screens.rs
  - resource: crates/port-tools/screen-tests/tests/steps.rs
  - resource: scripts/port-spec/rust-screens.mjs
  - resource: scripts/port-spec/same-tests.mjs
  - resource: scripts/port-spec/proof.mjs
  - resource: scripts/port-spec/reporter.mjs
  - resource: .claude/skills/preview/SKILL.md
---
# Working on the Rust app

The Rust app is in `crates/`. `crates/app` is the program: the window, and the page with every screen. The [developer guide](developer-guide.md)
has the crates, the conventions and the environment variables. This page is about running the app and trying a change.

Four crates hold the program together. They are apart because the compiler keeps a whole crate in memory at once.

| Crate | What belongs in it |
|---|---|
| `crates/app` | What starts the program and holds its window, the page's root, and the commands for developers such as `preview` and `package` |
| `crates/main/core` | The core process: it opens the databases, hands each part what it needs and answers the page. Its folders have the names of `crates/main` |
| `crates/main/program` | What every process of the program knows of itself: where its data lies, whether it is a shipped build, the names of its helper programs, and how a failure is written down |
| `crates/main/window-link` | What the core and the window's program say to each other |
| `crates/shared/app-link` | What the page and the core say to each other beside the messages of 0.74.0, and the list of what may run before the board can be used |

Code of one subject goes into the crate of that subject, not into these. `node scripts/port-crate-size.mjs` fails when one of the first two
grows past its limit, and `--count` shows the lines of every crate. It also fails when one of them gets a test program beside its unit tests,
because Cargo then compiles the whole crate twice at the same time. So the tests that start the program lie in `crates/port-tools/running-agent`.

Where a new module, a test or a helper goes inside a crate is in `.claude/rules/rust-port.md`. To read a commit that moves many files, run
`node scripts/port-moved.mjs <commit> --show`. It compares all pieces of code before and after it, wherever they lie, and prints the ones that
are only on one side.

## From a clean checkout to a preview

1. Install Rust 1.93 or newer with `rustup`, then the target of the page: `rustup target add wasm32-unknown-unknown`.
2. On Windows install the C++ build tools of Visual Studio. The preview builds [the browser of the window](../platforms/chromium.md) by itself, and
   fetches Chromium's files (143 MB) once for the computer.
3. Run `node scripts/port-preview.mjs` in a worktree below `.kangentic/worktrees/`, or
   `node scripts/port-preview.mjs --live` in any checkout.
4. The first time it stops and names a tool that is missing: `dx`, which does the live updates, and then Tailwind. It prints
   how to get each into the port's own tools folder. Tailwind is one file, saved under the name it prints. On macOS and Linux it also needs `chmod +x`. Do that, and run it again. All worktrees share that folder.

Never use a `dx` that is on the path: that one can report its use to its makers. The first build takes minutes and
the next ones seconds.

The packages of npm are needed for the scripts that compare with the original and for `package`, not to run the app. In a clone of its own, get
them with `npm ci`, because `npm install` can take the digests of some packages out of `package-lock.json`. In a worktree, use `npm install`. When
its `node_modules` is a link, `npm ci` empties the folder behind it.

Two lines of a first build look like faults and are none:

- "only one of the screens and the program has the tools for developers": the page and the program are built one after the other, and one of
  them is still from before. Only a release build stops there, when the page has the tools and the program has not.
- A folder such as `cef/156.0.31` that "has 156.0.35+... already": the folder has the version of the `cef` crate, and the files in it are a newer
  Chromium of the same line. `crates/main/browser/chromium/chromium.json` names those.

### The first build of a new worktree

Most of it is libraries from outside, which another worktree has compiled already. A new worktree takes a copy of them, in about
three seconds for each kind. Before that `cargo tools` itself is compiled once, in some 12 s.

- `cargo tools libraries take` copies them into `target/`. There are two kinds, `program` and `page`, and a word at the end takes one alone.
  `port-preview` takes both before its first build, `port-check` and `port-spec` the program's. Type `cargo tools libraries take program` yourself
  before a first `cargo test` or `cargo build`. A kind of which something was built already is not taken.
- `cargo tools libraries keep` puts those of this worktree on the shelf. A `port-check` that passed and a preview that is stopped do it when
  the shelf has none that fit, or clearly fewer. Only a worktree that asked for a copy before its first build, and has the same versions still, keeps
  one. Any other can have libraries from before beside the new ones.
- **A copy is taken only for the same compiler, versions, profiles, shared features and settings in `.cargo/config.toml`.** After a change of one of
  them the first new worktree compiles all, and keeps a new copy. Cargo checks each file once more: its name holds all these, and one that does not fit is compiled.
- Our own crates are not in it. Their names hold the path of the worktree, so each one compiles its own.
- **The shelf** is the folder `ready/libraries` below the port's data folder. It has the last two copies for the program and the last two for the
  page, some 4.6 GB for one of each on Windows. A newer one takes the oldest away. Deleting the folder costs one long build. What a worktree
  took lies in its `target/` and goes with it.

## The commands

Each is `cargo run -p kangentic-app -- <command>`.

| Command | What it does |
|---|---|
| (none) | The window with the screens that are built into the program. |
| `screens [--small]` | Builds those screens. Run it before a program without live updates. With `--small` they are those of a package: smaller, and with a note of [what a start and the first openings after it call](../platforms/chromium.md#what-is-compiled-before-the-page-asks-for-it). |
| `live [--pages kangentic-<crate>]` | The app that keeps up with its checkout, or the example pages of one screen crate. Start the first with `node scripts/port-preview.mjs --live`. See below. |
| `preview` | A window of this worktree with data of its own, in the background. Start it with `node scripts/port-preview.mjs`. See below. |
| `clean [--dry-run] [--here]` | Gives back the disk that old builds take, in all worktrees or only in this one. |
| `package` | Builds the installer of this system. It installs nothing, and signs only with `--signed` ([Making an installer](../releases/deployment.md#making-an-installer)). |
| `stop` | Asks the core of this checkout to end. |

With `cargo run -p kangentic-app --features devtools -- <command>` the program and its page have the tools for developers: the
inspection server, the `kangentic_devtools_*` tools, the test buttons and four more rows in Settings > Developer. 0.74.0 as it is shipped has
none of them, so a build without the feature is the one to compare. Cargo keeps both builds, and each takes its own
minutes the first time. `.claude/rules/rust-dev-tools.md` has the rest.

Add `--unfocused` to the window, `live` included, when somebody else is using the computer. The app that keeps up with its checkout opens
minimized then. Only the command that starts the app accepts the flag, so leave it off `--status`, `--stop` and `--restart`. A preview never takes the keyboard and needs no flag for it.

## The app you work in

`node scripts/port-preview.mjs --live` is to the Rust app what `npm start` is to the original. It works in any checkout, the main one
included, and keeps the app up to date while you work in it. The app opens at once with the program and the page that were built last. What is newer
is built behind the window. The command stays in the terminal and prints the log. Ctrl+C, a closed terminal and a closed window all end it, and the
agents are paused first. A second Ctrl+C does not wait for that. `--stop` and `--status` work as for a preview, and a second start shows the window that is open.
`--status` ends with 3 for as long as the window offers a restart.

`cargo run -p kangentic-app --features devtools -- live` starts the same app and returns, because Windows lets Cargo write no program that runs.

What a merge into the checkout does:

- **It is one change.** The builds begin once no file was written for two seconds. When the next merge comes meanwhile, only the newest is built after it.
- **A screen shows by itself,** as in "Live updates" below. An open dialog and what is typed in it stay. In the first minutes after a start `dx`
  still builds the page that it patches later, and a screen that is merged meanwhile waits for the restart.
- **The rest waits for you.** The new program is built in the background. When it is ready, the window says "Main process changed" and offers
  a restart. A change of comments, of tests or of a screen alone brings no such notice.
- **The page never loads again by itself.** A page that has to be built whole, as with a new crate, waits for the restart too. The notice comes
  once the page and the program of the merge are both ready.
- **The click only restarts.** All is built by then. Agents are paused and go on in the same conversation, the window comes back where it was, and
  minimized when it was. While an agent works, the app asks first.
- **A merge that does not build changes nothing.** The log has the words of the compiler, and the next merge is tried.

The builds take a quarter of the processors and run at a lower priority. The data is the checkout's own and stays from one start to the next. After a day of merged
screens the next start opens with the page that was last built whole. The newer one is built behind it, and the notice says when it is there.
A change of what holds the app together (`crates/app/src/tooling/preview/`) comes with the next start of the command, and not with a click. `--status` says so.
This app has no job of Windows around it, so for now it starts no agent and no terminal: see "Agents and terminals in a preview".

## Previews

`node scripts/port-preview.mjs` returns as soon as the preview runs, after 1 to 3 seconds. A process of its own holds the preview together: the
server of the page, Tailwind, the window and its core. The window opens minimized, and its board is there about ten seconds after the command.

| Option | What it does |
|---|---|
| `--fresh` | Opens no project, so the Welcome screen shows. |
| `--real-agents` | Its agents are the real Claude, on the cheapest model at the lowest effort. It costs tokens. See below. |
| `--as-live` | Takes a change as the app you work in does: a new core and a whole new page wait, and the window offers a restart. |
| `--env KEY=VALUE` | Sets a variable for the preview. Repeat it for more. Never a secret, none that a preview finds its data by, such as `TEMP`, and none of an agent's session, such as `CLAUDE_CONFIG_DIR`. |
| `--no-watch` | Prints no command to watch the preview with. |
| `--wait --port=<port>` | Waits until that preview ends. Exit code 0: ended cleanly. 1: nothing to watch. 2: crashed. 3: gone without a word. |
| `--stop [--port=<port>]` | Stops that preview, or every preview of this worktree. |
| `--status [--wait [--within=<seconds>]]` | Says whether the last save is on the screen. With `--wait` it answers once the last save is on the screen, did not compile or needs a restart, or after 300 seconds. The program can still be built behind it. Exit code 0: on the screen. 1: no preview. 2: it did not compile. 3: a restart is needed. 4: still being built. |
| `--restart` | Builds the program, starts the window and the core again, and keeps the board. It waits and ends like `--status --wait`. |

- **It says which task it belongs to.** The title bar and the taskbar show `#<number> - <title>`. The `/preview` skill writes both into
  `.kangentic/task-of-preview.json` of the worktree, for example `{"number":164,"title":"Its title"}`, and the window reads that file each time it opens. Without
  the file it shows `#<number>` when the worktree's folder is a number, and the folder's name otherwise, such as `spare_1a2b3c4d`. A file with another number than the
  folder is ignored. `--live` is always called "Kangentic Port".
- **Its projects are copies.** A preview makes two Git clones of its worktree and opens the first. What you do in a preview
  never changes the worktree.
- **Its data goes away with it.** The data folder is made when the preview starts and deleted when it ends. What a crash leaves
  goes with the next preview of the worktree, or with `clean`. A preview that ends because its worktree is removed next
  leaves its data for the next preview of any checkout.
- **It starts from what the last one kept.** The page and the program of the last preview open at once, each with a key of all that it was
  made from. When the key does not fit, the window opens with the earlier page. The log says so, and the taskbar does behind the name. The new one is built behind
  it and loads by itself. The key goes by what is in the files and never by their times.
- **All worktrees share what was kept,** in the folder `ready` below the port's data folder: the last three programs and the last three pages, about
  2 GB together. A new worktree opens with the one that is closest to it. `clean` leaves that folder alone.
- **A restart keeps the board,** from inside the app or by `--restart`. Only the window and the core start again.
- **One for each worktree.** A second one is refused. Previews of different worktrees run side by side.
- **It ends with its task.** The app that runs the board stops it when the task is done, by the same file that `--stop` writes. That
  app has to be a development build with "Stop leftover processes" on.
- **An agent can look at it and work in it** while it stays minimized, through the `kangentic_devtools_*` tools. They find it by
  `.kangentic/preview.lock` in the worktree. With `--fresh` there is no such file until a project is open.

The `/preview` skill has what an agent does with all this, and `/preview --electron` opens the Electron app instead.

### Agents and terminals in a preview

On Windows a preview opens terminals and starts agents, and it can end only what it started itself.

- **Its launcher puts the window in a Windows job** before the window starts anything, and only the launcher holds that job. The
  core, the terminals, the agents and what they start are in it, and none may ask to leave. When the launcher ends, also by a crash,
  Windows ends them all. A program of the Microsoft Store is the exception, see below.
- **One door ends programs:** `Fence` in `crates/shared/run-guard`. It opens the process, asks Windows whether that very process is in the job, and
  ends it through the same handle. What is outside is refused and logged. A test in `crates/app/tests/rules.rs` finds code that ends a
  program in another way.
- **`MayStart` in `crates/main/core/src/agent/may_start.rs` is the guard.** It asks for that job, or for the test container. A build for
  users, `live`, the tests and the benches have neither, so they start nothing. `node scripts/port-preview.mjs --as-live` opens a preview that takes changes as
  `live` does, to see what a restart does to agents.
- **`crates/main/agent/preview-limits/src/programs.rs` is the list of what starts:** Git, shells, and the mock agent or the real one. Each command line of a real one is
  checked before its terminal opens: model, effort, and a permission mode that asks no larger model (`cheap_start.rs` of `agent-claude`). What the app types or pastes into it
  later is checked too (`crates/main/pty/session-access/src/typing.rs`). WSL and SSH stay off, because what they start is outside the job.
- **The mock agent has a home folder in the preview's data.** A real one uses the user's own, where the app then changes only what
  `.claude.json` says of the preview's own folders.
- **No program of the Microsoft Store starts by its name.** Windows puts each of them in a job of its own, outside of the preview's. So
  the preview takes the folders named `WindowsApps` out of its PATH, and refuses a terminal whose shell is not in the job.
- macOS and Linux have no such job, so a preview there starts nothing.

## Live updates

`live` and `preview` send a change of a screen to the open window. A change of markup or of a class shows at once. A change
of logic is compiled first. Both keep what is in a `GlobalSignal`, which is why state sits there and never in a
`thread_local!` (`.claude/rules/rust-screens.md`). What a component holds in `use_signal` stays only when neither that component nor one around it
is in the edit: `dioxus` makes a component anew when its code or the markup around it changed. So an edit of a lane closes the dialog for a new
task that is open in it.

How long logic takes depends on where it is: 6 to 32 seconds in `ui-board` and 9 to 34 in `ui-common`, while other tasks compile too. In a preview the
edited crate is compiled, and a crate that uses it only when it can see the change. An edit inside a plain function is seen by none. A generic, `const` or `#[inline]` one is. Then only the
object files that the edit reaches are linked into the patch. Cargo's folder may be a link to another disk.
A folder that lies outside of the checkout, as with `CARGO_TARGET_DIR`, is another matter: each edit of logic then draws the page anew, and the log says so. Markup inside a closure that a component is given, such as `draw` of `Tooltip`,
counts as logic. The preview skill has a table of what each kind of edit does and how long it takes.

`dx` sends a change of markup to the page and compiles nothing. When it then builds a patch for another crate, the page drops that markup, and so
does `dx`. A dialog that was not open yet does not get it at all. In the app you work in, `crates/port-tools/preview/src/markup.rs` has the crate of the markup
compiled as soon as the page shows it, so a merged screen stays. A preview does not build that much. There an edit of logic in the same crate brings the markup back.

One preview takes 2.4 GB of memory at rest. While it starts it needs some 12 GB for a minute or two, so
previews take turns with that part and wait until 20 GB are free, for at most 10 minutes. The log then says `The page waits:` and why. Stop a preview you
do not look at, and start one again after many edits.

In a preview a change of the core arrives too. The preview builds the program when one of its sources is saved, and puts the
new core behind the open window, 20 to 50 seconds after the save. The program has one build at a time, so it takes longer while an earlier edit is still built. An open dialog and what is typed in it stay, and the lists load again. Windows that were popped
out and Browser panes close. A core that does not build changes nothing, and the log has the words of the compiler. Neither does a
`cargo build` of yours: only the preview's own build counts. A core that builds and does not start leaves the page waiting for the
next save. `live` does not do this: it says that a restart brings the new core.

What the window itself does (`window*.rs`, `pages.rs`) needs a restart: `--restart`, or `Ctrl+Shift+F5` inside the app. The preview says so in its
status and its log. It builds first, and a program that does not build leaves the last one. After a change of a `Cargo.toml` a preview starts the
server of the page again by itself, and the window loads the new page. A server that does not start is tried again every 15 seconds. The data
stays. `crates/port-tools/preview/src/parts.rs` says which part of the app each module belongs to, and a test fails on a module that is not in it.

## Data, and what the app refuses

The port's folder is `%LOCALAPPDATA%\kangentic-port` on Windows, `~/Library/Application Support/kangentic-port` on macOS and
`$XDG_DATA_HOME/kangentic-port` (or `~/.local/share/kangentic-port`) on Linux (`crates/main/program/src/place.rs`). An installed app keeps its
data in `app` there. `KANGENTIC_DATA_DIR` names another folder for the data. The tools (`tools`) and what earlier builds left for the next (`ready`)
stay in the port's folder.

A first start on an empty data folder makes a project named "Test project" in `test-projects` and opens it.

Each checkout has a data folder of its own below the port's folder, and a preview has one beside it. The app refuses to
start on the data folder of the released app, and it opens no project outside the test projects of its data folder. Both
checks are in `crates/shared/run-guard`. Neither has a switch.

The scripts that open a real window on your computer, to measure or to check it, make a project whose name says what they do and for which task, such as
`speed-test-145` or `drive-panes-145`. The number is the worktree's folder (`scripts/port-bench/test-project.mjs`). In the main checkout and in the container
the name has no number.

## Tests

| Command | What it runs |
|---|---|
| `cargo test -p <crate>` | The tests of one crate, recordings of the original included. |
| `cargo clippy --all-targets -p <crate>` | The lints of one crate. |
| `node scripts/port-format.mjs` | Formats what changed. |
| `node scripts/port-check.mjs main --own` | The early check of a large or risky change: format, clippy, tests and new lines of the crates you changed. It ends on `Rust checks: passed`. |
| `node scripts/port-check.mjs main --short` | What Code Review plays: the steps that read text, and the changed recordings. It compiles nothing of the app. |
| `node scripts/port-check.mjs main` | As `--own`, and each crate that uses a changed one. GitHub does that for a pull request. |
| `node scripts/port-tests-plan.mjs find <words>` | The rows of `tests/app/tests-plan.json`: each behavior, the ways it can fail, and the tests that prove it. |
| `node scripts/port-lines.mjs run <crate>` | Counts the lines the tests of a crate run. `--missing <folder>` then lists the others. |
| `node scripts/port-own-parts.mjs <part>` | All tests of a part that stands in for a library, native and in a page. That is each one in `crates/libraries/`, git, the start of a terminal and the texts. It names each line that none of them runs. |
| `node scripts/port-page-tests.mjs <part>` | The page tests of a part alone. `--record` writes down what the page of the library shows. Without `--only` it also drops the answers of tests that are gone. |
| `npm run test:screens` | Every screen test in a browser, on the Rust page with a stand-in core. |
| `npm run test:end-to-end` | Every test of the whole program, in the test container. |
| `node scripts/port-spec.mjs <files>` | Some of the screen tests. `--changed` picks those that look at what you changed. |
| `node scripts/port-box.mjs ignored <crate>` | The tests that start an agent or end a process, in the test container. Those of the whole program are in `running-agent`. |

GitHub plays the page tests of the parts by night only. So play a part you changed here, with `port-own-parts.mjs`. `port-check.mjs main --own` has that step too. After a change of a
crate that parts use, such as `crates/libraries/page`, play those parts by hand with `port-page-tests.mjs`.

The tests of a crate are one program, because each program is linked by itself. A new test file gets its `mod` line in the crate's
`tests/main.rs`. The pull request fails on a file without one, on a new behavior without a test, and on a new line that no test runs.
`.claude/rules/test-value.md` says what earns a test and where it belongs.

Code that starts an agent or a shell, or ends a process, runs on your computer in a preview alone, because a mistake in it
could end your own agents and servers. The one exception is
`cargo run -p kangentic-run-guard --example prove-fence`, which starts and ends only copies of itself. Tests of such code are marked
`#[ignore = "needs the VM"]`, and only the container plays them. The container plays the last commit, so commit first.

### Screen tests and end to end tests

Both are played in a browser. The screen tests show the page with a stand-in core, `mock-electron-api.js`, so nothing
starts. They are Rust, in `crates/port-tools/screen-tests/`. One is still TypeScript, `artifact-viewer-page.spec.ts` in
`tests/app/screens/`, because it opens the page of the canvas and not that of the app. What only the Rust app's canvas does is in
`artifact_viewer_page_rust_only.rs`, which opens that page too. `CANVAS_SPECS` in `scripts/port-spec/files.mjs` names the files it is built for.

The end to end tests have the real core with its terminals, worktrees and restarts, and mock agents. They are Rust too, in `tests/end_to_end/` of the same
crate. What is left in `tests/app/end-to-end/` plays on 0.74.0 alone. No new file goes there.

| It proves | It goes to |
|---|---|
| Logic, a parser, a store, the text of a part | a Rust test beside the code |
| That a part of ours answers as the library it replaces | a recording in the part, and `crates/libraries/<part>/tests/page/<name>.spec.ts` for what only a page shows |
| Layout, focus, keys, dragging, clipping, a state one can see | `tests/screens/<name>.rs` of the crate `kangentic-screen-tests` |
| A terminal, a restart, a worktree, a program that ends | `tests/end_to_end/files/<name>.rs` of the same crate |
| Something that 0.74.0 does not have | the same folders, as `<name>_rust_only.rs` |
| The window itself: its frame, its place, its panes, a second start | a `drive*.mjs` in `crates/app/` |
| The program as it ships: each screen beside 1, 4 and 20 played agents, with no error in its page | a step of `scripts/port-bench/walk.mjs`, which is run by hand before a release. Its head says how |

How to write one:

- Take a file that looks at the same screen and add your case there. Cases that only read share one page: `File::sharing` in Rust, a
  `test.step` each in TypeScript.
- Fill the stand-in with `__mockPreConfigure` before the page loads. Press and type as a person does, and look at what is on
  the screen. A case that only reads a store proves nothing a person sees.
- Wait for a condition, never for a time. To see that nothing happens, do the next thing and look that only it arrived.
- Every screen test lives on Wednesday 16 December 2026, 10:30, whatever the computer says, and time goes on from there.
  `--date 2027-01-02T10:30` plays another day. An end to end test has the computer's date, so it names no day.
- Never set `retries`. A case that fails once in five runs is mended or goes.
- Break the app once and see the case fail.

#### A screen test in Rust

A file is a list of cases and their functions. Its name goes into `tests/screens.rs` twice, as a `mod` and as a row of `FILES`.

```rust
use crate::app::{create_project, launch_page};
use crate::expect::{expect, poll};
use crate::locator::{Find, Role};
use crate::runner::File;

pub const FILE: File = File::free(&[
    ("the search finds a task by its title", finds_by_title),
]);

fn finds_by_title() {
    let page = launch_page();
    create_project(&page, "search-test");
    page.get_by_test_id("board-search").fill("one");
    expect(&page.get_by_role(&Role::named("button", "Task one"))).to_be_visible();
    poll(|| page.evaluate("() => window.localStorage.length")).to_be(0);
}
```

- **All names are those of Playwright,** and so are the answers. `crates/libraries/browser-page` speaks with Chromium by itself, with no Node
  between them. What Playwright says to 6,231 questions is recorded there, and `playwright_answers_rust_only.rs` asks them in each run.
- **A case fails by panicking,** and the message names the line of the case. It has 15 seconds, and `set_timeout` gives it more.
  `port-spec.mjs` keeps a picture of the page and what it logged, in the `failures` folder it names.
- **`File::free` plays the cases on any worker, and each opens its own page.** That costs no start of a browser, because the worker keeps
  its own. `File::sharing` is for cases that only read one page: `shared` makes it once for each worker. `File::in_order` plays them one after
  the other.
- **A long file has parts,** in a folder with its name: `settings_accounts/rows.rs` beside `settings_accounts.rs`, which has the list of cases. A
  change of a part, of another file that one takes from by `super::`, or of a text taken with `include_str!`, makes the file play again.
- **What fills the stand-in** is a script in `tests/screens/seeds/<name>.js`, taken with `include_str!` and `launch_seeded`.
- **A board with one task whose agent runs** is `OneAgent` in `tests/one_agent.rs`. A test names only what is different: the task, the settings, the
  column, or what the agent does.
- **A function that runs in the page stays JavaScript,** as a text. Keep it small, and compare in Rust.
- **Never wait until no toast is there.** Most go by themselves while the test waits, so it would pass also when one came that should not. The layer
  fails such an assertion. `assert_eq!(page.get_by_test_id("toast").count(), 0)` looks once, after something that shows that the step is over. For a toast
  that only a click closes, and for a part that goes while its toast stays, say `expect(&toast).that_stays().to_have_count(0)`. A case about the time
  of a toast sees it first, and then says `that_goes()`. The layer does not see a `poll`, an `until_it_passes` or a `wait_hidden` that waits for the same.
- **A window on its way out can still be seen.** So a claim that a window stays open passes after a wrong close too. Call `let_any_close_finish` before
  it. A new window grows for a moment as well, so measure it when it stands still.
- **See that a thing is free before you click it.** A click scrolls to what it is for, but a canvas puts that scroll back. Move the canvas or the window as a
  user would, and claim that it moved.
- **What a page cannot do yet is built in `browser-page`,** with a question to Playwright beside it. Dialogs and uploads are
  missing there. Never look for a way around it in a test.

#### An end to end test in Rust

It is written like a screen test, and has the same layer. These things are different:

- **It starts only in the test container.** `cargo test` checks its lists and starts nothing. Commit, and play it with `node scripts/port-box.mjs specs <name>`, or on
  GitHub with `/run-on-github end-to-end <name>`. With `--original`, or the word `original` on GitHub, it plays on 0.74.0 too.
- **Its name goes into `tests/end_to_end/files.rs`** twice, as a `mod` and as a row of `FILES`. A name that the screen tests have too is asked for as `e2e/<name>`.
- **`Desk` in `agents.rs` is the usual start:** a program with a project and mock agents. `Data` and `Project` in `folders.rs` are its folders, and `App` in
  `program.rs` is the program alone. `board.rs`, `sessions.rs`, `terminals.rs`, `processes.rs` and `tools.rs` have the steps of these subjects. Look there first.
- **The program and all that it started end with the case,** also when the case fails. With `File::sharing` one program serves all cases of a file.
- **Agents are mocks.** `mock` in `folders.rs` gives the path of one. `Recorder` writes down how the program started one.
- **A case has 45 seconds.** Ask for more by `set_timeout` where a restart or a wait of the app needs it.
- **It has the date of the computer,** so it names no day.
- **A file that asks for the tools for developers says so** behind its list: `]).with_tools();`. Its cases are skipped, unless the play has `--devtools`. No job on GitHub
  gives that, so play the `devtools_*` files after a change of the tools: `node scripts/port-box.mjs specs devtools_inspection devtools_page devtools_sessions --devtools`.
  Their steps are in `devtools.rs`.

#### A file that moves from TypeScript

It keeps the names of its cases, with the group before them: `The board > opens a card`. A `<name>.rust.spec.ts`
becomes `<name>_rust_only.rs`, and its proof plays on the port alone. Commit the new file beside the old one. Then `/run-on-github proof <names>` plays both on GitHub, about ten files in one run, and

```
node scripts/port-spec/same-tests.mjs --move <number of the run>
```

deletes each old file that the run has proven, and names the new one in the lists that had it. That is a second commit. A file whose old or
new text is no longer the one that was proven stays, and the command says so. So after a change of either file, or of a helper that the end to
end files of its kind share, it needs another run.
In `seconds.json` the new file gets the seconds of the old one, until somebody writes that list anew.

The proof compares the two files of your branch. A case that you took out of the old file before is in no list of the run, so name it in the
commit, with the test that holds it now.

The run plays three things:

- **Both files on the port and on 0.74.0.** All cases have to pass: the new file three times on each, and the old one once.
- **What each case looks at.** It counts the assertions of each kind, old against new: each of Playwright's that ask the page by its name,
  `poll`, `toPass`, and all that compare a value as one kind. `assert!` is such a value. `present` stands for `expect(x).not.toBeNull()`. One
  `assert!` with two conditions counts once, so write two. What runs inside a poll or a `toPass`, and what is made once for a whole file, is
  not counted. A `beforeEach` and an `afterEach` count in each case. In a loop each turn counts. Where the number of turns changes from play to play,
  join the claims into one in the old file first, and write the same in Rust.
- **The port, broken on purpose in six ways:** no push arrives, no terminal shows anything, typed text is lost, a task stays where it is, what a
  user sets, attaches or deletes is forgotten, and an agent ends at once. `scripts/port-spec/breaks.mjs` has them. Both files have to fail the same cases on each.

The last job, `Proof, list`, has the answer: which files are proven, which differ and in what, and the cases that no break makes fail. It also
names those of `tests/app/specs-left-out.json`, which play on 0.74.0 alone. Look at the cases that no break makes fail by hand: break the app
yourself where the case looks, and see both fail. Each keeps the old file until it stands in `EXPLAINED` of the script, under `NO_BREAK`, with
what you saw. A difference that does not come from the case itself, such as a clean-up of the old file that fails, goes there
with its reason too, and so does another number of assertions, under `COUNTS`. Then the proof runs again.
The commit that moves the file takes its entries out. A file that still differs stays in TypeScript.

`node scripts/port-box.mjs proof <name>` plays the same in the test container here, to look at one file. The proof is for end to end files alone,
because those of the screens have moved.

Not every case is worth moving, and whoever moves the file decides:

- **One that fails now and then, or leaves something behind,** is looked into first. A fault of the app is mended. A fault of the test is
  mended, or the case goes.
- **One that nobody would miss** may go: no break makes it fail, it tests its own copy of the logic, or a test at a lower level holds the
  same. Read that test first.
- **Many that open the same page and only read** become one case with steps. All they check stays.
- **It stays** when its row in `tests/app/tests-plan.json` has `harm`, when it is the only test of a row that matters, and when nothing else
  shows that the app answers as 0.74.0 does.

Take a case that goes out of the old file before the proof, and join cases there first too, so that both files have the same names. The commit
body names each case that goes, the reason, and the test that holds the behavior now.

`node scripts/port-spec.mjs <file> --original` plays the same case on 0.74.0, which is the proof that both do the same. It
passes over a `.rust.spec.ts` and a `<name>_rust_only.rs`, because 0.74.0 cannot pass it. `npm run test:screens -- --original` does it for all.

What is left in `tests/ui/` and `tests/e2e/` belongs to 0.74.0 alone. For the Rust app a Rust test covers it, or it needs
none. `tests/app/tests-plan-old-tests.json` says which.

A new behavior is proven against a recording of the original, never against the Rust code itself. The `port-module` skill
says how one is made.

## Texts

The English stays in the code, in `t!("...")`. A text that is not in `crates/shared/i18n/locales/en/` stops the build, so there is no
command to extract or check them. `crates/shared/i18n/src/lib.rs` has every form.

The texts of 0.74.0 stay as they are. A reworded one is a new one: add it and leave the old entry, which then nobody asks for. A new one goes into the same file of every language, with `#, fuzzy` above a translation that
nobody has reviewed. Then play `node crates/shared/i18n/fixtures/record-electron.mjs --newer`. It writes down what Lingui answers for
the new texts, and the tests of `kangentic-i18n` fail without it. The same goes for a text that 0.74.0 left untranslated and that gets
its translation here.

## Disk

Cargo never deletes an old copy of a crate, and the caches for quick rebuilds grow with each crate you work on. One worktree
reached 113 GB in six hours. `clean` takes these away, in all worktrees of the project:

- Copies of a crate that Cargo would compile again anyway. So no build takes longer afterwards.
- The caches for quick rebuilds, except those of a crate that you changed in the last day and built in the last four hours. A
  crate without its cache takes about ten seconds longer, once.
- The copies that the app makes of itself, in the data folders of the port and in what its scripts left in Temp, and the data
  of previews that crashed.

It leaves a worktree alone in which something builds, tests or shows live updates, and says so. Nothing younger than 40 minutes
goes, caches excepted. `--dry-run` says what it would take. `--here` cleans only the worktree you are in, which is what a task
does with its own.
