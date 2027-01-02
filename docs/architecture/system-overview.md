---
type: Reference
title: System overview
description: The processes of the app (window, core, terminal host and workers), what a start does first, a task move's data flow, and short summaries of the database, agent resolution order, transition engine and task template variables, terminal constants, board adapters and the mobile bridge.
tags: [architecture, processes, overview]
sources:
  - resource: crates/app/src/command.rs
    title: Command, every process the program can be
  - resource: crates/shared/app-link/src/start_list.rs
  - resource: crates/main/core/src/startup/services.rs
  - resource: crates/app/src/window/crashes.rs
  - resource: crates/shared/core-link/src/lib.rs
  - resource: crates/main/pty/host/src/entry.rs
  - resource: crates/main/pty/host/src/host_transport.rs
  - resource: crates/main/retrieval/worker/src/worker/process.rs
  - resource: crates/main/retrieval/embedder/src/embedder/worker.rs
  - resource: crates/main/diagnostics/src/crashes/renderer_recovery.rs
  - resource: crates/main/transition-engine/engine/src/spawn/agent_resolver.rs
  - resource: crates/main/transition-engine/engine/src/spawn/column_strategy.rs
  - resource: crates/main/transition-engine/engine/src/transition_engine.rs
  - resource: crates/main/automations/src/adapters/registry.rs
  - resource: crates/shared/content/src/automations/manifest.rs
    title: The automation manifest
  - resource: crates/shared/domain/src/templates/vars.rs
    title: Task template variable catalog
  - resource: crates/main/pty/sessions/src/manager.rs
  - resource: crates/main/pty/sessions/src/queue.rs
  - resource: crates/main/pty/lifecycle/src/spawn/shell_resolver.rs
  - resource: crates/main/pty/lifecycle/src/readers/file_watcher.rs
  - resource: crates/main/boards/registry/src/board_registry.rs
---
# System overview

## Process Model

The app is one program, `crates/app`. It starts itself again with another word for each process it needs
(`Command` in `crates/app/src/command.rs`). Three of them always run while the app is open:

- **The window** (no word) holds a page of [the Chromium that the app brings along](../platforms/chromium.md) on Windows, on Linux and
  in a package for macOS. On the first two that browser is a program beside the window's. A program built on a Mac without a package has WKWebView. The page in it has all screens. They are Rust too, drawn with Dioxus and compiled to WebAssembly
  (`crates/renderer/`). The page opens no file, starts no program and knows no database. It asks the core through the
  window (`crates/app/src/window/bridge.rs`).
- **The core** (`core`) has the databases, the settings, git, the session registry, the activity engine, the
  automations and the tool server that agents ask. Its code is `crates/main/core/` and the crates below
  `crates/main/`. **It goes on when the window closes,** and so do the agents. A window that opens later connects to it
  again. How it ends is in [Shutdown](sessions/shutdown.md).
