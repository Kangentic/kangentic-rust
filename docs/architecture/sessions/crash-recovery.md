---
type: Reference
title: Crash recovery and PTY host
description: "The project-open recovery pipeline: orphan marking, interrupted-exited records, per (task, isolated_swimlane_id) dedup, suspended placeholders, the restored grid, task-locked resumes, the reconcile that leaves a task to an in-flight move and hands a never-spawned one to the board path, the passes scoped to lost sessions after a terminal host crash and to the agents an SSH host program update stopped, what a crash of the window or the core does, and what the terminal host owns."
tags: [sessions, crash-recovery, pty-host, startup]
sources:
  - resource: crates/main/transition-engine/session-startup/src/lib.rs
  - resource: crates/main/transition-engine/session-startup/src/resume_suspended.rs
  - resource: crates/main/transition-engine/session-startup/src/prepare.rs
  - resource: crates/main/transition-engine/session-startup/src/auto_spawn.rs
  - resource: crates/main/transition-engine/session-startup/src/missing_worktree.rs
  - resource: crates/main/ipc/task-handlers/src/task_move/task_move_controllers.rs
  - resource: crates/main/db/repositories/src/sessions.rs
    title: get_interrupted_exited
  - resource: crates/main/ipc/task-handlers/src/projects/open.rs
  - resource: crates/main/ipc/task-handlers/src/projects/recover.rs
    title: recover_after_host_loss, resume_after_program_update
  - resource: crates/app/src/terminal_host.rs
  - resource: crates/app/src/window/crashes.rs
  - resource: crates/main/pty/host/src/host_transport.rs
  - resource: crates/main/pty/host/src/client.rs
  - resource: crates/main/pty/host/src/core.rs
  - resource: crates/main/pty/host/src/protocol.rs
  - resource: crates/main/pty/host/src/entry.rs
  - resource: crates/main/pty/host/src/spawn/worker_service.rs
  - resource: crates/main/pty/host/src/spawn/worker.rs
  - resource: crates/main/startup/src/start/boot_settle.rs
---
# Crash recovery and PTY host

## Crash Recovery (Session Recovery)

What a crash costs depends on which program it hits:

