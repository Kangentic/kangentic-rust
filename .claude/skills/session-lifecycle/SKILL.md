---
name: session-lifecycle
description: Session state machine, PTY lifecycle, and terminal ownership patterns in the Rust app
---

# Session lifecycle

How a session's record, its terminal and the screens that show it fit together in the Rust app. Read it
before you change a crate that starts, pauses, resumes or shows a session. The behavior is that of
0.74.0. The original of each file stands under `[package.metadata.port]` in its crate.

## State machine

A record goes from one state to the next only through `SessionRows` in
`crates/main/transition-engine/engine/src/sessions/session_lifecycle.rs`. Each step is a compare-and-set
(`compare_and_update_status` in `crates/main/db/repositories/src/sessions.rs`), so of two callers one goes on
and the other gets `false`. Never write a status with a plain update.

| Step | From | To | When |
|------|------|----|------|
| `promote` | queued | running | the queue lets the start go |
| `mark_exited` | running, queued | exited | the terminal ended, or a waiting start was cancelled |
| `mark_suspended` | running, exited, orphaned | suspended | a pause, a move to Done, a quit |
| `suspend_queued` | queued | suspended | a waiting start that keeps its conversation or its prompt |
| `settle_queued` | queued | by `queued_record_kind` | a move takes the task away while its start waits |
| `end_kept_fresh_start` | suspended | exited | a kept first start goes to a column that starts no agent |
| `retire` | suspended, orphaned | exited | a new session takes its place |

`queued` to `suspended` is legal through `suspend_queued` and `settle_queued` alone. `mark_suspended`
refuses it.

`mark_exited` never overwrites `suspended`. A pause sets that state before the terminal reports its end, and
the end arrives later. `on_exit` in `crates/main/pty/lifecycle/src/lifecycle/session_spawn_flow.rs` keeps the same
order for the live row.

**Whether a record can be resumed** is `is_resume_eligible` in `spawn_intent.rs`. It asks for an agent session
id, not for a status.

## What a move does, in order

`TaskMover::move_task` in `crates/main/ipc/task-handlers/src/task_move/` has three parts:

1. `commit.rs`, under the task's lock: writes the board, then ends or changes the agent that runs.
2. `start.rs`, without the lock: makes the worktree.
3. `start.rs`, under the lock again: starts or resumes the agent. When that fails, `roll_back` puts the task
   where it came from.

`Move::commit` takes the first of these that fits:

1. **Same column.** Only the order changes.
2. **To Do** (`reset` in `ends.rs`). Kills the session, then removes the worktree and the branch.
3. **Done** (`complete`). Suspends the session, or marks an exited one suspended, so that it can be resumed.
   Deletes the worktree folder. The branch and the records stay.
4. **A column that starts no agent** (`park`). Suspends, and starts nothing.
5. **An agent runs** (`change_live` in `live.rs`), by its `LiveSessionFate`:
   - `Switch`: the column has a conversation of its own. Suspend, then start or resume that one.
   - `Handoff`: another agent. Suspend, clear model and effort unless the agent is locked, start the other.
   - `Restart`: another model, effort or plan mode. Suspend, and resume with the new flags. Never type
     `/model` or `/effort`.
   - `Yield`: the column is full. Suspend, and wait for its turn in the same conversation.
   - `Keep`: the agent goes on. A column message is typed or pasted into it.
6. **No agent runs** (`plan_start`). Starts one, unless the owner's pause holds the task.

**Pending keystrokes are cancelled before the change.** `stop_typing` and the head of `change_live` do it, so a
message for the old agent never lands in the next one. Keep that order in a new branch.

## One terminal, one place

Two views can show a session, the bottom panel and a task's window, and never both at once. Two copies would
fight over the terminal's size.

- `dialog_session_ids` in `crates/renderer/stores/app/src/sessions.rs` lists what the task windows show.
  `claim_dialog_session` and `release_dialog_session` change it. Several windows can be open.
- `crates/renderer/window-manager/src/bridge/use_window_session_claims.rs` compares it with the windows that are mounted.
- `derive_panel_sessions` in `crates/renderer/utils/text/src/terminal/panel_sessions.rs` leaves the claimed ones out of the
  panel. `crates/renderer/components/terminal/panes/src/terminal_panel.rs` draws the rest.

