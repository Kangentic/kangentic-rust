---
type: Guide
title: Developer guide
description: "How the code of the Rust app is laid out and built: the crates and what lies where, the program and its page, the build profiles, how to add a message, a store or a screen, the conventions, the environment variables, what goes into a package, and how to run the Electron app of 0.74.0 as the reference."
tags: [development, build, testing, worktrees]
sources:
  - resource: Cargo.toml
  - resource: crates/app/build.rs
  - resource: crates/app/src/tooling/live.rs
  - resource: crates/main/program/src/place.rs
  - resource: crates/main/program/src/shipped.rs
  - resource: crates/shared/types/src/ipc.rs
  - resource: crates/shared/window-api/src/messages/table.rs
  - resource: scripts/dev.js
  - resource: scripts/build.js
  - resource: scripts/worktree-preview.js
  - resource: vitest.config.mts
  - resource: playwright.config.ts
  - resource: package.json
---
# Developer guide

How to get from a clean checkout to a running app, and every command, is in [Working on the Rust app](rust-app.md). This page is about the
code: where things are, how they are built, and what to follow when you add to them.

## Prerequisites

- **Rust** 1.93 or newer through `rustup`, with the target `wasm32-unknown-unknown` for the page.
- **Windows:** the C++ build tools of Visual Studio. **macOS:** the Xcode Command Line Tools. **Linux:** the development packages of GTK 3 and of WebKitGTK 4.1. Tauri's crates compile against the second, and the app does not load it.
- **Git** 2.26 or newer, which the app needs too, for its worktrees.
- **Node.js** 22.14 or newer, or 24, with `npm ci` in a clone of its own and `npm install` in a worktree. The app does not run on Node. The scripts, the tests of the original and `package` do.
- `dx` and Tailwind come from the app's own commands, which say how. Never use a `dx` from the path.

## Quick start

```bash
node scripts/port-preview.mjs --live
```

That opens the window with live updates, and stays in the terminal until you close it. In a worktree below `.kangentic/worktrees/`, `preview` opens it on copies of the worktree's repository.

On Windows that builds the [browser of the window](../platforms/chromium.md) too. To run the program by itself, build it with `node scripts/port-chromium.mjs ready`.

On Linux the window is drawn by `kangentic-chromium`, which is not built with the rest. Build it once first, and again when `crates/main/browser/chromium` changed.
`CEF_PATH` is what the first command prints:

```bash
node scripts/port-chromium.mjs get
CEF_PATH=<folder> cargo build -p kangentic-chromium-pane --features engine --bin kangentic-chromium
```

## Project structure

`crates/` has the folders that `src/` had in 0.74.0: what was in `src/main/git` is in `crates/main/git/`. Each folder that holds a group of crates has a `README.md` that says where to begin. Each crate names the files it was ported from under
`[package.metadata.port]` in its `Cargo.toml`.

