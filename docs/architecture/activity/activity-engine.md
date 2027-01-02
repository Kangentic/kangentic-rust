---
type: Reference
title: Activity engine
description: "How Kangentic decides a session is thinking, idle or in permission: the hook-to-ActivityEngine pipeline, ActivityState and ActivityReason, the kind of a wait (question or approval), strategy variants per adapter, the 400ms stability window, heartbeat recovery and idle provenance, Ctrl+C synthesis, the open-work ledger, the debug overlay and trace labels."
tags: [activity, engine, state-machine, hooks]
sources:
  - resource: crates/main/activity-engine/engine/
  - resource: crates/main/activity-engine/tracking/src/session_telemetry.rs
  - resource: crates/main/activity-engine/tracking/src/open_work_ledger.rs
  - resource: crates/main/activity-engine/tracking/src/conversation_switch_gate.rs
  - resource: crates/main/activity-engine/tracking/src/user_interrupt_coordinator.rs
  - resource: crates/main/activity-engine/tracking/src/pty_activity_tracker.rs
  - resource: crates/main/activity-engine/tracking/src/activity_interval_recorder.rs
  - resource: crates/main/activity-engine/tracking/src/activity_interval_store.rs
  - resource: crates/main/activity-engine/tracking/src/trace_recorder.rs
  - resource: crates/main/activity-engine/tracking/src/usage_accumulator.rs
  - resource: crates/main/activity-engine/tracking/src/rate_limit_ledger.rs
  - resource: crates/main/agent/core/src/hook/event.rs
  - resource: crates/main/ipc/handlers/src/notifications/desktop_notifier.rs
  - resource: crates/main/ipc/handlers/src/notifications/app_badge.rs
  - resource: crates/shared/domain/src/activity_engine.rs
  - resource: crates/renderer/components/board/src/activity/activity_reason_tooltip.rs
  - resource: crates/renderer/components/board/src/activity/activity_reason_text.rs
  - resource: crates/renderer/components/board/src/activity/agent_wait.rs
  - resource: crates/renderer/components/board/src/activity/use_activity_reason_tip.rs
  - resource: crates/renderer/components/terminal/panes/src/terminal_panel.rs
  - resource: crates/shared/types/src/activity.rs
    title: ActivityState, PermissionWaitKind, ActivityReason, SessionEvent
---
# Activity engine