- **The terminal host** (`terminals`) has every terminal and the work on its output: reading it, the parsed screen and
  the scrollback behind it, backpressure, the raw transcript in the project's database, and the look for an agent's first output. It also starts the
  core's other programs (git, scripts, the agents' headless runs), because on Windows a start holds the thread it is
  made on. It finds and stops what a task left running. The core starts it, starts it again after a crash, and the lost agent
  sessions resume. After five crashes within a few minutes the core gives up, and terminals stay unavailable until it starts
  again. 0.74.0 took the terminals into its main process then. See [Crash recovery](sessions/crash-recovery.md#pty-host).

The rest run when they are needed. Each ends when the core does:

- **The search worker** (`search-worker`, `crates/main/retrieval/worker`) starts with the first question that needs it. It alone reads and writes
  the Knowledge Graph's index, the archive of conversations and the usage ledger, and it reads the agents'
  transcripts for the Conversation window, the phone and the tools. It opens the project's database on its own
  connection and writes the WAL back on a thread with another one, so a long write holds no question up. A
  project that is closed for deletion stops its running jobs there first (`crates/main/retrieval/worker/src/worker.rs`).
- **The embedding worker** (`embed-worker`, `crates/main/retrieval/embedder`) holds the model of the search by meaning.
- **The dictation worker** (`dictation-worker`, `crates/main/transcription`) runs the speech library. A fault in that
  library then ends the worker and nothing else.
- **The waiting window** (`waiting-window`, Windows only) is the next window, hidden, with its page loaded and not
  begun. The core starts it 3 seconds after the last window closed, because most of a start is the browser. It has no connection to
  the core, and it ends with the core. A start that it does not fit, such as one that names a project, ends it and opens a window of its own.

Counting the lines of a diff and copying files into a new worktree were processes of their own in 0.74.0. They run on
threads of the core.

The core runs most of its work on one thread, as the original's main process did (`crates/main/core/src/thread.rs`). What
blocks goes to other threads. Project data is written in `write_transaction`
(`crates/main/db/database/src/transaction.rs`), which takes SQLite's write lock at its start and so waits for a worker's write. A plain
transaction fails with `SQLITE_BUSY` there.

On macOS the core, the terminal host and the search worker keep App Nap off while an agent works. See
[macOS](../platforms/macos.md#app-nap-while-an-agent-works).

### How the processes talk

The core and the terminal host each listen on an endpoint of the data folder: a named pipe on Windows, a Unix socket
elsewhere, open to this user alone (`crates/shared/core-link`). A window connects to both. **A keystroke and its echo go straight
between the window and the terminal host,** so a busy core never delays typing.

- A **request** is answered once. Requests start in the order they were sent.
- A **state** that a page follows arrives whole, and then change by change.
- A **terminal** has a connection of its own. Its output is numbered by byte, so a window that comes back goes on after the last
  byte it had.

Nothing is sent twice after a lost connection, typed input included. A request without an answer fails, and its caller
decides.

### What a start does first

The goal is a board that can be used less than a second after the program opens. `crates/shared/app-link/src/start_list.rs` lists what
may run before that. The page's first question holds twelve messages, and the core answers them in one piece of
work. Everything else is a service in `crates/main/core/src/startup/services.rs`: the terminals, SSH hosts, phones, search, the project's
clean-up and fetches, workflows, the tool server, and updates. They start once the page says that its board can be used,
or after 5 seconds. `.claude/rules/rust-start.md` has the rule.

On Windows the window shows before its browser is there, in the color and at the place it had last. On macOS and Linux it shows
once its page is ready, as in 0.74.0. A window's place is saved in whole pixels, rounded to the nearest, so a place that 0.74.0 saved can move
by one pixel, once.

A second start of the app shows the window that is open and ends (`crates/app/src/window/only_window.rs`). A start with
`KANGENTIC_DATA_DIR` takes no part in that and always opens its own.

On Windows a start with an update on the disk and no part of the app running installs that in place of opening the window
([Updates](../releases/deployment.md#updates)).

### Renderer crash recovery

When the page's process dies because it crashed or ran out of memory, the window loads the page again. No agent is touched, because
the terminals are in another process. This happens at most 3 times in 10 minutes (`RENDERER_RELOAD_MAX` and
`RENDERER_RELOAD_WINDOW_MS` in `crates/main/diagnostics/src/crashes/renderer_recovery.rs`). After that a dialog says what
happened, with the memory that was free, because a computer that short of memory would end the next page too. When the
whole browser engine behind the window ends, the window's program ends with it. The core and the agents go on, and the next start opens a window on them.

A panic of the page's own code leaves its process running and the page dead. The window loads that page again too, once a minute at most
([Error reports of the Rust app](../telemetry/rust-error-reports.md)).

## Data Flow

```
User drags a task to another column
  -> the board store of the page moves the card at once
  -> message task:move to the core
  -> core: writes the new position
  -> core: runs the SOURCE column's On exit automations
  -> core: checks the priority rules (To Do? Done? Active session? No session?)
  -> core: runs the TARGET column's On enter automations
  -> core: the agent starts before the first automation that needs it
  -> SessionManager asks the terminal host for a terminal (or queues the start)
  -> terminal host: output -> a batch each 16 ms -> the window's own connection -> the terminal in the page
  -> the agent's hooks write status and event files -> file watch -> core -> message -> the stores of the page
```

## IPC Channels

Every message has its name in `crates/shared/types/src/ipc.rs`. The names are those of the Electron app. A message is a Rust type whose
parameters and answer both sides share (`crates/shared/window-api/src/messages/table.rs`), and it crosses the link as
JSON. Each one is described in [IPC](ipc/index.md).

## Database

Two SQLite databases through `rusqlite`, which has SQLite built in, in WAL mode with foreign keys on. The global
database (`<configDir>/index.db`, `KANGENTIC_DATA_DIR` overrides the folder) holds the project list,
project groups and global config. Each project's database (`<configDir>/projects/<projectId>.db`,
created on project open and kept outside the project folder) holds its columns, tasks, column
automations and their runs, workflows and task links, sessions, transcripts, handoff records, the
usage ledger, and the Knowledge Graph's index and transcript archive, which only the search
worker reads and writes. A repository is one struct per table.

Where each database lives and how a connection opens is in
[Storage model](../database/storage-model.md). Every table's columns are in
[Board tables](../database/board-tables.md), [Session tables](../database/session-tables.md) and
[Knowledge Graph tables](../database/knowledge-graph-tables.md), each repository's methods in
[Repositories](../database/repositories.md), and what is done to a file
when it opens in [Migrations](../database/migrations.md).

## Agent Resolution

`crates/main/transition-engine/engine/src/spawn/agent_resolver.rs`

`resolve_target_agent()` determines which agent CLI to use when spawning a session. Resolution priority:

1. **Task `agent_override`** - per-task override set at creation time (highest priority)
2. **Column `agent_override`** - the target swimlane's per-column agent override, *after* the task's Board Profile has been folded over it (see below)
3. **Project `default_agent`** - the project-level default agent setting
4. **Global fallback** - `'claude'`

This function is used by task-move (to detect cross-agent handoff), session-recovery (to respawn with the correct agent), and agent-spawn (to build the right CLI command).

### Board Profiles (the column tier)

Tier 2 is not read straight off the swimlane row. A task may carry a `profile_id` naming a **Board
Profile**: a team-shared, named alternate set of per-column strategy settings, so one task runs
Planning in Opus xhigh and Merge in Sonnet high while another runs the same board more cheaply. The
profile's delta for the destination column is folded over the column's own settings before any tier
above or below it applies.

`crates/main/transition-engine/engine/src/spawn/column_strategy.rs` is the **single** place that fold happens
(`resolve_column_strategy` and `apply_profile_to_lane`). `load_task_profile`
(`crates/main/ipc/task-lifecycle/src/tasks/task_profile.rs`) is the one function that reads the profile of a task. Neither can
fail: a profile that a teammate deleted gives the column's own settings, and a task that is on its way is not held up.

One place matters. Before it, the start of an agent read the task's own `auto_command` and a move with a running agent read
only the column's, so the same task did different things depending on whether the destination already had a live session.

A profile and the task's Advanced pins exclude each other, which the task repository sees to. A task with a profile has no pins, so
`lock_advanced_overrides_on_first_spawn` does nothing for it and the profile holds for the task's whole life. See
[Board Profiles](../settings/board-config.md#board-profiles).

## Transition Engine

`crates/main/transition-engine/engine/src/transition_engine.rs`

When a task moves to another column, the core checks priorities in order:

1. **Target is To Do** → Forget the PR link of a task that did its own work as the move commits, then kill the session, reap what the task left running, and remove the worktree (and the branch when `git.autoCleanup` is on)
2. **Target is Done** → Suspend session (resumable), archive task
3. **Target has auto_spawn=false** → Suspend session
4. **Task has active session** → A model or effort change to a concrete value, or a move across the plan boundary as the session reports it, suspends and respawns so the new `--model` / `--effort` / `--permission-mode` land as CLI flags (never a typed `/model` or `/effort`). Otherwise live-inject the column's message, or keep the session alive (any other permission change never restarts). Either keep-alive return then runs the destination's On enter group, with the already-delivered message named to the runner so it is not sent twice. See [Transition Engine](automations/transition-engine.md) Priority 3 for the full sub-case order.
5. **Task has no session** → Create worktree (if enabled), run the destination's On enter group with the fallback spawn handed in, so the agent starts right before the first automation that needs it. For resumed sessions, the column's message is preloaded as the resume prompt where the agent's resume takes one, and typed in once the agent is ready otherwise (`unsent_prompt` of the outcome). For fresh spawns, it is injected via `TerminalSubmitScheduler::schedule_keystrokes`. Only a move that keeps the agent may restart it with the message as its prompt. A message to a fresh agent that is never confirmed ends as `failed`. See [Command Injection](automations/command-injection.md) for the delivery ladder.

The SOURCE column's On exit group runs ahead of all five, in Phase 1 inside the short lock, after
the DB write and before the priority branches: Priority 1 kills the session, so an exit automation
that needs the agent has to find it still attached. An exit row never aborts the move, and the
group is capped at 60 seconds in aggregate whatever the adapters declare, because holding the
short lock is what wedges that task's next move. Every row is isolated: a failure records its
outcome in `automation_runs` and the next row still runs.

On a move that keeps the agent, the live session's fate (switch, handoff, restart, yield or keep) is
decided once in Phase 1, before this group runs, and the active-session step above acts on that answer. A session
switch or a cross-agent handoff skips a row that needs the agent, with a reason. A model or effort
restart, a plan-boundary restart, or a full destination column, carries the row's message to the resume prompt instead of
typing it into a session about to be suspended, and the run reads "Held: ...". See
[Held messages](sessions/held-messages.md).

The column's On agent turn end group is not part of a move: `crates/main/automations/src/turn_end/runner.rs`
runs it when the agent working a task finishes a turn there (or, for a running workflow task, when only
background shells keep the turn open),
outside the task lock, one pass per task, and a Move to column row in it moves the task the way
any other move does. See [Automation triggers](automations/triggers.md#on-agent-turn-end).

### Automation adapters

Each type is an adapter under `crates/main/automations/src/adapters/`, registered in `registry.rs` beside it and declared
once in the manifest (`crates/shared/content/src/automations/manifest.rs`): its label, description, icon, what it needs, its
fields, timeout and retries. The page reads the manifest for the picker, the dialog's fields and the row's sentence. The
engine goes through the registry, so a new type is one file and one manifest entry, and neither the engine nor the page
asks for a type by name. Message delivery at a turn end is `turn_end/`, the Automation agent's one call per group is
`condition_check.rs`, and `runner.rs` keeps rows apart, bounds them and writes `automation_runs`.

| Type | Label | Needs | Timeout | What it does |
|------|-------|-------|---------|-------------|
| `send_message` | Send message to agent | the agent | the scheduler's own 120 s | Deliver an interpolated message to the task's agent, through the three delivery rungs |
| `run_script` | Run script | none | 10 minutes by default, per automation | Run a script as a child process in the task's worktree, awaiting the exit and recording the code |
| `webhook` | Call webhook | none | 30s | Send a request with an interpolated body, retried on a transport error, 408, 429 or 5xx with an idempotency key |
| `notify` | Notify me | none | none | Raise one desktop notification through the path every notification takes, and seal the row's Title and Body for every paired phone. The app does not send that push yet, as 0.74.0 did |
| `move_to_column` | Move to column | none | none (the move owns its deadlines) | Move the task to a named column, or the next one when none is named, and hand the agent there an optional message. Runs on `turn_end` only, and a row that runs ends its group |
| `spawn_agent` | Start agent | none | none | Legacy. Kept so a row carrying a custom `promptTemplate` still runs; never offered for a new automation |

The retired types are `kill_session`, `create_worktree` and `cleanup_worktree`
(`RETIRED_ACTION_TYPES` in the manifest). They are gone, rows and all: each was a no-op or a duplicate of the move
path. A hand-written `kangentic.json` naming one is warned and skipped rather than rejected.
`create_pr` never had an adapter, and takes the same way without being named in that list.

`send_command` is NOT retired. It is read as an alias for `send_message`, and its `command` field as
an alias for `message`, by the reader of the board file and by the tools, so a
hand-written file from before the rename still opens. Neither alias is written back. See
[Configuration cascade](../settings/cascade.md#column-automations).

Template variables available: `{{title}}`, `{{description}}`, `{{task_xml}}`, `{{workflow_xml}}` (a workflow task's `<workflow>` block, empty for any other task), `{{taskId}}`, `{{taskNumber}}`, `{{projectPath}}`, `{{projectName}}`, `{{worktreePath}}`, `{{branchName}}`, `{{baseBranch}}`, `{{prUrl}}`, `{{prNumber}}`, `{{prState}}`, `{{issueKey}}`, `{{issueUrl}}`, `{{labels}}`, `{{attachments}}`, `{{artifacts}}`, `{{port}}`, `{{design_guide}}` (the design guide in its `<design_guide>` block, for a column whose agent draws a canvas), plus `{{column}}`, `{{fromColumn}}`, `{{toColumn}}`, `{{trigger}}` and `{{agentReply}}` in a column automation, where there is a move to read them from. A workflow agent's first message (Settings > Workflows) has no task: it offers `{{projectName}}`, `{{projectPath}}` and `{{baseBranch}}`, plus its own `{{columns}}` (for its project and every other project its tasks are in or its agent was granted, board by board where a project has several: what each column runs, its purpose, whether only a person moves a card out of it, how recent tasks went through it, and its Wait clause) and `{{brief_xml}}` (what the workflow was made from). One declaration (`crates/shared/domain/src/templates/vars.rs`) drives the `auto_command` field, the `spawn_agent` promptTemplate, and the Automation section's "Template variable" picker, which lists each variable with its description - see [Transition Engine](automations/transition-engine.md#template-variables).

## PTY Session Manager

`crates/main/pty/sessions/src/manager.rs`

`SessionManager` runs in the core. It has the registry of sessions and the queue, and asks the terminal host for
everything a terminal does.

### Spawn Flow

1. Check the limit on agents. When it is reached, the session waits with `status: 'queued'`. A shell pane runs no agent and a Design agent runs beside the cap, so neither is ever queued
2. Clear every row the registry still has for the task (end each terminal, keep its files, carry over the scrollback of the one started last), so that it holds one row per task. The full list of steps is in [Spawn flow](sessions/spawn-flow.md)
3. Find the shell and its arguments
4. Ask the terminal host for the terminal. The answer has the pid, or says that the program did not start
5. Start two file watchers (status, events)
6. After 100 ms, type the agent's command into the shell, after the shell's own way to clear the screen (`build_spawn_clear_prelude`). A command past the budget of a typed line goes in a launcher file that the typed line runs. See [A command too long to type](../platforms/shells-and-paths.md#a-command-too-long-to-type)

### Output Streaming

All of it runs in the terminal host.

- **Batches:** what a terminal prints goes out every 16 ms, to each window that shows the session, on that window's own connection. Output that answers a key press goes at once. The core gets the bytes only for a session a phone streams. For every other session it hears that there was output, which the activity engine and the Monitor read. See [Output streaming](sessions/output-streaming.md#input-and-echo-path).
- **Scrollback:** 2 MB per session, which restores a terminal that comes on the screen. Its last 512 KB come first, and the rest when the user scrolls up to it or searches. A session on the alternate screen, or whose text spans a change of size, is restored from the parsed screen. See [Output streaming](sessions/output-streaming.md#scrollback-replay).

### File Watchers

Two watchers for each session read the files that the agent's hooks write
(`crates/main/pty/lifecycle/src/readers/status_file_reader.rs`):

| Watcher | File | Debounce | Emits |
|---------|------|----------|-------|
| Status | `status.json` | 100 ms | `session:usage`: tokens, cost, model |
| Events | `events.jsonl` | 50 ms | `session:event`: tool start and end, prompt, idle. `session:activity`: thinking or idle, worked out from the events |

The events watcher remembers its byte offset and reads only new lines. How events become an activity is in
[Activity event types](activity/event-types.md).

Both use `FileWatcher` (`crates/main/pty/lifecycle/src/readers/file_watcher.rs`): the system's own watch, with a poll each second
beside it, because a watch can stop without a word. On Windows a watch on a folder that is deleted sends about 150,000
events a second for ever, with no error. Two things follow from that:

- Both files are made, empty, before their watcher, so each one watches the file and not its folder. One that has to watch
  the folder counts the events, lets go when they flood, and watches the file once the poll finds it.
- Deleting the folder of a live session does no harm. The watcher lets go, the folder is made again, and the poll finds the
  file.

### Shell Resolution

The order in `crates/main/pty/lifecycle/src/spawn/shell_resolver.rs`:

| Platform | Order |
|----------|-------|
| Windows | pwsh, powershell, bash, cmd, WSL distros |
| macOS | zsh, bash, fish, nushell, sh |
| Linux | bash, zsh, fish, dash, nushell, ksh, sh |

What each shell needs:
- PowerShell: `& ` before a command, and `-NoLogo`
- WSL: the shell's setting is split into the program and its arguments
- bash and zsh: `--login`
- fish: `--features=no-query-term`, and no login flag
- nushell: no login flag, and `^` before a quoted program
- Windows paths are converted: `/c/path` for Git Bash, `/mnt/c/path` for WSL

### Key Constants

| Constant | Value | Purpose |
|----------|-------|---------|
| `MAX_SCROLLBACK` | 2 MB | Terminal history per session |
| `MAX_EVENTS_PER_SESSION` | 500 | Activity log cap per session |
| `FLUSH_INTERVAL_MS` | 16 ms | Batches of output |
| Wait for a repaint | 400 ms | The longest wait for the agent's repaint after a resize, before the scrollback is read |
| Status and events debounce | 100 ms and 50 ms | File watchers |
| Wait for exits at the end | looks every 25 ms, 4 more looks after the last exit (16 when a process id is unknown), 1500 ms at most | The core waits for the terminals it ended, and longer by `KILL_GRACE_MS` when one ends later (`crates/main/startup/src/quit/exit_drain.rs`) |
| Terminal host request | 15 s. On an SSH host 2 s more than the link's own limit. A reap or a Stop 30 s, a worktree holder's Stop 5 s | A request without an answer fails. A program that may have started is never started a second time. A late answer to a start or a reap still reaches its report |
| Terminal host heartbeat | asks every 5 s, stalled after 11 s | A host that stops answering is logged, and again when it goes on. A timer more than 60 s late means that the computer slept |
| Terminal host restarts | at once, then 1, 5 and 15 s, at most 5 crashes | After that terminals are unavailable (`crates/main/pty/host/src/host_transport.rs`) |
| `KILL_GRACE_MS` | 1500 ms | A young session of an agent that is typed into gets its exit sequence, and the end this much later (`crates/main/pty/lifecycle/src/lifecycle/deferred_kill.rs`). An agent that ends well when its console closes (Claude on Windows and Linux, not in a WSL shell) is closed at once |
| `YOUNG_AFTER_ALT_SCREEN_MS`, `YOUNG_SINCE_SPAWN_MS` | 12 s, 60 s | How long a session is young after its first full-screen frame, or after its start when it has drawn none |
| `AGENT_END_SETTLE` | 5 s | After a Command Terminal's agent said that it ended, where the process tree cannot tell: the wait for a new start before the terminal ends (`crates/main/pty/sessions/src/manager/launches.rs`) |
| `AGENT_EXIT_WAIT_MS` | 8 s | How long a reap waits for the agent that an ended shell left (`crates/main/pty/host/src/processes/exited_root_wait.rs`) |
| `AGENT_EXIT_REQUEST_TIMEOUT_MS` | 15 s | How long the core waits for the answer to that |
| `EXITED_ROOT_LEDGER_MS` | 30 s | How long the terminal host remembers an ended shell, longer than any such wait |
| `KILL_SNAPSHOT_CAP_MS` | 250 ms | macOS and Linux: how long an end waits for the list of the shell's processes |
| `DEAD_ROOT_ORPHAN_EXIT_GRACE_MS` | 10 s | Windows: how long agents that a dead shell left may take to exit before they are ended (`crates/main/pty/host/src/processes/dead_root_orphans.rs`) |
| `WORKTREE_HOLDER_STOP_TIMEOUT` | 5 s | How long the removal of a worktree waits for one process that holds it. The removal is in its project's git queue, so that queue waits too |
| `COMMAND_TERMINAL_REAP_DELAY` | 5 s | When the clean-up after an ended Command Terminal starts (`crates/main/ipc/task-lifecycle/src/command_terminals/command_terminal_leftovers.rs`) |
| `AGENT_SPAWN_GRACE_MS` | 30 s | Before this no launch is judged to have no agent |
| `AGENT_START_CEILING_MS` | 120 s | How long a launch with no sign of its agent waits past that, unless its output names a cause, once its shell ran the typed line, or shows it stopped and has been quiet for `STOPPED_QUIET_MS` |
| `UNRUN_LINE_CEILING_MS` | 240 s | The same wait while the shell has not run the typed line and may still do so |
| `STOPPED_QUIET_MS` | 60 s | How long a shell that looks stopped must print nothing before the wait for its line ends |
| `LATE_LINE_START_GRACE_MS` | 60 s | How long an agent gets whose typed line ran late |
| `AGENT_READY_CEILING_MS` | 15 s | When the launch overlay goes away without any sign of the agent (`crates/main/pty/lifecycle/src/lifecycle/agent_output_tracker.rs`) |
| Idle timeout check | 60 s | How often sessions are checked against the idle timeout |

A turn that hangs is found by the activity engine's watchdog, not by the session manager. See
[Activity watchdog](activity/watchdog.md#3-stale-thinking-watchdog-180s).

## Session Queue

`crates/main/pty/sessions/src/queue.rs`

At most 16 agents run at once by default (`agent.maxConcurrentSessions`). With `agent.maxConcurrentSessionsEnabled` off there is
no limit (`agent_session_cap` in `crates/shared/domain/src/agent.rs`). A shell pane runs no agent, so it takes no slot. Neither
does a Design agent (`takes_no_agent_slot` in `crates/shared/domain/src/sessions/owner.rs`): it runs beside its task's agent, and the
owner decides how many there are by how many Artifacts views are open. `kangentic_board_summary` tells agents the slots in use, the
length of the queue and the cap.

When the limit is reached, a session waits with the status `queued`. When a running one exits or is suspended,
`notify_slot_freed()` starts the next. A column's own agent limit (`swimlanes.max_agents`) uses the same queue, which holds entries back and
picks by the order of the cards (see [A column's agent limit](sessions/spawn-flow.md#a-columns-agent-limit)). Only one round of
starts runs at a time. A change of the queue during a round makes another one follow.

## Agent CLI integration

Each agent's adapter builds its own command line, permission flags and settings, and writes
whatever global config its CLI needs before a start. The contract is in
[Agent adapter interface](../integrations/agents/adapter-interface.md), and each agent's specifics
are in its own page: for Claude Code, the command builder, the permission mode flags, the
settings merge and the `~/.claude.json` writes are in [Claude Code](../integrations/agents/claude-code.md).

## Session Recovery

When a project opens (`crates/main/transition-engine/session-startup`), records that still say `running` become `orphaned`, and the latest record of
each `(task_id, isolated_swimlane_id)` session is recovered. A suspended, orphaned or OS-killed record with an `agent_session_id`
resumes, and a task in an `auto_spawn` column with no session at all gets a fresh agent. A window that opens on a running core finds its agents still running, and nothing is recovered. The same steps
run for the lost sessions after a crash of the [terminal host](sessions/crash-recovery.md#pty-host). The full
sequence is in [Crash Recovery](sessions/crash-recovery.md#crash-recovery-session-recovery).

## Performance

- **Terminals draw with WebGL,** at most 8 at a time (`WEBGL_ATTACH_BUDGET` in `crates/renderer/utils/text/src/terminal/terminal_webgl.rs`), because a browser
  engine drops the oldest of more than about 16 without a word. The terminals used last have it, and the rest draw with the page's own
  text. A terminal that lost WebGL tries again after 2, 10, 30, 30 and 60 seconds and then every 120, because the engine refuses it for up to two minutes after two losses.
  Which terminals have it is settled before a hidden one shows, because the two ways to draw have cells of another width.
- **A hidden terminal gets no output.** A window that is parked or covered stops following its session. When it shows again it is drawn from the scrollback (`crates/renderer/utils/text/src/terminal/parked_terminals.rs`). See
  [Output streaming](sessions/output-streaming.md#focus-catch-up-and-mouse-reports).
- **One terminal is built per frame,** and none while a card is dragged (`crates/renderer/utils/text/src/terminal/terminal_init_queue.rs`). Building one takes the page's
  only thread for about 10 ms, so panes that open together would add up. While the user types, it takes the next gap between two keys,
  40 ms after the last one, or 500 ms after it was asked for. 0.74.0 waited for a pause of 500 ms, because its terminals took 21 to 130 ms to build.
- **A pane tells its size after 200 ms** without a change (`crates/renderer/app/src/hooks/use_terminal_refit.rs`), and not while an edge is dragged.
- **After a resize the scrollback is read when the agent has painted again,** or after 400 ms, so a restored terminal never shows a frame drawn for another size.
- **The activity log is a plain list,** fed from the event files and not from terminal output.
- **One terminal per session.** A session is drawn in one place at a time, also across windows: the core tells each window what the others
  show (`detail:remoteOwners`). Two panes on one session would give its program two sizes. See [Terminal ownership](sessions/terminal-ownership.md).

## Board Adapters

`crates/main/boards/`

Imports issues from other trackers. Each provider is a crate in `crates/main/boards/adapters/` with its own sign-in, requests and mapping. The
registry (`crates/main/boards/registry`) picks one by its `ExternalSource` id, so nothing else asks for a provider by name. The adapter's
contract, the messages and the steps to add one are in [Board integration](../integrations/boards.md).

## Mobile Bridge

`crates/main/mobile-bridge/`

The desktop's half of the link to paired phones. `relay` has this computer's identity, the signed list of devices, the pairing by QR code and the connection
to the relay. `bridge` has what a paired phone may see and do, and the push notifications. The format of what is sent, and its
encryption, are in `crates/protocol`, which speaks the same protocol as the phone app's `@kangentic/protocol` package. The link
belongs to the computer and not to a project. Its settings are the Mobile Devices tab, through the `mobile:*` messages in
[App IPC channels](ipc/app-channels.md#mobile-bridge-14-channels). See [Mobile bridge overview](../integrations/mobile-bridge/overview.md).

## See Also

- [Sessions](sessions/index.md): state machine, spawn flow, queue, crash recovery
- [Agents](../integrations/agents/index.md): adapter interface, each agent's CLI, permission modes, hooks, trust
- [Transition Engine](automations/transition-engine.md): automation adapters, triggers, template variables, priority rules
- [Database](../database/index.md): every table, what happens to a file when it opens, repositories
- [Settings](../settings/index.md): the cascade and every setting
- [Platforms](../platforms/index.md): shells, paths, packaging
- [Activity Detection](activity/index.md): from events to thinking and idle
- [Worktrees](worktrees/index.md): branch names, sparse checkout, hooks
