---
paths:
  - "crates/app/src/window.rs"
  - "crates/libraries/terminal-view/**"
  - "crates/main/agent/adapters/claude/**"
  - "crates/main/core/src/transition_engine*"
  - "crates/main/core/src/transition_engine/**"
  - "crates/main/ipc/task-lifecycle/src/cleanup/**"
  - "crates/main/pty/**"
  - "crates/main/remote/**"
  - "crates/renderer/components/command-bar/**"
  - "crates/renderer/components/terminal/**"
  - "crates/renderer/stores/app/src/sessions*"
---
# Rule: terminals keep running, and end in one way

All terminals live in a process of their own, the terminal host, so that they stay when the core starts again and draw while it is busy.
What an agent started belongs to its task, and has to end with it and with nothing else. A shortcut past either works in a test. It shows
as typing that lags, a card that says "running" for ever, or a dev server that somebody else needed and that is gone.

## The rule

**The terminal host waits for nothing.**

- **Its thread that carries input and output starts no program and writes no file.** `crates/main/pty/host/src/entry/system.rs` gives programs to
  `WorkerSpawnService::on_a_thread` and transcripts to `HostTranscripts::on_a_thread`. New work that can block goes to such a thread. Otherwise each terminal of the app stands still
  while git starts.
- **A key and its echo do not pass through the core.** A window reads and writes through `behind.terminals()` (`crates/app/src/window.rs`), which speaks with the
  host itself. Anything put in between makes typing as slow as the core is at that moment.

**A terminal ends through the session manager** (`crates/main/pty/sessions/src/manager/ending.rs`).

- It notes the agent, stops the user's input and then gives a young agent its exit keys and some time. An agent whose console may simply be closed says so through its adapter,
  as Claude does on Windows and Linux. Killing the program directly makes Claude believe that it crashed, and it starts in its plain look from then on.
- `safe_kill_pty` has four other uses: a terminal that never became a session, a young agent whose time is over (`deferred_kill.rs`), the end of the app, which
  ends all sessions itself (`crates/main/startup/src/quit/sessions.rs`), and a terminal on an SSH host that no session uses any more and that never got its kill
  (`let_go.rs`), only when it holds up the next start of its task. Add no fifth.
- **What ends a session also tells the windows,** with its new state or with its removal. A removal is a message of its own: a page that asks for all sessions neither brings
  an ended one back nor drops one it has heard of since.
- **Whoever deletes a worktree waits until the terminal and its agent are gone.** Windows deletes no folder that a program stands in.
- **Only the lock of `claude_json_lock.rs` lets somebody write `~/.claude.json`.** Claude writes that file itself.

**Only a task's own programs end with the task.**

- Each terminal of a task carries `KANGENTIC_TASK_ID`, and a new way to start one sets it.
- What ends a task (Done, To Do, deleting it or its project) also ends the programs with that mark in the task's folders. A new such way calls the same clean-up
  (`crates/main/ipc/task-lifecycle/src/cleanup/task_cleanup.rs`). It never ends a program with a window, one that is shared, or one in tmux.
- **Nothing that reads the variables or the command line of a program writes them down or returns them.** They hold keys of other programs.

**A terminal on another computer.** It has no process id here. One that cannot be reached may still run, so a lost connection is a state and never an end. When the app
closes, the agents there go on. A session that is removed stays on its host until its terminal has exited, or the kill finds no terminal. One that the app let go of is ended by its
process id only when it blocks its task's next start, never while a session, a start or a record uses it.

**One count of cells.** What works out where text stands takes `wcwidth_v11` of `crates/shared/domain`. Two tables differ for emoji, and the text beside one moves.

**The Command Terminal** keeps its places by slot. Attaching to a running one never fetches or checks out a branch, and it never shows in the panel and in its own window at once.

## Enforcement (self-maintaining)

- **Test:** `crates/main/pty/host/src/host_transport/tests.rs` and `command_terminal_restart.rs` of the end to end tests hold that terminals come back after their host died, and
  `crates/main/pty/host/src/core/tests/roots.rs` how an agent without its shell is ended.
- **Test:** `crates/main/ipc/task-lifecycle/src/tests/task_cleanup.rs` holds the order of the clean-up.
- **Test:** `crates/libraries/terminal-view/tests/grid.rs` and `crates/main/pty/screen-grid/tests/answers.rs` hold what a terminal answers to a program. The emulator is built to
  stay silent where 0.74.0 does, so nobody has to switch that off.
- **Gap:** nothing fails on blocking work in the host's thread, a key that goes through the core, a new `safe_kill_pty` past the manager, an ending without the clean-up, or a line of the log with another
  program's variables. `/code-review` reads for these.

## Scope

The terminal host, sessions, what is left of them on this computer and on others, and the terminals of the page. How a session starts and who asks whether an agent works is in
`rust-agents.md`. The original's rules have the history: `pty-host-out-of-process.md`, `pty-teardown-grace.md`, `task-process-tag.md`, `session-replica-contract.md`, `ssh-remote.md`,
`xterm-unicode11-parity.md`, `xterm-query-replies.md` and `command-terminal.md`.