Kangentic tracks whether each agent session is **thinking** (working on a turn), **idle** (waiting for input or done), or in a **permission** state (paused awaiting the user's answer or approval). This drives the working ring and waiting marks on the task card and the bottom panel's session tab, the desktop "task done" notification, the in-app idle toast, idle-timeout suspend, and auto-focus behavior.

## Why this matters

The "task done" notification is one of Kangentic's core differentiators. An agent that started work in the background (`Bash(run_in_background:true)`) is usually still working until those processes exit, even after its hooks have gone quiet. A session that shows "idle" too early causes a false notification, and one that is stuck in "thinking" never notifies at all.

"Usually", because a background shell can also be one the agent is merely OBSERVING rather than working through - `/preview`'s watcher blocks for hours on a service the user controls. Those opt out explicitly; see [Opting a background shell out of the hold](background-shells.md#opting-a-background-shell-out-of-the-hold).

The notification should fire within seconds of the agent, and all its background work, being done.

## Architecture

```
   ┌──────────────────────────────────────────────────────────────────┐
   │  Agent CLI hook ↦ agent-hook program ↦ events.jsonl              │
   │  (each adapter wires its own hook flow; see below)               │
   └─────────────────────────────────┬────────────────────────────────┘
                                     │
                ┌────────────────────▼─────────────────────┐
                │  StatusFileReader (events.jsonl; status  │
                │  .json via the agent's status parser)    │
                │  → SessionTelemetry::ingest_events       │
                └────────────────────┬─────────────────────┘
                                     │
   ┌─────────────────────────────────▼──────────────────────────────────┐
   │                   Engine (one predicate decides)                   │
   │                                                                    │
   │   activity = permission IFF permission_pending                     │
   │            = thinking   IFF turn_active                            │
   │                              OR subagent_depth > 0                 │
   │                              OR background shells > 0              │
   │            = idle       otherwise                                  │
   └─────────────────────────────────┬──────────────────────────────────┘
                                     │
                ┌────────────────────┼─────────────────┬──────────────┐
                ▼                    ▼                 ▼              ▼
   ┌───────────────────┐ ┌─────────────────────────┐ ┌────────────┐ ┌────────────┐
   │ Stability window  │ │ Watchdog (5 holds)      │ │ BgShell    │ │ Ctrl+C     │
   │ (400ms)           │ │ - bg-shell 5min + 30s   │ │ Watcher    │ │ synthesis  │
   │                   │ │ - stuck-pending-tools 5m│ │ (proc-tree)│ │ (3s settle)│
   │                   │ │ - stale-thinking (180s) │ │            │ │            │
   │                   │ │ - stuck-subagent (5min) │ │            │ │            │
   └───────────────────┘ └─────────────────────────┘ └────────────┘ └────────────┘
                                                          │
                                                          ▼
                                                ┌────────────────────┐
                                                │ Process list       │
                                                │ (terminal host)    │
                                                │ Win: Toolhelp      │
                                                │ POSIX: ps          │
                                                └────────────────────┘
```

## Key files

The engine is a crate of its own, `crates/main/activity-engine/engine/`:

| File | Role |
|------|------|
| `lib.rs` | `Engine` and `EngineOptions` with the default thresholds. Takes events, commits transitions, runs the timers |
| `state.rs` | `SessionState`, what is known of one session. `derived_activity` and `reason_for` read a state from it without changing it. Also the counters of the audit log and the list of recent transitions |
| `events.rs` | What each event does to the counters (`update_counters`) and to the permission wait (`update_permission`) |
| `watchdog.rs` | The five holds ([Activity watchdog](watchdog.md)) |
| `snapshot_writer.rs` | `ActivitySnapshotWriter`, JSON snapshots to look at after a failure |

What surrounds it is in `crates/main/activity-engine/tracking/src/`:

| File | Role |
|------|------|
| `session_telemetry.rs` | Connects the engine to the events, the output tracker, the shell watcher and the Ctrl+C timer |
| `engine.rs` | The traits between the engine and its owner (`ActivityEngine`, `ActivityEngineHost`) |
| `open_work_ledger.rs` | What each session still has open (tool calls, background shells, background subagents), from its hook events and closed only by a real end (see [Open work](#open-work)) |
| `user_interrupt_coordinator.rs` | The 3 second timer for Ctrl+C. It makes up an Interrupted event if the engine still thinks, unless a newer prompt ends the window first |
| `usage_accumulator.rs` | Usage per tool (calls, run time paired by tool id, calls that waited on the user, cost, tokens) and each session's last usage report. It stamps each reported rate-limit window with its reset generation, and brings the reports of other sessions up when a reset opens. A report that leaves a window out keeps the last value for it. An idle Claude status carried only the seven-day window (measured), and a page that loads again builds its rate limits from here |
| `rate_limit_ledger.rs` | Rate-limit history that gives each window's resets a `generation`, so a free usage reset (usage falls, `resetsAt` stays) replaces stale reports of other sessions. `with_rate_limit_agent` stamps each window with the agent whose session reported it, so each agent's pill draws only its own |
| `command_detectors.rs` | Finds the PR commands. It also remembers the branch a `git push` named when the tool call starts, and reports it at that call's end as the task's `pushed_branch` PR anchor. The parser is `crates/main/git/core/src/process/push_command.rs` |
| `pty_activity_tracker.rs` | Reads activity from terminal output, for agents without hooks |
| `background_shell/watcher.rs` | Notices from the process tree that a background shell ended |
| `background_shell/process_tree.rs` | The descendants of a process, from one list of all processes per cycle |
| `plan_approval_gate.rs` | Runs first in `ingest_events`. For a plan Kangentic approves, it drops or holds the permission idle of the plan prompt, and of an allowed tool the adapter's hook answers, and emits `plan_auto_approved` (see [Plan approval gate](event-types.md#plan-approval-gate)) |
| `plan_mode_trail.rs` | Each session's reported plan-mode changes with their time, so the turn-end runner can ask whether a session had left plan mode by a past move |

Elsewhere:

| File | Role |
|------|------|
| `crates/main/agent/core/src/hook/event.rs` | What the `agent-hook` program does with a hook call: it writes a line to `events.jsonl`. It decodes typed `<kind>:<base64(JSON)>` directives (`extractTool`, `setTypeWhen`, `markSubagentLaunch`, `markCommandDetail` and others), which `crates/main/agent/common/src/agent/prompt/directive_builders.rs` builds. The path of the file is either written out or the word `env:<NAME>`, read from the hook's environment when it runs. Agents without settings per session (Grok) use the second form: one hook file per folder serves every session, and a session without the variable, such as the user's own run of the CLI, writes nothing |
| `crates/main/agent/adapters/claude/adapter/src/claude/launch/hook_manager.rs` | Claude Code's hooks |
| `crates/main/agent/adapters/claude/sessions/src/claude/permission_rejection_transcript.rs` | Notices a denial (task #640): it reads a failed `tool_result` for the awaited tool id from the session's transcript and those of its subagents, once it is 2.5 s old, whatever its wording. It covers a user's denial and the CLI's own, which no hook can report |
| `crates/shared/domain/src/agent/background_command.rs` | Which shell a start names (`named_shell_id_of`) |
| `crates/shared/domain/src/activity_engine.rs` | The one place that says which states are busy and which wait for the user (`is_active`, `requires_user_interaction`, `disposition_of`) |
| `crates/shared/types/src/activity.rs` | `ActivityState`, `ActivityReason`, `EventType`, `SessionEvent` |

## ActivityState

The three states, as the page and the hooks' files write them: `thinking`, `idle` and `permission`.

What each means:

- **`thinking`** - agent is working. The working ring shows on the task card and its session tab. Notifications NOT fired.
- **`idle`** - agent is truly done. Notification fires. Auto-focus / auto-suspend can act. Three
  readers act on it:
  - **The desktop notification** (`crates/main/ipc/handlers/src/notifications/desktop_notifier.rs`)
    listens to the session manager's `activity` event in the core. It decides on the cooldown, the
    focus, the active project and the title.
  - **The in-app toast** is the page's (`crates/renderer/app/src/app/idle_toast.rs`). It shows on
    the opposite condition: the user is on this project but is not looking at that session's
    terminal. It compares with the previous state, because `session:activity` also carries
    refreshes of the reason alone.
  - **The app icon badge** (`crates/main/ipc/handlers/src/notifications/app_badge.rs`) counts the
    running sessions that are `idle` or `permission` in every open project. It counts again when a
    session's activity changes, when one exits, changes or is removed, when the terminal host is
    lost, and when the reason of a waiting session changes. It leaves out what the notifier leaves
    out (a workflow's own agent, the idle that ends a turn which moved its own task, a running
    workflow step between turns), except a step the board has stopped, which only a person can
    move. It asks the system only when the number changes.

  While a task's Design agent works, the desktop notification, the badge and the phone's
  `turn-complete` push all wait for it (`crates/main/ipc/handlers/src/notifications/design_agent_hold.rs`),
  because the task does not wait on the user until both agents have stopped. The held notice goes
  out once, when the Design agent stops.
- **`permission`** - agent paused waiting on the user: a question it asked or an approval it wants. Distinct from `idle` so the UI can render a different affordance (the speech bubble or the quartered shield against the envelope). Both notification channels bucket it WITH `idle` through `requires_user_interaction`; only the alert text differs. What the wait is for rides on its reason, not on a fourth state (see [The kind of a wait](#the-kind-of-a-wait)).

## ActivityReason

Every transition carries an `ActivityState` and an `ActivityReason` that says why. Its kinds, with
the fields each has as JSON:

| Kind | Fields |
|------|--------|
| `idle` | `since`, and `inOwnCall` and `stopped` where they hold |
| `permission` | `since`, and `waitKind` when the agent said it |
| `tool` | `pendingCount`, `currentTool` |
| `subagent` | `depth` |
| `background-shell` | `count`, `ids` |
| `turn-active` | none |

The reason also moves without the state moving, and it is pushed on its own when it does. A
session stays `thinking` from before the first subagent spawns until after the last one stops, so
a push at transitions alone would leave the reason at whatever it was when the turn began. On a
recorded 9-way `/code-review` fan-out that was 3 deliveries across 711 events, while the kind
changed 176 times. So the engine remembers the reason it last delivered and calls a second
callback, `on_reason_change`, when the kind differs (`has_shape_of` in `state.rs`). Only the kind
counts, and a permission wait's `waitKind`. Tool calls move `currentTool` and `pendingCount` on
nearly every event, which would be about four pushes a second per session. A question raised while
an approval is open stays `permission` throughout, and its card must still swap its mark. The
session manager emits this as `activity-reason` and not as `activity`, because the notifiers, the
turn-end automations, the terminal submit scheduler and the interval recorder all read an
`activity` event as a real transition.

`since` (epoch ms) is `needs_user_since`: when the session first entered a state that needs the
user. It spans both `idle` and `permission`: a crossing between the two keeps the original time.
Only the return to `thinking` clears it. The page shows the elapsed wait with it ("Idle for 12m")
in the task card's tooltip. `format_activity_reason_text` writes the text and
`activity_reason_icon` picks the icon. `use_activity_reason_tip` puts them together and moves the
clock on each second while a wait is open. The bottom panel's session tab asks the same hook. All
three are in `crates/renderer/components/board/src/`.

`stopped` is not the engine's either. The session manager adds it to an idle reason while the board
has stopped the task (`set_task_stopped`, called from the run log through
`crates/main/automations/src/runner/stopped_mark.rs`), in every push and every read of the reason, so the
card draws `agent-stopped`. The turn-end rows run after the idle's own push, so a stop goes out as a
refresh of the reason, and a card's toast and desktop notice stay on the one idle. The phone's
reason leaves it out.

`inOwnCall` is not the engine's. The core adds it to the page's push (`mark_own_call_idle` in
`crates/main/ipc/session-handlers/src/sessions/messages.rs`) on the idle that ends the turn in which
the session moved its own task or paused its own workflow, while that call is still taking effect.
The call ends the session about 1.5 s later (see
[A call that ends the caller's own session](../sessions/suspend-and-cleanup.md#a-call-that-ends-the-callers-own-session)),
so the page raises no "Agent finished" toast and moves no bottom panel focus for it
(`ends_own_call_turn`). The desktop notifier skips the same idle. A permission prompt in that turn
still notifies both ways.

The page picks an icon and a label by the kind. The kinds that describe the agent itself use the
shared `@kangentic/branding` activity marks through `ActivityMark`, so they match the card's mark
(`idle` -> `agent-idle`, `permission` -> `agent-question` or `agent-approval` by its `waitKind`,
`turn-active` -> `agent-working`). The kinds that name a cause have no mark in that set and use
Lucide icons (`tool` -> Wrench, `subagent` -> Users, `background-shell` -> Terminal).

### The kind of a wait

A `permission` wait is a question the agent asked or an approval it wants (`PermissionWaitKind`:
`question` or `approval`, GitHub #452). Each adapter says which at the source, in the `waitKind`
field of the `idle:permission` event. Never in `detail`, because other code compares that whole
field with the word for a permission wait. A hook adapter tags its entry with a directive
(`set_wait_kind`, `set_wait_kind_when`, `append_permission_wait_for_tool`, see
[bridge scripts](../../integrations/agents/bridge-scripts.md)); a parser sets the field itself. Which
agents report it, and from what signal, is each agent's doc.

The engine keeps it as `permission_wait_kind` beside `permission_pending`. The wait that raised the
flag sets it (the newest wait wins), and everything that clears the flag clears it: the awaited
call's own start or end, a depth-0 tool event the engine cannot tell apart from it, Prompt,
Interrupted, TurnFailed, a SubagentStart the awaited call started, a non-permission Idle, a forced
state, a rejection read from the transcript and a final TurnRetrying. The permission reason carries
it as `waitKind`, absent when the agent did not say, and the debug overlay shows it as Wait kind.
The phone gets it too (protocol 0.26.0): `activity_reason_wire` builds the phone's reason field by
field and adds `waitKind` only when there is one, so the desktop-only `stopped` and `inOwnCall` never
reach the phone. The `input-required` push carries its own `waitKind`, so a phone titles it "Agent
has a question" or "Agent needs your approval".

Every new wait an adapter reports needs an end the engine already clears on, and the end must not
fake a turn end: a plain non-permission Idle from a parser is read as the agent's own Stop
(`TurnEndSource`) and runs the column's turn-end automations. A wait must also land after its own
tool's `tool_start`. Before it the engine cannot name the awaited call, and a depth-0 tool start
clears a wait whose call it cannot name. The output tracker leaves a wait alone (its silence timer
fires only while `thinking`, and output forces thinking only from `idle`), but a match of the
agent's idle prompt does end it.

A parallel sibling that finishes does not end a wait. A live run of 0.74.0 showed why: Claude ran a
ToolSearch beside AskUserQuestion, the question opened, and the search ended 30 ms later. The engine
took the newest call (the search) as the awaited one, and its end cleared the wait, so the card
showed thinking under an open question. The rules in `update_permission` close it:

- The awaited tool (`permission_awaited_tool_id`) is the newest pending entry the event's `tool`
  names, and the stack top only when the event names none or names no pending call. Claude, Qwen
  and the appended Codex, Antigravity and Grok hook waits carry `tool`, except Antigravity's status-derived approval wait, which names none and so awaits the newest call in flight; Grok's `permission_prompt`
  wait, which comes from a notification and not from a tool start, does not. The usage
  accumulator credits the waited call by the same rule.
- The other pending ids at that moment are the wait's siblings (`permission_sibling_tool_ids`). A
  depth-0 ToolEnd of a sibling leaves the wait open and drops that id.
- Another call's depth-0 ToolStart or ToolEnd clears the wait only when the engine cannot tell it
  from the awaited call: the event carries no `toolId`, or the awaited call has none. With both ids
  known, the wait stays open until its own call starts or ends, the transcript poll reads a denial,
  or the turn ends (task #952).
- A SubagentStart clears it only when the awaited call is one that starts subagents. The adapter
  marks those calls on their `tool_start` (`launchesSubagent`, from the `markSubagentLaunch`
  directive; Claude names `Agent` and `Task`), and the engine keeps the mark on the pending tool. A
  parallel subagent started in the same batch says nothing about the prompt (see
  [Permission flag](predicate.md#permission-flag) for the overnight case that showed it).

### Durable activity-interval history

The engine's own state is in memory only. `needs_user_since` and every other field is lost when the
session is removed or the core ends. `events.jsonl` is no substitute, because it records raw hook
events and not committed transitions. An `idle` event cancelled by the 400 ms stability window still
appears there, and a watchdog's idle commits with no raw event at all.

`crates/main/activity-engine/tracking/src/activity_interval_recorder.rs` records every committed
change of disposition (`disposition_of`: `active` for `thinking`, `idle` for both `idle` and
`permission`) in the per-project `session_activity_intervals` table. There is one row per interval
and not per transition, so a crossing between `permission` and `idle` does not close and reopen a
row. Both dispositions are recorded. Active time as the inverse of idle time would need exact session
boundaries across resumes and pauses, and would break without a sign on a row a crash left open. Each
row carries the engine's own `enter_trigger` / `exit_trigger` labels, so a reader can tell the agent's
own stop (`event:idle`) from a watchdog's guess (`timer:stale-thinking`), and a human reply
(`event:prompt`) from the agent resuming itself (`event:prompt:pty-activity`, `force-thinking`).
`started_ms`/`ended_ms` (epoch integers, for the arithmetic and the index) are mirrored by
`started_at`/`ended_at` (UTC ISO 8601 text). The store derives the mirror from the same value, so the
two cannot drift.

The `kangentic_get_activity_intervals` MCP tool (see
`docs/integrations/mcp-server/session-tools.md`) and `kangentic_query_db` read the table directly.
The usage page reads it through `ActivityIntervalStore::activity_totals`, which sums the closed
`active` and `idle` intervals of a time window. The answer of `usage:getDashboardStats` has them as
`activeMs`, `waitingMs` and `activeSessionsCovered`, for the Avg Active tile with its waiting line and
the per-project Avg Active and Avg Waiting columns. The covered count is every session with a closed
interval of either kind, so both averages divide by the same number, and a session that only waited
counts. This ledger covers fewer sessions than `usage_history` does, because it came later, so the
averages are never over the Sessions count.

The completed task view reads the same ledger for one task (`for_task`, from
`crates/main/ipc/task-lifecycle/src/tasks/task_report.rs`), its own agent's rows only. `assemble_task_report` clips
the closed intervals to the task's span and cuts them at each move, so every band names the column it
ran in. Active is an `active` interval and waiting an `idle` one.
An approval is an idle interval whose `state` is `permission`. Because a `permission` to `idle`
crossing stays inside one row, a row counts as an approval or a plain wait by the state it OPENED
with, so the approval share is approximate. Where two sessions overlap (an isolated column's own
session beside the main one), the band that started first keeps the overlap, so a shared stretch
counts once and the Route legend adds up to the lane drawn above it. A run's own row keeps its
session's full time. A task with no closed interval (one from before
2026-07-23) reports `activity: null`, and the view falls back to Agent runtime.

The recorder skips transient sessions (a Command Terminal, a workflow's own agent) with one
exception: a task's Design agent (#1497). It runs transient under a made-up task id, so its rows
are written under the real task's id with `agent` = `design`, and every other row carries `task`.
`for_task` reads one agent at a time and `activity_totals` reads only the rows of `task`, so a Design
agent's time reaches neither the Usage page nor the task report. `kangentic_get_activity_intervals`
reads it with `agent: "design"`. A Design agent's end removes its session before its exit lands, so
the removal is what closes its open interval.

`kangentic_wait_for_turn` (`crates/main/agent/mcp-http/src/tools/turn_wait.rs`) reads the live engine rather
than this ledger: the state, and the list of recent transitions for when the last turn ended. An agent
idle since before the caller's message therefore does not read as finished. See
[Session tools](../../integrations/mcp-server/session-tools.md#kangentic_wait_for_turn).

The end of the core leaves the interval it was in open (`ended_ms IS NULL`). Overnight, such rows
read as agents still waiting hours after their sessions had ended. So the first open of a project
after a start closes them (`close_intervals_left_open`, called from `resume_suspended_sessions` before
it starts any session, task #952). A row closes at its session's recorded suspend or exit time with
`exit_trigger` `app-quit`, and with neither recorded at its own start with `app-crash`, so the sweep
never adds time the session may not have spent. A session this core already runs (a phone started it,
the project was open before) keeps its row. Readers still filter open rows.

Each row also records what kept the session in its state, `reason_kind`, the activity reason's
kind when it opened. A thinking span splits where its reason crosses into or out of
`background-shell` (the `activity-reason` event, triggers `reason:background-shell` and
`reason:turn-work`), so an ended turn held by a hung command is a row of its own. Splitting on
every kind change would write a row per tool call. A session that starts out `thinking` opens an
`active` row (`enter_trigger` `seed`) once, even when the seed is emitted again. Skipping that window
lost a seeded session's whole first turn: one run's Code Review sessions recorded 38 of 709 minutes,
and one review's first 6h35m had no row.

Priority ladder: `permission > tool > subagent > background-shell > turn-active > idle`. The reason follows the committed state. A forced transition (Interrupted, `force_idle`) can differ from what the predicate alone says, and then the reason follows the transition.

## ActivityDetectionStrategy variants

Each agent declares where its activity comes from, as an `ActivitySource` in the `Runtime` of its bridge (`crates/main/agent/bridge/src/agents/`):

| Source | Hooks? | Terminal output? | Used by | Meaning |
|------|-------------|---------------|---------|-----------|
| `Hooks` | Yes, alone | No | Claude Code | Only hooks move the state. Terminal output is ignored for it. |
| `Pty` | No | Yes | Aider, Warp, Ollama | No hook protocol drives the state. The output tracker forces idle after 3 s of silence, or at once when the adapter's `detects_idle` finds the agent's input prompt. |
| `HooksAndPty` | Yes, first | Yes, as a fallback | Gemini, Qwen, OpenCode, Kilo, Copilot, Grok, Antigravity, Codex, Kimi, Goose, Cursor, Droid | Hooks decide when they fire. The first hook event that shows work turns the output tracker off. |

What differs among the agents with both:

- **Kimi** has no hooks. Its `wire.jsonl` history is the structured source, and its first read turns the tracker off.
- **Codex** opts out of that (`history_suppresses_output_guess` is false), so a session whose hooks Codex did not confirm keeps the tracker. The program status parsers of Goose and Codex opt out too, because they report only the waits on the user.
- **Goose**'s hook plugin runs its commands with `sh -c`. On Windows its spawn adds Git for Windows' `bin` folder to PATH when no `sh` is there. With no Git for Windows its hooks never fire, and the tracker carries activity (see `docs/integrations/agents/goose-cli.md`).
- **Grok** depends on the fallback: its project hooks are skipped without a word in a folder it does not trust, so the tracker carries activity until trust lands.
- **Antigravity**'s hook events are `session_start` (SessionStart, log-only), `prompt` (PreInvocation), `tool_start` (PreToolUse, every tool, not wired for an agy in a WSL distro), `tool_end` (PostToolUse) and `idle` (Stop). Its status line adds an approval wait, plan-mode changes and the end of background work. Its hooks never fire in `-p` print mode, where the tracker carries detection (the silence timer and the `? for shortcuts` footer).
- **Cursor**'s project hooks report only a session screen. A print run reports on its stream-json instead (`docs/integrations/agents/cursor-cli.md`).

An agent of either kind that reads the terminal may have an idle prompt to look for. Without one, idle comes from the silence timer.

## Stability window (400ms)

When the predicate flips from `thinking` to `idle` because of a Stop event or a counter that emptied, the engine waits 400 ms before it emits the transition. A thinking signal in that time cancels the pending idle. This prevents the flicker of hooks that arrive out of order.

These idles skip it:
- `Interrupted` (Esc), which is immediate
- `TurnFailed`, and a retry that ends the turn's open work
- `force_idle` (from terminal output, already 3 s of silence in `PtyActivityTracker`)
- The stale-thinking watchdog (already 180 s, or 30 s on a heartbeat-forced turn)

`EngineOptions::idle_stability_window_ms` sets it. Tests set it to 0.

## Heartbeat recovery and idle provenance

For an agent with hooks alone (Claude) the output tracker never fires, so the status file's heartbeat is the only thing that can force thinking. `SessionTelemetry::process_status_update` runs on every change of `status.json`. If the engine is idle and the agent's cumulative **output** tokens grew while it was idle for more than 1 s, it calls `force_thinking`: the agent resumed generating without a hook. It never looks at input. Claude's `totalInputTokens` is the current size of the context, which climbs while the agent is parked with no generation, so a sum of both would flip a correct idle to thinking (#295 / #297, fixed in #298).

Output alone is not enough. A parked session still ticks `total_output_tokens` upward for its own housekeeping (compaction, summaries) with no turn-start hook, and the heartbeat read that as a resumed turn and pinned a parked agent active (task #294). So the engine records where an idle came from, in `idle_authoritative`:

- **Authoritative** (true): the agent told us the turn ended. That is a non-permission `Idle` hook, an `idle_hint` that cleared the turn, `Interrupted` or `TurnFailed`, or a `turn_retrying` whose turn had already wound down or ended, which the engine treats like a final `TurnFailed`. A watchdog's `Idle/Timeout` does not count. `mark_idle_authoritative` (see below) is the one writer outside the hooks.
- **Fallback** (false): we only guessed. A watchdog reset a stuck holder, `force_idle` ran, or the session is new and never started.

The heartbeat may force thinking only on a fallback idle. That ends the housekeeping case and keeps the net's real job: a lost turn-start hook leaves a fallback idle, so the net still fires. The price is a rare false idle that corrects itself, when every hook of a new turn after an authoritative idle is lost. It lasts until any hook lands.

One caller asserts this from outside the hooks. The ordinary restart after a settings change (`restart_for_settings_change` with no message) starts the agent again with `--resume` and no prompt. The CLI's context reload is an internal turn that fires no hooks while `total_output_tokens` grows, which is exactly what the heartbeat forces. So a model switch from the context bar painted a parked agent `thinking` for 30 s. `mark_idle_authoritative` sets the flag on a session that is already idle and commits no transition. It does nothing in three cases: the engine is disposed; the session has no engine state yet (a respawn still waiting in the queue, whose resume is **not** covered and can still be forced); or the session is not idle.

Two status writes are never proof of work, because they compare the totals of two different
conversations. One is a session's first write, whose stored usage is only the spawn's model while a
resumed conversation reports its whole history. The other is a write whose agent session id differs
from the last one reported (a `/resume` or `/clear` inside the session). `process_status_update`
takes either as a new baseline, so it neither forces thinking nor keeps a thinking state warm.
Without it a Command Terminal resumed from its Earlier list, or switched with `/resume`, read as
working for the heartbeat's 30 seconds.

For Claude, a write whose id the session has not adopted never reaches the baseline at all. Every
process started with the session's `--settings` writes the same status file, and Claude Code's
background daemon runs an empty spare beside the conversation it moved. A changed id is adopted
only after a SessionStart hook that moved the conversation named it
(`ConversationSwitchGate`, see [Mid-session fork reconcile](../../integrations/agents/session-history.md#mid-session-fork-reconcile-clear-moves-the-conversation-to-a-new-id)).
A write from any other writer returns before the usage, the heartbeat and the stale-thinking
refresh, so the spare's zeros never reset the baseline.

The same function is also rung 3 of the delivery ladder for a column's message, called with a message so that it rides the spawn as the CLI's prompt argument (see [Command Injection](../automations/command-injection.md)). That call skips the assertion on purpose: a resume with a prompt starts a real turn, so the heartbeat is right to force thinking. A message that cannot ride the command line (lines a `.cmd` shim launch would flatten, or over the cap) is the exception. The engine keeps it off, asserts idle on the new session itself, and the restart types it in (see [How the resume prompt arrives](../sessions/resume.md#how-the-resume-prompt-arrives)).

The heartbeat also keeps a thinking session warm: `mark_thinking_signal` refreshes `last_signal_at`, so the session survives the 180 s stale-thinking watchdog. It does so only on proof of work, which is output tokens that grew since the previous status write and no `idle_hint` pending. Each condition closes a false active state that a parked TUI's repainting status line caused:

- **No `idle_hint` pending.** The agent reported that it waits for input, so its repaints are noise (task #294).
- **Output grew.** The reload of a `--resume` fires no turn hooks, so no `idle_hint` arrives when it finishes and Claude parks. Only output that stopped growing ends the churn that would starve the watchdog (task #331). A live generation keeps growing, and its streaming keeps `last_pty_output_at` fresh too (#246).

That closes the signal's side. A parked TUI that repaints with no gap over 180 s would still hold the stale-thinking net through `last_pty_output_at` (task #364). So the heartbeat's `force_thinking` is the only caller that sets `turn_forced_by_heartbeat`, and the watchdog reads it to ignore terminal output for such a turn and to fire after 30 s. See [the stale-thinking watchdog](watchdog.md#3-stale-thinking-watchdog-180s).

## Ctrl+C user-interrupt synthesis (3s)

When the user presses Ctrl+C in a session terminal, the page tells the core (`notify_user_interrupt`) beside the `\x03` it writes to the terminal. Telemetry arms a 3 second timer for the session. After it, if the engine is still `thinking` and work is open (a pending tool, or an active turn with `subagent_depth` 0, since a live subagent's own Stop settles the turn), telemetry makes up an `Interrupted` event whose `detail` is the reason (`user-ctrl-c`, or `idle-prompt` for the path below). A Ctrl+C still does so while a subagent is live, because the user asked for the interrupt. The engine then clears all counters and goes idle at once.

If Claude's hooks already settled the state in that time, nothing happens. Several quick presses count as one, because each arms the timer anew.

A prompt the agent's own hook reports ends a Ctrl+C window early (`note_prompt_submitted`, called before the engine sees the prompt). Claude Code puts an interrupted prompt back in the input, and a user who fixes it and submits again inside 3 s has started a new turn. Before this check the window fired on that live turn and committed a false idle. The idle moved the turn's transcript anchor past the message just sent, so a column's Text match on the user's message read none (task #1149).

Now the prompt clears the window, with no idle and no new turn stamp. When the window would have fired, the engine discards what the stopped turn left in flight, its pending tools and subagents (`discard_interrupted_turn_work`), and the open-work ledger closes the same calls, as it does for a made-up `Interrupted`. The turn end then reads from where the first submit began, both messages included.

Only a prompt stamped after the Ctrl+C counts. The stopped turn's own UserPromptSubmit can reach the core after the Ctrl+C does, and its hook stamped it earlier. A prompt guessed from terminal output (`PromptReason::PtyActivity`) never ends the window. Two cases can misread the order. A Ctrl+C pressed before the hook's program has started reads as a new submit. A hook stamped by another clock (a WSL distro after the computer slept, a remote host) can be out of order either way. In each case the window fires, or the turn waits for the agent's own hooks, as it did before the check.

Without this path, a Ctrl+C whose hooks are lost has to wait for the 5 minute stuck-pending-tools watchdog.

### The idle prompt arms the same window

Live hooks make the output tracker ignore the agent's idle prompt. An adapter whose idle prompt paints only between turns declares `idle_prompt_ends_open_turn`, and then a match seen while hooks are live arms this same window, with `idle-prompt` as its detail (`notify_pty_idle`). A line the agent's hooks write inside the window drops it (`notify_hook_lines`), since a live hook proves the turn is running: a footer can paint just before the next turn's first hook. So does new terminal text after the prompt (`notify_pty_data`), which means the match came from a tool's output rather than the footer. A status line's events do not drop it. A repeated prompt keeps the first deadline, and the window never ends a turn a live subagent holds. A Ctrl+C window is kept through all of these, and keeps its own detail. Only a new prompt ends one, as above.

Antigravity and Droid declare it. Measured on agy 1.5.13: an Esc during a tool fired neither PostToolUse nor Stop, so the engine held the turn with the tool pending until the next prompt, while the `? for shortcuts` footer was already on screen. An approval dialog keeps the `esc to cancel` footer, so a wait on the user does not match. Droid 1.30.0 is the same for an Esc, and its empty input box is the match ([Droid](../../integrations/agents/droid.md#turn-ends)).

## Open work

The engine's counters exist to paint the card, and a reset that is right for a card says nothing
about whether the work ended: the background-shell hatch drops a shell five minutes after it became
the only thing holding the turn, unless something shows it alive, and a watchdog or a non-permission idle empties the pending tools. Overnight, three failures came
from reading a reset as an end. A recovery nudge typed into a permission prompt the engine had
lost. An automatic pause stopped agents whose own gate was still running in the background. The
workflow step check judged a session by its reply's wording, with the same gate running each time.

`OpenWorkLedger` (task #952) keeps its own record from the same hook events. `SessionTelemetry` feeds
it each event after the engine has seen it, and only an event that says the work ended closes an
entry:

- **A tool call** opens on its `tool_start` and closes on its own `tool_end` (by id, else the newest
  open call of that name), on its move to a background shell, on `interrupted` or `turn_failed` (a
  synthesized interrupt included), on a `prompt` that ends a Ctrl+C window in its place (see
  [Ctrl+C user-interrupt synthesis](#ctrlc-user-interrupt-synthesis-3s)), on the main agent's turn
  end, on a denial read from the transcript, and at the session's end. A `subagent_start`, any
  other `prompt`, an `idle_hint` or a reset closes nothing.
- **A background shell** opens when the engine starts holding a named shell, so an exempt service
  never opens. It carries the command that started it: an anonymous launch's, or the `tool_start`
  detail of the call the CLI moved to the background (a foreground Bash at its timeout, a
  `Monitor`), carried by that call's own id so a parallel launch never lends it its command. It
  closes on an end that names it, a PID exit (except the one hold that stands for all of an agent's
  background work, `BACKGROUND_HOLD_ID`, and [a guessed PID](background-shells.md#a-guessed-pid) of an
  agent that reports its shells' ends) or transcript drain the watcher applied, the
  transcript's notice even after the engine drained the shell on a guess (the watcher keeps asking
  about ledger-only ids), its own time limit a minute past (a `Monitor`'s `timeoutMs`, see
  [Background shells](background-shells.md)), being marked a service (also one the
  engine no longer tracks), and the session's end. The hatch closes nothing.
- **A subagent** opens on its `subagent_start` and closes on its named `subagent_stop`,
  `interrupted`, `turn_failed`, a `prompt` that ends a Ctrl+C window, and the session's end. One started before the main agent's latest
  turn end is background work.

`SessionManager::open_work` reads it. Each spawn starts the session's ledger empty, so a resumed
agent carries nothing its old process left open. Two readers act on it. The automated keystrokes
guard holds every automated key while a tool call is open (see
[Command injection](../automations/command-injection.md#the-automated-keystrokes-guard)). The
workflow step check reads open background work as still working, and holds a move while a shell is
open. A lost end fails safe: Kangentic types nothing while an entry is open, and the workflow's
working wait bounds how long it waits. A running workflow's turn is judged at the agent's Stop even
while a shell holds the session (`on_turn_ended_held`, see [Activity event types](event-types.md)),
and the wait counts from when the oldest open entry started.

## Resume reconciliation (deliberately none)

When Kangentic restarts, the engine starts clean while the session's shell may still have living descendants. An early version listed those at the resume and adopted them as anonymous background shells. **It was deleted, and must not come back:** the engine had no way to drain the adopted count, so a resumed session sat in `thinking` forever.

The resume path now adopts nothing. Surviving shell-like descendants go into the watcher's first-cycle list of helpers (`pre_existing_helpers`), so they are treated as helpers rather than as background work. That takes in too many at a resume, on purpose.

## Observability

### TaskCard hover tooltip

The activity mark on each task card, and on each bottom panel session tab (which shows the shell on a second line), sits in the app's Tooltip through the same `use_activity_reason_tip`. The label leads with one icon per reason kind: "Running Bash", "2 subagents active", "1 background shell (bdrb9enzm)", "Asking you a question for 2m", "Waiting for your approval for 1m", "Waiting on you for 2m" (a wait of unknown kind). The mark's `aria-label` is the same text, so a screen reader hears the reason once, without hovering.

### Activity Engine Debug Overlay (Developer settings tab)

A global setting under **Developer → Activity Engine Debug Overlay** shows a floating panel with the live state of the engine. It is global because Developer is a system tab, and no project can override it. It shows:
- Current activity + reason for each running session
- Raw counters (tools, subagents, bg shells)
- **Compensation counters**: how often the engine recovered without a sign on the card. In a clean session the counters of the watchdog and of forced transitions read 0 (`stale_thinking`, `bg_shell_hatch`, `stuck_pending_tools`, `stuck_subagent`, `force_thinking`, `force_idle`, `unmatched_bg_shell_end`). Four others are harmless and can be above 0:
  - `ignored_inner_subagent_stop`: inner stops without a name that the engine discarded. Any session that ran subagents has some.
  - `duplicate_subagent_stop`: second named stops from subagents that were prompted again, and late stops from agents a reset already released (task #759). It also counts a `SendMessage` continuation's own stop when its first run's late stop already released the slot the two share (task #835).
  - `duplicate_subagent_start`: starts for a subagent id that is already live, which took no second slot (task #835). When both duplicate counters rise for one agent, its first run's stop landed after the restart.
  - `internal_agent_tool_event`: tool events from internal CLI agents the engine only logged, see [Internal CLI agents' tools](predicate.md#internal-cli-agents-tools).
- The latest of the 50 transitions the engine keeps (`kangentic_devtools_engine_state` reads all of them)
- **Terminal output over time**: how much output arrived in the last 120 seconds, in steps of 100 ms, drawn by `ActivityTimeline` beside the watchdog's deadline. The engine counts output only in a build with the tools for developers, so it is empty in any other.

It asks for the engine's state every 2 seconds. It is off by default.

### Reading a transition trace

Each entry of the 50 recent transitions carries a `trigger` that names what caused it:

| Trigger | Meaning |
|---------|---------|
| `event:<type>` | A hook event drove the transition, e.g. `event:tool_start`, `event:prompt`, `event:idle`. |
| `event:<type>:<detail>` | A hook event with a detail qualifier, e.g. `event:idle:permission` (paused awaiting approval). |
| `event:bg-shell-ended:<shellId>` | Id-keyed named drain - the watcher saw a named shell's OS process leave the tree (Tier A PID-exit). Not for [a guessed PID](background-shells.md#a-guessed-pid) of an agent that reports its shells' ends. |
| `event:bg-shell-ended:transcript` | Definitive drain - the watcher observed a tracked shell's own terminal `<task-notification>` directly in the durable session transcript (task #386). Fires independent of process-tree count or output-file state; distinct from the Tier A label above even though both are id-keyed. |
| `event:bg-shell-ended:expired` | Time-limit drain - a held shell's own time limit (`expiresAfterMs`, a Monitor's `timeoutMs`) passed a minute ago and no end notice closed it (`end_expired_holders`). |
| `event:bg-shell-ended:watcher` | Tier B count-heuristic drain - an anonymous shell reclaimed by the descendant-count drop. |
| `event:bg-shells-adopted` | Living descendants were adopted as anonymous shells. No resume does this any more (see [Resume reconciliation](#resume-reconciliation-deliberately-none)). |
| `event:bg-shell-service:mcp` | The agent marked background shells as services through `kangentic_mark_background_service`, which moves them out of the shells that hold the session and closes the open-work entry of each id it names (see [Opting a background shell out of the hold](background-shells.md#opting-a-background-shell-out-of-the-hold)). |
| `event:permission-rejected:transcript` | A denied permission prompt (task #640) - the transcript poll found an error `tool_result` for the awaited tool id in the agent's durable session transcript, a signal no hook can deliver. See [Permission flag](predicate.md#permission-flag). |
| `force-thinking` | PTY tracker / heartbeat recovery forced thinking (predicate saw no holder). |
| `force-idle` | Silence in the terminal, the agent's own idle prompt or files, or a dead shell forced idle. |
| `timer:stability` | The 400ms idle stability window expired and committed a pending idle. |
| `timer:bg-shell-hatch` | A bg-shell sole-holder hold fired (named 5-min cap or anonymous 30s grace; same label, different threshold). |
| `timer:stale-thinking` | The stale-thinking watchdog fired (`turn_active` held alone, matching Idle never arrived); 180s cap, or 30s when the heartbeat had forced the turn (see [Fast heal for the heartbeat-forced case](watchdog.md#3-stale-thinking-watchdog-180s)). |
| `timer:stuck-pending-tools` | The stuck-pending-tools hold fired (orphaned `tool_start`, lost `PostToolUse`); 5-min cap, or 180s when an `idle_hint` was pending. |
| `timer:stuck-subagent` | The stuck-subagent hold fired (`subagent_depth` above 0). Two causes: a named `subagent_stop` was dropped after its inner stop without a name was ignored (#237), or a wedged CLI never resumed during a live retry hold that kept the depth (#532). 5-min cap, or 180s when an `idle_hint` was pending. |
| `interrupted` | An Interrupted event (Esc / Ctrl+C, real or synthesized) reset all counters. |
| `event:turn_failed:<error>` | A `turn_failed` event (Claude `StopFailure`, a TERMINAL service/API error) reset all counters and committed idle; `<error>` is the error type (e.g. `authentication_error`). |
| `event:turn_retrying:<error>` | A `turn_retrying` event (Claude `StopFailure`, a TRANSIENT auto-retried error). It held the session `thinking` if the retry was live, or committed idle if the turn had already wound down or ended; `<error>` is the error type (e.g. `server_error`). |

Each transition also carries an optional text of what changed in the counters (`changes_to` in `state.rs`): `"tools +1"`, `"subagent +1"`, `"bg -1, turn no"`, `"perm yes"`. Numbers show their difference, and the turn and the permission show their new value.

### Trace capture and replay (dev only)

In a build with the tools for developers, `trace_recorder.rs` writes two JSONL files into each session's folder:

- `pty-chunks.jsonl` - one `{ts, length}` line per piece of terminal output, without its text
- `status-deltas.jsonl` - one `{ts, ...usage}` line per change of `status.json`

Both files rotate at `TRACE_FILE_MAX_BYTES` (10 MB) with one rotated copy kept (`.1` suffix), about 20 MB per file at most. The recorder is always on in such a build, so the data is there when a report comes in after the fact. A build for users never writes them.

`kangentic_devtools_capture_trace`, which only such a build has, puts these files and `events.jsonl` together as one trace.

### Invariant property testing

`crates/main/activity-engine/engine/fixtures/activity-engine-any-story.json` holds random stories, told to 0.74.0's engine and recorded step by step. The test `does_the_same_in_any_story` tells them to the engine and compares each step. They cover orders of events that no real session produced.

## Synthetic events

Two cases put an event into the activity log that no agent sent (`on_synthetic_event`):

- **Watchdog `Idle/Timeout`:** when any of the five holds fires. It is logged before the change of state it causes.
- **`BackgroundShellEnd` of a natural exit:** when the watcher infers that a background shell ended. Its detail is `natural-exit` for an anonymous shell found by the falling count. For a named shell it is the shell id, once its PID left the tree. Two are left out, because the agent reports the end itself: [a guessed PID](background-shells.md#a-guessed-pid) of an agent that reports its shells' ends, and the one hold of an agent that reports a single boolean ([Background commands](../../integrations/agents/background-commands.md#an-agent-that-reports-one-boolean)).

## Test infrastructure

0.74.0's own code was run on made-up and captured cases, and the answers were recorded. The tests give the same cases to the Rust code and compare every step:

1. **Engine** (`crates/main/activity-engine/engine/src/tests.rs`): written stories, stories in which a callback calls the engine again, and the random ones.
2. **Around the engine** (`crates/main/activity-engine/tracking/src/recordings/`): telemetry, the shell watcher, process trees, the output tracker, the Ctrl+C window, the ledgers and the intervals.

## Configuration

### `EngineOptions`

| Field | Default | Limit of |
|-------|---------|----------|
| `bg_shell_escape_hatch_ms` | 300 000 | Named background shells, pending tools and subagents |
| `bg_shell_only_grace_ms` | 30 000 | Anonymous background shells |
| `stale_thinking_timeout_ms` | 180 000 | A turn without any other holder |
| `stale_after_idle_hint_ms` | 180 000 | Pending tools and subagents while an `idle_hint` is pending |
| `stale_after_heartbeat_forced_ms` | 30 000 | A turn the heartbeat forced |
| `idle_stability_window_ms` | 400 | The wait before an idle is reported |
| `is_development` | false | Whether terminal output is counted for the overlay |

The engine asks its owner whether a session is held (`is_held`). It is while its silence proves nothing. That is while the link to its SSH host is down, and while its shell has not run the line that starts the agent ([a slow start](../sessions/agent-absence-sweep.md)), whose wait outlasts the 180 s watchdog. A watchdog that comes due waits instead of forcing idle, and asks again every 5 s (`HELD_RECHECK_MS`). When the link is back, the time the silence counts from starts anew. After a slow start the line's own output does that.

### Global setting

`developer.activityDebugOverlay` enables the debug overlay for every project on this install. It has no per-project override and is false by default.

### Environment variables

- `KANGENTIC_BG_SHELL_WATCHER=0` - disables the background shell watcher. What is left then is the grace of a sole holder.

## History

The current design (v2) replaced a state machine with three guards whose concerns overlapped: one that kept a subagent from waking the session during a permission wait, one that deferred the stop until subagents finished, and one that deferred it until background shells finished. Around them were hand-offs between the guards, a 45s stale-thinking watchdog, a 10-min escape hatch for the third guard, and a `pendingPermissions` counter with rules of its own for nested subagents.

One predicate and the process-tree watcher replaced all of it. They found nearly every natural exit of the cases that motivated the rewrite.
