---
type: Reference
title: Shutdown
description: "What ends the core and what does not (closing the window ends nothing, but for a waiting update), the order of the clean-up: settings written, metrics flushed into each session's own record, records marked suspended, terminals ended with the young-session grace, the bounded wait for their exits, the 6 second failsafe, and how the agents work on while an update replaces the app."
tags: [sessions, shutdown, quit, pty-drain]
sources:
  - resource: crates/main/startup/src/quit/clean_up.rs
  - resource: crates/main/startup/src/quit/routes.rs
  - resource: crates/main/startup/src/quit/exit_drain.rs
  - resource: crates/main/startup/src/quit/sessions.rs
  - resource: crates/main/startup/src/quit/failsafe.rs
  - resource: crates/main/startup/src/quit.rs
    title: HARD_SHUTDOWN_DEADLINE and QuitCause
  - resource: crates/main/startup/src/program/end.rs
  - resource: crates/main/core/src/startup/quit.rs
  - resource: crates/main/core/src/startup/app_program.rs
    title: The end for an update
  - resource: crates/main/core/src/thread.rs
  - resource: crates/main/core/src/startup/system_events.rs
  - resource: crates/app/src/window/closes.rs
  - resource: crates/main/pty/sessions/src/manager/ending.rs
  - resource: crates/main/pty/host/src/shutdown_wait.rs
  - resource: crates/main/startup/src/relaunch.rs
  - resource: crates/main/db/repositories/src/sessions.rs
    title: resolve_own_session_record
  - resource: crates/main/core/src/pty/handover.rs
  - resource: crates/main/core/src/startup/update_proof.rs
  - resource: crates/main/pty/sessions/src/manager/handover.rs
  - resource: crates/main/pty/host/src/entry/apps.rs
  - resource: crates/main/pty/host/src/host_link/handover.rs
  - resource: crates/main/pty/sessions/src/reports/abandoned.rs
---
# Shutdown

## What ends the core

Closing the window ends nothing, but for the update in the table below. The window is a program of its own, and the core, the terminal host and the agents go on. The next start opens a window on the same core. In 0.74.0 closing the app ended the agents.

