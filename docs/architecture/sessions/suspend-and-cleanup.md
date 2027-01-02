---
type: Reference
title: Suspend and cleanup
description: What each destination column does to a session (To Do cleanup, Done and auto_spawn=false suspend), the KANGENTIC_TASK_ID reap of leftover processes, a project's Stop script, SessionManager::kill with its young-session grace, the steps of SessionManager::suspend and double session-changed emit, and the timing constants table.
tags: [sessions, suspend, cleanup, kill-grace, constants]
sources:
  - resource: crates/main/pty/sessions/src/manager/ending.rs
  - resource: crates/main/pty/sessions/src/manager/removal.rs
  - resource: crates/main/pty/lifecycle/src/lifecycle/deferred_kill.rs
  - resource: crates/main/pty/host/src/processes/exited_root_wait.rs
  - resource: crates/main/transition-engine/engine/src/cleanup/resource_cleanup.rs
  - resource: crates/main/ipc/task-lifecycle/src/cleanup/task_cleanup.rs
  - resource: crates/main/ipc/task-lifecycle/src/cleanup/task_cleanup/leftovers.rs
  - resource: crates/main/ipc/task-lifecycle/src/tasks/task_windows.rs
  - resource: crates/main/ipc/task-handlers/src/sessions/own_call_turn_wait.rs
  - resource: crates/main/automations/src/stop_script.rs
  - resource: crates/main/retrieval/index/src/shell_pane_service.rs
---
# Suspend and cleanup

Session teardown varies by target column:

- **To Do** (role=`todo`), via `TASK_MOVE` from a column that is not a To Do (one board's To Do to another's suspends the session and keeps the worktree, branch, PR link and held messages): full cleanup via `cleanup_task_resources`: kills the PTY (via `SessionManager::remove`), deletes session files from disk, deletes all session DB records for the task, and then removes the worktree and (when `git.autoCleanup` is on) force-deletes the branch. Its pop-out windows close and its offscreen browser lane is destroyed before the reap and the removal. The PR link goes first, in the same tick that commits the To Do lane, so a quit during the cleanup cannot leave it (`forget_pr_link_on_todo_reset`). For a task that did its own work that nulls `pr_url`, `pr_number`, `pr_state`, `pr_merge_readiness`, the PR head columns, `pushed_branch` and `head_sha` and cancels its merge-verdict re-polls. A second pass after the cleanup clears the `head_sha` the cleanup captured. Destructive, which is why the drop is gated behind a pending-changes confirmation. Moving back to an active column spawns a fresh session.
- **To Do** (role=`todo`), via `TASK_UNARCHIVE` / `TASK_BULK_UNARCHIVE` (restore from Done): the SESSION-only half, `cleanup_task_session`, which also reaps what the task's agents left running (`reap_task_leftovers`). The worktree and branch are left alone. It deletes the task's session records and their `.kangentic/sessions/<id>` folders (`remove_session_folders`, which spares a session still live). Without this the task keeps the session Done deliberately suspended, and since `list_sessions` has no status filter the restored card renders "Paused" for the rest of the app session. It is not the full `cleanup_task_resources` on purpose: `delete_task_worktree` nulls `worktree_path` only when the Done-time removal SUCCEEDED, so a task whose worktree was pinned at Done time (routine on Windows) still carries both fields, and the full helper would re-attempt the removal and force-delete the branch holding its committed work with no confirmation on this route. It also closes the task's pop-out windows and destroys its offscreen browser lane (`TaskWindows::close`) after the sessions end and before the reap.
- **Done** (role=`done`): suspends session (preserves for resume via `SessionManager::suspend`), archives task, and deletes the worktree to reclaim disk while preserving `branch_name` and the session records. The worktree is renamed into `.kangentic/removed-worktrees/` at once and its files are deleted in the background, never while a Post-Worktree Script runs (see [Done removal](../worktrees/worktree-lifecycle.md#done-removal)). Only when that rename fails is it removed in place, and a removal that fails is retried 10 s, 1 min, 5 min and 30 min later while the app runs (`schedule_done_worktree_removal_retry`), stopping once it is removed or the task leaves Done, then left to the next project open. The task's pop-out windows close and its offscreen browser lane is destroyed after the session ends and before the worktree is removed. The DB record is marked `suspended` so the session can be resumed if the task is later unarchived into an auto-spawn column. That unarchive is the ONLY route back: resuming in place is refused for a Done or archived task (see [Where resume is refused](resume.md#where-resume-is-refused)), since it would recreate the worktree this move deleted.
- **Any column with `auto_spawn=false`**: suspends session (same as Done, but without archiving). A restore into such a column keeps the suspended session and its Resume affordance; only a `role=todo` target resets it. Its pop-out windows and offscreen lane stay open. Its Design agent's hidden page closes, as on any column change.

On a terminal transition the teardown runs in this order: the task's sessions are killed, awaited and removed; then the task's pop-out windows close and its offscreen browser lane is destroyed (`TaskWindows::close`, `crates/main/ipc/task-lifecycle/src/tasks/task_windows.rs`); then `reap_task_leftovers` kills what the agents left running; then the worktree is removed (a Done move sets it aside and deletes it in the background), and the branch too for a To Do move or a delete when `git.autoCleanup` is on. The windows close after the sessions end because closing a Browser pop-out ends its page, and a pane that goes away while its task still has a live agent is followed by an offscreen lane. A mid-board suspend (Pause, Stop, an `auto_spawn=false` column, an idle timeout, or the end of the app) closes no window.

## A call that ends the caller's own session

Two MCP calls can end the session that makes them: `kangentic_move_task` on the agent's own task, and `kangentic_pause_workflow` on its own workflow. Either way the session ends only after the turn that made the call, so the call and its reply stay in the agent's conversation.

For `kangentic_move_task`, the tool still replies at once and the move still commits at once. The wait sits in Phase 1, right before the suspend, on every branch that ends the session: Done, a column with `auto_spawn=false`, a switch into or out of an isolated or `always_spawn_new` column, an agent handoff, and a model, effort or plan-boundary restart. It is `OwnTurns::wait` (`crates/main/ipc/task-handlers/src/sessions/own_call_turn_wait.rs`): idle plus 1.5 s of PTY quiet (`wait_for_turn_completion`), bounded by `OWN_CALL_TURN_WAIT` (30 s). To Do does not wait, because its reset throws the conversation away.

Before this, the suspend landed 2 to 4 ms after the commit. Claude takes the console close as its graceful exit and left without writing the in-flight tool call or its result to its transcript. The next resume of that conversation had no record of the move, so the agent made it again, at the cost of a full Code Review pass each time in a Testing and Code Review loop. Measured on two Testing to Code Review moves (PostToolUse had even run) and a Merge to Done move (it had not). A move that keeps the session recorded its call normally. Waiting for the turn end is enough: the turn-end runner reads a turn's final reply from the transcript at the same point.

`kangentic_pause_workflow` used to suspend every member before it replied, the caller included, so after a Resume the agent paused its workflow again. Now the pause ends every other member's session at once and the caller's own after its turn ends (`pause_own_session_after_turn`, in `crates/main/workflows/src/service/pause.rs`), outside the task lock, with nothing waiting on it. A Resume that lands before the turn ends leaves the agent working. The reply says "Your own session pauses when this turn ends."

More pieces make the wait safe:

- **The caller's turn end belongs to the column the task left, or to a paused workflow.** It lands while the task already sits in the new column (or its workflow is paused) and `session_id` still names the caller. The session is marked while the call takes effect (`OwnCalls::mark`): for a move from the commit until Phase 1 settles, for a pause through the wait and the pause. While it is, the turn-end runner and the workflow recovery leave its turn end and idle alone, so no Move to column row sends on a card whose workflow was just paused. A move's mark starts at the commit, not at the wait, because the exit group runs between the two and a deferred exit message waits for that same turn.
- **That idle waits on nobody.** The desktop notifier raises no idle notice for it, and the core marks it on the activity message to the page (`in_own_call`), so no "Agent finished" toast appears and the bottom panel does not move focus to it. A permission prompt in the same turn still notifies. The phone's idle push needs 45 s of idle (`IDLE_SETTLE_MS`) and is cleared when the session exits, so the suspend ends it first.
- **A move's wait holds the task lock.** Another move of the task aborts this one before it queues (`MovesInFlight::abort`), which ends the wait at once. A Pause or Resume queues for at most the bound. An MCP call from the caller that needs this task's lock before it can reply (`kangentic_resume_workflow` is one) cannot return until then, so its turn runs to the bound and the session ends mid-call. A pause waits outside the lock, so the caller's own `kangentic_pause_workflow` returns at once.

## Reaping what the session left running

On the TERMINAL transitions above (move to To Do or Backlog, move to Done, unarchive into To Do, task delete including the MCP delete and a move to another project, and project delete), the teardown also kills every process the task's agents left running. An agent that backgrounds a dev server leaves it running when the session ends; on Windows it then holds the worktree directory as its current directory and blocks the removal.

Every task session's PTY is spawned with `KANGENTIC_TASK_ID=<taskId>` (`crates/main/pty/output/src/process_tag/`), and every process the agent starts inherits it however it detached. The teardown calls `reap_task_leftovers` (`crates/main/ipc/task-lifecycle/src/cleanup/task_cleanup.rs`) AFTER every session of the task has exited and before any worktree delete; the terminal host then kills every process carrying the task's tag AND working inside the task's project or worktree, except what is shared (something under it is not the task's, or other Kangentic work holds a TCP connection to a port it listens on), a launcher whose every child is kept (unless it listens itself), a visible app (read only for the task's tagged processes and what runs under them, never an ancestor such as a terminal), a tmux server, Kangentic's own process tree, and any PTY it still holds. The order matters because the reap force-kills, and a young agent must get its exit grace (`.claude/rules/pty-teardown-grace.md`). A Command Terminal carries its own made-up tag and is reaped the same way 5 s after it ends (see [command-terminal.md](../renderer/command-terminal.md#leftover-processes)).

The tag is the same across every session the task ran, so a dev server started by an agent that a Code Review entry suspended long before is still reaped at Done, and it lives in the processes themselves, so a task parked across an app restart is reaped at its later terminal transition too. A startup sweep, once per project per launch, reaps the archived and To Do tasks of every board whose transition's reap was cut short by a crash. To keep one process past Done, start it with the tag cleared (`KANGENTIC_TASK_ID= npm run dev`). See [Process reaping](../worktrees/process-reaping.md#what-the-reap-kills) for what the reap kills and spares (measured on Linux, macOS and Windows), the per-platform readers, what the tag cannot see, and the removal-time backstop.

`auto_spawn=false` columns (including a Code Review entry), a user-pressed Pause or Stop, an idle-timeout suspend, and the end of the app are deliberately NOT terminal: the task is parked rather than finished, so Kangentic kills nothing and its dev server stays up for manual testing until the task's own terminal transition. Its pop-out windows stay open for the same reason, and so does its offscreen lane, unless a Stop script's pause closes it (below).

## A project's Stop script

A paused task keeps everything its agent started, and a stack can hold far more than its agent. Measured on a parked .NET Aspire stack: 45 processes and 7.8 GB of commit with no client connected for about 21 hours, where a paused agent frees about 1.15 GB. Kangentic cannot stop such a stack well: only the project knows how, the reap force-kills and cannot see containers, and asking the agent at pause time is a paid turn. So a project can declare a Stop script, `stopScript` in `kangentic.json` (see [Board config](../../settings/board-config.md)). A project that sets none behaves as if the feature did not exist, with no host call on any event.

| Event | Runs the Stop script |
|---|---|
| Idle-timeout pause (`suspended_by = 'auto'`) | Yes, unless a client is connected. No pause lands while a background job is open, or while the task is open, so none runs then either |
| A user's Pause or Stop, an `auto_spawn=false` entry | No. This is the testing case the parked rule protects |
| Settings or model respawn, handoff (`'system'`) | No. The agent comes straight back |
| Quit | No |
| Every terminal transition | Yes, before `reap_task_leftovers`, bounded |

It runs in the task's worktree, or the project folder for a task with none or whose worktree is gone from disk, through the platform shell, with no `KANGENTIC_TASK_ID`. With "Stop leftover processes" off it does not run at all.

**After a pause** (`crates/main/automations/src/stop_script/parked.rs`). `StopScripts::start_parked` runs outside the task lock and nothing waits for it, up to 2 minutes (`STOP_SCRIPT_PAUSE_TIMEOUT_MS`). The idle pause is its only caller, so a server the agent started as a background shell, which holds the pause off while the open-work ledger lists it, gets no Stop script until a terminal transition. Marking it a background service takes it off the ledger. One attempt runs per task at a time. It re-reads the pause, since the user may have resumed by then, and again right before the script. A Resume after that does not cancel the script, since a stack stopped halfway is worse than one stopped: it runs to its end, and its held message reaches the resumed agent. It asks the terminal host what the task has running (`probe_task_processes`, `crates/main/pty/output/src/process_tag/probe.rs`): a task that left nothing runs no script, and a probe that fails runs none. The probe also waits for an agent still exiting, as the reap does, or the agent would read as something left running.

**A connected client holds it off.** Connected means a process outside the task's tree holds a TCP connection to a port the tree listens on. The tree is every process carrying the tag, wherever it works, with everything under it. Read by folder, a stack's own dashboard, which carries the tag and works in a package cache, would be an outside client of its own stack and hold the stop off for good. An untagged client counts here, unlike at Done, because a browser tab on a dev server is someone using the stack. So does a Browser pane, whose connection looks the same as that of an offscreen lane. A lane is no person, and its open connection would hold the stop off forever, so a connected pause closes the task's lanes, waits a second and probes again. That includes the hidden page of the task's Design agent (#1517), which keeps its address for the Design agent's next turn. Measured on two live stacks of 45 and 44 tagged processes: no outside client on either, so Docker's proxies do not read as one, a scan of 41 to 46 ms over about 500 processes, and a connection read of 1.3 to 3.2 ms.

**A stop held off is tried again** (`crates/main/automations/src/stop_script/held_off.rs`). The set is in memory and normally empty, and then a tick does nothing. It rides the host memory sampler's 60 s tick and checks every fifth one, so nothing polls a task with nothing running. Each check drops a task that stopped, resumed, moved or has nothing left. A restart forgets the set, which only misses: the task's terminal reap still comes.

**The next agent is told.** Kangentic never restarts anything: it has no start command, and a resume may not need the stack. After the script exits, a second probe finds what really ended, and a held message names it, so the next agent can restart on demand. The message opens with when the stop happened, in UTC (`On 2026-01-05 at 09:15 UTC, ...`), because it can wait days for the next agent and an undated note reads as news. It says the agent was paused for being idle: a bare "while it was paused" read as the card's Automations paused badge, which the Stop script never reads. A script that stopped nothing leaves no message. A plain Resume has no message of its own, so that message is the opening message and starts a turn. Opening the task resumes it without one, and the message waits for the end of the turn the user starts, a turn end held by background shells included ([Resume on open](resume.md#resume-on-open)). Held messages are refused or cleared at Done and To Do, so a terminal transition holds none.

**Before a reap** (`crates/main/automations/src/stop_script.rs`). `reap_task_leftovers` calls it after any background session stop, so every terminal transition is covered. One probe for all the call's tasks, no connected check, one run per folder, two at a time, 30 s at most for the whole call (`STOP_SCRIPT_TERMINAL_TIMEOUT_MS`). This runs inside the task lock wherever the reap does: Done, To Do, a delete, a demote and an unarchive. Moving it out would split six teardown paths around an unlocked gap where a move could wipe a new session's records, so it stays, short, and a second move of the task aborts it through the move's signal. The lock is already held through the agent's exit, the reap and the worktree removal. A run already in flight from a pause is waited for, not started again, and ended if it outlasts the same bound or the move's signal fires: it carries no tag, so the reap would not stop it, and it works in the folder the removal comes for. A Command Terminal and the startup sweep run none.

**A failure changes nothing else.** A non-zero exit or a timeout is logged as `[STOP-SCRIPT]`, and the pause stands or the reap goes on. A broken script otherwise leaves a stack running with no sign of it, and only the user can fix it, so it raises one warning toast a minute per project, with the task, the exit code and the script's last line. A cancelled run raises none.

**What it does not cover.** A WSL task's processes run inside its distro, out of the host's sight, so a WSL task reads as nothing running and runs no script. A Stop script runs a third-party tool that can reach past its own tree: a tree kill that follows recorded parent pids without comparing start times ends a stranger's tree (see [Process reaping](../worktrees/process-reaping.md#parent-pids-windows-reuses)). Test one with a stub, never a real stack on a machine running Kangentic.

## The task's shell pane

A shell pane is not the task's agent, so a Pause, a session reset, a failed move and an aborted promote leave it running. A move to Done ends it before the reap, since a live PTY shields its own process tree from the reap (`ShellPaneService::end_of_task`). A delete, a demote and a project delete end it through `remove_by_task_id`.

## What is preserved on suspend (Done / auto_spawn=false)

- `agent_session_id` (for `--resume` on next spawn)
- The branch. The worktree's folder too, except on a move to Done, which removes it
- Session files on disk (`status.json`, `events.jsonl`, `settings.json`)
- Scrollback buffer in memory

## What is destroyed on To Do cleanup

- PTY process (closed or force-killed; a young session of an agent that is typed into first gets its exit sequence and the grace, see below)
- The task's pop-out windows (Browser, Changes, each file diff), closed through the normal close path, and its offscreen browser lane and its Design agent's hidden page, with the agent's control of its Browser ended (`TaskWindows::close`, which drops the passkey guard's mark)
- What the task's agents left running in its folders, once that PTY has exited (`reap_task_leftovers`; see [Process reaping](../worktrees/process-reaping.md))
- Session files on disk (deleted)
- All session DB records for the task (deleted)
- The PR link (`pr_url`, `pr_number`, `pr_state`, `pr_merge_readiness`), its head columns (`pr_head_sha`, `pr_head_branch`, `pr_head_repository`, `pr_maintainer_can_push`, `pr_head_local_sha`), `pushed_branch` and `head_sha`, for a task that did its own work. A link typed onto a task that never started stays. See "A To Do move forgets the PR" in [PR linking](../../integrations/pull-requests/pr-linking.md).
- In-memory caches (usage, activity, events) for the session
- The task's shell pane, only when the move removes its worktree. A task with no worktree keeps its shell running (`keep_shell_panes`)

Before the registry row is deleted, `SessionManager::remove` emits `session-removed` (broadcast
as `SESSION_REMOVED`) with the row's last snapshot. The page's `SessionReplica` drops the row,
the task index entry, and every per-session map entry keyed on the id (`remove_sessions` in
`crates/renderer/stores/board/src/sessions/session_index.rs`). Two failures shaped this:

- With no push at all, a status push landing mid-teardown (a `sync_sessions` call in the grace
  window, say) resurrected the row via `upsert_session` after the page's SESSION_EXIT handler had
  already ignored the intentional exit, leaving a ghost `running` card and panel tab for an agent
  that no longer existed anywhere in the core (#80).
- Announcing the removal as a forced-`exited` `session-changed` fixed that and caused #661: the
  page's only handler for that message is an upsert, so for a task moved to To Do (whose rows
  `move_task` evicts optimistically the instant the move starts) the removal itself re-inserted an
  `exited` row for a PTY, worktree, and session directory that no longer existed, and its surviving
  `session_usage` entry filled a context bar under a black terminal. A removal and a status change
  cannot share one message.

For a terminal on an SSH host that has not exited yet, `remove` leaves the host's session in place and
the terminal's exit drops it, so a kill still inside its grace reaches the host. A quit before that exit
leaves a dead entry there until the host's program restarts.

The page also refuses to show a session for a task in a `todo`-role lane, whatever row the store
holds (`lane_holds_session` and the lane-aware `task_detail_surface_for` in
`crates/renderer/utils/board/src/board/task_progress.rs`; `use_task_session_state` resolves such a task's
session to null), and both ways to start an agent refuse the To Do and Done roles regardless of
`auto_spawn`, so that classification is true rather than assumed.

The same holds for a bare `SessionManager::kill`. The page's `SESSION_EXIT` handler ignores an
intentional exit, so every kill is followed by the message that says what happened.
`SessionManager::remove` announces `session-removed`, and `SessionManager::suspend` announces
`suspended`. `crates/main/pty/sessions/src/recordings/manager.rs` compares what a kill, a suspend
and a removal emit with 0.74.0.

## SessionManager::kill() and the young-session grace

`SessionManager::kill` (`crates/main/pty/sessions/src/manager/ending.rs`) does not wait, and what it
ends cannot be resumed. It marks the session `intentional_exit` and takes the terminal off the row
at once, so a write or a resize does nothing and a new start cannot find the old terminal. It then
either force-kills immediately or, for a YOUNG session of an agent that is typed into, writes the
adapter's exit sequence and parks the terminal on `DeferredKillRegistry`
(`crates/main/pty/lifecycle/src/lifecycle/deferred_kill.rs`), whose timer force-kills it
`KILL_GRACE_MS` (1500 ms) later. A session whose console close is graceful is closed at once (see
below).

Young means the agent may still be inside its own exit work. For Claude that is its SessionEnd hook
and its transcript write, which a cut-short exit would lose. Claude's fullscreen boot canary
(`fullscreenBootPending[pid]` in `~/.claude.json`, written at REPL mount and withdrawn 10 s after the
first frame or on a graceful exit; a dead pid found at the next launch is a strike: one is a classic
renderer for that launch, two are sticky until `/tui fullscreen`) no longer applies to a Kangentic
session: Kangentic turns fullscreen on with `CLAUDE_CODE_NO_FLICKER=1`, which writes no record.
Measured on Claude 2.1.268, before the graceful close existed, a bare kill gave Claude about
100 ms, and the locked withdrawal of its boot record needed 82 to 97 ms of that.
The predicate (`is_young_session`): alt-screen entered under `YOUNG_AFTER_ALT_SCREEN_MS` (12 s) ago,
or no alt screen yet and spawned under `YOUNG_SINCE_SPAWN_MS` (60 s) ago. The first alt-screen entry
is stamped on the row as `alt_screen_entered_at` when the output shows it.

An agent whose console close is its own graceful exit skips all of this. Its adapter says so per
platform (`console_close_is_graceful`, read onto the row as `console_close_is_graceful` at spawn),
and Claude does on Windows and Linux: measured on Claude Code 2.1.302 on Windows (task #854),
closing its console made it run its SessionEnd hook, withdraw its boot record within 170 ms, and
exit by itself in every state it can be in, while the typed `\x03` + `/exit\r` re-sent a thinking
turn's prompt as a second turn and approved an open permission prompt; on Linux the hangup did the
same on 2.1.304. Such a session is closed at once at any age, by a kill, a suspend and `kill_all`
alike, and nothing is typed into it. macOS is not measured and is still typed into, and so is a WSL
shell on Windows, whose close (ConPTY closing `wsl.exe`, then a hangup in the distro) is not
measured either: `perform_spawn` reads the flag as false there.

The deferred terminal lives OUTSIDE the registry row on purpose. `SessionManager::remove` may delete
the row in the same tick, and a new start hard-kills any row it finds for the task. The spawn flow's
exit listener stays attached and still emits `exit` after the row is gone, and that event cancels the
timer on a natural exit. `SessionManager::kill_now` skips the grace for the agent-absence sweep, whose
agent is already gone.

A caller that touches the cwd or process tree after a kill therefore waits for the PROCESS: kill,
take `await_exit` (the row must still exist), then remove, then wait before any folder removal
(`remove_folder_within_budget`, `remove_worktree`) or `reap_task_leftovers`. `cleanup_task_session`,
project delete, project relocate, the MCP task delete, and `SESSION_KILL_TRANSIENT` all do.

The PTY's exit is the shell's, and the agent it started can outlive it while it runs its own exit:
0.3 to 0.9 s for Claude after a close, about 1.9 s with an answer streaming, and up to 4 s with a
real session's hooks and MCP server. The terminal host keeps a ledger of task roots for that wait
(`crates/main/pty/host/src/processes/exited_root_wait.rs`). It records each root when its kill
arrives, so a wait posted right after the kill still finds it, or when its shell exits on its own.
`await_agent_exit` then polls the agent that shell left running until it is gone or
`AGENT_EXIT_WAIT_MS` (8 s) runs out. The agent is the shell's children, looking through a shell or
launcher among them (`cmd.exe` under a `.cmd` shim, a Git Bash stub) to what it started, and never
what the agent itself started: a dev server it left running never exits by itself, so watching it
would hold every wait to its bound. Windows finds the agent by parentage and creation time. POSIX
re-parents it when the shell dies, so the host runs one `ps` just before it sends the hangup (shared
by kills that arrive together, and by a process-table read the core asked for just ahead of the
kill, such as an abandoned launch's `agent_process`, see [Agent absence
sweep](agent-absence-sweep.md); the hangup held for it at most `KILL_SNAPSHOT_CAP_MS`, 250 ms) and
polls those pids. For a Windows shell that exited on its own the wait lasts until the orphan cleanup
is done instead. A quit's kills still take that listing, since they reach the host before its
shutdown does: about 10 ms that no reap reads, accepted rather than a quit flag on every kill.

Three callers wait on it. `reap_task_processes` waits before it scans: before the wait, a reap
killed one process 1.6 to 3.2 s after each of two busy young Claudes moved back to To Do was
force-killed, and the next launch counted both boot records as failed starts.
`SessionManager::suspend` and `await_exit` wait too for a session whose console close is graceful,
since that close ends the shell at once: a settings or model respawn would otherwise resume the
agent while the old one still writes its transcript, and a relocate would move the folder from under
it.

An agent still running when the wait gives up is logged as a warning from `await_agent_exit_of`,
with the caller's prefix (`[TASK-REAP]`, `[SUSPEND]`, `[SessionManager]`), an 8-character task
prefix, the image names and the time waited. The wait terminates nothing, so after a mid-board
respawn that `[SUSPEND]` line is the only record that an earlier agent copy kept running. It is a
warning so the log keeps it with Persist Console Logs off (Sentry DESKTOP-62).

## SessionManager::suspend() flow

1. Remove the adapter's hooks from the project settings file (idempotent with `on_exit`)
2. Close file watchers and detach telemetry readers, preserving the files for resume
3. Flush the transcript to the DB
4. Emit a synthetic `session_end` event (the agent's own hook will not fire on a kill)
5. Clear subagent depth tracking
6. Mark status as `suspended` and stamp `suspended_by` with the caller's value (a second suspend that names nobody keeps the first)
7. **Emit `session-changed`**, before the shutdown below and not after
8. Release backpressure so the agent's exit-sequence output is not held back
9. `end_gracefully`: send the exit sequence, wait up to 1500ms for a natural exit, then
   force-kill and wait up to 1500ms more for kill propagation. A session whose console close is
   its graceful exit (Claude on Windows and Linux) skips the keys and the first wait: the close is
   the ask, and the suspend then waits for the agent itself (`await_agent_exit`, bounded)
10. Last-resort scan for an agent session id not yet captured. It reads what this session's own terminal
    printed, without what the run before it left on the screen, and passes over the ids Kangentic sent to
    the session (see `session_id_from_output` in
    [adapter types](../../integrations/agents/adapter-types.md#adapterruntimestrategy))
11. **Emit `session-changed` again**, now carrying the post-shutdown session
12. Notify the queue (slot freed)

A queued session has no PTY, so there is no exit to wait on: the suspend takes it out of the queue
at step 12 and resolves. What its DB record becomes is the caller's decision, through
`settle_queued` (`crates/main/transition-engine/engine/src/sessions/session_lifecycle.rs`), called by the
move handler, the reconcile and the quit, which keeps a queued resume's conversation and ends or
keeps a fresh start that never ran.

Steps 7 and 11 are a deliberate DOUBLE emit, and both are load-bearing:

- Step 7 exists because the bottom panel's tab set is the sessions whose status is `running`
  (`derive_panel_sessions`). Emitting only at the end left a tab for a session the user had already
  watched leave the board, for the whole of step 9. A user's Pause never showed that, because the
  page's store writes the suspended status at once; a suspend by the core (move to Done, idle
  timeout, settings restart) had no such write and wore the full delay.
- Step 11 carries state that only exists after the shutdown, including an agent session id
  recovered by step 10.

The gap between them is what sets `FINALIZE_DEBOUNCE` (3500) in
`crates/main/retrieval/index/src/retrieval_service.rs`: finalize indexing is debounced per session,
and the two reports can be up to 3000ms apart on a force-kill, so a shorter window would fail to
coalesce them on exactly the slow path where the later read matters most.

## Key Constants

| Constant | Value | Purpose |
|----------|-------|---------|
| MAX_SCROLLBACK | 512 KB | Terminal history per session |
| MAX_EVENTS_PER_SESSION | 500 | Activity log cap per session |
| Flush interval | 16 ms | Output batching (~60fps) |
| Repaint-settle max wait | 400 ms | Ceiling for the post-resize repaint wait before sampling scrollback |
| Status debounce | 100 ms | Usage file watch |
| Event debounce | 50 ms | Event log + activity state watch |
| Hard shutdown deadline | 6000 ms | Failsafe timer before force-killing process tree |
| Exit drain | 25 ms poll, 100 ms settle (400 ms blind), 1500 ms deadline (+ 1500 ms with a deferred kill) | The end of the core waits this long at most for the killed terminals and the terminal host, which leaves once its last terminal has (`crates/main/startup/src/quit/exit_drain.rs`). A kill whose pid was unreadable has no probe and is waited out on the blind budget (see [Shutdown](shutdown.md)) |
| Terminal host exit wait | drain deadline less 200 ms | After `shutdown`, the host exits once every terminal has ended and every transcript chunk is written, or at this bound |
| Terminal host restart | at once, then 1, 5, 15 s; 5 crashes with less than 5 min between them | Past the cap terminals are unavailable until the core starts again |
| KILL_GRACE_MS | 1500 ms | `SessionManager::kill` on a young session of an agent that is typed into: exit sequence written, force-kill deferred this long (`crates/main/pty/lifecycle/src/lifecycle/deferred_kill.rs`). An agent whose close is its graceful exit (Claude on Windows and Linux) is closed at once |
| YOUNG_AFTER_ALT_SCREEN_MS | 12000 ms | A session is young this long after its first alt-screen frame (Claude's 10 s canary window plus margin) |
| YOUNG_SINCE_SPAWN_MS | 60000 ms | A session with no alt-screen frame yet is young this long after spawn |
| AGENT_EXIT_WAIT_MS | 8000 ms | How long a task reap waits for what a killed shell left running to exit by itself before it scans (`crates/main/pty/host/src/processes/exited_root_wait.rs`); it answers as soon as that is gone |
| AGENT_EXIT_REQUEST_TIMEOUT_MS | 15000 ms | How long the core waits for the host to answer that wait: the longer of the bound and the orphan cleanup's 10 s grace, plus 5 s |
| EXITED_ROOT_LEDGER_MS | 30000 ms | How long an exited task root stays in the terminal host's ledger, longer than any `await_agent_exit` wait on it |
| KILL_SNAPSHOT_CAP_MS | 250 ms | POSIX: the longest a kill waits for the host's `ps` listing of the shell's agent before the hangup lands |
| WORKTREE_HOLDER_STOP_TIMEOUT | 5000 ms | How long a worktree removal's reap waits for the host to stop one holder by pid and creation time (`crates/main/pty/sessions/src/manager/processes.rs`). The removal waits inside its project's git queue, so a hung host holds that queue this long |
| COMMAND_TERMINAL_REAP_DELAY | 5000 ms | A Command Terminal's leftover reap starts this long after it ends: the backstop for a WSL shell, which the agent-exit wait holds no ledger for |
| Command inject delay | 100 ms | The longest wait after the terminal starts before the command is typed. On Linux and macOS a shell that says it reads gets it at once |
| AGENT_SPAWN_GRACE_MS | 30000 ms | The agent-absence sweep judges no launch before this (`crates/main/pty/sessions/src/manager/launches.rs`). Past it, a launch with no sign its agent ran waits for its start bound unless its output names a cause (see [Agent absence sweep](agent-absence-sweep.md#a-board-launchs-start-bound)) |
| AGENT_START_CEILING_MS | 120000 ms | How long a launch with no sign its agent ran waits, past the grace, before the sweep judges it, once its shell ran the typed line, or shows it stopped and has been quiet for `STOPPED_QUIET_MS` (`crates/main/pty/lifecycle/src/lifecycle/agent_output_tracker.rs`) |
| UNRUN_LINE_CEILING_MS | 240000 ms | The same wait while the shell has not run the typed line and may still do so; also how long the typed-line detector keeps scanning (`crates/main/pty/lifecycle/src/lifecycle/agent_output_tracker.rs`) |
| STOPPED_QUIET_MS | 60000 ms | How long a shell whose output looks stopped must print nothing before the wait for its typed line ends (`crates/main/pty/sessions/src/manager/launches/unrun_line.rs`) |
| LATE_LINE_START_GRACE_MS | 60000 ms | How long such a launch gets after the shell ran its typed line, when that ends later than `AGENT_START_CEILING_MS` (`start_bound_ms`, `crates/main/pty/sessions/src/manager/launches.rs`) |
| AGENT_READY_CEILING_MS | 15000 ms | The launch overlay's backstop when no evidence the agent is on screen arrives, and the age past which a person stopping a silent launch counts as giving up (`crates/main/pty/lifecycle/src/lifecycle/agent_output_tracker.rs`) |
| OUTPUT_CHECK_INTERVAL_MS | 2000 ms | The shortest wait before the start bound reads a pending launch's own output again. The wait grows to half the time spent past the grace, up to 45 s (`crates/main/pty/sessions/src/manager/launches.rs`) |
| STOP_SCRIPT_PAUSE_TIMEOUT_MS | 120000 ms | A Stop script after a pause, outside the task lock (`crates/main/automations/src/stop_script.rs`) |
| STOP_SCRIPT_TERMINAL_TIMEOUT_MS | 30000 ms | The Stop scripts of one terminal transition, in all, ahead of the reap and often inside the task lock |
| HELD_OFF_RECHECK_TICKS | 5 sampler ticks | How often a stop a connected client held off is tried again, about every five minutes (`crates/main/automations/src/stop_script/held_off.rs`) |
| Idle timeout check | 60000 ms | How often `check_idle_timeouts` runs |
| Stale thinking threshold | 180000 ms | If no activity signal for 180s while in "thinking" state, emit a synthetic idle event |