## Race guards

| Where | Guard | What it stops |
|-------|-------|---------------|
| `crates/main/ipc/task-handlers/src/task_move.rs` | the task's lock, and a newer move ends an older one | two moves of one task writing over each other |
| `crates/main/pty/sessions/src/manager/spawning.rs` | `in_flight` starts can be cancelled | a session that starts after its task was reset |
| `crates/main/pty/sessions/src/manager/spawning.rs` | `discard_hidden_of` ends an early agent first | two agents for one task |
| `crates/main/pty/sessions/src/queue.rs` | `is_processing` and `is_dirty`, one start at a time | more agents than there are slots |
| `crates/main/pty/lifecycle/src/lifecycle/session_spawn_flow.rs` | the end of a terminal is checked against its row | an old terminal's end marking the new one |
| `crates/renderer/stores/app/src/sessions.rs` | `memory.is(call)`, `merge_sessions`, `SyncGap` | an answer of the core that is older than a push |
| `crates/renderer/stores/board/src/board/tasks.rs` | `claim_move_generation`, `is_superseded` | an old answer putting a card back |
| `crates/renderer/stores/board/src/board/lane_pins.rs` | a moved card keeps its column | a list that was read before the move |

A `RefCell` borrow is never held while a listener or an `.await` runs. The manager keeps each field in a cell of
its own for that reason. A panic that says "already borrowed" is this mistake.

## Resume

Claude keeps a conversation in a folder named after the directory it ran in, so `--resume` works only from the
same directory.

1. `is_resume_eligible` looks at the record.
2. `reconcile_resume_agent_session_id` in `resume_id_reconcile.rs` reads what the agent last reported. After a
   `/clear` that is another id, and that one is resumed.
3. `resume_conversation_guard.rs` looks for the conversation. It is given up only on proof that it is gone.
4. `crates/main/transition-engine/engine/src/transition_engine/` retires the old record and starts the terminal.

**The worktree's path must not change.** Done deletes the folder, and a later start makes it again.
`task_worktree_folder_for` in `crates/main/git/core/src/worktree/task_worktree_folder.rs` reads the name the task stored once.
A name made anew from the title or the branch loses the conversation.

**A failed `--resume` is loud.** Claude prints `No conversation found with session ID` and ends. The shell
around it stays, so the task looks idle. `recover_stale_session_id` cannot help, because no agent starts.

**A resume carries no prompt.** Only a first start gets `--session-id` and the task's prompt.

## Subagents and background work

The activity engine counts tools, subagents and shells. Its rules are in the `debug-activity` skill. Do not
decide in a session crate whether an agent is busy: ask `is_active` of `crates/shared/domain`.

## The record and the live session

- **The record** (`SessionRecord`, in the project's database) says what can be resumed. It outlives the app.
- **The live session** (`ManagedSession` in `crates/main/pty/sessions/src/registry/`) says what happens now. It is
  gone with the core.
- **The page** has a copy of the live ones (`SessionReplica`). A removal is a push of its own, so a session
  that is missing from a list is not proof that it ended.

The window and the core are two processes. Closing the window ends no agent. Another core gives every window
the whole state again, and its sessions are not those of the core before it.

## Testing a change

- Logic: `cargo test -p kangentic-transition-engine`, `-p kangentic-pty-sessions`, `-p kangentic-ipc-task-handlers`.
  They replay recordings of the original with a fake terminal host.
- A real terminal and a mock agent: `crates/port-tools/running-agent/tests/running_agent*`. They carry `#[ignore = "needs the VM"]` and
  run with `node scripts/port-box.mjs ignored running-agent`, in the container, on the last commit.

## Known pitfalls

- **Two moves in a row.** The second can arrive while the first makes the worktree. Read the task again after
  each `.await`, and ask `is_aborted` before you act.
- **Same start time.** Two sessions can start in one millisecond. Order by time and then by id.
- **An answer is not the new state.** The answer of a request can come before the push that carries its change.
  A screen shows what the followed state says.
