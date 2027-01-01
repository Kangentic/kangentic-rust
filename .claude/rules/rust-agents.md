---
paths:
  - "crates/main/accounts/**"
  - "crates/main/activity-engine/engine/**"
  - "crates/main/agent/**"
  - "crates/main/browser/window-panes/**"
  - "crates/main/startup/**"
  - "crates/main/ipc/**"
  - "crates/main/core/**"
  - "crates/main/pty/**"
  - "crates/main/remote/live/**"
  - "crates/main/transition-engine/**"
  - "crates/main/window/**"
  - "crates/main/workflows/**"
---
# Rule: agents and their sessions in the Rust app

An agent is started, watched, moved and ended by code in a dozen crates. Each of these broke in the Electron app when one
place did it its own way. The original's rules have the history: `agent-adapters-boundary.md`,
`activity-state-classification.md`, `spawn-entry-point-parity.md`, `task-lifecycle-lock.md`, `agent-driven-focus.md`,
`terminal-arrival-focus.md` and `synchronous-shutdown.md`. Their files are TypeScript. What they protect holds here.

## The rule

**No agent by name.** Only `adapters`, `bridge`, `common`, `core` and `launch` below `crates/main/agent/` know that an agent is
Claude or Codex. Elsewhere ask the adapter for what differs, through a method or a flag. A name that is data, such as a logo, is listed in the test with its
reason.

**One place says busy or waiting.** `is_active` and `requires_user_interaction` of
`crates/shared/domain/src/activity_engine.rs`. A permission question waits for the user, so `state == Idle` is the wrong test for "the
agent waits", and `state != Idle` the wrong one for "it works". Compare with one state only when you mean that state.

**One way to start an agent.** `spawnAgent` is `crates/main/ipc/task-lifecycle/src/agents/agent_spawn/`, and an agent that starts with the
app goes through `prepare_agent_spawn` of `crates/main/transition-engine/session-startup/src/prepare.rs`. Both call `run_spawn_preamble` first, which settles
the agent, model and effort that the first start locks. A new way to start one calls one of the two.

**One change of a task at a time.** What changes a task's session, worktree or column holds the task's lock from before it reads
the task until it has written. The app has one `TaskLifecycleLocks` (`crates/main/ipc/handlers/src/tasks/task_lifecycle_lock.rs`), and each
crate gets a clone through its own trait. Never make a second one. Never ask for the lock of a task while you hold it: it
waits for ever. Making a worktree is slow and runs without it, so read the task again afterwards.

**No agent takes the keyboard.** A tool call opens, raises and focuses no window. A pane that an agent opens is out of sight until
the user looks. A terminal that comes on the screen asks `may_take_arrival_focus`
(`crates/renderer/utils/board/src/terminal/terminal_arrival_focus.rs`) and never decides for itself.

**The end has an order.** `crates/main/startup/src/quit/` and `crates/main/core/src/startup/quit.rs` have it. Settings in memory are written, then the
rows of what runs, and then the terminals end. No step may stop the ones after it, and none waits without a limit. A row that is
written after its terminal ended says "exited", and the next start does not take that agent back. A new service with something to
end or write gets its line there.

## Enforcement (self-maintaining)

- **Test:** `crates/app/tests/rules.rs` fails on an agent's name outside its crate and on a second sorting of the activity states.
- **Test:** the recordings of `transition-engine`, `transition-engine-session-startup` and `ipc-task-lifecycle` hold the first start's locks, and `quit/*/tests.rs` of
  `startup` the order of the end.
- **Agent:** `session-debugger` finds the cause of one wrong session.
- **Gap:** nothing sees a change of a task without its lock, a start past the preamble, or a tool that raises a window.
  `/code-review` reads for those.

## Scope

The crates that start, watch, move or end an agent, and what the core does with them. The page's part of the focus is in
`rust-screens.md`.
