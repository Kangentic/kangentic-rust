---
type: Reference
title: Resume
description: Why Resume is refused for To Do, Done and archived tasks, resume on open and on the owner's move for an idle-paused task, the never-started, expired and unknown verdicts of the check before a resume, with the expired-conversation recap, the return recap a main conversation gets after an isolated column's session, who resumed a session (resumed_by), fork id reconcile, plan-exit continuation, auto_command escalation, and restore progress labels.
tags: [sessions, resume, expired-conversation, recap, return-recap]
sources:
  - resource: crates/main/transition-engine/engine/src/resume/resume_conversation_guard.rs
  - resource: crates/main/transition-engine/engine/src/resume/resume_id_reconcile.rs
  - resource: crates/main/transition-engine/engine/src/resume/expired_recap_sources.rs
  - resource: crates/main/agent/launch/src/prompt/recap.rs
  - resource: crates/main/agent/adapters/claude/sessions/src/claude/conversation_gone.rs
  - resource: crates/main/agent/adapters/claude/sessions/src/claude/resume_transcript.rs
    title: the two report-only facts about a transcript on disk
  - resource: crates/main/agent/launch/src/folders.rs
  - resource: crates/main/ipc/task-lifecycle/src/projects/pending_conversation_expired.rs
  - resource: crates/main/ipc/task-lifecycle/src/agents/resume_miss.rs
  - resource: crates/main/ipc/task-handlers/src/sessions/session_resume.rs
  - resource: crates/main/ipc/task-handlers/src/sessions/session_transcript_path.rs
    title: the two writers of the row's transcript path
  - resource: crates/main/ipc/task-handlers/src/sessions/session_resume_on_open.rs
  - resource: crates/main/ipc/task-lifecycle/src/agents/idle_pause_lift.rs
    title: whether the owner's open or move lifts an idle pause
  - resource: crates/renderer/window-manager/src/persistence/restore_workspace.rs
    title: a switch back to a project resumes the tasks whose windows it restores
  - resource: crates/main/activity-engine/tracking/src/session_telemetry.rs
    title: the idle sweep skips an open task and starts its wait over
  - resource: crates/main/pty/sessions/src/manager.rs
    title: is_task_open and set_task_window_lookup
  - resource: crates/main/task-detail/src/left_open.rs
    title: a window left open in a backgrounded project's saved layout counts as open
  - resource: crates/main/startup/src/program/window.rs
    title: when the agents of the other projects come back after a start
  - resource: crates/shared/domain/src/sessions/resume.rs
  - resource: crates/main/ipc/handlers/src/sessions/session_reconcile.rs
  - resource: crates/main/transition-engine/engine/src/spawn/spawn_progress.rs
  - resource: crates/main/automations/src/turn_end/recap.rs
  - resource: crates/main/ipc/task-lifecycle/src/agents/idle_restart.rs
    title: an idle settings restart keeps a recap's waiting message
  - resource: crates/main/transition-engine/engine/src/resume/resume_prompt_delivery.rs
  - resource: crates/main/transition-engine/engine/src/resume/return_recap.rs
  - resource: crates/main/automations/src/turn_end/carried.rs
    title: the turn a restart cut off, carried by startup recovery
  - resource: crates/main/db/repositories/src/sessions.rs
    title: mark_agent_never_ran, the never-ran mark's freshness rule
  - resource: crates/main/transition-engine/engine/src/sessions/session_lifecycle.rs
    title: a queued record's promotion takes the never-ran mark off
  - resource: crates/main/transition-engine/engine/src/messages/owed_messages.rs
    title: the messages a queued start still has to type
  - resource: crates/main/ipc/task-lifecycle/src/messages/owed_message_delivery.rs
    title: keeps them on the record, and types them at the next session
---
# Resume

