---
type: Reference
title: Activity watchdog
description: "The five safety nets that reclaim a stuck thinking state: named bg-shell cap (5 min), anonymous grace (30s), stale-thinking (180s, 30s when heartbeat-forced), stuck-pending-tools and stuck-subagent, the time each deadline is measured from, when a parked agent's repaints stop counting, and how to add a hold."
tags: [activity, watchdog, timers, recovery]
sources:
  - resource: crates/main/activity-engine/engine/src/watchdog.rs
  - resource: crates/main/activity-engine/engine/src/lib.rs
    title: default thresholds
---
# Activity watchdog

The predicate handles the common case. Five timer-driven safety nets in `watchdog.rs` catch lost hooks and orphans. Each is a variant of `Hold`: `NamedShells`, `AnonymousShells`, `Tools`, `Turn` and `Subagents`. A hold has a threshold, an `Anchor` (the time its deadline is measured from), a reset, and a trigger, which is its label in the audit log. `Hold::of(&state)` answers which one a session is in. At most one matches, and none does while a permission wait is open.

## 1. Named bg-shell sole-holder cap (5 min)

Once the turn is over and a named background shell is the only holder of `thinking`, the engine reclaims it at the 5 minute cap (`timer:bg-shell-hatch`). A named shell is one a `background_shell_start` hook declared with a shell id. That is positive evidence of real work, so a watcher that cannot confirm it must extend the hold, not shorten it. It is reclaimed sooner by evidence of its exit: a `background_shell_end` event, the shell's notice in the transcript, or the watcher seeing its PID go, which does not count for [a guessed PID](background-shells.md#a-guessed-pid) of an agent that reports its shells' ends. It is held while the watcher keeps confirming it alive (`mark_background_shells_alive`): its PID is still there, its output file keeps growing, or the number of shell processes matches what is expected. See [How it works](background-shells.md#how-it-works). The reset drops the shells and goes idle through the stability window.

The deadline is measured from when background shells became the sole holder (`shell_hold_since`, `Anchor::ShellHoldSince`), not from `last_signal_at`. An earlier design had the watcher refresh `last_signal_at` every 2 s while it saw any shell-like descendant. For an orphan whose exit the watcher could not attribute, that pushed the deadline out forever and pinned the session active (tasks #175/#180). Now only confirmed liveness advances it, and a dropped SSH link that returns (`note_link_restored`), since an outage is not quiet time. The first design also used one 30 s grace for all shells, which falsely idled a 10 minute test run at the turn's end when the watcher could not confirm it alive (tasks #210/#212). Splitting named shells from anonymous ones fixed that.

## 2. Anonymous bg-shell sole-holder grace (30s)

When only anonymous shells (`anonymous_shell_count`, no shell id) hold `thinking` and the turn is over, the engine reclaims them after 30 s, also as `timer:bg-shell-hatch`. Such a shell is known by a count alone, so a fast reclaim is right. The anchor and the reset are those of the named cap. For a clean exit the watcher is faster (about 4 s). The grace is for an exit it cannot attribute.

## 3. Stale-thinking watchdog (180s)

`turn_active` alone (no tools, no subagent, no bg shells) held the session for 180 seconds, so the matching Idle or Stop hook never arrived. The engine emits a synthetic `Idle/Timeout` and clears `turn_active`. This hold skips the stability window, because 180 s (or 30 s on a heartbeat-forced turn) already outlast any flicker.

It is anchored to the fresher of `last_signal_at` and `last_pty_output_at` (`Anchor::SignalOrPtyOutput`, read by `silent_since`):

- **`last_signal_at`** is refreshed by every event that is not log-only, `tool_end` included. A foreground tool longer than 180 s that ends while the turn goes on therefore gets a fresh window, and is not idled the moment it ends (task #229).
- **`last_pty_output_at`** is refreshed by `mark_pty_output` on every piece of terminal output. A single long generation that streams for more than 180 s with no hook event is not idled either (task #246).

A finished turn sits at a quiet prompt. The blinking cursor is drawn by the page's terminal and is no output, so the anchor freezes and the net fires at the threshold.

**Exception while the agent is believed parked.** A parked Claude TUI keeps repainting its status line (rate limits, context meter, spinner). Those are real bytes, so the anchor would stay fresh forever and the net would never fire. The hold narrows its anchor to `Anchor::Signal`, which ignores terminal output, while any of these three holds:

- `idle_hint_pending`: the agent reported that it waits for input, so its repaints are noise (task #294). The heartbeat does not refresh `last_signal_at` then either (see [Heartbeat recovery and idle provenance](activity-engine.md#heartbeat-recovery-and-idle-provenance)), so it freezes at the last genuine hook.
- `turn_forced_by_heartbeat`: the turn was started by the status heartbeat (`force_thinking(session, true)`, output tokens that grew while idle), and no turn-starting hook has confirmed it. The context reload of a `--resume` fires no turn hooks, so it can never produce an `idle_hint` when it parks (task #364). Only the heartbeat sets the flag. Every turn-starting hook, the way back from a permission wait, every turn end and every reset that ends a turn clear it. The terminal output tracker's own calls leave it false, so agents without hooks keep their output as proof of life.
- `retry_failure_pending`: the session is in a live `turn_retrying` hold (see [Aborted-turn recovery](event-types.md#aborted-turn-recovery-service-errors) Layer C). A repainted "retrying in Ns..." is noise the same way, and must not defer the net forever if the error turns out to be final (task #367). It is cleared by every turn-starting hook, by the reset of the hold, and by a forced state.

With any of the three the net fires about 180 s after real activity stopped. A live long generation meets none of them, so its output keeps it alive.

**Fast heal for the heartbeat-forced case (30s, not 180s).** A `--resume` reload can never receive a confirming hook. Once `last_signal_at` freezes, there is nothing further to wait for. So `threshold_ms` looks at `turn_forced_by_heartbeat` first and uses `stale_after_heartbeat_forced_ms` (30 s) in place of `stale_thinking_timeout_ms`. The anchor is unchanged. A reload that still generates keeps refreshing `last_signal_at` through its growing output tokens and never reaches the grace. The 30 s are reasoned, not measured. They are safe because a heal that comes too early corrects itself: the next growing status write forces thinking again, so the worst case is a short idle blip. The trigger and the counter are those of the 180 s net, so a trace tells the two apart only by time.

## 4. Stuck-pending-tools watchdog (5 min, or 180s once an idle_hint is pending)

`pending_tool_count > 0` alone held the session for 5 minutes. When an `idle_hint` is pending, `stale_after_idle_hint_ms` (180 s) replaces the cap: the agent said it waits for input while a tool is still pending, so that tool's PostToolUse was lost in an aborted turn. The common cause is a Ctrl+C where the agent killed the command and `PostToolUseFailure` never came. No other hold covers this state, so without this one the engine would stay in `thinking` forever.

It drops the pending tools and clears `turn_active`, because the Stop hook of that turn was lost along with the PostToolUse. It goes through the stability window.

The anchor is the fresher of `last_signal_at` and `last_pty_output_at`. A single test run that streams output for more than 5 minutes with no hook event used to be idled here (task #210). Its output now keeps it active. After a Ctrl+C the agent sits at a quiet prompt, and the hold fires 5 minutes after the last output.

## 5. Stuck-subagent watchdog (5 min, or 180s once an idle_hint is pending)

`subagent_depth > 0` alone (no pending tools, no bg shells, no permission) held the session for 5 minutes. With an `idle_hint` pending the 180 s budget replaces the cap here too. The anchor does not change with it, so a live subagent's output still defers the hold.

The engine skips the inner stop with an empty name (see [Subagent depth](predicate.md#subagent-depth)), so the depth is sticky. When the named final `SubagentStop` is dropped, the depth would stay above zero forever: every other hold needs a depth of zero, and the output tracker is off for an agent with hooks. This hold is the only recovery. It releases the subagents (`release_subagents`) and clears `turn_active`. It also marks the live subagent ids as stopped, so a late named stop counts as a duplicate rather than a decrement. A live subagent refreshes the anchor with its tool events and its output, so the hold fires only after a long silence. It counts as `stuck_subagent` (task #237).

**Exception while believed parked.** A live `turn_retrying` keeps the subagent depth (task #532), so this hold decides there in place of stale-thinking. A TUI that repaints "retrying in Ns..." would defer it forever. So this hold narrows its anchor to `Anchor::Signal` too, but for `retry_failure_pending` alone and not for the three flags of section 3.

The narrowing must not extend to `idle_hint_pending`. An idle_hint can fire in the middle of a subagent's work (task #237), and there the subagent's output has to keep deferring the hold.

The narrowing is safe because any event that is not log-only refreshes `last_signal_at`. `tool_start` and `subagent_start` also clear `retry_failure_pending`, which ends the narrowing. `tool_end` and a plain `idle` refresh the anchor without clearing it. `idle_hint`, `subagent_stop` and `notification` are log-only, with the other kinds in `is_log_only` (`events.rs`). What is left to the cap is an agent that emits nothing but repaints.

Two consequences:

- The cap is 5 minutes, or 180 s once an `idle_hint` has also fired during the retry.
- During a retry hold, a subagent that produces only terminal output and no hook event no longer defers the net. See [Aborted-turn recovery](event-types.md#aborted-turn-recovery-service-errors) Layer D, and keep the two in sync.

## Adding a new watchdog

Add a variant to `Hold` in `watchdog.rs`. Each question about a hold is a function with a `match` that names every variant, so the compiler shows each place that needs an answer:

| Function | Answers |
|----------|---------|
| `Hold::of` | Which state is stuck. It matches on what holds the session (shells, tools, subagents), so the holds cannot overlap |
| `threshold_ms` | How long it may last, with the shorter budgets for `idle_hint_pending` and `turn_forced_by_heartbeat` |
| `anchor` | The time the deadline is measured from, and when a parked agent narrows it to `Anchor::Signal` |
| `trigger` | The label in the audit log |
| `waits_until_stable` | Whether the idle goes through the stability window. All but `Turn` do |
| `reset` | What it clears, and which compensation counter it adds to |

A shorter threshold and a narrower anchor are independent, so one does not imply the other. The two bg-shell holds share the trigger, the anchor and the reset, and differ only in the threshold.

`crates/main/activity-engine/engine/src/tests.rs` replays recorded stories of 0.74.0 against the engine, each hold among them.