- **The page or the window.** No agent is touched, because agents run below the terminal host. When only the page's process dies, or the page's own code panics, the window loads it again (see [Renderer crash recovery](../system-overview.md#renderer-crash-recovery)). When the whole browser of the window ends, the window program ends with it, and the next start opens a window on the same core. In 0.74.0 that ended the app and its agents.
- **The terminal host.** The agents in it are lost, and the core resumes them in a new host. See [PTY host](#pty-host).
- **The core.** The terminal host ends with it, and so do the agents. An open window starts the core again. The next core recovers the sessions as after a quit.

After an update the agents of the earlier version can still be at work. The core has taken them over before it opens a project, so each is a live session by then and the steps below leave its task alone. See [Agents work on through an update](shutdown.md#agents-work-on-through-an-update).

When a project opens (`crates/main/transition-engine/session-startup/`), the core does this:

1. **Verify ownership.** The cold open first heals attachment rows a relocation left at the old folder (`heal_moved_files` of both attachment tables). It removes nothing, so it needs no proof, and a failure is reported as the `attachment_heal` pass. Then it reads this instance's standing on the folder (`verify_ownership`). Only an owner sweeps. A foreign folder also skips every recovery step below and the Command Terminal restore, because its database may be a copy and its agents are running in the instance that owns it. See [On Project Open](../worktrees/worktree-lifecycle.md#on-project-open). A task whose worktree folder is gone is not deleted: its card stays, as the steps below describe.
2. **Take back, then mark crash recovery.** A `running` record on an SSH host is not a crash's leftover, because a quit leaves a remote agent running ([SSH hosts](../../platforms/ssh-remote.md)). So a connected host is first asked which agents it kept (`crates/main/remote/hosts/src/sessions/rejoin_sessions.rs`):
   - An agent the host holds becomes a session again (`adopt_remote_session`).
   - A record whose host could not be asked stays `running` and untouched, and auto-spawn skips its task.
   - It falls through only on the host's own word that the agent is gone, or when the task was deleted, archived or moved to To Do or Done meanwhile.

   A record kept either way holds its whole task: the steps below do not resume, suspend or show as paused any other record of that task. The cold open's pass and the host's first-connect pass can overlap, and an agent the other pass is still taking back has no session yet, so it counts as pending. The records retired here are the older ones on the track of an agent this pass took back, the duplicates step 4 would retire. A record waiting for its host keeps every sibling, since the host may yet say its agent is gone.

   Then leftover `running` records become `orphaned`, except those with a live terminal and the remote ones above. Once recovery has run for a connected host, an agent alive there for this app's projects that nothing here holds or records as `running` is ended on the host (`end_unowned`). Before the orphaning, the first unscoped pass for a project after a start closes the activity intervals the last quit or crash left open (`close_intervals_left_open`, task #952). A session this core already runs keeps its open row.
3. **Collect candidates.** All `suspended` and `orphaned` agent records, plus the **interrupted-exited** ones (any `session_type` except `run_script`). Such a record is `status='exited'` with an abnormal code (`exit_code != 0`: Windows `1073807364`, Unix `137`/`143`/`130`) and a captured `agent_session_id`, and is the latest record for its `(task, session_type, isolation)` group (`get_interrupted_exited`). This catches a hard shutdown (OS restart, power loss, SIGKILL), where the terminal died and `exited` was recorded before the clean-quit path could write `suspended`. Exit code 0 is left out, so a deliberate `/exit` is never resurrected at a start.

   Exit code 0 does not only mean "the agent ended itself cleanly". The [agent-absence sweep](agent-absence-sweep.md) also writes 0 when it retires a session whose agent vanished under a live shell, which covers a CLI crash and a failed launch too. So a retirement is never resurrected here, whatever ended the agent. That is deliberate, because the alternative resurrects the conversation a user exited. The result is uneven: a crash that kills the shell reports an abnormal code and is recovered, while a crash that leaves the shell alive is reported as 0 and is not.
4. **Deduplicate per `(task_id, isolated_swimlane_id)`.** Only the latest record of each parallel session is kept (see [Isolated Sessions](spawn-flow.md#isolated-sessions-per-column-session-model)). Older duplicates of the same session become `exited`. A task may hold multiple sessions, and only duplicates of the same one are retired.
5. **Select the current session.** Per task, only the session that matches the current column's strategy is recovered (`resolve_isolated_swimlane_id`). The others are preserved (an orphaned or interrupted-exited one becomes `suspended`), so re-entering their column later continues their own conversation.
6. **Filter.** These are not resumed:
   - **Tasks in columns that start no agent.** An interrupted-exited record there becomes `suspended` for a later resume, and an `orphaned` one is retired. The program update's scoped pass, below, resumes its records there anyway, never in To Do or Done.
   - **Held pauses** (`suspended_by` `user`, `auto` or `low_memory`, `is_held_pause`), except a `low_memory` row on a running workflow's task, which an earlier version wrote and which recovers like a quit's suspend.
   - **Deleted and archived tasks.**
   - **A missing folder.** When it is a worktree Resume can make again (`can_recreate_worktree`), the record stays resumable as a placeholder with reason `worktree-missing`, and the card keeps its branch. On an SSH host the pass asks the host whose the worktree is. One that is not provably the task's keeps the record resumable with `worktree-taken` and starts nothing, and a host that cannot answer starts nothing either. Only a worktree nothing can recreate (worktrees off, not a plain repository, a remote agent) retires the record and drops the task's worktree fields (`demote_missing_worktree`).

   Skipped does not mean invisible. A record that ends up `suspended` in a **custom** column gets a suspended placeholder (`register_suspended_placeholder`), because the page takes the Resume control and the card's click target from its list of sessions, not from the database. Without one the task looks like a To Do card: a click opens the edit form, and nothing offers Resume. To Do and Done are excluded by role and not by the `auto_spawn` flag, because both hide Resume on purpose.

   The placeholder is made once per task. A live or suspended row already in the registry blocks it, and an exited row is replaced. Recovery can run twice for a project in one core (an explicit open while the background activation still works on that project), and a second placeholder once survived the spawn and sat ahead of the live terminal in the page's list, which painted "Resume session" over a running agent. The registry holds one row per task (the task's current session; the database keeps its other resumable records), and every spawn drains all of the task's rows to keep it that way.
7. **Resume or respawn**, per session track (`get_latest_for_task_by_type_and_isolation`). A column with an agent limit fills from its top card down, here and in step 8. In this step the agents that were running at the quit go ahead of those that only waited ([A column's agent limit](spawn-flow.md#a-columns-agent-limit)):
   - **With an `agent_session_id`:** the agent starts with `--resume`, which tries to restore the conversation. The id is first compared with the record's own `status.json`, see [Resume](resume.md#resume). The spawn says that recovery resumed it, so workflow recovery knows the agent's background commands died with the old process and starts its recovery over at once (see [Workflow engine](../workflows/workflow-engine.md)). The new record keeps the replaced one's `start_head_sha`. When the record belongs to another agent than the one the column runs, the spawn resumes that agent's own latest conversation on the same track, or starts fresh when it has none (`resume_for_agent`, see [Spawn flow](spawn-flow.md)). The new record carries the running agent's `session_type`, and a swapped-in record is retired along with the gathered one.
   - **With an id whose agent never wrote a conversation** (a launch check marked it, or the row proves it, as with a kept queued fresh start): it starts fresh, on the prompt the launch never ran when the agent takes a starting prompt.
   - **Without an id:** a fresh start with a new id and the prompt of the matching `spawn_agent` action.
   - **A resume that cannot be prepared** (an unknown agent, a missing CLI, a failed detection or trust write) keeps its conversation. The record becomes `suspended` (system) and gets a placeholder, so the card shows Resume, step 8 skips the task, and the next start tries again. Retiring it used to let step 8 start a fresh agent over it. A record with no conversation is still retired, so step 8 starts the task fresh. Whether it has one is read ahead of every step that can fail.
   - **A resume whose spawn fails** is kept the same way. A fresh start that fails is retired, and so is a spawn a move, a reset or a close cancelled.
   - **A queued resume** that a quit, a crash or a pause ended before its command ran owes the column message that command carried (#1235). Its record keeps the column it was queued in (`prompt_owed_swimlane_id`). While the task is still there, the resume opens on the record's `prompt` (`owed_queued_prompt_of`) and is registered as the resume it is. The prompt is recorded as Kangentic's own text, held messages it already carries are not pasted again, and a replay that queues again stamps its new record. When the agent's resume command cannot carry the message (a `typed` resume, or past the line's cap), preparation refuses with `owed-prompt-typed` and the record is kept for Resume, whose engine types it in.
   - **A queued start that still had a column message to type** (`owed_messages`, a slash command behind the task's prompt) has it typed at the recovered session, while the task is still in that column. A recovery that queues again keeps it on its new record. See [Resume](resume.md#a-queued-start-owes-the-messages-it-was-to-type).
   - **The size of the terminal** is the one recorded on the record it replaces (`last_pty_cols` / `last_pty_rows`, handed on as `restored_grid`). The registry is empty after a restart, so the grid kept in memory (see [Repaint-settled scrollback sampling](output-streaming.md#scrollback-replay)) cannot apply. Every resume used to come up at 120x30, and a phone that opened the task had to wait for a resize in the middle of the agent's start. A grid under 20 rows (the bottom panel's strip) is not restored. A Resume or a move after a restart does the same through `resolve_spawn_intent`.
8. **Reconcile.** Tasks in columns with `auto_spawn` that have no session in the registry get a fresh agent (user-paused tasks do not). Fresh rows are tagged with the column's `isolated_swimlane_id`. Five kinds of task are not started here:
   - **A task in a paused workflow** (`is_task_held_by_pause`). A paused workflow starts nothing by itself, and its Resume starts the agent. A task a person reopened out of Done is the exception: the reopen's pause leaves its agent working. The pass after a lost terminal host does not skip it, because the agents it brings back were running, and in a paused workflow a person had resumed those.
   - **A task a board path is working on.** A move, a resume or a start by the board registers a controller for its whole run (`task_move_controllers.rs`, `session_resume_controllers.rs`). Each can sit in an unlocked gap where the row is already in its new column with no session and no worktree yet. The pass skips such a task when it finds it, again under the task lock before it spawns, and again before a hand-off. On 2026-10-27 a pass ran while a workflow's moves were making their worktrees, and it started four agents with no prompt in the project root. Each move then found the session and skipped its own spawn, which a move now logs as a warning.
   - **A task whose worktree folder is gone, where Resume can make it again.** A fresh agent would land in the shared checkout, which is not the work the task asked for, so the pass registers a placeholder with `worktree-missing` and starts nothing. Resume makes the folder again from the branch.
   - **A task whose worktree folder on an SSH host is not its own.** The pass asks the host, registers a placeholder with `worktree-taken` unless the task moved or started while the host answered, and starts nothing. When the host cannot answer it starts nothing, and the host's first connection runs the pass again.
   - **A task that never had an agent** (no session record: a new task, or one a move to To Do reset). A fresh spawn would start it in whatever folder the row names, with no prompt. It goes to the board path instead (`start_first_agent`): its worktree first, then the column's enter automations and the task prompt, as the move into the column would have done. That finishes a move a quit cut short after its column commit.

   Three more rules for the last kind:
   - A `session_id` on the task that no record and no registry row backs is cleared under the task lock first. The board path starts no agent for a task that names a session, yet would still run the enter automations.
   - The hand-offs run one at a time after the pass's own spawns, and the pass waits for them. A read that fails while the pass sorts a task skips that task, not the pass. After a lost terminal host nothing is handed off, because every task there had a session.
   - When the column's enter automations already recorded a run on the task this visit (`has_enter_run_since`, counted from `visit_started_at`), the move reached its spawn and the agent failed to start. The task is left alone, or its automations would run again at every start. The run log is pruned to 200 rows per project at this same open, so `prune_to` keeps the newest enter run of each such task in its current column, until the task has a session record, moves on or is archived. It also keeps every run of a task whose workflow is still going or has been done for less than a day (`workflow_ids_keeping_runs`, task #952), since the newest 200 rows were a few hours of one overnight workflow.

The other projects run these passes in the background, once per core. They begin when the first project has its agents back, and after 5 s at the latest. 0.74.0 always waited the 5 s. A page that loads again or a window that opens again does not repeat them, because the core's sessions and boards outlive the window, and a second pass would only replay the recovery against live boards.

### When a launch has settled

Background work that starts processes waits for the launch to settle (`crates/main/startup/src/start/boot_settle.rs`). Before the signal existed each piece ran on its own fixed timer, and all of it landed on the seconds the resumed agents were starting in. A launch is settled once:

- the window has loaded,
- the open project's cold-open passes and the background run over the other projects have returned (`track_work`), and
- no agent has started for `BOOT_SETTLE_QUIET` (10 s), counted from each session's first `running` status and its first output,

and no sooner than `BOOT_SETTLE_FLOOR` (15 s) after the window loaded. `BOOT_SETTLE_CAP` (90 s) settles it whatever happened, so a recovery pass that hangs holds nothing back for good. One log line, `[BOOT] settled after N ms`, says which bound ended the wait. A quit drops the timers and the waiters, so nothing that waited starts while the app ends.

These wait on it: on macOS the App Nap check ([macOS](../../platforms/macos.md)), the agent inventory's read of the agents in use ([Agent inventory cache](../../integrations/agents/adapter-types.md#which-agents-a-build-starts-a-cli-for)) and the account usage startup pass ([Agent accounts](../../integrations/accounts.md)).

### Scoped passes

The same pipeline recovers what a crash of the [terminal host](#pty-host) takes down, scoped to
exactly those sessions: `recover_after_host_loss` passes the lost session ids, so step 3's
gather is filtered to them and step 2 orphans nothing. Without the scope, an agent that exited
non-zero on its own earlier in the run, or one suspended this run, would be woken with them.
Step 8 runs scoped too, to the lost sessions' tasks. A lost session with no `agent_session_id` yet
has nothing to resume (the interrupted-exited gather requires one), so its task starts a fresh
agent there, as it would at a start. Its lost row is still in the registry, exited, so in this pass
every row but the lost ones counts as the task having a session: a resumed session, a paused
placeholder that keeps its Resume, and a resume whose spawn failed, whose exited row a fresh agent
must not replace.

An update of an SSH host's program runs the pipeline scoped the same way, to the task agents it
suspended to swap the program (`resume_after_program_update`, see
[Updating the program](../../platforms/ssh-remote.md#updating-the-program)). For those records it
skips the `agent.autoResumeSessionsOnRestart` gate and a column's `auto_spawn` gate
(`resume_regardless`): Kangentic stopped those agents itself, and leaving one paused would stop work
nobody asked to stop. To Do and Done still get no agent. It runs no step 8.

Command Terminals recover after the task pass. An SSH Command Terminal has a local ownership
record with its exact terminal id. When the host confirms that terminal is alive, the core binds it
to its original slot again and leaves its opening message alone. Until then, the record holds the slot
and keeps host and local cleanup from removing the session. A disconnected host retries on reconnect.
Local Command Terminals use the conversation-based [restart pass](transient-sessions.md#restored-after-a-restart).

Both passes spawn each task under its lifecycle lock (`lock_task`), after reading the task again,
because their preparation waits for the shell and every agent's detection. A task is skipped when its
column changed or its `session_id` changed (a Reset clears it). A resume is also skipped when the
task gained a live session, its record is gone, or its record's status moved (a user's Resume retires
it). A fresh agent is also skipped when the task gained any session row (in the crash path, any row
but the lost ones), or when its worktree is no longer the one it was prepared in (a move to To Do and
back removes it). A resume skipped because the task moved into a custom column that starts no agent
keeps its record resumable with a placeholder, as step 6 does for a record it finds there: that move
had no session to suspend, so the card would otherwise offer no Resume until the next start. A resume
whose preparation failed is kept resumable (step 7) under the same lock and the same re-check, since
its preparation waited too: a record a Resume retired meanwhile is exited, and a write without the lock
would have taken it back to suspended under the live agent and cleared that agent's `session_id`.

## PTY host

Every terminal runs in the terminal host, so its output never crosses the core. The host is a process
of its own: the core starts its own program again with the word `terminals`
(`crates/app/src/terminal_host.rs`), and the host ends by itself when the core is gone. Only for an update it
waits for the next core. It has the
terminals, the parsed screen and scrollback, the backpressure, the raw transcripts and the agents'
output detectors. The session manager in the core talks to it with ordered commands, requests that are
matched by id, and ordered events (`crates/main/pty/host/src/protocol.rs`).

- **What the core keeps.** The session registry, the activity engine and every push to the page. It
  mirrors the alt-screen state and the buffer width from the host's events. It reads scrollback, the
  serialized frame, the phone's seed frame, raw scrollback, the output peek and diagnostics by
  request. The seed frame is the serialized frame with the parser offset it covers and the time its
  settle and serialize took.
- **Where output goes.** A window has a connection of its own to the host. It asks for a snapshot of a
  session, joins its terminal, and sends its keystrokes on the same connection (see
  [Input and echo path](output-streaming.md#input-and-echo-path)). The core gets `Tap` for the sessions
  a phone streams (`subscribe_data_tap`, counted, so a reader that needs raw output briefly
  subscribes for that long). Each piece carries its cumulative parser offset. For every other session it
  gets only a combined `OutputSeen` without the bytes.
- **A host crash.** The core first stops the process tree each terminal left behind, by pid
  (`stop_lost_pty_tree`). A closed console or a hangup usually ends the agent, but nothing guarantees it, and
  one still running would edit its worktree beside the session that resumes. Each terminal is then
  reported with exit code -2 (`PTY_HOST_LOST_EXIT_CODE`), so the session ends exactly as any exit ends
  it. The page and the desktop notifier fold those exits into one "Terminals restarted" notice. The core
  starts the host again at once, then after 1, 5 and 15 s. An open window waits for the new host and
  connects to it by itself. The core adds the host's SSH links back and sends the activity of each
  working remote session again, so the App Nap hold covers those agents too. The lost agent sessions resume (see
  [Scoped passes](#scoped-passes)).
- **After five crashes** the core gives up, and terminals stay unavailable until it starts again. 0.74.0
  ran the terminals in its main process then. The app does not, because a crash of a terminal would take
  the open databases with it.
- **Starting programs.** Most programs the core needs are started in the host too: the short ones whose
  output is read, the terminals the probes use, the agent CLIs' headless runs, scripts, shortcut commands,
  one-shot `ssh` and git. So is the process list of the background shell watcher. Starting a
  program can block its thread, on Windows above all.
  - A host crash fails a run that is still going. It is never run again, which would be a second paid answer,
    and the core stops the tree it left. At a quit both sides stop every run: the host in its
    shutdown, and the core by pid, since a host that runs out its exit wait may never read its stop.
  - A run started with `outlives_app` (a script, a run-script automation, a shortcut command) is the exception
    to both. A crash still fails the call that waited on a script, and that caller ends what the
    script left, since nothing reads it any more. A shortcut command is left running.
  - Each start happens on a worker thread of the host (`crates/main/pty/host/src/spawn/worker.rs`). In 0.74.0 a start
    once held the thread that flushes every terminal: `cli:spawn` held it 105 times in 20 hours, for
    16 to 291 ms each, and one git start under disk load for 454 ms. After three crashes of the worker the
    host starts programs on its own thread. Terminals are started there always.
- **Raw transcripts.** A second worker thread (`crates/main/pty/host/src/transcripts/worker.rs`) opens the project
  databases and writes the transcripts, so a locked or slow database never holds the host's thread. See
  [Transcript capture](output-streaming.md#transcript-capture).
- **Diagnostics for developers.** In a build with the tools for developers the host watches its own
  thread for stalls and answers three requests that any other build refuses: `devLagReport` (its stalls
  and slow spans), and `devArmRoundTripProbe` and `devReadRoundTripProbe` (the scroll-latency probe, see
  [Output streaming](output-streaming.md)). It also tells the core of each long stall, so the lag journal keeps
  them past a restart ([Dev diagnostics](../../contributing/dev-diagnostics.md)).
- **Task leftover reap.** The host scans for and stops what a task's agents left running
  (`reapTaggedProcesses`). It stops one reported process when the user asks (`stopReportedProcess`), and a process
  that holds a worktree, found by the pid and creation time a scan read
  (`stop_process_by_creation_time`). It answers which reported processes have ended
  (`checkReportedProcesses`, by pid and start time, never a scan). For a project's Stop script it answers what
  a task has running and whether anything outside its tree is connected, and signals nothing
  (`probeTaskProcesses`). `awaitAgentExit` answers, within a bound, once the agent a task's ended shell left
  running has exited (`crates/main/pty/host/src/processes/exited_root_wait.rs`), and a task reap waits for it before
  it scans. The tag it reads is `KANGENTIC_TASK_ID` in a process's environment. See
  [Process reaping](../worktrees/process-reaping.md).