A resumed agent comes back idle and reports no turn end, so `SessionManager` announces the resume
itself. Every task session spawned with `resuming: true` and reaching `running` (a Resume, a
workflow's Resume, launch recovery, recovery after a crash of the terminal host) emits
`'session-resumed'` with the session, task and project ids, the conversation it resumed, and its
work serial as it came back. A resume begins no turn, so the payload carries neither a turn start
nor a transcript anchor. The turn-end runner uses it to give a workflow task the step check a Pause
or a quit cut short (see [On agent turn end](../automations/triggers.md#on-agent-turn-end), "A
resume catches up the workflow step"). The payload also says who resumed the session (`resumed_by`,
a `SessionResumer`), from `SpawnSessionInput::resumed_by`. A person's resume is `'user'`, the
default. Startup recovery, which also brings agents back after the terminal host was lost
(`resume_suspended_sessions`), passes `'recovery'`. A `running` record on an SSH host that the pass
keeps holds its whole task: no other record of that task is resumed in that pass (see [Crash
recovery](crash-recovery.md), step 2). Workflow recovery reads `resumed_by`: an agent Kangentic
restarted lost the background commands it started, so its recovery starts over at once (see
[Workflow engine](../workflows/workflow-engine.md)). Startup recovery also carries the turn the
restart cut off. The old record's `open_turn` (where its last turn began, kept until a turn end
takes it) is copied to the new record's `carried_owner_turn` and cleared on the old one
(`carry_interrupted_turn`, `crates/main/automations/src/turn_end/carried.rs`). A resume that ran no
turn hands on what it carried: the old record's own `carried_owner_turn` wins, since it began
earlier, and the old record's id is appended to its `record_ids`. A carried turn from another
conversation than the old record's `open_turn` gives way to it: that record started fresh, and no
later read can use the earlier conversation's position. The new session's first turn end then reads
the owner's message from there, so a sign-off typed just before a restart still moves the card.
Nothing moves at the resume itself (see [On agent turn
end](../automations/triggers.md#on-agent-turn-end), "A turn a restart cut off keeps the owner's
message"). A person's Resume carries nothing. A fresh spawn's first turn is carried too: its
position is byte 0 with `opens_conversation`, which survives the carry, so the read still leaves the
opening prompt out (kangentic.com #173). The spawn's caller writes that position once the new record
exists (`reannounce_open_turn`). A transient session emits none.

Agents run on when the window closes, so startup recovery is for a start of the core: after an
update, a restart or a shutdown of the computer. The open project's agents come back first. Those of
the other projects follow once the open project has its own, 5 s after the page loaded at the latest
(`activate_all_projects_soon`, `crates/main/startup/src/program/window.rs`). 0.74.0 always waited
the 5 s.

Turn ends themselves arrive as `'turn-ended'`, or as `'turn-ended-held'` when the agent's Stop is
held by background work (a running workflow task's step and a plain idle resume's held messages both
act on it), both separate events from `'activity'`; see [Activity event
types](../activity/event-types.md#turn-ends-onturnended).

## A queued resume owes its column's message

A task that arrives in a column at its agent limit suspends its agent, and the move queues a resume
whose command carries the column's message. That command is the only place the message lives, so the
engine stamps the queued record with the column (`prompt_owed_swimlane_id`) and the promotion takes
the stamp off once the command runs. A quit, a Pause or a move settles the record suspended with the
stamp kept, and a crash leaves it orphaned with the stamp kept. While the task is still in that
column (`owed_queued_prompt_of`, `crates/main/transition-engine/engine/src/messages/owed_queued_prompt.rs`),
the next start opens on the record's own `prompt`, never the lineage's (`owed_prompt_of`):

- Startup recovery resumes the conversation with it on the command line, or keeps the record for
  Resume when the resume command cannot carry it ([Crash recovery](crash-recovery.md)).
- The Resume button leads with it, with no template, as it does for a `launch_failed_at` record. A
  command the person chose from the Commands menu leads instead, and the owed message is dropped.
- Opening the task (`PlainResume`) declines, so the card keeps its Resume button and the record
  keeps the message.

A task in another column owes nothing: the message was for the column it left. Before #1235 a quit
while the resume waited brought the agent back at a quiet prompt with no turn, and no turn-end row
moved the card. The enter row that put the message on the queued command reads "Queued. It goes with
the agent, which starts when the column has room." in the run log (`QUEUED_WITH_THE_AGENT`), not
`Sent`.

## A queued start owes the messages it was to type

A task's first agent opens on the task's prompt, and a column's slash command cannot follow that on
one command line. So the command is typed once the agent is up. While the agent is queued behind the
column's limit, only the in-memory `TerminalSubmitScheduler` held that command, so a Pause then a
Resume, or a quit, lost it. Now the queued record keeps it too, in `owed_messages`
(`crates/main/transition-engine/engine/src/messages/owed_messages.rs`): the column it is for, and each
message with its mode and its run log row. Held messages are left out, since they have rows of their
own.

`OwedMessages::owe_while_queued` (`crates/main/ipc/task-lifecycle/src/messages/owed_message_delivery.rs`) writes it
when the message is sent, and the promotion clears it (`clear_queued_marks`). A Pause, a quit and a
crash leave it. While the task is still in that column (`owed_messages_of`):

- The Resume button and startup recovery type the messages at the new session, after its opening
  (`OwedMessages::deliver`). A start that queues again owes them on its new record.
- A command the person chose from the Commands menu takes their place.
- Opening the task declines, as it does for an owed prompt.
- The recap of an expired conversation withholds them, as it withholds a column's message.

The Pause ends the scheduled delivery with nothing typed. That report is dropped while the record
still owes the message (`is_still_owed`), so no "Command didn't run" toast appears for a command that
Resume will send. A delivery that ends any other way is reported.

## Resume on open

A person opening a task the idle timeout paused resumes it at once, with no click and no settle
delay (`ResumesOnOpen::resume`, `crates/main/ipc/task-handlers/src/sessions/session_resume_on_open.rs`). The
idle timeout is on by default because of this: a pause costs the user nothing. Flicking across cards
starts each idle-paused one. That was accepted: a plain resume spends no tokens, a full column
queues it, and the agent idles out again on the normal clock, which a spawn seeds from its start.

**What counts as opening.** Every click that opens a task passes `set_detail_task_id`, and it sends
the message `resume_on_open` unless the open is an agent's or the edit form's. The Agent Monitor's
own open, `request_monitor_detail`, calls it too. A project switch writes `detail_task_id` directly
and a workspace restore rebuilds windows directly, so neither sends it. That is why the call is
there: neither of the two starts an agent. A task a notification click
or a Monitor row parked across the switch opens through `set_detail_task_id`
(`use_project_switch_effect`).

A switch back to a project asks on its own, once the saved layout is restored:
`resume_restored_tasks` (`crates/renderer/window-manager/src/persistence/restore_workspace.rs`)
calls `resume_on_open` for each task window it brought back. A window left open in a project nobody
is looking at still counts as open (below), so the sweep does not pause its agent meanwhile. The ask
is for a pause that stands anyway, such as one carried across a restart. The launch restore never
asks, since a restart lifts no pause.

A pause that lands on a window already open asks nothing, and the sweep makes no such pause. Until
#1191 it did, and a level check ("focused and paused") was ruled out because it would resume, idle
and pause in a loop all night (#1041). With the open window exempt there is nothing to loop.

**What the core requires.** The page reads `Session::suspended_by`, which mirrors the record's
`suspended_by`, only to word the pause: "Paused while idle" on the card, and a line under the
window's Resume button (a held pause says it stays paused until resumed). It still asks on every
open, because only the core knows the other conditions below. One read (`is_plain_idle_resume`) runs
unlocked first, where most opens end with no log line, and again under the task lock in both of
`SessionResumes::resume`'s locked phases, through its `PlainResume` option:

- No refusal from `resume_block_reason_for_task`.
- The latest record is `suspended` with `suspended_by = 'auto'`, so a user's Pause stays paused.
- No `launch_failed_at`: that launch still owes its prompt.
- The task has not entered a column since the pause: the column's message is a paid turn.
- The task's workflow is not paused, and is readable. A member the idle timeout paused first never
  reached the workflow's Pause, so its record still reads `auto`.
- No workflow recovery is armed or running, the same check the idle pause makes.

The record, launch, workflow and recovery checks are `is_liftable_idle_pause`
(`crates/main/ipc/task-lifecycle/src/agents/idle_pause_lift.rs`), which the owner's move shares (below). The
column check is the open's own, because a move IS the entry.

**The owner's move resumes it too.** A move into a column that starts an agent ends an idle pause
when the owner made it: a drag or a phone move (`is_move_by_a_person`), or an agent's
`kangentic_move_task` the owner asked for (`owner_requested`): any Command Terminal's move, one from
a client outside Kangentic, or one in a turn the owner started. The same flag is written to the move
row's `owner_requested`. Priority 4 of `TaskMover::move_task` keeps its spawn plan, and Phase 3
calls `AgentSpawns::spawn` with `lifts_idle_pause`, which asks `is_liftable_idle_pause` again under
the lock. The start is the move's: the column's session strategy, its message and its whole enter
group, with held messages in the opening message. It costs the turn a running agent would get from
the same move. When the re-check declines (a workflow paused or a recovery armed during the move's
worktree phase), `AgentSpawns::spawn` runs the enter group with `agent_paused`, as the move's held
branch would have. A move the board made (a Move to column row, a plan approval's auto-move, a
workflow step, an agent's move in a turn the board started) keeps the pause, and so does a restart,
since `HELD_PAUSE_SOURCES` still lists `'auto'`.

A resume already in flight wins (`ResumesInFlight::is_in_flight`), since `SessionResumes::resume`
cancels whatever is in flight and that could be a Resume carrying a prompt, a workflow's Resume, or
the launch retry.

**It never sends a message.** `PlainResume` claims no held messages, and passes `resume_only`, so the
engine declines (`SpawnOutcome::declined`) a start that is not a resume: no id to resume, an agent
changed while paused, or a `never-started` or `expired` verdict. The record stays `suspended`, and
the card keeps its Resume button after a brief "Resuming" label. The engine can only decline after
the git phase and the CLI checks, so `ResumesOnOpen::resume` remembers the record in memory and later
opens of the card end at the first read. Held messages wait for the agent to end a turn
(`defer_until_turn_end`): the flush that follows any other start would paste them and spend a paid
turn. The mark clears on the agent's own Stop, `'turn-ended'` or a turn end held by background
shells (`'turn-ended-held'`, whose paste accepts the held turn), and never on an activity edge: Claude
reloads its context on a resume with no hook, the status heartbeat reads that as thinking, and a
watchdog idles it with no turn run. If no turn ends they stay held for the next start, which is also
where an agent that reports no Stop leaves them. A task in a running workflow is the one way a turn
can still follow: its resume announces `'session-resumed'` like any other, so the turn-end runner
catches the workflow step up, and recovery may nudge the agent.

**Failures.** A refusal is quiet, and a resume that fails after it started raises the spawn-blocked
notice through `on_failed`, since nobody awaits it. The launch carries the start path `open`, so returns
can be counted.

**From a phone.** A paired phone opening the task (a push tap, a card tap) reaches the same function
through `start-session` with `trigger: 'open'` (`SessionStarts::open`, protocol 0.28.0), with the
start path `phone_open`. `ResumesOnOpen::resume` reports what it did, `not-eligible`, `live` or
`starting`, through `on_decided` as soon as it knows, before the git phase, so the phone's verb
answers inside its budget. The desktop's own open ignores the outcome. See [Capability
verbs](../../integrations/mobile-bridge/capability-verbs.md).

**What the sweep leaves running.** An agent whose task is open is never paused for being idle
(`SessionManager::is_task_open`). Open is a task window in any window of the app (the board's, the
Agent Monitor's, the detached Monitor's), read from the core's `DetailOwnerRegistry` through
`set_task_window_lookup`, or the task's screen on a paired phone (`MobileTerminals`). A Design agent
counts as open while the task it draws for is. A window the user closed and one kept only for its
Browser pane are not in that registry. A Monitor window counts while the Monitor is closed, because
it is still there when the Monitor reopens. The bottom panel does not count: it picks a tab by
itself. The focused-session set was not used, because it drops a window hidden by the Backlog view
and includes that tab.

When the app's window closes, the core goes on and the registry forgets the page's task windows (`page_event` with
`PageEvent::Closed` in `crates/main/ipc/handlers/src/tasks/task_detail_ownership.rs`). The project that was in front
stays the open one for the core, so its layout is not read either, and its idle agents pause after the timeout.

A window left open in a project the owner switched away from counts too. The project in front is
counted from the registry. Closing the task's window is how the owner lets an agent sleep. Such a window is
off screen and out of the registry, which is what lets the Agent Monitor open that task meanwhile,
so the core reads it from the layout the page saved for that project as the owner switched away
(`AppConfig::workspace_by_project`, `is_task_left_open_in_background` in
`crates/main/task-detail/src/left_open.rs`). The core holds the last layout the page sent in
`ConfigManager`'s cache and reads it from disk at boot, so the answer is there before the first
sweep after a restart. The project in front (`current_project_id`) is never read from its layout:
its windows are live in the registry, and its saved layout lags a close by the save's debounce. A
Browser pane window kept across the switch is in the layout, saved before it was retained. A window
closed while its pane was live (parked) is not. The sweep asks only about a task with a running
session, so a layout entry for a task that left its column for To Do or Done, or was deleted, is
never read. Nothing rewrites a backgrounded project's layout, so a task moved back into an agent
column while the owner is away counts as open again. That matches the screen: switching back
restores its window. Hiding a project pauses its sessions, and deleting one ends them. The reason
for all this is the sidebar's "waiting on you" count. A paused agent drops out of it. Counting
idle-paused tasks too was rejected, because it counts every task the timer paused and not only the
ones the owner left open.

The sweep asks (`check_idle_timeouts`), and so does the pause's `still_eligible` under the task lock,
for a window opened while the pause waited. The wait starts over when the task closes. The sweep
stamps each idle session it sees open and counts from one sweep after the last stamp, so the pause
comes between the whole timeout and about two minutes past it, never early. It is a sample and not
a close event, so a window and a phone need no events of their own and a reload or a handover
opens no gap. The engine's `idle_timestamp` and `needs_user_since` stay as they are, so the card still
shows how long the agent has waited. A window opened and closed between two sweeps is not seen. A
window left open overnight keeps its agent running, and the project's Stop script, which follows an
idle pause, does not run for it. That agent also keeps its place under `agent.maxConcurrentSessions`,
so a full limit queues new starts behind it until the owner closes the window.

With the timeout on by default, the idle pause also waits while
`open_work` lists a background shell. The activity engine reclaims a shell the watcher cannot
confirm at the five-minute cap, so a long build can read idle, and a pause ends it. A service the
agent marked never opens there, so a task that only left a dev server running still pauses. An agent
that cannot resume (`resume_prompt_delivery` is `no-resume`) is exempt from the sweep
(`is_idle_timeout_exempt`), because a pause would end its conversation for good. An agent stopped at its
account's usage limit is not paused while it waits for an account to free (`is_waiting_at_limit`). A
pause would end the session the continuation is about to continue. See
[Agent accounts](../../integrations/accounts.md#at-a-usage-limit).

## Where resume is refused

`SESSION_RESUME` (the task detail's Pause/Resume toggle and the card menu's Resume session row)
restarts a suspended session **in place**, in the task's current column. Its body is
`SessionResumes::resume` (`crates/main/ipc/task-handlers/src/sessions/session_resume.rs`), which the phone's
`start-session` verb also calls for a paused task, so a phone Resume is the same resume: it cancels
a resume already in flight for the task, labels the task "Resuming session...", resumes the
conversation idle, and runs no enter automations or column message. The exception is a task that
entered its column after it was paused (its current visit's `task_moves.at` is later than the
record's `suspended_at`) in a column that starts an agent. A move starts no paused agent, so that
entry ran only its rows that need no agent. The owner's move of an idle-paused task is the
exception, described above. The Resume then calls `AgentSpawns::spawn` with `resumes_entry` instead
of the engine: the column's own strategy (a fresh conversation in an always-new column) and its
enter rows that need the agent. An entry out of Done, a drag back or an unarchive, is a recovery
move, which sends the agent nothing, so that start passes `suppress_auto_command` too. A drag out of
Done does not stop at the paused branch: Done removed the worktree, so the move restores it, as an
unarchive does. The read-stream feed tells the phone when that promise holds (`resumable`, see [Data
feeds](../../integrations/mobile-bridge/data-feeds.md)). It is refused for three states, resolved by
one shared rule (`session_toggle_offer` in `crates/shared/domain/src/sessions/resume.rs`, over
`resume_block_reason_for_task`) that the core's handler, the task detail, the card menu row, and the
phone's `SessionStarts::start` (`crates/main/ipc/task-handlers/src/sessions/session_start.rs`, the
`start-session` verb) all read, and whose role set startup recovery shares:

| State | Why |
|---|---|
| Lane role `todo` | A To Do card has not started; its detail opens straight into the edit form |
| Lane role `done` | The task is complete. The route back is to move it OUT of Done |
| `archived_at` set | Same, for a task archived without a live Done-role lane |

Resuming a completed task in place would recreate the worktree the move to Done had just deleted
and leave the task archived AND running at once, with no board card to show for it. The supported
route is the recovery move below, which unarchives first and then spawns through the normal
start, so the refusal never applies to it. The core's guard is the contract; the task
detail hides the control so it is never offered. Pausing a session that is genuinely live is NOT
refused in any of those states, so a stray agent can still be stopped from the window showing it.

The guard runs three times. `SessionResumes::refusal_before_lock` reads the task row before the
resume cancels anything or queues on the task lock, and refuses at once. A move to Done holds that
lock through its suspend, reap and worktree removal (17 s on a project with a large `node_modules`),
so a refusal that waited for the lock reached the user only after all of it. A task with a live
session passes that read, because Phase 1's self-heal hands its PTY back even on an archived task.
Phase 1 and Phase 3 still check under the lock, which catches a move that commits after the read.
`SessionStarts::start` runs the same read before its own lock, inside the phone's 10 s budget.

The task detail's gate is only as fresh as the page's board. Every move whose card the page did not
move itself (an agent's `kangentic_move_task`, a plan exit, a phone, an automation, a workflow)
sends a quiet board reload at its commit point. Before that, an agent's move of its own task to Done
reached the board only once the move settled: the card stayed in its old column, unarchived, while
its paused session offered a Resume that the core refused. A move from the detached Agent Monitor
sends `task:changedInOtherWindow` at its commit point too. The in-app Monitor covers the board while
it is open and reloads it as it closes, since its own moves resync the board only when they settle.

## A resume the CLI cannot serve starts fresh instead

Two cases spawn `--resume <id>` for a conversation the CLI cannot find. It answers "No conversation
found with session ID" and exits, and the user is left on a bare shell with the record still
reading `running` (the shell PTY outlives the CLI).

- **The conversation never started.** Kangentic pre-specifies `--session-id` for Claude and
  persists it on the session record AT SPAWN TIME, while the CLI writes its transcript on the first
  turn. The recovery move out of Done spawns command-free, and moving the task back before typing
  suspends a record with nothing behind it. Reachable in seconds of ordinary use.
- **The agent deleted it.** Claude Code deletes transcripts older than its `cleanupPeriodDays` (30
  by default), so any task idle that long hits this on its next resume.

`assess_resume_conversation_with_evidence`
(`crates/main/transition-engine/engine/src/resume/resume_conversation_guard.rs`) decides before the spawn,
on both ways to start an agent (`AgentStarts::start_agent` and `prepare_agent_spawn`), and answers
`{ verdict, evidence }`: the verdict is `never-started`, `expired`, or `unknown`, and the evidence
is a summary of what the check read, in fixed values (`ResumeEvidenceSummary`). A spawn that still
resumes carries the summary as `resume_evidence`, and a launch report for it sends the `resume_*`
tags ([Error reporting](../../telemetry/error-reporting.md)). For a transcript on disk the summary
also holds what the adapter says of it (`describe_resume_transcript`): whether it is in the folder
the CLI's resume from this cwd reads, and whether it holds any message. Both are for the report
alone. The folder is one Kangentic computes, so it never decides a resume (#255). The check runs
AFTER the resume-time id reconcile, so it checks the id actually being resumed, and on the board
path after the cwd migration too, so it finds a migrated file where it now is (startup recovery
migrates nothing). Both build the lineage below with one helper, `resolve_resume_lineage`.

The evidence is per record of the conversation's lineage (the retiring record, then every record
sharing the reconciled `agent_session_id`, newest first), from three agent-written sources:

| Source | Transcript path | Turns |
|---|---|---|
| the session row | `sessions.transcript_path`, written from the status line when it changes, filled from the SessionStart hook when the row has none, and set at insert to the path its agent had already reported, else inherited from the same conversation's newest row | token or cost totals above zero prove turns; zero proves nothing |
| `status.json` | the status line's `transcript_path`, when its `session_id` is the resumed id (another process with the same `--settings`, such as a background daemon's spare, can write it last) | tokens or cost |
| `events.jsonl` | `transcript_path` inside the SessionStart hook payload | any event beyond `session_start` / `session_end` |

The row exists because a quit or a removal deletes the session folder (`detach_and_delete`), which
left most old conversations with no evidence at all. The SessionStart hook exists because the
status line only runs once the TUI is up, so a CLI killed in its first second leaves no status.

The row takes its path from both reports. The status line was its only source, and nothing makes
that line run before a session ends. Rows of sessions that never took a turn reached a restart with
no path, and after the quit nothing the agent reported was left (Sentry DESKTOP-2M and DESKTOP-2J,
the `resume_transcript=not_reported` events, 3 of 6 tagged, on Claude Code 2.1.322 to 2.1.326).
Why the status line wrote nothing on those installs is not established: measured on Claude Code
2.1.327 on Windows, with the `refreshInterval` Kangentic sets, it ran 46 ms after the SessionStart
hook of a session nobody opened. The hook fires at session start and names the same file, so the
session manager announces it (`'transcript-path'`) and `TranscriptPaths::persist_from_hook`
(`crates/main/ipc/task-handlers/src/sessions/session_transcript_path.rs`) fills the row:

- It only fills an empty path (`fill_transcript_path`). The status line stays the
  authority and overwrites. A resumed row starts with the path its conversation's newest row
  holds, which can sit outside the folder the new cwd maps to, and the hook never replaces it.
- A hook that names another conversation is ignored. Every process started with the session's
  `--settings` fires SessionStart, and Claude Code's background daemon runs an empty spare.
- A Command Terminal and a workflow's own agent have no row. A session on an SSH host keeps none
  either: its hook payload is the host's word, and the check reads no file here for a host (below).
- An early agent's hook fires while it is hidden, before its record exists. That record takes the
  path at insert: `commit_session_record` asks `SessionManager::agent_reported_transcript_path`.
- Only an adapter whose `parse_session_start` reports a `transcript_path` takes part, which is Claude.

- **`never-started`** needs no turns anywhere in the lineage and one of four things:
  - The agent's own report (status or hook) says nothing happened, and the path it names fails
    with ENOENT.
  - A launch check marked the record (`launch_failed_at`).
  - The record that minted the resumed id, the oldest of the lineage holding it, is marked
    `agent_never_ran_at`: its fresh launch ended, or still waits queued, with its CLI never run,
    or ended with its agent never seen and no transcript of it found.
  - No report is left, the path a row kept fails with ENOENT, and the adapter's
    `prove_conversation_gone` proves the conversation gone.

  The last is the restart case (Sentry DESKTOP-2M). A quit deletes the session folder, so every
  never-turned session that startup recovery restored used to resume into "No conversation found".
  The row's path is still the agent's own, copied from its status line or its SessionStart hook,
  and the proof is the adapter's, so a moved project still resumes.

  The third covers the rows with no path at all (DESKTOP-2M again, on 0.63.0, both events
  `resume_transcript=not_reported`). A fresh launch mints its id and its record carries it before
  the CLI runs, so a launch Kangentic ended in its first second, one a quit suspended, or one still
  queued at a quit or a crash, left a resumable record naming a conversation no CLI wrote. Now the
  record is marked from what Kangentic saw of its launch:

  - **At its end.** `note_launch_ended` emits `'launch-ended-before-agent-ran'` for a fresh launch
    that minted its id and shows no sign its agent started (no start hook, no alt screen, no end
    signal, no other hook, no id of its own), when its terminal printed nothing at all, or its
    adapter reports its start and the shell never ran the typed line
    (`SessionManager::agent_never_ran`). The listener in
    `crates/main/ipc/session-handlers/src/sessions.rs` writes it, whoever ended the launch and
    whether or not a pause or a park lands after: those decline when a person's start overtook them.
    The 0.63.0 Ubuntu event fits that shape, a session that spawned and exited in one second with no
    output, then the resume. Its breadcrumbs do not say which record that resume retired.
  - **At its end, once no transcript is on disk.** A launch whose typed line ran and whose agent
    never showed used to leave no mark, so the next start ran `--resume` on an id no conversation
    was written under (a lead from Sentry DESKTOP-7D, shown in a test and not in that event). A
    Claude whose hooks were silent looks the same from here and holds a real conversation. So
    `note_launch_ended` emits `'launch-ended-agent-unseen'` instead, and its listener marks the
    record only when neither `locate_session_history_file` nor `locate_resume_history_file` finds a
    transcript and the adapter's `running_home_may_hold_conversation` does not say one may exist.
    Claude answers that last one from the home it runs in, which an inherited `CLAUDE_CONFIG_DIR`
    moves away from the `~/.claude` the other two read. A `CLAUDE_CONFIG_DIR` set only in the
    shell's own startup, or inside a WSL distro, is not known to Kangentic, so a transcript there is
    still missed. The listener runs under the task lock, so the look waits for a pause to see the
    agent exit, and a queued Resume reads the record after the mark. An error marks nothing. The
    event needs an adapter that reports its start, hooks that had a `node` to run, no typing by a
    person, and an end inside the start bound (`SessionManager::agent_unseen_after_line_ran`). A
    quit does not make this check, because it has no time to read the disk.
  - **At a quit.** `mark_sessions_suspended` marks a running record by the same test, since no exit
    listener runs during a quit.
  - **At its insert.** A spawn that queued, or whose terminal failed to start, is marked as it is
    written, on both ways to start, and its promotion to running takes the mark off. So a queued
    record a quit or a crash orphans still reads as never run. A clean quit and a pause keep that
    record `suspended` with its mark and its prompt (`settle_queued` with `'keep'`), where they once
    exited it and gave up its id. Startup recovery and auto-spawn now write a queued spawn's record
    `queued`, as the board path does, where they wrote `running`.

  Freshness comes from the spawn itself, never from a row's shape alone: only a launch that minted
  the id (`SpawnSessionInput::minted_agent_session_id`) is marked, and only when no other row of its
  task holds the id (`SessionRepository::mark_agent_never_ran`). A resume can hold an id no other row
  holds, after the reconcile follows a background session, so the row rule alone could mark one.
  Both tests are Kangentic's own facts, so the ground stays inside the #255 rule. The typed-line
  test needs the start report beside it because a shell whose clear the handoff test does not know
  never shows its line run (`AgentOutputTracker`). A session on an SSH host is never marked at its
  end or at a quit. Its output crosses the link late, so a terminal silent here may hold a CLI that
  already ran on the host, and only the host proves a conversation absent. Its insert mark still
  holds: a remote spawn is a bare login shell, and the agent line is typed only after it starts, so
  a queued or failed remote start never ran the CLI. Its resume's own miss is not marked either:
  `ResumeMisses::mark` answers `host_retry`, which leaves the record unmarked and keeps its one retry,
  because that retry's check asks the host. It is a separate column from `launch_failed_at`
  because a person moving a task on before its agent booted is no failed launch: it holds no idle
  pause and changes no held-message commit.

  A row with no path and no mark proves nothing and still resumes, and the post-failure heal is its
  only way out: a CLI a quit stopped after its typed line ran and before its SessionStart hook, one a
  person had typed into by then, a hook payload `agent-hook` cut short, or an agent whose adapter
  reports no hook path.

  The last two cases end where `ResumeMisses::mark` and its retry used to end, without the dead launch.
  The verdict carries `prompt_owed`, and two starts read it. Both rest on the same rows-only turn
  evidence as a marked launch:

  - Startup recovery replays the lineage's prompt (`owed_prompt_of`) itself.
  - The Resume button passes the engine `SpawnOverrides::owed_prompt_opening`. The engine calls it
    with the owed prompt only when its own check set `prompt_owed`, and opens on what it returns,
    with no task template. `SessionResumes::resume` composes that opening as it does for a
    `launch_failed_at` record: a command the person chose leads, else the owed prompt, then any
    held messages. A lineage that owes nothing (a launch that carried no prompt, such as a
    recovery move out of Done) opens on any held messages alone, and with no prompt when none are
    held. It never gets the task template.

  A move into a column passes no such callback and re-resolves its column's prompt, as for any
  `never-started`. So does a Resume after the task entered its column while paused, which goes
  through `AgentSpawns::spawn`, and a `never-started` the agent's own report decided.

  Either way the spawn is re-resolved `force_fresh`, with no recap and no notice. Where the
  column's first message takes the prompt (the task template by default,
  `SpawnOverrides::first_message`; a row that is off or whose Condition misses the task leaves the
  prompt to the column's message rows; see
  [The column's first message](../automations/transition-engine.md#the-columns-first-message)),
  a column message the resume carried is treated as on any fresh spawn. One the caller lets follow
  it (`SpawnOverrides::carried_message_joins_template`: an `immediate` message that is not a slash
  command, after a first message that is not one either) joins the opening after it, #1138. Any
  other goes out after the spawn, and the spawn hands it back in `SpawnOutcome::unsent_prompt` for
  the caller to type in. A start that opens on the owed prompt hands nothing back: its caller built
  the whole opening, the carried message included.
- **`expired`** needs turns and the adapter's proof that the file is gone
  (`AgentAdapter::prove_conversation_gone`), or the CLI's own word for it (the mark below). Claude's
  proof (`crates/main/agent/adapters/claude/sessions/src/claude/conversation_gone.rs`) wants an
  absolute reported path named `<id>.jsonl` (a Linux path seen from Windows, a WSL session's, stops
  here); that path and the one every reader would open both failing with ENOENT (the transcript
  locator's, which looks past the cwd to the folder the conversation started in, see [Where a Claude
  transcript is](../../integrations/agents/session-history.md#where-a-claude-transcript-is); a
  permission or lock error is not proof, `is_confirmed_missing` in
  `crates/main/agent/launch/src/disk.rs`); and no project folder, a symlinked or junctioned one
  included, holding `<id>.jsonl` (measured at 16 to 22 ms over 617 folders) in either of two places,
  so a file Claude might find elsewhere always resumes. One is the projects folder two levels above
  the reported path. The other is the home this resume runs in, the `projects` folder of
  `claude_home_dir`: every account's `projects` links there, so it is the one folder the CLI will
  read. Either may be missing (ENOENT), as when the recorded account's folder was removed, but at
  least one must have been searched. Before GitHub #1269 a missing recorded folder refused the
  proof, and the task ran the same `--resume` on every try (Sentry DESKTOP-7D). The folder listing
  and that scan are `crates/main/agent/launch/src/folders.rs`, which Qwen's proof uses too. The
  proof names the step that refused (`ConversationGoneRefusal`), which a failed resume's report
  sends as `resume_gone_check`.

  The mark ends the loop for a cause the proof does not cover. When the CLI answers a resume with
  "No conversation found" and every transcript path its lineage recorded fails with ENOENT,
  `ResumeMisses::mark` stamps the record `conversation_missing_at`. The next check reads a lineage with
  turns whose retiring record carries it, for the same conversation, as `expired`, after it looks at
  those paths again. A transcript on disk, or one that came back, resumes as before.

  Claude's own retention sweep does not race it: in Claude Code 2.1.300 it is background
  housekeeping, first run 5 s after launch and at most once a day, while `--resume` resolves its
  file at launch. Gemini's (`crates/main/agent/adapters/gemini/src/gemini/conversation_gone.rs`)
  reads the path its SessionStart hook reported (`transcript_path`, from the session's events file):
  absolute, in a `chats` folder under Gemini's `tmp`, named `session-<time>-<first 8 of the
  id>.jsonl` (or the legacy `.json`) and failing with ENOENT; the reader's own folder holding no
  file for the id; and `tmp` readable with no project's `chats` folder holding one. Gemini deletes
  chats past `general.sessionRetention.maxAge` (30 days by default). Built from its docs and source,
  not yet run against an expired chat. The guard asks only when the agent reported a path, unless
  the adapter sets `proves_conversation_gone_without_reported_path`. The Kilo CLI does: it keeps
  every conversation in `kilo.db` and reports no path, and its proof is a read-only lookup that
  finds no session row for the id (`crates/main/agent/adapters/kilo/src/adapter.rs`). A `kilo.db`
  that is missing or will not open read-only proves nothing, and neither does a WSL or SSH place or
  a folder that runs on a `kilo serve` server.
- **`unknown`** is everything else, and resumes exactly as before. Mocked CLIs write no status and
  no row path, so they land here structurally, which is what keeps the E2E resume specs passing.

A conversation on an SSH host is judged by Kangentic's own marks and the host, never by this
computer's disk. With no turn on any record, a mark decides first: `launch_failed_at` on the
retiring record, or `agent_never_ran_at` on the minting record, which owes its prompt. Otherwise the
host is asked through the adapter's optional `prove_conversation_gone_on_host`. Claude's runs one
fixed `sh` script through the `run_command` of the spawn place's files, an existing helper call
every helper daemon answers. It takes the projects folder from a transcript path the agent reported,
and the guard does not ask when none was reported. Claude's default folder is never searched,
because the helper's command runner may skip the rc file that sets the agent's `CLAUDE_CONFIG_DIR`.
The script answers `KG:absent` only when every project folder was readable and none holds
`<id>.jsonl`. When the host says gone, the verdict is `never-started` with `prompt_owed` (no turns)
or `expired` (turns). Anything else is `unknown`: a present or unreadable file, a failed ask, a
timeout, or a place with no helper, as a place read back from a record has none. The mirror copy on
this computer decides nothing (GitHub #970, Sentry DESKTOP-2M on a host).

A Claude conversation held only in `~/.claude`, while Claude runs in an inherited
`CLAUDE_CONFIG_DIR`, is not gone and is not expired. The resume copies it
into the running home first ([Accounts](../../integrations/accounts.md)).

This is deliberately narrower than the guard on a present transcript that was reverted in
#255 (see docs/integrations/agents/session-history.md), whose computed paths and false misses silently lost
real conversations. A wrong `expired` costs a new conversation in place of the resume, never data.

On `expired` the same spawn starts fresh. The old record is retired and kept, nothing is deleted,
and the new session's prompt is a recap (`build_expired_conversation_recap`,
`crates/main/agent/launch/src/prompt/recap.rs`): what happened and when, the task, its summary, the
old conversation's last turns (from the transcript archive, else the index), the branch's commits
and uncommitted changes, and a pointer to `kangentic_get_transcript`. It rides the command line, so
it is measured as cmd.exe receives it (`command_line_length` in
`crates/main/agent/launch/src/prompt/budget.rs`, where each `%` is the 4 characters `quote_arg`
writes for it) against the 7,000-character inline budget, less what the caller's own text beside it
takes (an isolated column's prompt, a handoff pointer). The three sources are read at once, each
with its own wait (1.5 s for the retrieval worker, 3 s for git). Once one worker read in a set runs
out of its wait, the set's later worker reads answer at once, so a startup pass over many expired
tasks pays that wait once.

- **On the task's main session the recap is the whole prompt** and ends "reply with a short summary
  of where the work stands, then wait". The message the resume carried (a column's message, a
  plan-exit continuation) and the column's first message are not sent, and neither is the task's own
  `auto_command`: a conversation old enough to expire belongs to a stale task. The automation runner
  records every message row of that move as skipped, "Not sent"
  (`AgentStartReport::withhold_messages`), and so does a move whose legacy Start agent row opened
  the session on that recap. A cross-agent handoff that resumes the target agent's own deleted
  conversation sends no column message either. The turn that answers the recap runs no On agent turn
  end rows and no workflow step (`crates/main/automations/src/turn_end/recap.rs`). That turn began
  at the spawn, before the session first went idle, and it lasts until the agent receives a prompt
  after that idle: an idle no Stop caused (the stale-thinking watchdog) can land mid-turn, and the
  engine re-stamps the turn's start when thinking resumes. A turn the user starts with a prompt
  after an interrupted recap runs its rows, unless the prompt lands inside the engine's interrupt
  settle (about 3 s after a Ctrl+C between tool calls, which fires no hook), where it still counts
  as the recap's turn. Startup recovery's recap is the whole prompt on every session whose CLI takes
  a starting prompt, so its first turn is skipped the same way. An agent with
  `fresh_prompt_delivery` `typed` (Kimi Code) opens with no recap. That pass therefore starts each
  expired task working: one summary turn per task, paid in model tokens with nobody watching, which
  is the price of the task saying where it stands when the user next opens it.
- **On an isolated column set to keep its own conversation** (isolated plus `create_or_resume`,
  never the default) the old conversation says the column's pass is old, not the task, so it starts
  a normal fresh pass with the recap prepended as context, and its turn end runs the column's rows.
  When the column sends its first message, that message is the pass's prompt. The column's message
  follows it when it is `immediate` and not a slash command (#1138). A `deferred` message or a slash
  command goes out after the spawn, as on any fresh spawn. A column prompt too long to leave room
  for the recap's header and pointer gets no recap, and the pass runs on its own prompt.

Once the new session exists, the core queues a notice for the task's project
(`crates/main/ipc/task-lifecycle/src/projects/pending_conversation_expired.rs`) and pushes
`task:conversationExpired`. Startup recovery does the same. The page never shows a toast from the
push's own content. It takes the project's queue (`task:takeConversationExpired`), and it does so on
the push when the push names the project on screen and whenever a project becomes current
(`use_project_switch_effect`). The take removes what it returns in one step, so a notice shows at
most once however the two takes race. It can show not at all: a reload of the page between the take
and the toast loses it, and a take that resolves after the user switched to another project is
dropped rather than toasted over that board. Each notice gives its own toast, titled New
conversation, with one sentence naming the task and the old conversation's date: "Fix login
redirect" started fresh because its conversation from Sep 3 expired. A click on it opens the task. A
long absence expires every suspended task on the same launch, so the toast limit drops the oldest.
The toast does not say whether a message was held back: the agent summarizing instead of acting
shows that, the run log records it for a column's rows, and a handoff writes it only to the log.

The queue is what keeps the startup notice. The auto-opened project's recovery starts while the
window is still loading, before the page listens and before its project store holds the opened
project, and `SpawnNotices::conversation_expired` runs with no window at all during it. A push alone was
dropped there. A task recovered in a background project now gets its toast when the user opens
that project, rather than none. The queue keeps the latest notice per task and is cleared when the
project is deleted. The take drops a notice whose task was deleted or archived while it waited,
so a toast never names a task that is gone.

## A return to the main conversation opens on a recap

An isolated column's session runs in a conversation of its own (see
[Isolated sessions](spawn-flow.md#isolated-sessions-per-column-session-model)). Its commits land
in the shared worktree, but the main conversation never saw them. In an overnight workflow, Code
Review ran in its own conversation, committed its fixes and ended Ready. Testing then resumed the
main conversation, which ran its gate against a branch it believed it knew (task #952). So when
`AgentSpawns::spawn` resumes the task's main conversation, it tells the agent what the isolated sessions
did (`crates/main/transition-engine/engine/src/resume/return_recap.rs`). The recap is plain text in the opening
message, so it works for every agent and every column setup.

- **What ran.** `SessionRepository::list_isolated_since` lists the task's isolated sessions that
  started at or after the main conversation last ran: its record's suspend, else its exit, else
  its start (`main_conversation_left_at`). A column re-entered after a send-back counts, and so do two
  isolated columns in a row.
- **What it says.** The isolated columns by name. The first-parent commits since the earliest
  session's `sessions.start_head_sha` (`read_commits_since` in
  `crates/main/git/core/src/worktree/worktree_head.rs`), at most 20 of the newest with a count of the rest,
  and HEAD now. A merge of the base branch reads as one commit. The final message of each of the
  latest three sessions, each cut to 1,500 characters. A move that carries its own message (a Move
  to column row's Message, `kangentic_move_task`'s `message`, passed down as `move_carries_message`)
  leaves the final messages out, since that message is usually the same reply. With no commit and no
  message there is no recap.
- **Bounded.** It is built under the task lock. Each final-message read gets 2 s and the whole
  recap 3 s, after which the resume goes without it.
- **Only a resume of the same agent's main conversation.** A fresh spawn has nothing to catch up,
  a handoff gets the other agent's history, an always-new column starts over, and a recovery move
  out of Done sends nothing. A resume the engine started over (`SpawnOutcome::start_over`) drops it.

How the recap opens the resume depends on the lead the column would send, and on whether messages
held for the task go with it (`return_recap_opening_for`):

- **Plain text** gets the recap ahead of it, in one turn (`prefix`). With no lead, held messages
  take its place.
- **A slash command** cannot have text ahead of it, because that stops the command running in every
  agent CLI. The recap is then the resume's whole prompt and asks for a one-line reply
  (`before-command`). The session is marked a `return` recap
  (`crates/main/automations/src/turn_end/recap.rs`), so that turn runs no On agent turn end rows and
  no workflow step. The command, and any held messages, wait for that turn to end
  (`RecapTurns::ended`) and then go as usual. After 20 minutes without a turn end (an interrupted
  recap) they go anyway, except while the session waits at a usage limit with every account full,
  when that bound is paused (`RecapTurns::pause_wait`). A move of the task or the session leaving
  first sends nothing: the column's message is reported cancelled and held messages are released. An
  account continuation that restarts the session during the recap is not a leave. It carries the
  mark to the session that replaces it (`RecapTurns::carry_across`), which opens on the same recap,
  and what waited goes to that session once its recap turn ends. A settings change that restarts the
  session idle during the recap (a column or Board Profile edit, a model or effort pick) carries the
  mark too (`restart_idle_keeping_recap`). That replacement takes no recap turn, so what waited goes
  to it at once.
- **No lead and nothing held** makes the recap the whole prompt, which asks for a one-line reply
  and then a wait (`acknowledge`). That turn is a `return` recap too, so it runs no rows and no
  step. This is a send-back (Code Review moving the task to a column whose own message is off),
  whose findings follow the move as its message once this turn ends, or a person who moved the task
  to type the next instruction. A recap that told the agent to carry on had it working a whole turn
  before the findings arrived.

A recap the resume command line could not carry is typed ahead of the next message the start
sends, never ahead of a slash command. Ahead of one it is typed on its own first, and if that
delivery fails nothing waits on it.

## A restore reports progress instead of showing a Resume button

Restoring from Done is slow (the worktree is recreated from the preserved branch, then the CLI
boots) and the task's suspended record survives that whole window, so the UI used to advertise a
manual "Resume session" button while the engine was already restoring the conversation. Three things
now prevent that:

- `TASK_UNARCHIVE` / `TASK_BULK_UNARCHIVE` thread `on_progress` into their git helpers exactly as
  `task-move` does, and emit `resuming` immediately so the card is never silent while the lane is
  resolved and the git op queues.
- The Resume button's own handler (`SESSION_RESUME`) does the same once it knows it will spawn
  (its self-heal return spawns nothing): it emits `resuming`, threads `on_progress` into
  `ensure_worktree`, and releases the label when it ends, so a paused card stops reading
  "Paused" while its resume runs. It labels through `SpawnProgress::claim`, whose release clears
  only while no other path has labelled the task since. The label slot is per task, and a phone
  Start or a newer resume can be labelling the same task when this one unwinds. Every other spawn
  path still clears unconditionally.
- `get_task_progress` lets an in-flight spawn label outrank a `suspended` session (only `suspended`;
  a running or queued session owns its own display). An emitted label means the core is starting an
  agent right now, which is newer than a record suspended earlier.

The task therefore shows the `preparing` launch overlay from about 100ms after the drop, through
"Creating worktree..." and "Starting agent...", until the terminal takes over.

The same mechanism generalizes to a **same-column respawn**: a live session forced to suspend and
restart in place, not because the task moved to Done and back but because the destination column
needs new CLI flags on a resumed process. `suspend_for_restart`
(`crates/main/ipc/task-handlers/src/task_move/live.rs`) is the shared helper behind all six triggers: a
model change, a cross-agent handoff, an effort change to a concrete value, a move across the plan
boundary from the mode the session reported, a session-track switch (isolated-column entry/exit,
or `always_spawn_new`), and a destination column that is full. It emits its phase label (`switching-model` /
`switching-agent` / `applying-settings` / `new-session` / `queuing-for-column`) before the record is marked
suspended. When the move comes from the session's own agent, it first waits for that turn to end. Without this, the suspend that begins the respawn left the card reading "Paused" and the
detail offering a manual "Resume session" for the whole unlocked worktree/branch-checkout window
between the suspend and the eventual `starting-agent` label.

The in-place restart, `SessionReconcile::restart_for_settings_change`
(`crates/main/ipc/handlers/src/sessions/session_reconcile.rs`), follows the same contract with a required
`phase`: the ContextBar model/effort pick, an MCP `kangentic_update_task` settings write, and a
column or Board Profile propagation emit `switching-model` (or `applying-settings` for an
effort-only restart), and the auto_command escalation emits `resending-command` ("Re-sending
command..."). A queued session is not restarted by any of these: its waiting command is rebuilt in
place (see [Command injection](../automations/command-injection.md)), so no phase label is emitted
for it. It emits before its suspend and clears the label once the resume has returned or failed, the
ordering task-move's Phase 3 uses. The emit is what lets the mobile bridge tell this respawn from a
park (see [Scope and protocol
history](../../integrations/mobile-bridge/scope.md#protocol-0140-a-respawn-shows-the-phone-switching-not-ended));
until #682 this path emitted nothing, and the phone showed "Session ended" for the swap.

That label alone is not enough: `SessionManager::suspend` sends the session's `suspended` row to the
page almost immediately, well before its own graceful-shutdown wait completes, and the page's
`upsert_session` (`crates/renderer/stores/app/src/sessions.rs`) used to clear any in-flight
spawn-progress label on every arriving row, that one included, wiping the label within
milliseconds of it being set. `upsert_session` now skips the clear specifically when the arriving
row's status is `suspended`, since that row is the respawn's own suspend landing, not a genuine
park. `SpawnProgress::clear` remains the only way a label actually retires, but only two park paths
in `crates/main/ipc/task-handlers/src/task_move.rs` call it explicitly (move to Done, move into an
`auto_spawn=false` column). Four other genuine parks suspend through `apply_suspend_db_writes` and
clear no label: a manual pause (`SessionPauses::pause` in
`crates/main/ipc/task-handlers/src/sessions/session_pause.rs`, which the desktop's `SESSION_SUSPEND` and the
phone's `pause-session` verb share), the idle-timeout suspend, a project relocate, and the
auto-spawn reconcile. This is a known gap. A label still in flight when one of those fires stays
until the 120 s limit sweeps it.

When a suspended task moves to an active column:

- Command: `claude --settings <path> --resume <agent session id>`, plus `-- "<message>"` when the
  move carries one (the column's message, a plan continuation, held messages). On an agent whose
  resume takes no prompt, the message is typed in once the agent is ready instead (see
  [How the resume prompt arrives](#how-the-resume-prompt-arrives))
- The resumed id tracks mid-session forks. Running `/clear` inside a Claude session forks the
  conversation to a brand-new session id. Its SessionStart hook names the new id, the statusline
  re-reports it, and the change-sensitive status-file capture
  (`SessionTelemetry::process_status_update` -> `recover_stale_session_id`) rewrites
  `sessions.agent_session_id` live. The capture adopts a changed id only after such a hook named it,
  because another process started with the same `--settings` can write the same status file. At
  resume time, `reconcile_resume_agent_session_id`
  (`crates/main/transition-engine/engine/src/resume/resume_id_reconcile.rs`) additionally checks the
  retiring record's own `status.json` and swaps the resumed id if a fork landed in the final seconds
  before suspend (the status watcher detaches before the CLI exits), under the same hook rule.
  Details and the empirical grounding: docs/integrations/agents/session-history.md, "Mid-session
  fork reconcile".
- A conversation Claude Code's `/bg` moved into a background session of its own can still be running
  there, because the supervisor runs it outside the task's PTY. When the record's own events file
  shows that (`background_session_holding_conversation`), the same reconcile first stops it through
  the CLI (`AgentAdapter::stop_background_session`), so the resume never runs a second process on
  the conversation, then asks `resolve_resumable_session_id` for the id `--resume` reaches: a
  background session that took no turn resumes by the conversation it continued. An ordinary resume
  runs no CLI. See [Claude Code background
  sessions](../../integrations/agents/session-history.md#claude-code-background-sessions-bg).
- New PTY spawned with scrollback carried over from the most recently started previous row for the task (see [Spawn flow](spawn-flow.md#engine-spawn-board-driven-path))
- New session DB record inserted, old record marked `exited`
- The destination column's settings are re-applied as CLI flags on the resume command:
  `--permission-mode` (a column set to plan wins, else the task's pin, then the column's mode, then
  the global default), `--model`, and `--effort`. A resume in the same column can leave
  `--permission-mode` out (the next bullet). A move into a column that changes the model or effort
  to a concrete value forces this suspend + respawn cycle on a live session; neither is ever typed
  into the PTY as `/model` or `/effort`. A permission-mode change restarts a live session only when
  the move crosses the plan boundary, judged from the mode the session last reported, never the
  recorded spawn-time mode (see [Transition engine, Priority
  3](../automations/transition-engine.md#priority-3-active-session-handling)). An approved plan
  moving on to Executing has already left plan mode in-session, so it keeps its session.
- A resume in the column the session was paused in keeps the permission mode the conversation was
  last in. The Resume button, opening a paused task, a phone resume, a restart of the app and an
  in-place restart for a settings change all pass `keep_session_mode`, and
  `keeps_session_permission_mode` (`crates/main/transition-engine/engine/src/spawn/spawn_preamble.rs`)
  then leaves `--permission-mode` off for an agent whose CLI restores the mode itself
  (`restores_permission_mode_on_resume`, Claude and Kilo CLI, whose builder leaves `--agent` off
  instead). So a session the user switched out of plan mode comes back in the mode it was switched
  to. The flag is still stated when the column's mode differs from the one the session was last
  launched with (the column was edited), when that mode is bypass (Claude never restores bypass), on
  a move into a column, and on a Resume after the task entered its column while paused. The new
  session row records the column's mode either way.
- A plan-exit auto-move (Planning -> Executing), triggered when the plan is
  approved, by the user or by Kangentic with the column's Plan approval set to
  Automatic (the `ExitPlanMode` tool completes, not when the agent merely
  invokes it), passes a continuation prompt
  ("The session restarted to apply the <column> column's settings. Proceed
  with implementing the approved plan.", naming the destination column)
  delivered as the resumed session's first message only when neither the
  destination column's message (its first enabled `send_message` enter
  automation) nor the task's own `auto_command` is set. Either one takes the
  prompt slot instead. On an agent whose resume takes no prompt, the
  continuation is typed in once the agent is ready; it used to be lost there.
  It names the restart because the suspend lands right after approval and Claude
  Code records it as `[Request interrupted by user]`. Without the reason, the
  resumed turn reads as the user stopping the agent and typing a new
  instruction. A plan exit that switches session track (into an isolated
  column, or out of one back to main) or lands in an always-new column sends
  no continuation, and neither does one into a column that runs a different
  agent. Each of those moves lands in a different conversation, which never
  saw the plan. A handoff drops it whether or not the target agent has an
  older conversation on the task; when it has one, `AgentSpawns::spawn` resumes that
  conversation.
- The resume prompt is also how **auto_command escalation** lands. When a live
  session's keystroke injection cannot be confirmed in the agent's transcript,
  `SessionReconcile::restart_for_settings_change` suspends and resumes with the command as the
  prompt argument, which is guaranteed by the spawn rather than by TUI timing.
  Only an adapter whose resume carries a prompt
  (`resume_prompt_delivery` is `command-line`) escalates. For any other, the restart
  would type the command again, which is the delivery that just failed, so
  `prepare_injection_plan` marks it as not `escalatable` and an unconfirmed command
  ends `failed`.
  That restart is gated on the turn-completion predicate (activity idle AND a
  quiet PTY) so it can never kill live work, is attempted at most once, and
  carries only the user's `auto_command`, never an adapter-emitted settings
  write, which would arrive as literal message text. While the gate waits, the
  scheduler re-polls the verifier against the burst's original first-Enter
  watermark, and a late confirmation cancels the restart: a command that went
  in but confirmed late (a late transcript flush, or a submission the CLI
  queued behind a running turn) must not be run a second time, which is what
  happened on every observed Tests-to-Ship-It move before #682. Unlike the
  ordinary settings-change restart it does NOT assert idle-authoritative
  afterwards, because a resume with a prompt starts a real turn. The exception
  is a command that cannot ride the command line (lines a `.cmd` shim launch
  would flatten, or over the cap): the engine keeps it off, asserts idle itself,
  and the restart types `unsent_prompt` in once the agent is ready. See
  [Command Injection](../automations/command-injection.md) for the full delivery ladder.
- The **first move OUT of Done** (the recovery / restore move, whatever the
  destination column) resumes the session WITHOUT delivering the destination
  column's message. Restoring a Done task is usually to inspect the
  session or ask a question, so the message (e.g. `/merge-pull-request`)
  sits idle until the next move. This is unconditional and matches crash
  recovery, which also resumes command-free. Every Done-out path goes through
  `AgentSpawns::spawn`'s `suppress_auto_command`: the unarchive handlers
  (`TASK_UNARCHIVE` / `TASK_BULK_UNARCHIVE`) set it on their `AgentSpawns::spawn`
  calls, and a non-archived Done-out move (MCP `move_task`, legacy rows) gets
  it from `TaskMover::move_task` when the column it leaves has the role `done`. Model / effort /
  permission-mode settings still apply on the recovery move. The next move
  delivers per column config as usual.

  **Only rows that need the agent are suppressed.** The destination's On enter
  group still runs, so a script, a webhook or a notification fires as it
  normally would; a recovery move is not a reason to stop telling a webhook the
  task moved. The flag reaches the runner as `suppress_agent_messages` and each
  suppressed row is recorded `skipped` with the reason, rather than being
  allowed to run against a `deliver_to_agent` that silently does nothing and then
  report a success for a message nobody received. See
  [The column's message on a move](../automations/transition-engine.md#the-columns-message-on-a-move).

## How the resume prompt arrives

A resume can carry a message: a column's message, a plan continuation, a handoff pointer to the
source agent's history, or [held messages](held-messages.md). Not every CLI takes a prompt with a
resume, so each adapter declares `AgentFacts::resume_prompt_delivery`
(`crates/main/agent/core/src/adapter/facts.rs`):

- `command-line`: the resume command carries the prompt (`claude --resume <id> -- "..."`,
  `codex resume <id> "..."`) and nothing is typed. Claude, Codex, Gemini, Qwen Code, Antigravity,
  Droid, Goose and Aider. Aider's resume restores the session's own history file
  (`--restore-chat-history`) and carries the message on `--message`, which replies once and exits,
  as a fresh Aider start does.
- `typed`: the CLI takes no prompt with a resume, or does not document that it does. Copilot,
  Grok, OpenCode, Kilo CLI and Cursor each take a prompt on a new session, but nothing they document says it
  runs on a resumed one. Kimi Code's interactive session takes no prompt on any launch.
- `no-resume`: the adapter has no session id to resume by, so every start is fresh. Ollama and
  Warp's oz.

`crates/main/agent/core/tests/agents/registry.rs` compares what each adapter declares with 0.74.0.

A fresh session has the same question, answered by the optional
`AgentFacts::fresh_prompt_delivery`. Omitted or `command-line`, the launch carries its prompt. Set
to `typed` (Kimi Code), the engine keeps the whole prompt off the command line and returns it as
`SpawnOutcome::typed_opening`, the field an adopted early agent uses, and the caller types it in
before it sends the agent anything else. That spawn opens idle (`mark_idle_authoritative`), since no
turn runs until the prompt lands. Startup recovery types nothing, so it opens such an agent with
no recap. A workflow's agent cannot be one (`can_be_workflow_agent`). A fresh prompt too long for its
command line goes the same way on an agent that may take it typed, and is refused on any other
([A prompt too long for its command line](spawn-flow.md#a-prompt-too-long-for-its-command-line)).

The engine decides per spawn with `resume_prompt_rides_command_line`
(`crates/main/transition-engine/engine/src/resume/resume_prompt_delivery.rs`). The prompt rides only when
all four hold:

- the adapter is `command-line`;
- a multi-line prompt keeps its lines. A `.cmd` shim under PowerShell or Git Bash flattens one
  (`ShimLaunchStrategy::FlattenedPrompt`), and so does quoting for a cmd.exe shell or for
  no known shell (`quote_arg_keeps_newlines`). Flattened, a numbered list of held messages runs
  together;
- it does not open with `-`. Codex takes its resume prompt as a bare positional, so such a prompt
  would read as an option and the resume would not start;
- it fits under `RESUME_PROMPT_COMMAND_LINE_CAP`, 6,000 characters by `command_line_length`, which
  counts each `%` as the `"^%"` cmd.exe gets. cmd.exe cuts a whole command line at 8,191, and the
  rest of a resume command takes up to about 1,500 of them.

A prompt that passes all four can still come off once the command is built. That happens at a `.cmd`
shim that cannot be read past, when the whole line is past cmd's typed budget or holds something cmd
would act on ([A prompt too long for its command
line](spawn-flow.md#a-prompt-too-long-for-its-command-line)).

Otherwise the builder gets no prompt and the resume opens idle. The engine hands the whole prompt
back in `SpawnOutcome::unsent_prompt`, the handoff pointer included, and calls
`mark_idle_authoritative` on the new session. Claude's resume reloads its context with no hook, which
the status heartbeat reads as 30 s of thinking, and that would hold the typed delivery back.
`unsent_prompt` is also set when a fresh spawn's first message took the prompt slot (a resume that
started over, a forced-fresh spawn) and the carried message could not follow it: the caller did
not set `carried_message_joins_template`, or the joined opening would not fit a command line the agent
cannot type past. 

Every caller types what comes back once the agent is ready:

- `AgentSpawns::spawn` (`crates/main/ipc/task-lifecycle/src/agents/agent_spawn.rs`): the column's message or the
  task's own command, a plan continuation, and a handoff pointer, with any held messages in the same
  delivery.
- `SessionResumes::resume` (`crates/main/ipc/task-handlers/src/sessions/session_resume.rs`): the Resume
  button, the Commands menu's command, the phone's resume of a paused task, and an agent's
  `kangentic_resume_task` at the owner's request
  (`crates/main/ipc/task-handlers/src/sessions/session_resume_for_agent.rs`).
- `SessionReconcile::restart_for_settings_change`
  (`crates/main/ipc/handlers/src/sessions/session_reconcile.rs`): an escalation command that could not ride.

The engine used to report a resume prompt unsent only for a fresh spawn. Codex, Copilot, Grok,
OpenCode and Cursor built their resume commands without the prompt while `AgentSpawns::spawn`
believed it rode and skipped its typed fallback, so the column's message never arrived. The Resume
path and the escalation restart discarded the spawn's outcome entirely, and a plan continuation or
handoff pointer that did not ride was lost. Escalation, rung 3 of the [delivery
ladder](../automations/command-injection.md#the-delivery-ladder), now runs only for a `command-line`
adapter.
