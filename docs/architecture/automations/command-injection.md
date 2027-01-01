---
type: Reference
title: Command injection
description: "How a column message reaches a live agent: the settings delta that restarts instead of typing /model, the verifier contract, the four-rung delivery ladder, handshake keystrokes (Ctrl+U, one Esc, retried Enter), the prompt-draft ledger, the automated keystrokes guard, outcomes, awaited exit delivery, the wait for a starting agent, test coverage and the file map."
tags: [command-injection, keystrokes, verifier, delivery]
sources:
  - resource: crates/main/transition-engine/engine/src/messages/injection_plan.rs
  - resource: crates/main/transition-engine/engine/src/messages/terminal_submit_scheduler.rs
  - resource: crates/main/transition-engine/engine/src/messages/turn_completion.rs
  - resource: crates/main/transition-engine/engine/src/messages/paint_give_up.rs
  - resource: crates/main/pty/lifecycle/src/terminal_submit.rs
  - resource: crates/main/pty/sessions/src/typing/slash_command.rs
  - resource: crates/main/pty/sessions/src/typing/automated_keys.rs
  - resource: crates/main/pty/sessions/src/typing/prompt_drafts.rs
  - resource: crates/main/pty/sessions/src/typing/output_settle.rs
  - resource: crates/main/pty/sessions/src/typing/paste_engine.rs
  - resource: crates/main/ipc/task-lifecycle/src/messages/auto_command_outcome.rs
  - resource: crates/main/ipc/task-lifecycle/src/messages/exit_message_delivery.rs
  - resource: crates/main/automations/src/held_messages/sent_message_runs.rs
    title: an enter message's Sent row revised from its outcome
  - resource: crates/main/pty/sessions/src/manager/readiness.rs
    title: is_agent_launching and await_agent_launched
  - resource: crates/main/ipc/task-handlers/src/task_move.rs
    title: the exit hook passes agent_ending_reason
  - resource: crates/main/automations/src/runner.rs
    title: the agent_ending_reason skip
  - resource: crates/shared/content/src/automations/manifest.rs
    title: the exit group budget and exit agent rows
  - resource: crates/main/ipc/task-handlers/src/task_move/move_ends_agent.rs
    title: an exit message is skipped when the move ends the agent
  - resource: crates/main/ipc/task-lifecycle/src/agents/live_session_fate.rs
    title: the live session's fate, decided before the exit group
  - resource: crates/main/ipc/task-lifecycle/src/messages/exit_message_carry.rs
    title: an exit message carried to a restarted agent's resume
  - resource: crates/main/ipc/task-lifecycle/src/automations/automation_run_again.rs
    title: Run again refuses an exit message
  - resource: crates/main/ipc/task-lifecycle/src/automations/automation_failures.rs
    title: the failure notice for an exit message offers no Run again
  - resource: crates/main/automations/src/turn_end/agent_messages.rs
  - resource: crates/main/automations/src/turn_end/moves.rs
    title: a moved task's message waits for the agent's turn, with the paint give-up
  - resource: crates/main/agent/adapters/claude/sessions/src/claude/slash_command_verifier.rs
  - resource: crates/main/agent/launch/src/conversation/submitted.rs
  - resource: crates/main/transition-engine/engine/src/resume/resume_prompt_delivery.rs
  - resource: crates/main/ipc/handlers/src/tasks/task_runtime_override.rs
  - resource: crates/main/ipc/handlers/src/tasks/strategy_propagation.rs
    title: a column or Board Profile edit restarts the live sessions it changes
  - resource: crates/main/ipc/task-lifecycle/src/agents/idle_restart.rs
    title: an idle settings restart keeps a recap's waiting message
---
# Command injection