| Folder | What is in it |
|---|---|
| `crates/app` | The program: the window (`src/window.rs`), the page that holds all screens (`src/screen/`), the terminal host (`src/terminal_host.rs`), and the commands such as `preview` and `package` |
| `crates/main/core` | The core process, which connects all of `crates/main` and answers the page |
| `crates/main/program` | What every process of the program knows of itself: its data folder, its kind of build, how it writes a failure down |
| `crates/main/agent` | `common` (what every agent shares), `core` (the list of agents, and the hook program `agent-hook`), `launch` (starting an agent), one crate for each agent in `adapters/`, `bridge` (one adapter in the form each other part asks for), `commands` (what the MCP tools do) and `mcp-http` (the MCP server) |
| `crates/main/pty` | `host` (the terminals and their processes), `output` (the output pipeline), `screen-grid`, `sessions` (the registry) and `lifecycle` (start, suspend, end) |
| `crates/main/activity-engine` | `engine` (the state of an agent) and `tracking` (what feeds it) |
| `crates/main/transition-engine` | `engine` (what a move does) and `session-startup` (what comes back after a start) |
| `crates/main/db` | `database` (schema and opening) and `repositories` (one for each table) |
| `crates/main/git` | `core` (every git call) and `worktrees` |
| `crates/main/ipc` | The handlers of the messages: `handlers`, `lifecycle`, `task-handlers`, `session-handlers` |
| `crates/main/browser` | The Browser pane: `pane`, `pane-link`, `sessions` (cookies), `cdp` (the driver) and `chromium` (what draws it). `app-window` puts the whole app into that Chromium, on a Mac only in a package |
| `crates/main/remote` | Projects on an SSH host: `hosts`, `link`, and `host-program`, which runs there |
| `crates/main/retrieval` | Search and the Knowledge Graph: `index`, `worker`, `embedder` |
| `crates/main/` (the rest) | One crate for each subsystem: `boards`, `pr`, `automations`, `workflows`, `mobile-bridge`, `config`, `accounts`, `artifacts`, `transcription`, `startup` and more |
| `crates/renderer` | The screens: `kit` (the look, icons, the way to the core), `components/` (one crate for each part of the app), `stores/`, `hooks`, `utils/`, `window-manager`, `pop-out`, `artifact-page` (the page that shows a saved artifact) |
| `crates/libraries` | What stands in for a JavaScript library: the terminal's view, dragging, the diff editor, charts, Markdown, the flow canvas, the MCP server. None knows anything of the app |
| `crates/shared` | What the core and the page both use: `window-api` (the table of all messages), `types` (settings, rows, names of the messages), `domain` (rules with no input or output), `content`, `core-link` (the way between the two), `app-link` (what the page and the core say to each other beside that table), `i18n` |
| `crates/protocol` | What the phone and the desktop say to each other |
| `crates/devtools` | The inspection server and its tools, in development builds only |
| `crates/port-tools` | What compares, measures and checks. None of it ships |
| `src/` | The Electron app of 0.74.0, unchanged |

## Build system

One program has everything in it: `kangentic-app` is the window, the core, the terminal host and the workers, told apart by the first word of its command line
(see [System overview](../architecture/system-overview.md)). Its page is a second program, the same crate compiled to WebAssembly. `dx` builds the page, Tailwind
its styles, and `crates/app/build.rs` puts the result into the program. A program without screens says how to build them.

| Profile | For |
|---|---|
| `dev` | The program while you work. It keeps line numbers and no other debug information, because every worktree has a `target` folder of its own |
| `wasm-dev` | The page under live updates |
| `release` | A fast program for a look or a measurement |
| `wasm-check` | The page for a look or a test. It leaves out the linker's optimizer, which took 355 of 634 seconds |
| `wasm-names` | That page with the names of its functions, for a profile |
| `wasm-demo` | The page of the web demo, which is downloaded, so its size comes before its speed |
| `ship`, `wasm-release` | What a package holds. `ship` takes some 10 minutes, and its first start is some 300 ms shorter |

A change of the texts needs no command: the build reads `crates/shared/i18n/locales/` and stops at an English text that is not there.

### Web demo (`npm run build:demo`)

The app's own screens in a plain browser, with a sample install of three projects and no core. `crates/port-tools/demo-page` is its page, and the scripts
around it answer in place of the core. `demo/README.md` has its address options, its scenes, how the posters are shot and its numbers.

```bash
npm run build:demo                 # dist/demo/, as small as it gets
npm run build:demo -- --quick      # compiles in less time and is larger, for a look
npm run demo:serve                 # serves dist/demo/ and prints the address
npm run build:demo -- --original   # the demo of 0.74.0 into dist/demo-original/, to compare with
```

Nothing puts it on the web from this repo. The public demo is the one of 0.74.0. `rust-nightly.yml` builds this one each night and plays its tests.

### Other build and check scripts