These end the core, and the agents on this computer with it. Only a restart into an update can leave them at work ([below](#agents-work-on-through-an-update)):

| What | How it reaches the core |
|---|---|
| The app's program started with the word `stop` | It sends the `StopCore` message (`stop_core()` in `crates/main/core/src/startup/start.rs`) |
| A restart the app asked for, such as after a setting that needs one | The window sends the same message, waits until the core has ended, and starts again |
| A preview that closes its window | The same message, from the window |
| An update that the app restarts for | The core ends the window first, because a window that finds its core gone starts another (`end_for_the_update()` in `app_program.rs`) |
| The window closes while an update waits for the end, and no agent or terminal runs or starts | The core ends, and on Windows and macOS the update is installed on the way out ([The update engine](../../releases/deployment.md#the-update-engine)). When macOS still unpacks the update, the core asks the same again once that is done |
| SIGINT, SIGTERM or SIGHUP on macOS and Linux | `end_on_a_signal()` in `crates/main/core/src/startup/app_program.rs`. On Windows the core hears no signal |
| Windows signs out or shuts down | The core hears `WM_ENDSESSION` through a hidden window of its own (`system_events.rs`), because it outlives the app's window |
| Linux shuts down | The core hears logind and holds the shutdown until it has ended |
| macOS shuts down | The window hears it and tells the core. macOS does not wait for the core |

Cmd+Q on macOS ends only the window's program. On Windows another program closes only the window too, for example `taskkill` without `/F`. Its close message can go to a hidden window. That of the window library passes it on to the app's window (`crates/app/src/window/closes.rs`), and the core's own ignores it.

Every route ends in `Program::before_quit()` or `Program::signal()` (`crates/main/startup/src/program/end.rs`). Both call `perform_shutdown()`, which does its work once: it sets the `ShutdownFlag`, starts the failsafe, records the exit, and runs `clean_up()`. That is one call that waits for nothing, apart from up to 2 s for the last change of a board's files. The records are written before a terminal ends. A row written after its terminal ended would say `exited`, and the next start would not take that agent back.

## The clean-up

`clean_up()` (`crates/main/startup/src/quit/clean_up.rs`):

1. Run the steps before the sessions, in the order of `BEFORE_THE_SESSIONS`. The first is `FlushProjectSettings`, which writes the project settings that are only in memory, so no later step can cost the user a setting they changed (see [Configuration cascade](../../settings/cascade.md)). The others stop timers, offscreen browsers, the agents' programs that run for one answer, and pending command injections. `AbortSpareWorktrees` stops any spare worktree build, whose init script runs outside every session, so ending the terminals does not reach it. The half-built spare it leaves is deleted by the next project open (see [The spare worktree](../worktrees/worktree-creation.md#the-spare-worktree)).
2. Write the launches it is about to end that had shown nothing for 15 s or more (`LAUNCH_ABANDON_MS`) to `abandoned-launches.json` (`record_abandoned_launches()`), while the rows still read `running`. The next start reads them. Each carries `quit_by`, what began the quit (`update`, `os` or `user`), from `QuitCause`. A shutdown of the system notes `os` just before it quits, and a signal reads `user`. The run record written at the exit keeps the same word (`crates/main/analytics/src/analytics/run_uptime.rs`), so a crash found at the next start can say who ended the run. See [Error reporting](../../telemetry/error-reporting.md).
3. List all in-memory sessions with `running` or `queued` status, by project.
4. For each such session whose OWN record is running, flush cost, tokens, duration, `tool_breakdown` and `compaction_count` to the database with `capture_session_metrics()`. See [Metrics at the end](#metrics-at-the-end).
5. Mark each running record `suspended` and settle each queued one. See [Records at the end](#records-at-the-end).
6. End the terminals with `SessionManager::kill_all(allow_grace)`. See [Ending the terminals](#ending-the-terminals). It also cleans up the session files and clears the in-memory session maps.
7. Tell the terminal host to shut down (`SessionManager::dispose()`).
8. Answer with the `PtyKillReport`: the process ids that can be looked for, the count of all terminals ended, and `deferred_count`, how many ride the grace timer. The host is counted too.

Every step runs through `run_step()`, which catches an error and a panic, logs `[SHUTDOWN] cleanup:step-failed <name>` and continues. In 0.74.0 a throwing step once aborted the whole clean-up and left every terminal alive, which held the app open until the failsafe.

The databases close after the wait for the terminals, when the core's thread has run what was registered with `at_the_end()` (`crates/main/core/src/thread.rs`). The core keeps its claim on the data folder until then, so no second core opens the same databases.

### Metrics at the end

The session's own record is looked up by the session's id, which is the record id, never the task's newest record. `capture_session_metrics()` writes to the `sessions` row and, when there is usage, to a `usage_history` row, so lifetime period totals survive any later deletion of the task. Without this step every clean end would lose the metrics of a session that had not yet checkpointed.

The end uses the numbers in memory only. The refinements that read a transcript run only on the exit, suspend and move paths, so a run ended this way keeps no per-tool `resultTokens` until the next run of its session starts and reads them from that run's own transcript window (see [Session tables](../../database/session-tables.md#sessions-table)). A timer of about 45 s runs the same capture for live sessions, so a kill of the app loses at most one interval.

Writing into the task's newest record instead could put one session's numbers on another session of the same task (a main and an isolated one), which the context bar's merged tool totals would then count twice. The suspend, the move to Done, the move into an `auto_spawn=false` column and the queued-to-running promotion read the session's own record the same way, through `resolve_own_session_record()` (`crates/main/db/repositories/src/sessions.rs`). They fall back to the task's newest only for a spawn whose record is not inserted yet. The Done move's git churn capture uses the same helper, and for a task with no live session it takes the task's newest record.

### Records at the end

A running record is marked `suspended`, with a `suspended_at` timestamp and `suspended_by = 'system'`, so the session can resume on the next start. Its task lets go of the session id.

- **On an SSH host** ([SSH hosts](../../platforms/ssh-remote.md)) the record stays `running`, with its task still pointing at it. The quit leaves that agent running on the host, and the next start asks the host and takes it back (`crates/main/remote/hosts/src/sessions/rejoin_sessions.rs`, [crash recovery](crash-recovery.md)). Marked suspended here, that start would resume a second agent beside the live one.
- **A fresh launch whose CLI never ran** (`SessionManager::agent_never_ran()`: it minted its id and shows no sign its agent started) is also marked `agent_never_ran_at`. The next start then starts it fresh, in place of resuming a conversation no CLI wrote (see [Resume](resume.md)).
- **A queued record** is settled by `SessionRows::settle_queued()` (`crates/main/transition-engine/engine/src/sessions/session_lifecycle.rs`), which reads what the record is off its row and never off the session.
  - A queued resume (an `agent_session_id` with no `agent_never_ran_at` mark) is marked `suspended`, because the record it resumed was retired when it queued. This one is the only record left that says how to get back to the conversation.
  - A queued fresh start (its minted id carries the mark) is marked `suspended` too, with its id, its mark and its `prompt` kept. The next start reads the mark as `never-started` and starts it fresh on that prompt. Marked `exited`, a clean quit used to start it with nothing to do.
  - A queued record with no `agent_session_id` is marked `exited`.
  - The column's message rode only the queued command, so the record keeps the column it owes it in (`prompt_owed_swimlane_id`, written when it queued). The next start opens the resume on the record's `prompt` while the task is still there (#1235). A message the queued start was still to type stays in `owed_messages`, and the next start types it.

## Ending the terminals

`SessionShutdown::end_all()` (`crates/main/startup/src/quit/sessions.rs`) goes through every session:

- An agent that is typed into gets its exit sequence, and its terminal ends right away.
- A session whose console close is graceful (Claude on Windows and Linux) is closed at once with nothing typed, at any age.
- A YOUNG typed-into session (see the [`kill()` grace](suspend-and-cleanup.md#sessionmanagerkill-and-the-young-session-grace)) is parked on the 1500 ms timer of the deferred kills when `allow_grace` is set. Only a route that waits for the exits sets it, so never the end of a Windows session or a signal. Those end every parked terminal at once.
- A session on an SSH host is left as it is. Nothing is signalled, typed into, counted or waited for, and its input is not sealed: the host keeps a seal, and the rejoined agent would then take no keystrokes. The session's folder here is kept, because the rejoin reads its status, events and hook files.

`kill_all()` also ends the ready shells of the Command Terminal, and adds the terminal host's own process id to the report. A session ended just before the quit and a spawn still on its way have an exit to land in the host and no row to count, so the host itself has to be waited for.

The host then waits for every terminal's exit and for the transcript thread's last write (`wait_to_exit()` in `crates/main/pty/host/src/shutdown_wait.rs`), and exits by itself. It gets the deadline of the wait below less 200 ms.

## The wait for the exits

When the report names anything, which a live terminal host always is, `BeforeQuit` holds the end and runs `drain_pty_exits()` (`crates/main/startup/src/quit/exit_drain.rs`):

- It looks at the ended process ids every 25 ms until all are gone, and then takes four more looks (100 ms).
- It gives up after 1500 ms, plus the 1500 ms grace when `deferred_count` is above zero, since a deferred kill lands exactly at the grace.
- A terminal whose process id nobody knows cannot be looked for. The wait then takes 16 more looks (400 ms) instead of four. The count, not just the list of ids, starts the wait: an empty list must never read as "no terminal was ended" when one was ended and could not be named.

It logs `[SHUTDOWN] pty-drain:start n=<looked for> blind=<not looked for>` (with ` deferred=<n>` when a kill rides the grace timer) and `pty-drain:done <ms>` or `pty-drain:timeout <ms> lingering=<pids> blind=<n>`. In 0.74.0 this wait kept a late exit callback from crashing Node's teardown. The app keeps it because the host needs that moment to see its last terminal exit and to write the last transcripts.

Every route that skips the wait says so:

- `pty-drain:skip reason=no-pty-killed` for an empty report, which means no host and no terminal ended.
- `pty-drain:skip reason=os-initiated-shutdown` when a Windows session ends. Windows waits for nobody, so the clean-up runs within the event and gives no grace. The core holds Windows up for at most 5 s.

A signal runs the same clean-up through `exit_on_signal()` with no grace, so its deadline is 1500 ms, and then the core ends. A shutdown on macOS or Linux runs the clean-up with the grace, and the quit that follows waits normally. It logs `pty-drain:note cleanup-ran-earlier` first, since the clean-up already ran.

## The failsafe

`start_hard_failsafe()` ends the core by force 6 seconds after the end began (`HARD_SHUTDOWN_DEADLINE`). On Windows it ends the core's whole process tree. On macOS and Linux it sends SIGKILL to the core's process group, and to the core itself when it leads no group. It records the exit as a failsafe exit first.

## Agents work on through an update

When the user presses Restart to update, or the wait behind that button ends, the agents of tasks on this computer go on while the app is replaced. 0.74.0 ended them and resumed them.

**What stays.** An agent of a task that runs, has shown its first output and has a record. Everything else ends as at any other end: a Command Terminal, a shell, a Design agent, a workflow's own agent, a queued or hidden one, and an agent inside WSL. Agents on an SSH host go on there anyway.

**The version that ends:**

1. It asks the host to hold still (`begin_leaving()` in `crates/main/pty/sessions/src/manager/handover.rs`), reads the hook files of each such agent to the end of the last whole line, and lets go of it. From then on no key and no ending reaches it.
2. It runs the whole clean-up above for the rest. The records of the agents that stay are written `suspended` too. So whatever happens next, the following start can resume them.
3. Last of all it leaves a note with the host (`LeavesAgents::leave`): the address and the token of the tool server, and for each session its start, how far its files were read, and the state of its activity. The note lies in the memory of the host alone, and nothing writes it into a file or a log.

**The host** waits three minutes at most (`NEXT_VERSION_COMES_WITHIN`) and keeps what the agents print and how they end, up to 64 MiB. When the time or the room is over, it ends the agents in order by itself. It waits only when it was given a note. After a quit, a crash, a shutdown or an uninstall it ends with the core, as ever.

**The version that comes** asks for a waiting host before it can start an agent (`Earlier::find`). It opens the tool server at the old address with the old token, takes each session over under its old id, sets its record to `running` again, and reads the hook files from where the earlier version stopped. So a turn that ended meanwhile ends once, with its automations. All of that is over before the core answers its first message. An agent that calls a tool while no app runs gets an error from its own client, and has to call again.

**No agent runs twice.** An agent is started only through a host, and a data folder has one host at a time. Until a session is taken over, `SessionManager` refuses each start for its task.

**When a step fails it goes as before this:** the agents end in order and are resumed. That is so when the host's messages have another number (`HANDOVER_NUMBER`), when nobody came in time, when another program has the port of the tool server, when the note cannot be read, and when the host is gone. A new core that crashes right after it took the agents over ends them with it, like any crash.

**On Windows** the installer ends each program in the app's folder. So there the host runs from `terminal-host/<build>/` in the data folder, with the console library beside it, and the hooks of the agents run from `agent-hooks/` (`crates/main/core/src/startup/update_proof.rs`). Both are copied once for each version, before the services start. Until the copy of a new version is there, no host starts, and what a page tells it waits (`UtilityHostTransport::hold()`). An old host's folder goes at a later start, when nothing runs from it. The first run ever has no such hook program at its start, so an update at its end resumes the agents. The uninstaller removes both folders.

**On macOS** the script that swaps the bundles waits for every program of the app but the host.

## After it

Sessions are resumable on the next start via `--resume <agent_session_id>` from the saved record. A mature session gives up the graceful time after its exit sequence, which keeps the end short and leaves no process behind. A young session of an agent that is typed into keeps its 1500 ms, because the timer runs inside a wait the end already takes.
