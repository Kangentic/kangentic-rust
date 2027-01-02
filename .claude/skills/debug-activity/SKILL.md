---
name: debug-activity
description: Diagnose activity-engine issues in the Rust app - a task shows active or idle wrongly, the board indicator is stuck, false thinking or false idle, activity engine debugging playbook
---

# Debug activity

How to find out why a task's indicator is wrong: active when the agent is done, idle while it works, or stuck.

`docs/architecture/activity/activity-engine.md` describes the engine. It names the Electron files, and the behavior
is the same here. Read its section instead of working the behavior out from the symptom.

**Look first at who is wrong.** If the engine's state is right and one screen counts or groups it wrongly, the
engine has no bug. Every screen asks `is_active` of `crates/shared/domain/src/activity_engine.rs`
(`.claude/rules/rust-agents.md`). This skill is for a wrong state in the engine.

## Is it a bug of the port, or one of 0.74.0?

The port copies 0.74.0, bugs included. Play the same events to both before you change anything:

- **Only the port is wrong.** Fix the port, and pin it with a recording of the original.
- **Both are wrong.** The port is right. Name it in your report and change nothing.

## Working rules

- **Evidence first.** Reproduce the symptom from a real `events.jsonl`. Never argue from what the board shows.
- **Say whether it is a bug or meant so.** A board that stays active while a test runs in the background is right.
- **The smallest fix.** Do not rebuild the engine for one sign.
- **Pin it.** Each confirmed bug gets a story in the recording, see below.
- **See it fail.** Switch the fix off, and see the new test fail. Then switch it on.

## The one rule

```
thinking if (turn_active or subagent_depth > 0 or holding_shells > 0), and no permission is open
```

`SessionState::derived_activity` in `crates/main/activity-engine/engine/src/state.rs`. An open permission
question always shows as `permission`. So one of two things is wrong: an input of the rule, such as a counter that
stays too high, or a watchdog or a forced change that overrode it. Find out which.

**`exempt_shells` is left out on purpose.** Those are shells that the agent called a service, by
`--kangentic-no-activity-hold` in their command or by `kangentic_mark_background_service` (trigger
`event:bg-shell-service:mcp`). They hold nothing. A session that reads idle beside one is right.

## Evidence, in this order

1. **The session.** `kangentic_find_task`, then `kangentic_list_sessions`. A task can have several.
2. **The events.** `kangentic_get_session_events`, with `eventTypes` and `since` to make it short.
3. **The engine.** `kangentic_devtools_engine_state` for one `sessionId`. Read `recentTransitions` and
   `compensationCounters`. It needs a preview.
4. **Around it.** `kangentic_get_session_files`, `kangentic_tail_logs`, `kangentic_get_transcript`.

A pasted screenshot has its time in its name (`pasted-image-<epochMs>.png`). Give that to `since`.

A session's files go when the session is cleaned up. Copy them out first.

## Reading a trace

- **The counters are 0 in a clean session.** One that is not names the way the engine helped itself:
  `bgShellHatch`, `staleThinking`, `stuckPendingTools`, `stuckSubagent`, `forceThinking`, `forceIdle`,
  `unmatchedBgShellEnd`, `ignoredInnerSubagentStop`, `duplicateSubagentStop`, `duplicateSubagentStart`. Start there.
  `internalAgentToolEvent` is harmless.
- **How a shell ended** is in its label. `event:bg-shell-ended:<shellId>`: its process is gone, which for Claude
  counts only when nobody guessed that process. `event:bg-shell-ended:transcript`: the agent's transcript said so. `event:bg-shell-ended:watcher`: one
  without an id, by counting.
- **Each transition says what changed:** `turn yes`, `tools +1`, `bg -1`.

## When a watchdog fires

At the time its silence began, plus its limit, plus the time in which a new event can still change it. A turn does not wait
for that last one. `Hold` in `watchdog.rs` has all of it:

| Hold | `silent_since` counts from |
|------|----------------------------|
| shells | since shells alone hold the session. Only a sign that they live moves it |
| tools | the last event or output |
| turn, subagents | the last event or output. Only the last event, when the agent seems parked |

`threshold_ms` picks the limit from `EngineOptions`. Read the numbers there. Do not copy them into a report.

A turn that only the heartbeat started has a much shorter limit. The same trigger and counter are used, so only
the time between the last event and the change tells the two apart.

## Known signs

Read [references/failure-signatures.md](references/failure-signatures.md) before you look for a new cause. Each one
was a day of work:

| Sign | Section starts with |
|------|---------------------|
| idle while a named shell still runs | PID-capture starvation, A start hook read seconds late |
| active long after a shell ended | Inverse, Task-notification hook drain |
| one shell looks like two | Double-start / promotion |
| active after a resume, until the next prompt | Resume-picker |
| idle while Claude tries again after a server error | Transient server-error retry |
| active after an injected command | Injected settings burst |
| idle while a second subagent runs | Re-prompted background subagent |
| active for good after a subagent started twice | Re-tasked subagent |
| idle until the first tool of a queued message | Queued message (meant so) |

## Pinning a fix

The stories stand in `crates/main/activity-engine/engine/fixtures/record/activity-engine.ts`. The recorder tells each one
to the original engine. `src/tests.rs` tells it to the port, and compares every step.

1. Add the story, made from the events of the incident. Take out paths and names.
2. `node scripts/port-record.mjs crates/main/activity-engine/engine/fixtures/record.ts` writes what the original does.
   Never edit the JSON.
3. `cargo test -p kangentic-activity-engine`

The recorder's clock is moved by hand, so a watchdog of three minutes costs no time.

A bug in the reading of processes or files is pinned where that is: `crates/main/activity-engine/tracking`, with
`fixtures/record/shells.ts` and `telemetry.ts`. The original's own incidents are in `tests/fixtures/replay/`, with
their tests in `tests/unit/activity-engine-replay.test.ts` and `activity-engine-trace-replay.test.ts`. They are part
of the frozen reference, and good material for a story.

## Files

| Part | Rust | Original, in `src/main/activity-engine/` |
|------|------|------------------------------------------|
| the rule, reasons, counters as text | `src/state.rs` | `engine/predicate.ts`, `counter-snapshot.ts`, `shapes.ts` |
| what each event changes | `src/events.rs` | `engine/event-handlers.ts` |
| transitions, timers, forced changes | `src/lib.rs` | `engine/activity-engine.ts` |
| the holds | `src/watchdog.rs` | `engine/watchdog.ts` |
| processes of shells | `crates/main/activity-engine/tracking/src/background_shell/watcher.rs` | `background-shell/watcher.ts` |
| events and status into the engine | `crates/main/activity-engine/tracking/src/session_telemetry/` | `session-telemetry.ts` |
| Ctrl+C | `crates/main/activity-engine/tracking/src/user_interrupt_coordinator.rs` | `user-interrupt-coordinator.ts` |
| shells that ended, from Claude's transcript | `crates/main/agent/adapters/claude/adapter/src/claude/background/background_shell_transcript.rs` | `agent/adapters/claude/background-shell-transcript.ts` |

`src/` is that of `crates/main/activity-engine/engine`.