- `node scripts/port-check.mjs main --own` checks a large change before its pull request. [Working on the Rust app](rust-app.md#tests) has its other forms.
- `cargo tools` lists the commands of this repo that are written in Rust (`crates/port-tools/repo-tools`). They compile into `target/tools` the first time, which takes some 10
  seconds, and a start takes half a second more than the program itself. `cargo tools public-scan <from>..<to>` says what those commits would show to everybody.
  `cargo tools api <crate>` shows its public names, and with names behind it their definitions without the source around them.
  `cargo tools review-pack <base>` writes one file with every change of a branch, for the finders of a code review.
  `cargo tools notices --repo` writes `THIRD_PARTY_NOTICES` again, after a change of what is ported or of its list in `src/notices/lists.rs`.
- `cargo tools docs` checks that these pages name files, commands, settings, messages and tools that exist. It is a step of the check.
- `cargo tools circles` fails when crates of this repo use each other in a circle, and names the links. Cargo allows one that a dev-dependency closes, but
  then no [live update](rust-app.md#live-updates) of the logic reaches the page from a crate below it. Move the test or example to the crate that uses the other. It is a step of the check too.
  It also holds the direction: the app uses `main` and `renderer`, those use `shared` and `libraries`, and nothing the other way. A crate never lies in the folder of another.
  The links that go another way stand with their reason in `KNOWN` of `crates/port-tools/repo-tools/src/places.rs`.
- `node scripts/port-host-asset.mjs` packs the program for an SSH host. See [SSH remote](../platforms/ssh-remote.md).
- `npm run cursor:rules` writes the Cursor copies of `.claude/rules/` and `.claude/agents/`. `npm install` runs it too. See
  [Agent instructions](agent-instructions.md).
- `npm run check:integrations` asks Trello, Jira, Linear and GitLab whether the browser sign-ins of the app still work. See [Boards](../integrations/boards.md).
- `npm run check:distribution` checks what an install depends on outside this repository. See [Scheduled checks](../releases/scheduled-checks.md).

### The Electron app as the reference

`/preview --electron` opens it on a data folder of its own. `npm start` and `npm run dev` open it on the data of the installed app, so never run them here. What is worth
knowing about it:

- **`scripts/dev.js`** builds the main process, the preload and the workers with esbuild, serves the renderer with Vite and starts Electron.
  `scripts/build.js` makes the production build.
- **`npm install`, never `npm ci`,** in a worktree whose `node_modules` is a link: `npm ci` empties the folder behind the link.
- **`scripts/worktree-preview.js`** runs the preview in the background, minimized. `--stop --port=<port>` stops it.
- **One preview for each worktree.** Two of them once shared one data folder. The exit of the first deleted the clone the second had made, Git searched upward from there,
  found the worktree itself and wiped every change in it that was not committed. Since then a preview's Git may not look above the folder of its clones (`GIT_CEILING_DIRECTORIES`), and the
  preview of the Rust app sets the same limit.
- **On Windows `scripts/dogfood-launcher.ps1`** keeps a dev server from being ended by another program's tree killer. Windows gives a process id out again, and a tool that
  follows recorded parent ids without comparing start times can take a stranger for a child.

## Adding features

### New message

A screen asks the core with a message. The layers are the name (`crates/shared/types/src/ipc.rs`), the types beside it, one line in the table
(`crates/shared/window-api/src/messages/table.rs`), the work in the crate of its part, the handler (`crates/main/ipc/handlers/src/register_all/messages/`), the store that asks, and an
answer in the `FakeCore` of the example pages. `/add-ipc-endpoint` goes through them in order. While parity is the goal, a message is one that 0.74.0 has: the table is compared with a recording of its bridge.

### New store

A store is a `GlobalSignal` with a plain struct in it, and its logic is methods of that struct, so its tests need no browser. One whose actions also ask the core is a `Store` of
`crates/renderer/stores/board`. Never keep state in a `thread_local!` or a `static` cell, because a live update resets them. `.claude/rules/rust-screens.md` has the rest.

### New screen or component

1. Put it into the crate of its part below `crates/renderer/components/`, one `#[component]` function for each.
2. Give it a page in `examples/pages/` with made-up data, so `live --pages kangentic-<crate>` shows it.
3. Use `data-testid` for what a test looks for.
4. An icon is a constant of `crates/renderer/kit/src/icon.rs`. Write class names out whole, because Tailwind reads the source.
5. Hover text is a `Tooltip`, never a `title` attribute. A control with only an icon also has an `aria-label`.
6. Shown text goes through `t!("...")`, or `msg!` in a list. See [Display language and i18n](../architecture/i18n.md).

### New test

1. Find the behavior in the plan with `node scripts/port-tests-plan.mjs find <words>`, or write a row for a new one: what a user loses when it breaks, and the ways it can fail.
2. Take the lowest level that can fail for that reason. The table is under [Testing](#testing).
3. Name the test in the row's `tests`, as `crates/<place>/<file>.rs#<name>`, and put the row in with `node scripts/port-tests-plan.mjs merge <file>`.
4. Break the code in one place, and see the test fail.

## Conventions

- **No `unwrap`, `expect`, `panic!`, `todo!` or `dbg!` outside tests.** Clippy denies them. A true invariant says why with `#[expect(clippy::expect_used, reason = "...")]`.
- **`unsafe` only to call the system or a C library,** in a small module with a `// SAFETY:` comment on each block.
- **What reaches outside the process is behind a trait:** disk, clock, processes, network, databases, windows. The tests pass a fake.
- **No failure is dropped without a reason.** `let _ =`, `.ok();`, a dropped `.send(..)` and an empty `Err` arm need a comment that says why nobody has to hear of it, or what happens instead. A few kinds need none. `node scripts/port-dropped.mjs`, a step of the check, fails on the others.
- **No lock is held across an `.await`.** Work that blocks goes to `spawn_blocking` or a thread.
- **A module has the file of its name,** never a mod.rs in a folder.
- **A library** needs a million downloads in 90 days or a thousand stars, a change in the last year, and a license that `cargo tools licenses` accepts. The full bar is in `.claude/rules/rust-port.md`.
- **Message names** are in `crates/shared/types/src/ipc.rs` and nowhere else.
- **`allowScripts`** at the bottom of `package.json` is live npm 12 configuration. npm runs a package's install script only when it is named there, so without the block `npm ci` ends well and leaves packages unbuilt.
- **`package-lock.json`** is never made again over a filled `node_modules`. npm then writes entries without `resolved` and `integrity`, and nobody checks those packages any more. `node scripts/repair-lockfile-integrity.js` mends it.

## Environment variables

| Variable | For | What it does |
|----------|-----|---------|
| `KANGENTIC_DATA_DIR` | The app | Names another data folder. The app refuses the one of the released app |
| `KANGENTIC_TEST_PROJECT` | The app | Names the project that a first start makes, and its folder. The scripts that open a window set it |
| `KANGENTIC_START_MARKS` | The app | Names a file for the steps of a start, for measuring |
| `KANGENTIC_ANNOUNCEMENTS_URL` | The app | Names another feed of announcements |
| `KANGENTIC_BG_SHELL_WATCHER` | The app | Turns the watcher of background shells off. See [Background shells](../architecture/activity/background-shells.md) |
| `KANGENTIC_PORT_NEWER_CONSOLE` | The app, Windows | `0` takes the console that is built into Windows in place of the one the app ships |
| `KANGENTIC_DRIVEN_PORT` | The browser of a checkout, Windows | Opens a port for the debugging protocol. The scripts that drive a window set it. A browser for users does not know it |
| `KANGENTIC_DRAWS_COVERED` | The app, Windows and Linux | `1` has its page draw on where other windows cover it. The scripts that drive or measure a window set it |
| `KANGENTIC_DRIVEN_SWITCHES` | The browser of a checkout on Windows, any browser in the test container | More switches for Chromium, one in a line and without the two dashes |
| `CEF_PATH` | `package`, and a build of the browser | The folder with Chromium |
| `HEADED` | Tests of the original | `1` shows the Electron windows of its end to end tests |
| `VITE_PORT`, `PLAYWRIGHT_VITE_PORT`, `PLAYWRIGHT_VITE_DEV_PORT` | Tests of the original | The ports its screen tests load the app from |
| `KANGENTIC_UI_BUNDLE` | Tests of the original | `1` serves its screen tests the bundle of `npm run build:ui-bundle` |
| `CONTEXT7_API_KEY` | Claude Code | Optional key for the `context7` docs server in `.mcp.json` |

What the app gives to an agent it starts is in [Bridge scripts](../integrations/agents/bridge-scripts.md).

## Testing

What the app does stands in `tests/app/tests-plan.json`, one row for each behavior, with the tests that prove it. What earns a test is in `.claude/rules/test-value.md`. The
commands are in [Working on the Rust app](rust-app.md#tests).

| Level | For | Where | Runs |
|---|---|---|---|
| `logic` | A function, a state machine, a store, with fakes | Beside the code | `cargo test -p <crate>` |
| `crate` | A crate as others use it, with a real Git, database or folder | The crate's folder of tests | The same |
| `markup` | What a screen draws, without a browser | The crate's folder of tests | The same |
| `container` | A real terminal, a mock agent, the end of a process | Marked `#[ignore = "needs the VM"]` | `node scripts/port-box.mjs ignored <crate>`, never on this computer |
| `screen` | What only a browser shows: focus, layout, dragging | `crates/port-tools/screen-tests/`. The canvas's own page has one in `tests/app/screens/` | `npm run test:screens`, or `node scripts/port-spec.mjs <files>` for some |
| `whole-program` | That the parts are connected | `crates/port-tools/screen-tests/tests/end_to_end/` | `npm run test:end-to-end`, in the container |

- **Expected values come from the original.** `node scripts/port-record.mjs <record.ts>` runs its code and writes the answers down. Never edit a recording by hand. With `--original <folder>` it reads a clone of the desktop repo in place of `src/`, for what changed there after 0.74.0. Such a recording names the commit of the clone, and lies with a `record.ts` of its own in `fixtures/newer/` of the crate, because all recordings of a folder come from one version. `port-check` does not play that folder, so play it by hand with `--check --original <folder>`.
- **A crate's tests are one program,** `tests/main.rs`, with a `mod` line for each file. Only a test that sets something for the whole process is a program of its own.
- **The pull request holds it.** It fails on a row that is new and has no test, on a test that is gone, on a test file that no program has, and on a new line that no test runs.
- **Lines are counted** with `node scripts/port-lines.mjs run <crate>`. The page has no counters, so the lines of screens are not held.

How each card is tested on its way to `main` is in [Board test gate](board-test-gate.md).

### The tests of the original

`tests/ui/`, `tests/e2e/` and most of `tests/unit/` belong to the Electron app of 0.74.0 and are frozen with it. The screen tests of the Rust app play on the
Electron renderer too, with `npm run test:screens -- --original`. `tests/app/end-to-end/` has what plays on 0.74.0 alone. Nothing below runs for a card that changes only Rust.
`/test electron` runs it by hand. No pull request runs them: `rust-ci.yml` plays the tests of the Rust app alone.

#### Unit Tests (`tests/unit/`)

```bash
npm run test:unit
```

- **Runner:** Vitest
- **Speed:** Sub-second
- **What to test here:** Pure logic -- parsers, filters, state machines, utility functions
- **No build needed**, no browser, no Electron
- **Real databases:** better-sqlite3 loads under the unit tier, so a suite that needs SQLite opens
  the real driver with `openTestDatabase()` from `tests/unit/helpers/test-database.ts` (`vec: true`
  loads sqlite-vec, `prepared` records each statement's SQL). Do not probe for the driver and skip:
  `tests/unit/better-sqlite3-loads-in-vitest.test.ts` already fails if it stops loading, and
  `tests/unit/helpers/node-api-floor.ts` stops the whole run on a Node without Node-API 10
  rather than letting each worker segfault
- **Isolated data directory:** every test file gets its own throwaway `KANGENTIC_DATA_DIR` (and,
  on Windows and Linux, platform config base) from `tests/unit/helpers/isolate-data-dir.ts`, so a suite that reaches the
  real `getGlobalDb()` can never open the developer's own database
- **No network lookup:** `tests/unit/helpers/no-network-check.ts` stubs the launch report's
  network check for every file, so a spawn never resolves a real host. Its own test unmocks it

#### UI Tests (`tests/ui/`)

```bash
npx playwright test --project=ui
```

- **Runner:** Playwright with headless Chromium
- **Speed:** a test that boots its own page pays that boot before its first assertion, so a test
  here must need a browser
- **What to test here:** React components, forms, dialogs, drag-and-drop, board interactions
- **Two ways to load the app.** Locally the specs load it from the Vite dev server, which
  Playwright starts: no build, and an edit shows on the next run. CI builds the renderer once per
  shard as a static development bundle (`npm run build:ui-bundle`, into `dist/ui-bundle/`) and
  serves that with `KANGENTIC_UI_BUNDLE=1`. The dev server answers one request per source module,
  759 of them into a browser context with no cache, and that boot was most of what a UI test cost.
  The bundle is the development app, so every test hook is in it.
  `npm run test:ui:bundle -- tests/ui/<spec>` builds and runs the CI way, for a spec that fails on
  CI and passes locally.
- **Reaching the app from a spec:** through `window.__zustandStores` and
  `window.__kangenticTestModules` (`src/renderer/App.tsx`), never `import('/src/renderer/...')` in
  the page, because a bundle serves no source path. A spec that needs the dev server itself (it
  fails a module by its source path, or drives the HMR client) loads the page from
  `DEV_SERVER_URL` in `tests/ui/dev-server.ts`, after one `warmDevServer()` call: on CI nothing
  else loads from the dev server, so its first boot is a cold start. `tests/unit/ui-bundle.test.ts`
  fails a spec that does neither, and one that skips the warm-up.
- **CI shards:** each UI shard runs the spec files `scripts/ui-shard-plan.mjs` assigns it by
  measured time, from `tests/ui/shard-timings.json`. A new spec needs no entry: it is weighed by
  its test count until `node scripts/ui-shard-timings.mjs <run-id>` refreshes the file from a green
  run's logs.
- **Vite's log:** the webServer pipes Vite's stdout, so its "page reload", "new dependencies
  optimized" and "server restarted" lines print as `[WebServer]` lines in the run. `gotoVite`
  (`tests/ui/helpers.ts`) logs every navigation it retried or adopted, with what navigated the page.
- **Mock:** `tests/ui/mock-electron-api.js` injects a full in-memory mock of `window.electronAPI` via `addInitScript()`. Supports full CRUD for projects, tasks, swimlanes, actions, sessions, config, attachments.
- **Pre-configure:** `window.__mockPreConfigure(fn)` lets tests set up mock state before React mounts
- **Asserting a tip:** every tooltip is a `Tooltip`, and the renderer has no native `title`
  attributes (`.claude/rules/one-tooltip.md`), so never select by `[title=...]`. Find a control by
  its role and name or a `data-testid`. A tip that adds to the control's name is its accessible
  description, so assert it with `toHaveAccessibleDescription(...)` without hovering. To check what
  the tip draws, hover and read `[data-tooltip]` (its `data-tooltip-part` children for a rich
  tip). It opens after 400ms of pointer movement, so wait for it to be visible. Never assert "no
  tip" right after a hover: that passes during the delay without testing anything.

#### E2E Tests (`tests/e2e/`)

```bash
npm run build
npx playwright test --project=electron
```

- **Runner:** Playwright with `_electron.launch()`
- **Speed:** Slower, opens real windows (no headless mode on Windows). `workers` is 1 on
  Windows/local (concurrent `electron.launch()` is flaky there); CI runs the tier on Linux/xvfb at
  `workers: 8`, sharded, with node_modules caching and the `closeApp()` teardown helper (see
  `.github/workflows/ci.yml` and `playwright.config.ts`).
- **What to test here:** PTY sessions, terminal rendering, session lifecycle, shell detection, config persistence
- **Build required** before running
- **Agent homes stay in the data dir:** `launchApp` gives every run its own `CODEX_HOME`,
  `CLAUDE_CONFIG_DIR` and `KIMI_CODE_HOME` under its data dir (`codexHomeForDataDir`,
  `claudeHomeForDataDir`), and the mock CLIs write there. Before, a local run left a trust entry in
  the developer's real `~/.codex/config.toml` and `~/.claude.json` for every test folder, and
  planted rollouts in their Codex history. A spec plants a Codex, Claude or Kimi file through those
  helpers, never `os.homedir()`. A spec that tests Claude accounts passes its own `CLAUDE_CONFIG_DIR`.
- **Boot reuse (opt-in):** a spec that uses the canonical default config and never relaunches
  Electron can import `{ test, expect }` from `./shared-app` instead of `@playwright/test` to
  share one worker-scoped Electron boot. See the header of `tests/e2e/shared-app.ts` for the
  eligibility and never-migrate lists.
- **Leak janitor:** a worker crash bypasses per-fixture teardown and leaves the launched Electron
  app (main plus its GPU and network-utility children) running with a dead parent, pinning the
  worktree's `node_modules`. `tests/e2e/electron-janitor.ts` is wired into Playwright `globalSetup`
  and `globalTeardown` (`playwright.config.ts`) to sweep these. It is conservative: a process is
  killed only when its command line points at the repo's `.kangentic/worktrees/` or the main
  checkout's `.vite/build/index.js` AND its parent is dead, so the dogfooding `npm start` app, any
  `/preview` window, and concurrent runs in other worktrees are never touched. "Parent is dead" is
  resolved against the COMPLETE liveness scan (`scanLivePids`, every process image), not the
  electron/node-only matching scan, so a concurrent worktree's live app whose supervising parent is
  a non-enumerated image is not mistaken for an orphan and reaped mid-test (bug #258); if that
  liveness scan returns nothing the sweep aborts rather than treat every process as orphaned. Every
  kill is logged under the `[E2E-JANITOR]` prefix with PID, parent PID, reason, and a command-line
  excerpt. The pure matching predicate is unit-tested in `tests/unit/e2e-janitor.test.ts`; the
  janitor reuses the scan and kill primitives from `src/main/git/zombie-reaper.ts`.

#### Demo smoke (`crates/port-tools/screen-tests/tests/demo/` and `tests/demo/`)

```bash
npm run build:demo
npm run test:demo
```

- **Runner:** `demo/tests.mjs`, over the finished build in `dist/demo/`, one worker locally and three on GitHub (`--workers=3`). It starts
  the test program in Rust, which has the page, the runner and the assertions of the screen tests and a server of its own for each case.
  `tests/demo/data.ts` hands it the scenes and the sample install as JSON. Three specs are left in `tests/demo/` and play with Playwright: the
  budgets of memory and download, the page's clock, and esbuild as the judge of minified scripts. `-- <words>` picks files, and `-- --rust` or
  `-- --typescript` one kind
- **What it asserts:** every scene in the registry reaches its `ready` element (the list
  is `SCENES`, so a new entry is covered with no test change), a held gesture through the
  pose its still plays, and, where it names a `focus`, that element is a real region rather than
  nothing, an empty box, or the whole frame; every choreography finishes a cycle under `loop=1`
  back at rest, a scene that ends its story on a `cut` puts its edit back only behind the landed
  veil, and a visitor's own click stops it; `scenes.json` is served and matches the registry, the ready
  message carries a dialog scene's focus rect, Escape posts `kangentic-demo-escape` when the app
  has nothing of its own to close and stays silent when it does, a task window takes the first
  Escape even with its terminal under the pointer, an open terminal find bar takes the first Escape
  and leaves its window open, Escape posts from a Command Terminal, from the
  bottom panel's terminal, and after a window parks, `settings-language`'s Restart now switches
  the frame to German in place with no English message left on screen and back again, a frame
  draws no focus outline for its own clicks until a visitor's first key, `embed=1` hides the window
  controls, `theme=` applies, an unknown
  scene shows the error card, a `state=` blob naming only part of a nested config block is
  refused, the console stays clean, and boot makes no request off the serving
  origin
- **Build required** before running. The `Web Demo` job of `rust-nightly.yml` builds the page and plays these tests each night. No pull
  request does, so play them by hand after a change of `demo/`.
- **Type check:** the root `tsconfig.json` covers only `src/` and `packages/protocol/src/`, so
  `npm run typecheck` chains `npm run typecheck:src` (the root program) and
  `npm run typecheck:demo`, a second program (`tsconfig.demo.json`)
  over `tests/demo/`, `tests/captures/`, and `demo/*.ts`, then a third (`tsconfig.demo-build.json`)
  over the web build (`demo/build.mts` and what it loads, and the Vite config of `--original`), ES modules
  that the second program's CommonJS settings cannot resolve. No workflow of this repo runs `typecheck:demo`, so `/pull-request` runs
  `npm run typecheck` before it pushes a change of a script or a test. The
  rest of `tests/` is typechecked only where those files import it (`tests/ui/helpers.ts`), so
  `tests/unit/` and the UI specs are not.

#### Decision Guide

| What you're testing | Tier |
|---------------------|------|
| Logic, parser, store, state machine, repo convention | Unit |
| Layout, focus, keyboard, drag, a visible state | UI |
| Real PTY, file watcher, restart, kill, worktree | E2E |
| The web build boots and stays embeddable | Demo smoke |

Release-time manual validation against real authenticated agent CLIs lives in [release-checklist.md](../releases/release-checklist.md). Automated tests use mock fixtures and intentionally do not exercise real model latency, real tool calls, or conversation continuity across resume.

#### All of its commands

```bash
npx playwright test              # UI + E2E
npm run test:headed               # UI + E2E with visible windows (HEADED=1)
npm run test:unit                 # Unit (separate runner)
npm run lint                      # ESLint over src/ and packages/protocol/src/, zero warnings allowed
npm run i18n:extract              # Update the PO catalogs after changing UI text
npm run i18n:check                # The catalog gate CI and the release build run
npm run i18n:compile              # Compile the catalogs main reads into .vite/build/locales
npm run i18n:translate            # Draft missing translations, marked fuzzy (see translations.md)
npm run i18n:translate-readme     # Translate the README for shipped languages (translations.md)
```

## Further Reading

- [System overview](../architecture/system-overview.md) - Processes, data flow, messages, stores
- [Sessions](../architecture/sessions/index.md) - State machine, spawn flow, queue, suspend, resume
- [Transition Engine](../architecture/automations/transition-engine.md) - Action types, templates, execution flow
- [Database](../database/index.md) - Full schema reference, migrations, connection management
- [Agents](../integrations/agents/index.md) - Adapter interface, per-agent CLI details, permission modes, hooks, trust
- [Settings](../settings/index.md) - Config cascade, all settings keys, permission modes
- [Platforms](../platforms/index.md) - Shells, paths, packaging, SSH
- [Activity Detection](../architecture/activity/index.md) - Event pipeline, thinking/idle state
- [Worktrees](../architecture/worktrees/index.md) - Branch naming, sparse-checkout, hook delivery
- [User Guide](../user-guide/index.md) - End-user feature walkthrough

## Documentation maintenance

The docs describe what the code does today. `node scripts/docs-bundle.mjs sources <file>` lists the pages that name a source file, and `cargo tools docs` finds a page that names something that is gone. `/sync-docs` goes
through the pages of a change. Nothing runs it by itself.

## Packaging

`cargo run -p kangentic-app -- package` builds the installer of the system it runs on. What each package has in it is one list, `crates/main/program/src/shipped.rs`, and one more file is one more line there. SQLite with its vector extension, the screens, the texts and the sounds are
inside the program. Beside it are:

| Files | Why they are apart |
|---|---|
| `agent-hook` | The program that the agents' hooks start |
| `plugins/opencode/` | OpenCode loads its plugins as JavaScript |
| `artifact-viewer/` | The page that shows a saved artifact |
| `speech/` and `search/` | The libraries of dictation and of search by meaning. Each has its own build of `onnxruntime` under one file name, so neither may lie beside the program, where Windows would give it to whoever asks first. A Mac with Intel has no `search/`, because there is no such library for it |
| `conpty/` (Windows) | Microsoft's newer console. Its two files are a pair |
| `spawn-helper` (macOS) | Starts a shell with the exception ports of the app taken out |
| `chromium/` (Windows, Linux) | The program that draws the window and the Browser pane, with Chromium. macOS has it as a framework in the bundle |

What the installers do, and what is signed, is in [Packaging and security](../platforms/packaging-and-security.md) and [Deployment](../releases/deployment.md).