Kangentic injects a column's message to its agent into a live agent session when a task moves between columns. The column's model and effort settings are never typed into a task session. A change to either restarts the session with the new launch flags (see the next section). Only the Command Terminal, which has no session to `--resume`, still switches model and effort live with a typed `/model` or `/effort`. The message comes from a **Send message to agent** automation on the column (see [Column automations](../../settings/cascade.md#column-automations)); it used to be the `auto_command` field, and this document still uses that name for the delivery machinery, which did not change: the scheduler, the verifier contract, and the four `auto_command_*` outcome columns on `tasks` are all as they were. `TerminalSubmitScheduler` (`crates/main/transition-engine/engine/src/messages/terminal_submit_scheduler.rs`) schedules each task's burst, decides WHEN it is delivered, and records the outcome. `TerminalSubmit::submit_keystrokes` (`crates/main/pty/lifecycle/src/terminal_submit.rs`) executes the byte-level sequence (`Ctrl+U? → text → Esc? → Enter` per command), where the leading `Ctrl+U` clears any draft on a warm session and the `Esc` fires only for a `/`-prefixed command, at most once, and never during a live turn. Each step is a drain plus output-settle handshake rather than a fixed sleep. This document covers how the **command-injection** verification context confirms each chained command lands cleanly on the agent's TUI. The per-adapter support matrix and the recipe for graduating an adapter are in [Command injection support matrix](command-injection-support-matrix.md); the flush measurements are in [Command injection measurements](command-injection-measurements.md).

## What a move does to a live session (the settings delta)

`prepare_injection_plan` (`crates/main/transition-engine/engine/src/messages/injection_plan.rs`) decides whether a column
transition or a column/profile edit must restart the live session, by diffing a **source** against
a **target** for model and effort. It returns `restart_reason`: `'model'` when the target model is
concrete and differs, else `'effort'` when the target effort is concrete and differs, else
`'plan-mode'` when a move crosses the plan boundary (below), else `null`.
A column move with a reason suspends the session and resumes it with `--model` / `--effort` /
`--permission-mode` as launch flags (phase label `switching-model` for a model change,
`applying-settings` for the others), carrying the column message or
plan-exit continuation as the resume prompt. Where the resume cannot carry it (an adapter whose
resume takes no prompt, a launch that would flatten its lines, a prompt over 6,000 characters), it
is typed in once the agent is ready (see [How the resume prompt arrives](../sessions/resume.md#how-the-resume-prompt-arrives)). A restart from a ContextBar pick or a column or Board
Profile edit resumes idle instead. A null target is the "Default" column and never
restarts: `--resume` keeps whatever the session runs at.

The plan boundary is judged only for a move (`LiveSessionFates::read` passes `plan_mode`; an edit and
a ContextBar pick pass none). The source is the mode the session itself last reported
(`SessionManager::reported_plan_mode`, from the [plan-mode trail](../activity/event-types.md)), never
`sessions.permission_mode`. The target is the destination's `resolve_effective_permission_mode`, the
rule the resume applies. A session that has reported no mode since it started or resumed is not
judged, nor is a destination whose mode resolves to `default`, for which the resume states no
flag. Only an adapter that declares `stated_permission_mode_wins_on_resume` is: a resume that
restored the conversation's mode over the flag would cut a turn and change nothing. Details in
[Transition engine, Priority 3](transition-engine.md#priority-3-active-session-handling).

A column or Board Profile edit (`strategy_propagation.rs`) restarts every running session
in that column it changes, each resuming idle. A queued session in that column is not restarted:
`TaskSettings::apply_to_queued_start` rebuilds its waiting command and it keeps its place in line. Each restart runs under its own task lock and first
re-reads the task: if a move, a ContextBar pick, or an earlier edit already restarted or moved the
session, it skips. An edit that did not change effort never restarts for effort, so drift it never
touched (a manual `/effort`) leaves the turn alone; a move still realigns it. A session still
answering a return recap keeps the column's waiting message across either restart
(`restart_idle_keeping_recap`, see [Resume](../sessions/resume.md#a-return-to-the-main-conversation-opens-on-a-recap)).
The ContextBar pick decides with the same rule, `resolve_restart_reason`, in
`TaskSettings::apply_to_live_session` (`task_runtime_override.rs`). The target is the task's effective
value after the write. The source is what the session runs at: for effort, the same
`resolve_source_effort` a move uses, with the task's pin left out because the pin is what the pick
changes; for model, the session's `applied_model`. So picking an effort the user already set by
hand with `/effort`, or the model a Default column kept the session on, saves the pin without a
restart. Only the fields the pick touched count, so an effort pick never restarts to realign a
model the session drifted from. The record it reads is the live session's own
(`resolve_own_session_record`), not the task's newest, which can belong to an isolated track.
A queued session takes the same pick without a restart: the call returns `persisted` and rebuilds
the waiting command.

An agent or the phone setting a model or effort pin, a profile, or a run mode through
`kangentic_update_task` reaches the running session the same way: the app's MCP server calls
`TaskSettings::apply_to_live_session` under the task lock, after the tool reply is sent. A field counts
as changed only when the write moved its stored value; a profile or run-mode change counts for
both. So an agent re-sending the run mode the task already has leaves a manual `/effort` alone.
Until now that write only took effect at the next spawn, and a move still reads the pin first, so
nothing realigned the session. A running session restarts, which ends its current turn (the
calling agent's own turn when it updates its own task), and the tool's reply says so. A queued
session has no turn to end: its waiting command is rebuilt, and the reply also says it starts with
the new settings (`crates/main/agent/commands/src/tasks.rs`).

Effort used to switch live with a typed `/effort`. That could not be confirmed where it mattered
most: a plan-exit move always lands mid-turn, a mid-turn `/effort` writes no transcript entry, and
the `command-match` retries pressed bare Enter into the running turn. A restart cuts the in-flight
turn, the same cost a model change already accepts. Measured from transcripts, a same-model
`--resume` within about an hour of the previous request reads the conversation back from the
prompt cache; a resume that also changes `--effort` has not been sampled yet.

- **Target** is the destination column's effective value: `task.<override> ?? toLane.<override> ?? project.default_<field> ?? null`.
  The project-default tier is read on both sides of the diff: without it, a task moving between
  two override-less columns on a project with a default model/effort set would read source = the
  applied project default (recorded at the last spawn) vs target = null, and spuriously
  restart even though nothing actually changed.
  That project tier is **gated on the destination agent**: it applies only when the agent the
  destination resolves to (`task.agent_override ?? toLane.agent_override ?? project.default_agent`)
  equals `project.default_agent`. Model and effort ids are adapter-specific, so a default chosen
  for the project's agent is meaningless for a different one - a Codex column on a `claude` project
  with `default_model: "haiku"` would otherwise target `haiku` and restart into a model Codex
  rejects outright. A task's or column's OWN override is never gated: it was chosen alongside that
  scope's agent. The gate is the shared `project_model_defaults_apply` predicate
  (`crates/main/transition-engine/engine/src/spawn/spawn_preamble.rs`), and the spawn path applies the identical rule -
  they must agree, or a move would restart toward a model the spawn never applied.
- **Source** is the value the live session is *actually running at*. It is NOT the leaving
  column's config. The leaving column disagrees with reality after an in-flight ContextBar switch
  or a `kangentic.json` column-config edit, and is null on a move with no resolvable
  leaving-column - either case used to manufacture a spurious change even though the
  spawn/resume `--model` / `--effort` flags had already applied the value. `record` is the live
  session's own record (`resolve_own_session_record`), not the task's newest, which can belong to an
  isolated track.
  - **Effort:** `task.effort_override ?? <agent-reported effort> ?? record.applied_effort ?? null`
    (`resolve_source_effort`, subject to the silent-downgrade rule below). `applied_effort` records what Kangentic *asked for*; an `/effort` the
    user types straight into the terminal never reaches it. Preferring the agent's own reported
    level fixes the case where applied = `high`, the user switched to `medium` by hand, and the
    destination column requires `high`: source and target would both read `high`, nothing would
    restart, and the session would silently keep running at `medium`. Callers resolve the live
    value with `resolve_reported_effort()`, which reads the session's usage and first reported effort.
    It is empty for agents with no live telemetry and for models with no
    effort levels, where the record decides.
  - **A silent downgrade counts as applied.** Claude reports the level in force after any silent
    downgrade for its model, so a column asking for `max` on a model that tops out at `high` sees
    `high` reported back. Read plainly, every move into that column would restart, and each
    restart would land on `high` again. So the source is the target itself when two things hold:
    the target equals `applied_effort` (this session was launched at it), and the live level still
    equals the first level the agent reported after that launch (nobody has typed `/effort`
    since). `UsageAccumulator` keeps that first report per session id; every spawn or resume mints
    a new id, so it pairs with exactly one `applied_effort`. Both conditions are needed: a session
    launched at `max` and running at `high` must still read `high` when it moves into a `high`
    column, or it would restart for nothing. One cost remains. A session never launched at the
    target cannot know the model will downgrade it, so a session at `high` moved into a `max`
    column restarts once, and the moves after that converge. Removing that one restart needs
    per-model effort levels, and adapters discover `effort_levels` per agent, not per model. Only
    Droid and OpenCode 2 report levels per model (`effort_levels_by_model`). Droid's serve its
    headless runs only. OpenCode 2 also sets `session_effort_follows_model`, so its interactive
    session takes the model's own variant, and it never restarts for an effort change at all
    (`resume_keeps_session_model`).
  - **Model:** `task.model_override ?? record.applied_model ?? null`. Deliberately *not* sourced
    from telemetry: the agent reports a canonical id (`claude-opus-4-8`) while the configured
    values are flag strings (`opus`), so comparing across those id spaces would read "changed" on
    almost every move and `restart_reason` would turn that into a terminal restart each time.
  - A per-task override still wins for either field (source = target = pin, so that field never
    restarts the session).

Nothing is recorded as applied by the plan. A restart records `applied_model` / `applied_effort`
itself: A settings restart and a move's Phase 3 both end in a spawn or resume that
writes `SessionRepository::update_applied_settings` with the resolved spawn overrides, so the *next*
transition diffs against what the session was launched with. A queued session's rebuild records
them the same way, after `rebuild_queued_command` succeeds. When the rebuild does not happen, nothing
is recorded and the session keeps the values it was queued with.

## Why verification exists

A column transition used to chain several commands in sequence: `/model X`, `/effort Y`, then a user-supplied `auto_command`. Settings now restart instead of being typed, so a task session's burst carries the `auto_command` alone, but the hazard it was built for still applies to that command. Without verification, an Enter key can be silently dropped by the TUI (autocomplete still showing, model picker overlay open, render frame skipped), causing the next text to concatenate into the previous prompt buffer. The original failure was a single combined entry like `<command-args>claude-opus-4-7\n/effort xhigh</command-args>`, a "model not found" failure that quietly left the column's intended settings unapplied.

Time-based settles cannot detect this because the writes did succeed; only the input semantics broke. We need an **authoritative signal** from the agent that the command was processed as the discrete invocation we intended.

## The verifier contract

An adapter declares what it can verify with `submission_verifier` (`crates/main/agent/core/src/adapter.rs`):

```rust
fn submission_verifier(&self, kind: SubmissionContextType) -> Option<SubmissionVerifier>;

pub type SubmissionVerifier = Arc<dyn Fn(SubmissionContext) -> Asked<bool> + Send + Sync>;
```

The kind is `'paste'` or `'command-injection'`. The context (`SubmissionContext`,
`crates/shared/types/src/agent_runtime.rs`) of the second one holds:

- `text`: the command as typed.
- `agentSessionId`, `cwd`.
- `sentAt`: the wall-clock time of the most recent Enter the verifier should match against.
- `mode`: `'command-match'` or `'submitted'`.
- `cliTarget`: where the session's CLI runs when it is a WSL distro, whose history is there.
- `transcriptPath`: the path the agent reported (the session row's `transcript_path`). It may be
  stale or name another id.

For the `'command-injection'` context, the verifier receives the literal command text plus session metadata (the `agent_session_id`, the session `cwd`, the transcript path the agent reported, and `sentAt` - the wall-clock timestamp of the most recent Enter the verifier should match against) and returns `true` once it confirms the command was processed. `sentAt` advances on each retry-Enter so stale transcript entries from previous attempts cannot satisfy the current verification. `mode` selects HOW strongly the command must be confirmed; see "Per-command verification modes" below.

The `agent_session_id` is NOT captured once at plan-build time: `build_command_injection_verifier`
re-reads the session record by primary key (`find_by_any_id`) on every poll, and when the
record's id has changed mid-burst it accepts a match under either the current or the
plan-build-time id. A `/clear` during an in-flight burst forks the live conversation to a new id
(see docs/integrations/agents/session-history.md, "Mid-session fork reconcile"); polling only the
plan-build-time id would never confirm, so the burst would spend its whole retry budget pressing
Enter into a session whose evidence is being written somewhere else.

The record is re-read on a 250ms TTL rather than on every poll. A read blocks the core's thread, and
a poll runs every 25ms. The TTL stays well inside a single 400ms retry attempt, so a fork is still
picked up in the attempt that follows it.

A session on an SSH host gets no verifier: its conversation is not on this computer.

## Claude's JSONL-polling implementation

Claude's is the richest verifier, and the only one that matches on a structured slash-invocation record rather than on the submitted text. Eight adapters provide a `'command-injection'` verifier today (see the [matrix](command-injection-support-matrix.md#per-adapter-support-matrix)). Of the seven besides Claude, four (Codex, Qwen, Grok, Antigravity) reuse the shared submitted-text scan; Copilot, OpenCode, and Aider each ship a bespoke verifier, because their history formats cannot support that scan safely.

Claude Code writes every successful slash invocation to its session JSONL transcript as a `local_command` system entry whose `<command-name>` matches the slash and whose `<command-args>` matches exactly what was sent. The verifier (`crates/main/agent/adapters/claude/sessions/src/claude/slash_command_verifier.rs`) tail-scans this file for an entry matching both fields exactly:

- Match `<command-name>` against the slash (e.g. `/model`).
- Match `<command-args>` against the literal args we sent (e.g. `claude-opus-4-7`).

A combined-args entry like `claude-opus-4-7\n/effort xhigh` is **not** a match by design -- that is the failure mode we want to detect and retry.

The scan is bounded by a 50ms tolerance window around the send time (the time of the FIRST Enter for the command), so the polling cadence (~25ms) lands on the expected entry within ~50-100ms in the happy path. That watermark is held fixed across the command's retry-Enters and the scheduler's late re-check; see [Retry, and what happens on exhaustion](#retry-and-what-happens-on-exhaustion) for why it must not advance.

## The delivery ladder

A column's message reaches the agent by more than one mechanism, and they do not have equal guarantees. Delivery is an ordered ladder that ends in one:

| Rung | Mechanism | When | Guarantee |
|---|---|---|---|
| 1 | **argv prompt** | The session is being spawned or resumed anyway (fresh spawn; a move that already needs a restart for a model or effort change) | Guaranteed by the spawn. On a fresh spawn the column's first message has the slot, and an `immediate` message that is not a slash command follows it in the same opening (`carried_message_joins_template`), unless the first message is a slash command itself. A resume whose prompt cannot ride its command line, or an opening the message would push past it on an agent that cannot type it, hands the message back (`unsent_prompt`), and it is typed in once the agent is ready, with no rung 3 behind it |
| 2 | **keystrokes** | A live warm session | Verified in the transcript, or falls to rung 3 |
| 3 | **restart + argv prompt** | Rung 2 exhausted its retries on a *verifiable* command, on an adapter whose resume carries a prompt (`resume_prompt_delivery` is `command-line`) | Guaranteed by the spawn |
| 4 | **recorded failure + notice** | Rung 3 unavailable or itself failed | Observable |

Rung 1 is the most reliable path and must not be regressed into keystrokes (see `crates/main/ipc/task-lifecycle/src/agents/agent_spawn/run.rs`: a promptless isolated spawn never emits `'thinking'`, so the keystroke scheduler would burn its full 30s fallback and read as "the auto_command never ran").

Rung 3 is what makes the guarantee falsifiable rather than aspirational. It routes through the settings restart, so escalation adds no new way to start an agent. These constraints hold:

- It needs an adapter whose resume carries a prompt (`resume_prompt_delivery` is `command-line`). For any other, the restart would type the command again, which is the delivery that just failed, so `prepare_injection_plan` marks the command `escalatable: false` and it ends `failed`. Today the only adapters that escalate at all, Claude and Codex, are both `command-line`, so this gate changes no adapter's behavior yet; it stops a future graduation of a `typed` one. A `command-line` restart can still type its command, when it has lines a `.cmd` shim launch would flatten or is over the cap: the engine hands it back in `unsent_prompt` and the restart types it in.
- It is gated on the same turn-completion predicate deferred mode uses, never a bare `idle` check. A bare idle would fire during an API retry backoff or a `Monitor` wait and kill live work.
- While that gate waits, the verifier is re-polled every second against each command's original first-Enter watermark (its `CommandDelivery::first_sent_at` on the burst result), and once more when the turn completes. A confirmation anywhere in that wait cancels the restart and the outcome becomes `confirmed`. A restart re-runs the command, and it did: every observed live injection of a skill command (`/merge-pull-request`, four of four moves) was reported `failed` by the burst and then run a second time by the restart (#682). The poll runs during the wait rather than only after it because the verifier reads a bounded tail; a long turn can push the entry out of reach of a single check at the end. Turn completion on its own is never taken as delivery evidence: the turn that completes may be the one that was already running when the command was typed. A verifier that throws is a miss on both looks (logged, then the restart proceeds), never a reason to abandon the restart: the gate is the one path that re-sends a swallowed command.
- It is attempted at most once. If the restart's argv prompt still does not confirm, the outcome is `failed`.
- It carries **only** the user's message. An adapter-emitted settings write joined into an argv prompt stops being a slash invocation and becomes literal message text, and `--resume` preserves already-applied settings anyway.
- It emits the `resending-command` spawn-progress phase ("Re-sending command...") before the suspend, through the phase the settings restart requires, so the card names the swap and the mobile bridge can attach the label to the suspend's `session-ended` (see [Scope and protocol history](../../integrations/mobile-bridge/scope.md#protocol-0140-a-respawn-shows-the-phone-switching-not-ended)).

### The exit path is rung 2 only, and it is AWAITED

A **Send message to agent** automation in a column's On EXIT group is the one injection in the app that cannot be fire-and-forget, and the reason is structural rather than a matter of taste. `TerminalSubmitScheduler::schedule_keystrokes` returns as soon as the burst is started, and every priority branch below the exit hook opens with a scheduler `cancel` for the task before it kills (To Do), suspends (Done, a non-spawning column) or re-points (a live session) the session. So a scheduled exit burst is cancelled a few milliseconds later, mid-burst, by the very move that asked for it.

Measured in a preview of 0.74.0 against a live session: the run row read `succeeded` / "Delivered" in one millisecond, and the agent received the burst's leading Ctrl+U and nothing else, ever. The text was never written. No typecheck or unit test could see it, and the row said it worked.

`ExitMessages::deliver` (`crates/main/ipc/task-lifecycle/src/messages/exit_message_delivery.rs`) awaits the scheduler's own outcome, so the cancels run after delivery rather than through it and the run row records what happened instead of what was scheduled. The same message then measured 2203ms in 0.74.0 and arrived in full. Three consequences:

- **Rung 3 is unavailable.** The task is leaving the column; a restart to re-deliver its exit message would be spawning a session for a column the task is no longer in. An unconfirmed burst is the end of the ladder here.
- **`unconfirmed` counts as delivered.** Eight adapters have a submission verifier. Failing the row on "could not be checked" would fail it on every other agent.
- **The wait is bounded by the run's own signal**, which is this row's slice of the 60s exit budget. That cap is why holding the short lock is acceptable: the budget that bounds a hung exit script bounds a hung exit message too.

Three more rules keep an exit message from being typed where it cannot land:

- **A move that ends the agent sends it nothing.** When the task has a live session and the destination is To Do (which kills the session), Done, or a column with "Start an agent here" off (both suspend it), the exit group runs with `agent_ending_reason` and every row that needs the agent is recorded `skipped` with that reason. A task with no session gets the runner's own "not running" skip instead, since there is no agent to end. The message could only land a moment before the agent stops, and waiting on its confirmation held the move: a To Do cleanup sat 13 s on one and left a failure toast. `move_ends_agent` (`crates/main/ipc/task-handlers/src/task_move/move_ends_agent.rs`) is the one test of those three destinations, read by the exit hook and the Priority 1, 2 and 2.5 branches alike.
- **A move that restarts the agent carries the message to its resume.** Priority 3 suspends a live session four ways: a session switch (an isolated column, back to main, or a column that always starts fresh), a cross-agent handoff, a model or effort restart, and a full destination column. Each used to type the exit message first, and the suspend cut the turn off about a second later. Claude's transcript then shows "No response requested.", the run still read "Delivered", and a destination with no enter message resumed with no prompt (kangentic.com #145, Design at high effort into Planning at xhigh). `LiveSessionFates::read` (`crates/main/ipc/task-lifecycle/src/agents/live_session_fate.rs`) now decides which of the four, or keep, before the exit group runs. Priority 3 acts on that answer rather than deciding again, because the exit group can run a minute and an exit row can type `/effort`.
  - **A switch or a handoff** ends the conversation for another, so `exit_agent_ending_reason` skips the row with a reason, as on Done.
  - **A restart or a full column** resumes the same conversation. The exit hook types nothing and keeps the message back (`exit_message_carry.rs`), and the run reads "Held: ... the message goes in its resume prompt." Once the session is suspended, Priority 3 holds the message for the task. The resume claims it into its opening message, after the destination's own message (see [Held messages](../sessions/held-messages.md)). It is held only after the suspend, because a hold hands its message to a live agent at once.
  - **A message over the held-message cap** fails its row up front. A hold that fails rewrites the run's detail.
  - **Held messages follow the rules every held message does.** Behind a destination message that is not a slash command, a slash-command exit message arrives as text. A move that supersedes this one leaves the message held for the task's next agent, unless it goes to Done or To Do, which clear it. A resume that starts over on an expired conversation's recap sends nothing, so the message waits for the next start.
  - **A suspend that throws** still holds the message. If the agent is still running, the hold pastes it once the turn settles. Otherwise it waits for the task's next agent. The run's detail is rewritten to say the restart did not finish.
- **Run again never re-sends an exit message.** `run_automation_again` works on the task as it is now, which is past the column the message was for, and nothing records which session the failed run targeted. So it refuses an On task exit row that needs the agent, and the failure notice for one carries `runAgainOffered: false`, which the page turns into a timed toast with no Run again.

### A session that is still starting waits

The scheduler used to read any `running` session the caller did not flag `freshly_spawned` as ready. An exit message two seconds after its column's spawn was typed into the shell 1.4 s before the Claude CLI started, every verifier poll read `stop=unreadable, newest=none`, and the row failed after its grace.

Readiness is now asked of the session itself. `SessionManager::is_agent_launching` is true while the agent is not on screen yet, by the same evidence that lifts the launch overlay (`mark_agent_ready`): the agent's first visible text after the shell ran the launch line, its alternate-screen entry, or its SessionStart hook. It is bounded by `AGENT_READY_CEILING_MS` from the spawn, the overlay's own 15 s backstop, so an agent that never shows that evidence holds a message here no longer than that. The [automated keystrokes guard](#the-automated-keystrokes-guard) then holds the keys while the shell has not started the agent. A cold Claude reaches it about 3 s after spawn.

Such a burst is held (`schedule_after_launch`) until `await_agent_launched` answers. Later bursts for the same session queue behind it rather than replacing it, and a burst for a different session drops the held ones as cancelled, since the task no longer uses that session. Once the agent is up, the row's own mode decides, as on any live session. A timeout, or the session exiting during the wait, ends the hold with every held burst reported `failed` and nothing typed ("The agent had not started, so the message was not sent." or "The session exited before the command could be sent."), and a cancel reports them `cancelled`. This is not the fresh-spawn wait: that one cancels the task's other bursts, and its alive edge for a prompted spawn is the end of the agent's whole first turn. A queued session waits for `'idle'` after it starts, because its first `'thinking'` is the terminal painting the boot screen and keys typed then are lost. The 120s hard timeout starts only once that session is running, so a card waiting on one-agent-at-a-time can sit in line without losing the column's message. The same 30s fallback as a fresh spawn delivers anyway when no `'idle'` arrives. A queued session that is suspended or ends before it runs fails the message at once, reported as not sent, since no terminal exit follows a pause that never had a terminal. Both paste paths ask `await_agent_launched` too.

The adapter's own start evidence (`agent_ran`) is not the signal, on purpose. It needs a hook, an agent id or an alternate-screen entry, and the mock Claude of the tests prints plain lines and fires none of them, so every early message to it would have waited out the bound. An agent's first output after the launch line is what the overlay already trusts.

The ENTER path deliberately does not await. Nothing there cancels, and awaiting would hold Phase 3's lock across a deferred message's full 120s wait.

## Handshakes, not fixed sleeps

`submitKeystrokes` in 0.74.0 and before used to sleep a flat 100ms between keypresses, sized against the worst observed render of the CLI's picker. That is correct on an idle machine and wrong on a busy one, which is exactly why delivery degraded under load: when the picker took longer than 100ms, the Esc landed before it mounted (a no-op), the picker then rendered, and it ate the Enter.

Each keystroke now waits for the TUI's own render instead:

```
Ctrl+U (if warranted) -> drain -> settle
text                  -> drain -> settle    // longer idle for a slash picker
Esc (slash, once, no live turn) -> drain -> settle   // separate READ
Enter                 -> drain -> verify    // retries re-press Enter only
```

### Which keys, and why (verified against Claude Code's docs)

Three key choices were originally wrong, and each produced a distinct reported bug. They are now grounded in Claude Code's documented behaviour rather than inference.

| key | why |
|---|---|
| **Ctrl+U** clears the prompt | The docs name it directly: "Up arrow to edit queued messages or **Ctrl+U to clear the input line**". It replaced Ctrl+C, which means CANCEL and **exits the CLI on a double press**, and which did not reliably clear a draft - producing `Tell me about 10 planets with details/merge-pull-request`. Ctrl+U is line editing, so it also leaves a running turn alone. |
| **no interrupt, ever** | "When a command is sent while Claude is responding, it typically **queues** and runs after the current turn finishes." Immediate mode therefore types and presses Enter; the CLI queues it. Interrupting was both unnecessary and the cause of the "it looked like it was editing a message already in flight" behaviour. |
| **Esc at most once, never during a live turn** | Esc is not picker-scoped - the docs describe it as "**stop Claude while it is generating output**". So it must never fire while a turn is running (it would abort the agent), and never twice: on a non-empty prompt the first press prints "Esc again to clear" and the second **clears the command being submitted**. |

Three details are load-bearing:

- **The drain is what makes the wait mean anything.** A write only enqueues; the queue drains over later ticks. A delay measured without draining is a delay from the enqueue, not from the PTY.
- **Settle observes `'data-tap'`.** It is the session's output for the core, whether or not a terminal of
  it is on the screen. Auto_command injection normally targets a session nobody is looking at. The tap is
  not free-running: the terminal host sends a session's output as `tap` only while something holds a
  `subscribe_data_tap` subscription for it, so the settle subscribes for the length of its wait (and
  the paste for the whole paste).
- **Esc and Enter must land in SEPARATE reads.** `\x1b` immediately followed by `\r` in one read *is* the terminal's Meta encoding: the TUI parses it as Alt+Enter, which Claude Code binds to "insert a newline" rather than "submit". `drain` does not prevent this - it empties the app's write queue and says nothing about how ConPTY chunks bytes to the child, so the two writes routinely coalesce. The two are separated by an output-settle wait (idle-based, capped by `ESC_SETTLE_CAP`, 400ms), not a fixed sleep. What the gap buys is an encoding boundary, not a render wait: it matters only that the bytes land in separate reads, not how long the pause is.

  This shipped briefly and was caught in manual testing: the command typed correctly, then every retry added a blank line to the prompt instead of submitting, and the burst escalated to a restart. An earlier version of this document argued the opposite - that Esc and Enter should stay adjacent to dodge a picker mounting between them. That trade was wrong twice over: nothing new is typed between the two keystrokes, so no new picker can mount, and the adjacency silently changed which KEY the TUI received.

  0.74.0's load rig missed it because its simulated session delivered every `write()` as its own key event, which is not how a PTY behaves. It now buffers incoming bytes and parses them on a coalesce window, so Meta sequences form the same way they do in a real terminal. Removing the gap drops the no-verifier sweep from 85.7% to 57.1% and produces submissions like `"/code-review\n"`.

**Esc is sent only for `/`-prefixed commands.** Its job is dismissing the slash-command picker, which only opens for a slash. On a plain-prose auto_command no picker exists and Esc is not a no-op on Claude Code's prompt, so sending it risks clearing the text just typed.

### Retry, and what happens on exhaustion

For a verifiable command, each attempt polls the verifier for 400ms; up to 5 attempts. **Retries re-press Enter alone.** Esc is sent at most once, on the first attempt only, because it is not a picker-scoped key: Claude Code documents it as "stop Claude while it is generating output", and on a non-empty prompt with no picker the first press prints "Esc again to clear", so a second press would delete the very command being submitted.

**The watermark is the first Enter, for every poll of that command.** It used to be re-stamped on each retry, and that made every later attempt blind to the first one's success. The backward scan stops at the first entry older than its watermark, and a submission stamped between two Enters has newer siblings between it and the tail (Claude writes a `command_permissions` attachment in the same instant as a skill invocation's user turn, and a `pr-link` a moment later), so a retry's scan returned false on a sibling before it could reach the entry. Claude also stamps the user turn at submit but flushes it ~780ms or ~1830ms later (see [Measured flush latency](command-injection-measurements.md#measured-flush-latency)), which is why attempt 1's 400ms window rarely saw it in the first place. The two together turned a delivered `/merge-pull-request` into `failed` on every observed move (#682).

**After the last retry the burst keeps polling for 10000ms without pressing Enter** (`LAST_GRACE_MS`). The retry cadence answers "did a picker eat the Enter?" and the evidence horizon answers "has the transcript caught up?"; tying the second to the first is what made the budget 2000ms when the slow flush mode plus a skill's expansion exceeds it. A sixth Enter would buy nothing (the prompt is empty if the command went in) and risks answering whatever the started turn has since put on screen. The first 2000ms of the grace are for a transcript written late, and the other 8000ms for a command the agent queued behind its turn (task #952). The horizon is ~12s.

**The prompt hook is evidence too.** Under load the transcript and the hooks both land late: one overnight nudge's prompt hook arrived 3.1s after its first Enter, and the "unconfirmed" warning had already gone out 1s after that, for a delivery that had worked. So a `submitted` command also confirms on a `prompt` event from the agent's own hook (Claude's `UserPromptSubmit`, never the PTY tracker's synthesized one) dated at or after its first Enter. It counts only when nothing else sat in the prompt to be submitted with the command: the burst cleared the prompt, or a fresh spawn had no draft. A `command-match` write still needs the transcript. Waiting costs only the passive window, and only when neither signal has come.

On exhaustion the code does **not** write `Ctrl+C`. If the command actually did submit and verification merely lagged, that Ctrl+C would kill the turn it just started, and it was the only path that could produce two consecutive Ctrl+C presses and exit the CLI. Exhaustion reports a failure alongside one `CommandDelivery` record per command (its text, its first-Enter `first_sent_at`, whether it confirmed; positional, so two identical commands in a burst keep separate records), and the scheduler escalates.

### Prompt-state policy

The clear is not a blunt universal. Three states:

1. **Empty prompt** - nothing to clear. A fresh spawn's prompt is empty by construction, so the clear is skipped; sending it would only add a keystroke that historically landed mid-render.
2. **User has text typed** - clear it, then type. Concatenation becomes impossible because the prompt is empty when we type. The discarded text is surfaced in a notice so it is recoverable rather than silently lost.
3. **Agent mid-turn** - in immediate mode Ctrl+U clears the input line and leaves the turn alone, and the CLI queues the message. Deferred mode cannot reach this state.

"Empty at spawn time" is not "empty at delivery time": fresh-spawn delivery is deferred, and a user can type during the wait. That is the realistic path to the reported `instead can we/pull-request` bug, and it is why the fresh-spawn path still clears when the draft ledger saw the user type.

### Fresh-spawn concatenation failure mode

Fresh-spawn auto_command paths just consumed the CLI prompt arg (e.g. `claude -- "<task>...</task>"`) and the CLI is mid-render of that first user turn. On Windows ConPTY, with Claude Code's TUI, sending `Ctrl+C` during that render landed in a state where the just-submitted prompt and the follow-up keystrokes rendered as one user message: `</task>/test` glued together. That was a *timing* failure, and the drain + settle handshake after the clear is what fixes it properly; skipping the clear on an already-empty prompt is a separate, smaller decision.

## The prompt-draft ledger

`PromptDraftLedger` (`crates/main/pty/sessions/src/typing/prompt_drafts.rs`) answers "has the user typed something and not sent it?" without reading the screen. Every byte the user types passes through the terminal host's write queue for that terminal, so accumulating those is a direct measure rather than an inference.

A write carries a `WriteOrigin` (`user` or `system`). What a person types (the window's keystrokes, which reach the terminal host on its own connection, dictation, the mobile bridge's interactive terminal and permission answers) is tagged `user`. The ledger runs in the terminal host, which records each write in the order its queue hands it to the terminal. Submit and clear bytes empty the ledger whatever their origin, since they empty the real prompt too; printable text counts only from `user`, so an injected command passing through is never mistaken for a draft.

The core reads the draft two ways. Keystroke injection asks the terminal host (`SessionManager::read_pending_draft`), so a key the window sent just before a burst is counted. The idle pause check reads the core's copy (`pending_draft`), which the host's `promptDraft` event keeps, since it asks again on its next sweep.

It is deliberately **not** load-bearing for correctness: a warm session clears unconditionally, so a stale or missed entry degrades the message the user sees, never the delivery. It changes behavior in exactly one place - the fresh-spawn path, where it only ever *adds* a clear that would otherwise be skipped.

## The automated keystrokes guard

A permission prompt takes typed keys as its answer, so an automated Enter approves a tool call nobody saw. Every key the app types on its own asks one gate first (`crates/main/pty/sessions/src/typing/automated_keys.rs`, task #952): a column message, a workflow recovery nudge, the Enter of an automated paste, and an agent's message to another session. The gate reads `SessionManager::automated_keys_blocker`, which refuses while the session is in `permission` or while a tool call has no end in the [open-work ledger](../activity/activity-engine.md#open-work). The second signal is there because the first can be lost: a parallel subagent's start once cleared the permission flag 4ms after a prompt opened, and a recovery nudge's Enter then approved the call. It also refuses while an agent that reports its start (`reports_agent_start`) has not shown it ran (`launch_owes_agent_sign`: no start hook, no hook, no first alt-screen frame, no id it reported). An event Kangentic made from the shell's own output counts only once the shell ran the typed line. Claude can sit at a screen it draws before it starts, its bypass warning or its trust prompt, whose focused choice is "No, exit", so an Enter there ends Claude. Before this, a one-line column message on a resume could reach that screen through the submit scheduler's 30 s fallback, which the gate did not stop. That was found by reading the code: the resumes of 0.74.0's crash report DESKTOP-2E that left that screen cannot say whether this Enter or a person's ended them. The wait rechecks on the agent's start (`agent-ran`), so the message goes in once Claude runs, or ends with the session. An agent that reports no start (Codex) is held by `automated_keys_screen_blocker` instead, read again every second, until its shell runs the line that starts it or the agent's own program shows under the shell. Another process there does not count, because a slow profile runs a prompt theme, conda or git. That hold also ends with the launch's [own wait](../sessions/agent-absence-sweep.md), which is all that ends it where the program cannot be found: on WSL, on an SSH host, with the background-shell watcher off, or for a CLI that runs as `node`. Before this, its message was typed into a slow shell 15 s after the spawn. Each refusal is logged once per session and reason (`[automated-keys]`).

A prompt no hook reports is read off the screen. Once nothing above refuses, the wait asks the terminal host for the screen as text and hands it to the adapter's `prompt_holding_keys` (`SessionManager::automated_keys_screen_blocker`), then asks the checks above again, since one can start refusing during the read. While the prompt shows, it reads again every second (`SCREEN_RECHECK`), because closing the prompt may fire no hook. An agent without `prompt_holding_keys` costs no read, and a failed read holds nothing. Claude's [account prompt](../../integrations/accounts.md#claudes-account-prompt) is the one prompt read this way: it opens after SessionStart with its focus on "Exit Claude Code". Its words must end the screen, so a conversation that quotes them does not hold the keys.

- **A keystroke burst** (`submit_keystrokes`) asks before it types, before each Esc and Enter, and again right before the Enter that follows an Esc's settle. A refusal waits for the session to clear, re-checking on each of its events and activity changes, however long that takes (`wait_until_automated_keys_clear`), and logs every 10 minutes that it still holds (`AUTOMATED_KEYS_HOLD_LOG`). A message for an agent busy in a long foreground tool call goes once the call ends. An earlier 10-minute bound dropped it as "Not sent", where before the guard the CLI took it after the tool. Only the caller's signal (a move superseded the delivery) or the session exiting ends the wait early. A session that exits returns `failed` with `heldBy` naming it, and the scheduler records "Not sent: <reason>." with no escalation.
- **An automated paste** (`PasteOptions::automated`) waits the same way: before it writes, with no bound but its signal or the caller's `clearance_timeout` (before the paste's own timeout starts), and within that timeout before each Enter. Only the MCP `now` send passes a bound (30 s), because its caller's own tool call waits on it. One whose session exits during the wait throws `PasteSubmitError` with code `held`, and one whose signal ends it throws code `aborted`. A `held` before the write (`heldStage` `writing`) types nothing. A `held` before the Enter leaves the text in the prompt (`enter`), and one before the retry Enter leaves it there with the first Enter pressed (`retry-enter`). An `aborted` can land before or after the write. The column message paste after a turn end and `kangentic_send_session_message` set it. A paste a person sends from the phone, dictation or the Browser pane never waits. A phone's file paste is the one of these that is refused outright, not held, while the session has bracketed paste off or sits at a permission prompt (`crates/main/mobile-bridge/relay/src/uploads/paste.rs`), and the phone can send it again.
- **An agent's `deliverWhen: 'now'` send** is refused at once with `target-at-prompt`, which names the reason and points the caller at `deliverWhen: "idle"`.
- **Workflow recovery** asks the gate before it nudges and holds the nudge while it refuses (see [Workflow engine](../workflows/workflow-engine.md)).

The cost is deliberate: a message meant for a running agent waits while a foreground tool runs, and goes in between tool calls instead.

**Keys that reached a prompt anyway.** A burst watches the session's hook events while it runs. A permission hook that arrives within 2s after an Enter, dated no more than 100ms after it, with no prompt hook for the command, means the prompt was on screen when the Enter landed, and the Enter most likely answered it. The burst stops typing and its result carries `reachedPermissionPrompt`. The scheduler records that as its own outcome: `failed`, with "An Enter reached a permission prompt, so it may have answered it.", never retried and never escalated. The exit path rejects with `KeysReachedPermissionPromptError` for it, and workflow recovery logs it as an attempt that does not count.

## Per-command verification modes

Each command carries how its delivery may be confirmed:

| Mode | Used for | Question answered |
|---|---|---|
| `command-match` | adapter-emitted settings writes (`/effort xhigh`). No current caller sends one: task sessions restart for settings, and the Command Terminal's slashes go out as `none`. It stays the Claude verifier's default mode. | did the transcript record a discrete invocation with exactly these args? |
| `submitted` | the user's `auto_command` | did exactly this text become a user turn? |
| `none` | adapters with no verifier | nothing; the outcome is `unconfirmed` |

This replaced a single `verifiedPrefixLength` count. That shape could express only ONE semantic for a whole burst, so the trailing user auto_command - the thing users actually care about - had to be excluded from verification entirely and settled on a fixed timer. Per-command modes remove the hole by construction rather than by tuning a number.

`submitted` is strictly weaker than `command-match`, and therefore always available: a user's command may be plain prose or an unregistered `/foo`, and Claude only treats a *leading* slash as a command anyway. The match must be **exact** - `instead can we/pull-request` *contains* `/pull-request`, so a substring test would confirm the precise bug this exists to catch.

On Claude, `submitted` accepts a third record shape besides the raw user text and the `<command-name>` rewrite: a `queue-operation` `enqueue` whose `content` equals the command. Text typed during a running turn is queued by the CLI, which writes the enqueue entry at once and the user turn only when the queue drains at the end of the turn, minutes later in a `/pull-request` pass. From the enqueue on the CLI owns the text (it is dequeued as the next turn or absorbed mid-turn), so keystroke delivery is complete and further Enters are no-ops. Without it a mid-turn injection could never confirm inside the retry budget, and the escalation restart ran it a second time (#682, two of the four incidents). `command-match` does NOT accept it: an adapter-emitted settings write must prove it parsed as the discrete invocation with these args, and "the CLI took the text" says nothing about that. Diagnostic: every `false` from Claude's scan logs one rate-limited `[slash-verifier] "..." not yet in <file>: stop=..., watermark=..., newest=..., scanned=N` line (at most one per 500ms per command for the first ten lines, then one per 5s, so a two-minute escalation gate on an unreadable transcript does not write 240 copies of the same fact); `newest` older than the watermark means nothing has flushed yet, `stop=watermark` on a newer sibling means the scan stopped before reaching the entry.

## Outcomes

Every scheduled injection ends in exactly one recorded outcome, persisted on the task (`auto_command_state`, `auto_command_text`, `auto_command_error`, `auto_command_at`):

| Outcome | Meaning | Notifies? |
|---|---|---|
| `confirmed` | seen in the transcript | only if it discarded a draft |
| `unconfirmed` | nothing could be checked | no |
| `escalated` | keystrokes went unconfirmed, so the command was delivered by restarting the session with it as the argv prompt | yes - a session respawn is never silent |
| `failed` | a verifiable command exhausted its retries, and no restart delivered it either | yes |
| `cancelled` | superseded or the session went away | no |

An enter message rides the move and its run row is written "Sent" at once, so a later `cancelled` or `failed` outcome revises that row (`sent_message_runs.rs`): `interrupted` with "superseded before the message was sent" when none of it was typed, "while the message was being sent" once some was, `failed` with the reason otherwise. An outcome that arrives before the runner has written the row is parked and applied when it does. Frequency counts a revised row as before, since `failed` and `interrupted` are executed statuses.

`escalated` is checked BEFORE `confirmed` in the outcome's mapping (`crates/main/ipc/task-lifecycle/src/messages/auto_command_outcome.rs`), so a delivery that required a restart is never reported as `confirmed`. Escalation resolving means the restart was ISSUED and argv delivery is guaranteed by the spawn; it does not mean a verifier watched it land, which is why it is neither `confirmed` nor `failed`.

`unconfirmed` is **not** a failure. It is the normal outcome on every adapter without a verifier, and conflating the two would turn a normal delivery into an error notice for most users. See the [per-adapter matrix](command-injection-support-matrix.md#per-adapter-support-matrix) for which agents verify today.

## When to use `'paste'` vs `'command-injection'`

| Context | Caller | What gets verified | Latency |
|---------|--------|-------------------|---------|
| `'paste'` | `TerminalSubmit::submit_content` (browser captures, single auto-command paste, and a column message of more than one line or over 1,000 characters that is not a slash command and did not ride a fresh spawn's opening) | "the agent acknowledged this prompt" | at least 1s (the wait before the Enter), longer for a long paste |
| `'command-injection'` | `TerminalSubmit::submit_keystrokes` (chained slash commands) | "this exact command was processed as a discrete invocation" | 50-150ms typical, ~12s worst case (five 400ms windows plus the 2000ms grace and the 8000ms passive window) |

The two contexts solve different problems: `'paste'` confirms one-shot paste submissions of arbitrary user prompts, while `'command-injection'` confirms each link in a multi-command chain landed cleanly. They share an interface (`submission_verifier`) so adapters declare what they support per context, and no caller has to branch on an agent's name.

**The wait before the Enter.** A paste's Enter waits for the output to settle after the write. A paste longer than an adapter's `long_paste_shown_as`, over its character count (Codex, 1,000 characters) also waits until the TUI has drawn the paste placeholder, because an Enter that arrives while the agent still reads the paste joins the text as a newline. The wait has a cap that grows with the paste (`paste_engine.rs`), doubled for such a placeholder. Packets pasted ahead of the text (`leadingPackets`) share its one settle and one Enter. A session that exits during the wait gets no Enter: the paste fails as held, with the reason `the session exited`. An exit after the Enter, with no proof yet that the agent took it, fails the same way and at once (`retry-enter`). An agent turns bracketed paste off as it exits, and waiting out the window blamed an open prompt.

**OR-combine vs poll-and-retry.** The two contexts also differ in how the engine consumes the verifier:

- `'paste'` runs the verifier **in parallel** with the activity-event listener and post-`\r` data path. The first signal to resolve wins. A verifier resolving `false` does not short-circuit the fallbacks - they remain active for the rest of the wait window. This matches the "best-effort confirmation" model: a verifier strengthens evidence but cannot weaken the existing fallback path. The data path sits out the first window on an idle session whose agent reports activity only through hooks (`SessionManager::expects_turn_after_submit`): the agent can repaint the paste after the Enter, and that repaint read as a submit while the text stayed in the prompt. There the turn starting is the proof, and the Enter is pressed once more without it. A session mid-turn keeps the data path, because a queued message starts no turn. A pasted slash command keeps it too, because a CLI can run one itself with no turn. The retry window always keeps it, so a late hook costs a no-op Enter rather than a false failure. Output the first window saw still counts when the retry window ends with nothing (`first-window-data`): a session whose hooks never fire answers a submit with output and no turn, and a short reply leaves the retry's no-op Enter nothing to print.
- `'command-injection'` runs the verifier in a **tight poll loop** in `terminal_submit.rs` (25ms between polls). On each iteration the verifier is invoked with the command's first-Enter `sentAt`; if it returns `false`, the loop sleeps 25ms and asks again. Past the retry interval (with no confirmation), Enter is re-fired and the watermark stays where it was. This matches the "deterministic chain" model: each command must be confirmed before the next.

**A text that never went in.** `TerminalSubmit` records the app's own text before it types it, and reports it back through its `record_not_delivered` hook when a paste throws, or when a burst throws or ends `failed`. An `unconfirmed` outcome is not reported, since the text may be in the prompt, and a person's text is never reported. The one reader is the design guide's delivery record, which takes its entry back.

## Test coverage

Most of these replay recordings of 0.74.0.

- `crates/main/pty/lifecycle/src/terminal_submit/tests.rs` - the keystroke chain and the paste hand-off, byte for byte.
- `crates/main/pty/sessions/src/recordings/typing.rs` - the paste engine, the output settle, the keys held until the session can take them, and the draft ledger.
- `crates/main/transition-engine/engine/tests/recordings/delivery.rs` - the wait for the end of a turn, and the scheduler.
- `crates/main/ipc/task-lifecycle/src/tests/` - the outcomes, the exit messages and what a spawn carries.
- `crates/main/agent/adapters/<agent>/tests/recordings/` - each adapter's verifier.
- `crates/main/agent/core/tests/agents/registry.rs` - which adapter has a verifier and which may escalate, so changing either fails.

## Files

- `crates/main/transition-engine/engine/src/messages/injection_plan.rs` - decides the `restart_reason` (`'model'` / `'effort'` / `'plan-mode'` / null) for a column transition or column/profile edit, and builds the auto_command sequence (with its verify mode) + verifier; sources the effort delta from the agent's reported level ahead of the session record's `applied_effort`, counting a silent downgrade of the launch level as applied (`resolve_reported_effort` / `resolve_source_effort`), and the model delta from `applied_model` alone. `resolve_target_settings` resolves the target side for a move and a ContextBar pick alike.
- `crates/main/transition-engine/engine/src/messages/terminal_submit_scheduler.rs` - task-keyed lifecycle: the burst FIFO, fresh-spawn wait, deferred wait, escalation, and outcome reporting.
- `crates/main/automations/src/turn_end/agent_messages.rs` - the one paste-or-type decision every column message path asks (`should_paste`: more than one line or over 1,000 characters, and not a slash command), and the paste after the agent's turn ends. A live session's `immediate` message goes into the running turn instead, once the scheduler holds nothing for the task (`TerminalSubmitScheduler::await_idle`), when its adapter declares `paste_queues_mid_turn` (Claude: it queues the paste and takes it at the next tool boundary). A fresh spawn, a `deferred` row, an owner's half-typed draft and every other adapter keep the turn-end wait. Only Claude sets it. Qwen Code (0.19.12 and later) and OpenCode document taking Enter mid-turn too, but how they handle the paste engine's retry Enter is unmeasured, and Codex, Cursor and Grok Build can preempt or stop a turn on Enter. Gemini CLI, Kimi and Antigravity hold the message to the turn end anyway, and Aider documents nothing.
- `crates/main/transition-engine/engine/src/messages/turn_completion.rs` - the shared turn-completion predicate, and the give-up: an idle session whose terminal never goes quiet counts as done after `PAINT_GIVE_UP` (120 s, `paint_give_up.rs`), with a console warning. A turn held only by background work also counts for the two callers that ask: a running workflow task, and the paste of held messages an opening resume set aside, released at a held turn end.
- `crates/main/pty/lifecycle/src/terminal_submit.rs` - byte-level engine: `submit_content` (bracketed paste) + `submit_keystrokes` (handshake chain, prompt-state policy, per-command verification). Both take an `origin` (`TypedOrigin`, `'kangentic'` by default or `'person'`, #1078). Before a Kangentic-origin text is typed, its optional `record_typed` recorder stores a hash of it in `session_typed_messages`, so a Text match on the user's message never reads Kangentic's own words as the user's. A `'person'` origin (the phone's message, dictation, a Browser pane Send, a Changes comment, a saved prompt picked from a menu and sent to a running agent) is never recorded. A caller that forgets to say is recorded, which can only keep a row from running. The spawn and resume command-line prompt is recorded the same way, right after the session row is written (`commit_session_record`).
- `crates/main/pty/sessions/src/typing/automated_keys.rs` - the one gate every automated keystroke asks (`wait_for_clearance`, `wait_until_automated_keys_clear`), `refusal` for a check that reads no screen (workflow recovery's, before its nudge asks the gate), and `KeysReachedPermissionPromptError`.
- `crates/main/pty/sessions/src/typing/output_settle.rs` - the settle primitive, shared with `paste_engine.rs`.
- `crates/main/pty/sessions/src/typing/paste_engine.rs` - the bracketed paste behind `submit_content`: the wait before the Enter, its cap, the retry Enter and the outcome.
- `crates/main/pty/sessions/src/typing/prompt_drafts.rs` - unsent-user-text accounting.
- `crates/main/ipc/task-lifecycle/src/messages/auto_command_outcome.rs` - persists the outcome and rations the notice.
- `crates/main/agent/adapters/claude/sessions/src/claude/slash_command_verifier.rs` - Claude's JSONL-polling implementation, including the `submitted` exact-content scan.
- `crates/main/agent/launch/src/conversation/submitted.rs` - the bounded 256KB tail read. Its cache (`TranscriptTailCache`) is shared by six of the eight verifiers: Claude and Aider use it directly, Codex, Qwen, Grok and Antigravity through the shared scan. Copilot and OpenCode read no appendable text file (a global JSON blob and a SQL query), so they bypass it.
- The same file has the shared backwards tail walk, `sentAt` watermark, and exact trim-equality. Adapters supply only a synchronous path resolver and a record-shape extractor.
- `crates/main/agent/adapters/codex/src/codex/command_injection_verifier.rs` - Codex resolver (memoised readdir scan) and rollout record shape.
- `crates/main/agent/adapters/qwen-code/src/submission.rs` - Qwen resolver (direct path construction) and chats record shape.
- `crates/main/agent/adapters/grok/src/submission.rs` - CONFIRM-ONLY. Resolves the 2.x agent-host JSONL when it is on disk, else `chat_history.jsonl` (deterministic paths from the caller-owned session UUID). The extractor unwraps `<user_query>`, and on a 2.x line the `<timestamp>` tag before it; no record has a JSON timestamp field, so `timestampMs` is null and the scan matches on text alone within the bounded tail.
- `crates/main/agent/adapters/aider/src/command_injection_verifier.rs` - CONFIRM-ONLY. One of the three bespoke verifiers that cannot use the shared scan (with OpenCode and Copilot): no per-entry timestamps, so it guards on file mtime and matches the LAST user block only.
- `crates/main/agent/adapters/opencode/src/opencode/submitted.rs` - CONFIRM-ONLY, and the only SQL-backed verifier; a remote session has no local row and is reported `failed`.
- `crates/main/agent/adapters/copilot/src/copilot/submission.rs` - CONFIRM-ONLY. Reads `command-history-state.json` newest-first, guarded by file mtime and a bounded recent-entry window. Copilot keeps the file in its config home, and a session of the app has its own home, the `copilot-config` folder (`--config-dir`), so the adapter hands the verifier the files of the sessions built for that folder first, then `~/.copilot`'s.
- `scripts/measure-injection-flush.mjs` - the manual measurement harness that gates every verifier above ([Command injection measurements](command-injection-measurements.md)).
- `crates/shared/types/src/agent_runtime.rs` - `SubmissionContext` and `SubmissionContextType`.
