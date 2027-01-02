---
type: Reference
title: Agent absence sweep
description: How the background shell watcher's process-tree sweep retires a session whose agent exited under a surviving shell, the start bound a launch with no sign its agent ran waits for (and the slow-shell measurement behind it), why a Command Terminal ends but a task stays resumable, the WSL exclusion, how a session on an SSH host is judged without a tree, what a failed launch does next, and the measured Claude exit paths (console close, hangup, Esc sequence).
tags: [sessions, agent-exit, process-tree, command-terminal, claude]
sources:
  - resource: crates/main/activity-engine/tracking/src/background_shell/watcher.rs
  - resource: crates/main/activity-engine/tracking/src/background_shell/process_tree.rs
  - resource: crates/main/pty/sessions/src/manager/launches.rs
    title: is_agent_absence_candidate, retire_agentless_session, start_bound_ms, check_pending_launch_output, can_tree_judge
  - resource: crates/main/pty/sessions/src/manager/launches/unrun_line.rs
  - resource: crates/main/pty/sessions/src/registry/managed_session.rs
  - resource: crates/main/pty/sessions/src/reports/launch.rs
  - resource: crates/main/pty/sessions/src/reports/launch/facts.rs
  - resource: crates/main/pty/sessions/src/reports/output_class.rs
    title: shell_line_state_of
  - resource: crates/main/pty/host/src/processes/agent_presence.rs
  - resource: crates/main/pty/lifecycle/src/lifecycle/agent_output_tracker.rs
    title: AGENT_START_CEILING_MS and UNRUN_LINE_CEILING_MS
  - resource: crates/main/pty/output/src/buffer/manager.rs
    title: own_output_start
  - resource: crates/main/ipc/session-handlers/src/sessions/failed_launch.rs
  - resource: crates/main/ipc/task-lifecycle/src/agents/resume_miss.rs
  - resource: crates/main/pty/host/src/processes/dead_root_orphans.rs
  - resource: crates/main/pty/host/src/system_terminals/conpty.rs
  - resource: scripts/probe-claude-exit-paths.js
  - resource: scripts/probe-claude-exit-paths-linux.py
  - resource: scripts/probe-conpty-exit-race.js
  - resource: scripts/probe-powershell-slow-shell-typed-line.js
---
# Agent absence sweep

Kangentic starts a shell and types the agent's command into it, so the agent is a child of the
terminal's root process and never the root itself. When the agent exits on its own (a user typing
`/exit`, a crash, a launch that fails), the shell survives, the terminal reports no exit, and nothing
marks the session finished. The record stays `running` with `suspended_at` and `exited_at` NULL, the
status bar counts a phantom agent, the card reads active, and the bottom panel keeps a tab
(`derive_panel_sessions` takes every `running` session).

The check before a resume (`assess_resume_conversation_with_evidence`, see [Resume](resume.md#a-resume-the-cli-cannot-serve-starts-fresh-instead)) removed the two common causes. The general case is closed by an
**agent-absence sweep**, a third task of the background shell watcher
(`crates/main/activity-engine/tracking/src/background_shell/watcher.rs`). The watcher already knows
every session and its root PID, and already takes one shared list of processes per cycle.

The reports this page speaks of go to the app's log. The app sends them nowhere. 0.74.0 sent them to
Sentry, which is where the DESKTOP numbers below come from.

## Deciding the agent is gone

**No descendant process means no agent.** That holds for every agent, so it needs no adapter
capability. These things make it correct:

- **Any descendant counts, not only what looks like a shell.** `has_no_non_console_descendants`
  (`process_tree.rs`) does not use the filter for shells (`topmost_shells`), which exists to hide the
  `cmd.exe` shim an agent is often launched through. Measured live: a real session tree is
  `pwsh -> cmd.exe -> node`, and the shell filter would treat that `cmd.exe` as a helper.
- **Console hosts do not count.** Measured across three running instances of 0.74.0, all nine session shells
  had their `conhost.exe` as a sibling and not as a descendant, so a plain check for an empty set would
  have worked. The filter stays because Windows does not specify where a console host hangs. One stray
  console host would silently disable the sweep for that session forever, while the filter costs
  next to nothing.
- **A false positive is worse than the phantom**, so five guards must all hold: the terminal's root
  itself is alive (otherwise this is an ordinary exit); the process list is healthy, which means that it
  contains that root (an empty or partial list means the probe failed, not that nothing is running);
  two confirmations in a row; more than 30 s since the spawn; and the session is a candidate.

`is_agent_absence_candidate` owns everything that depends on the session, so the watcher needs no
knowledge of it. It requires a `running` session with a live terminal, an agent adapter, a shell that
is not WSL, a session not on an SSH host (that session has its own path,
[below](#a-session-on-an-ssh-host)), an elapsed spawn grace, and, for a launch that never showed its
agent ran, the start bound (below). A slow-starting agent needs no exception: its process exists, it
just has not drawn yet, which is why the process tree is a safer signal than a wait for the first
output. A slow-starting shell is another matter: its agent has no process yet either.

## A board launch's start bound

A shell still in its profile, or still taking in the typed line, shows the same empty tree as an
agent that exited. Through 0.56.0 only a Command Terminal waited for that; a task was judged at the
30s grace. On one install (DESKTOP-2E and DESKTOP-2G) a Windows PowerShell 5.1 held every
board launch past the grace: each was judged `never_started` about 32s after its spawn (the grace
plus two 2s cycles, since another session's background shell kept the watcher enumerating),
paused, and retried, and the retry got the same 30s. The task stayed paused with its prompt
undelivered. A later retry on the same install ran its agent 14s after spawn.

So every launch now waits the same way. Past the grace, a session is a candidate in three cases:

- Its agent made a sign of its own (`has_agent_own_run_evidence`): its SessionStart, its first
  alt-screen entry, a hook line or an event of its own, or an id it reported.
- Its start bound has passed (`AGENT_START_CEILING_MS`, 2 minutes, or later for a line that ran
  late or has not run yet, both below).
- Its output already names a cause (`launch_failure_identified_at`). A launch that failed in words the
  classifier knows is still judged at the grace: a conversation the CLI could not find, a line the
  shell refused as too long, a missing command path.

`check_pending_launch_output` reads the launch's own output once at the grace and again on new output
after it, one read at a time. After each read it waits 2 s, or half the time the launch has spent past
the grace if that is longer, up to 45 s. So an agent with no hooks that streams output costs about ten
reads in two minutes, and a few more up to a longer bound. "Own" means without the output a retry or resume carried over from the session it
replaced. The terminal host keeps where that output ends (`own_output_start`) and moves the mark with
every trim, so the last launch's failure line never judges this one. The launch report reads the same.
On an identified class the read stamps the session and asks for a check
(`request_agent_absence_check`), so the sweep looks within seconds instead of at its 60 s cadence. That
also judges a failure such as DESKTOP-2H's `no_such_file`, which sat until the person paused it at
47 s. At the start bound the same timer asks the sweep to look once more. The read reports nothing; the
sweep reports once, when it judges. A retry gets the same bound. Each read keeps the class it found on
the session (`launch_output_seen`), because a quit cannot read the host's output, and the report of an
abandoned launch takes that class in its place (DESKTOP-2N, whose quit events all said `not_read`).

**A stand-in is not a sign.** For an agent read from its terminal output, the output tracker makes two
events of its own: a Prompt when output starts, and an idle after 3 s of silence
(`is_synthetic_session_event`). A shell's own output makes both. 0.74.0 counted them as the agent
running, so on a slow Windows PowerShell an Antigravity launch printed at 5 s, read as an agent that
ran at 8 s, and was ended at 33 s with its line still waiting (DESKTOP-4Z). A stand-in does not count
once the shell runs the line (`agent_output_at`) either. It was made before the line, the shell's
"command not found" sets that stamp too, and a `.ps1` shim leaves the tree empty for a while after it.
Claude gets neither event, because an agent read from its hooks alone has no such tracker.

`has_agent_left`, asked before a paste, still counts a stand-in. For a launch inside its start bound
with no sign of its own, it looks for a missing process for 5 s before it says the agent is gone. For
any other it looks once. A slow shell can take longer than 5 s, so whoever acts on that answer asks
`is_launch_line_pending` first, and before the look, because the line can run during it. A Design
agent's start whose line was pending waits for it up to the same bound (`await_late_launch_line`), then
waits for the input box again before it calls the agent exited. A message to a task's agent is refused
as still starting rather than as just exited. A message to a Design agent already handed over is
refused the same way, and its session is kept rather than started again.

That wait does not reach two cases, by decision. On an SSH host and under WSL no process tree can say
the agent is missing, and a shell that has printed nothing gives `has_agent_left` no evidence to judge.
Both answer false, so a Design agent's start hands the session over with its line still pending.
Waiting whenever a line is pending would hold every healthy start to the bound on a shell whose clear
is not recognized, since that shell never shows its line.

The cost is an adapter that shows nothing of its own (no hooks, no alt screen): its agent exiting
inside the first two minutes is counted until the start bound. On a shell whose clear is not
recognized and whose prompt is not either, that is 4 minutes. A launch that failed with no words the
classifier knows waits for that bound before its retry. At the bound, an adapter that does not report
its start exits with no pause, even when its line never ran. An unset `agent_output_at` is not proof
there, because a shell whose clear is not recognized never sets it, and a pause could restart a
conversation its user had ended.

**A line the shell ran late gets a grace of its own.** On 0.74.0 a Windows PowerShell under a CPU
limit of 50 to 74% ran the typed line 100 s after the spawn (DESKTOP-2E). The launch was judged at
124 s with nothing shown yet, because the ceiling counted from the spawn alone, and was paused and
started again. The retry's line ran at 72 s and its agent showed 9 s later. Whether the first launch's
Claude was still starting is not known: PowerShell runs a `.ps1` shim in its own process, so the tree is
empty until the shim starts something. So the bound is now the later of the ceiling and
`LATE_LINE_START_GRACE_MS` (60 s) after the shell ran the line (`agent_output_at`). `start_bound_ms` in
`launches.rs` is the one place that works it out. The bound can move after a timer was armed, so each
timer asks again as it fires, and every 5 s from there until the bound is up.

The grace is 60 s and not the 30 s spawn grace for two reasons. The launch above had already been
silent for 24 s, so 30 s would have given it 6 s more, where 60 s is over 6 times what its retry took.
And the wait between output reads reaches 45 s by the ceiling, so a shorter grace could end before a
read owed at the ceiling was made. A line that ran in the first minute is judged at the ceiling. The
cost is a late launch that failed in words nobody classified: its bare shell stays up to 60 s longer.

**A line that has not run yet is waited on for 4 minutes.** A Windows PowerShell on a throttled CPU had
echoed the typed line and not run it at about 124 s (DESKTOP-2E). The launch was stopped there, and the
one retry started an equally slow shell from zero and went the same way. So while the line has not run,
the bound is `UNRUN_LINE_CEILING_MS` (4 minutes from the spawn). A line that runs inside it gets the
60 s grace above, so the longest wait is 5 minutes, which is where the session-id ceiling sits. No
report says when the incident's line would have run, so the 4 minutes is a judgment. The output tracker
looks for the line for the same 4 minutes.

A shell that has stopped will never run the line, and it is still judged at 2 minutes.
`shell_line_state_of` (`reports/output_class.rs`) reads the launch's output and answers `Stopped` for a
bare prompt, a question, or a line the shell refused. PowerShell quotes only the part of a refused line
around the error, so that piece is compared with what was typed. Everything else is `Waiting`: nothing
printed, a banner, or the echoed line with no handoff after it. Once the handoff clear is there the line
ran, so an agent's own question is never read as the shell's. An echoed line that wraps is matched
against the line that was typed (`typed_line_echo`, kept in the core and never sent), because a wrapped
row can end on the prompt's own question mark.

`arm_unrun_line_look` asks from 110 s, then every 5 s, sooner when the bound or the end of the quiet
time comes first. It takes `Stopped` only from output that has been quiet for 60 s (`STOPPED_QUIET_MS`).
PowerShell draws its prompt before it reads the line waiting for it, 2.7 s and 3.4 s before in the
measurement below, on a fast computer. A shell that stopped in its first minute has been quiet that long
by 2 minutes, so an ordinary failure is reported no later than before. One that stops later is judged
once its 60 s are up. The answer sticks (`line_wait_over`), so a launch already judged is not taken back.
A read that fails ends nothing. The cost is a launch that failed under a prompt the classifier does not
recognize: it is reported after 4 minutes, not 2.

Past 2 minutes the card says "Starting agent..." while the wait goes on (`Session::start_slow`, pushed
on `session-changed`). On a resume the board card says "Resuming agent..." and the Agent Monitor's card
keeps "Starting agent...", as each does before 2 minutes. A column that sets a model names it at the
spawn, so without the flag the card showed that model at 0%. The flag clears when the line runs, the
agent shows a sign, or the wait ends. It is not set while the agent's own program runs under the shell,
which is an agent that started behind a clear the output scan did not recognize. A paired phone gets no
such flag and still shows the named model at 0%.

The stale-thinking watchdog, due after 3 minutes of silence, is held until the line runs or the wait
ends (`is_activity_held`), or the task would read idle before its agent started. An automated message
waits in the [automated keys guard](../automations/command-injection.md) until the shell has started the
agent, so it is never typed into the waiting shell.

A launch that waits out the whole 4 minutes is not retried, because the same shell would cost another 4.
`may_retry_launch` says no, and the card shows the failed start with Resume. Every other failed launch
keeps its one retry. A retry never runs beside the first launch: the sweep ends the first shell before
it is decided. A shell that exits while it is waited on is reported as `shell_exit`, as at any other
time.

**Measured: the line is late, never lost.** `scripts/probe-powershell-slow-shell-typed-line.js` measured
it with the code of 0.74.0. It starts `powershell.exe -NoLogo` in a real ConPTY, types a line built as the
app builds it (Clear-Host prelude, `& `, PowerShell quoting) at +100 ms, and waits for a stub agent
to record when it started and the prompt it got. The prompt is prose from these docs, cut to length. A
slow profile is approximated, never edited: `-NoProfile -NoExit -Command "Start-Sleep -Seconds N"`
keeps the shell busy before its interactive loop and PSReadLine start. Windows PowerShell 5.1,
Windows 11 build 26200:

| Shell held | Line bytes | Agent started | Prompt | Typed-line detector (15 s scan, before this fix) |
|---|---|---|---|---|
| this machine's profile | 7,649 | 3.1 s | whole | 2.5 s |
| 0 s | 7,649 | 3.2 s | whole | 2.5 s |
| 20 s | 7,649 | 23.4 s | whole | never (15 s scan) |
| 40 s | 7,649 | 43.5 s | whole | never (15 s scan) |
| 0 s | 1,552 | 2.3 s | whole | 2.3 s |
| 0 s | 15,769 | 4.3 s | whole | 2.9 s |

The line runs once the shell reaches it, about 3 s after the profile ends for 7,649 bytes, so the
bound was the fix and typing only at the prompt was not needed. "Whole" counts the content `"` that
the quoting writes as `'` on purpose (`escape_for_double_quoted_shell`). The last column is the second
finding: the tracker stopped looking 15 s after the first output (the launch overlay's
`AGENT_READY_CEILING_MS`), so a line that ran later was never seen. The launch then logged no
`typed_line_ran` and read `shell_printed=before_launch`. The tracker now looks until
`UNRUN_LINE_CEILING_MS`.

A later run of the same measurement also read the output through the desktop app's own
`shellLineStateOf` every 10 s, as the start bound does. Windows PowerShell 5.1 with a 7,649-byte line,
both prompts whole:

| Shell held | Prompt drawn | First key of the line echoed | Typed-line detector | Agent started | Line state during the hold |
|---|---|---|---|---|---|
| 20 s | 22.4 s | 25.2 s | 26.1 s | 27.2 s | waiting |
| 150 s | 150.7 s | 154.1 s | 155.2 s | 157.1 s | waiting |

Between the prompt and the first key the state reads stopped, which is what the 60 s of quiet is for.
The held shell echoed nothing, where the incident's had its line on the screen. A sleeping profile is
not a throttled CPU, so that half was not reproduced, and the tests cover it with the echoed line.

## Command Terminals

**Command Terminals are judged too, and ended rather than kept.** A Command Terminal runs the
project's agent in a shell at the project root, so the tree signal reads it as it reads a task's
session. Its row used to be excluded, which left a bare shell at the project root after `/exit` for
anyone holding the session's input, a paired phone included. Now `retire_agentless_session` tells of
the absence and ends the terminal: its process is killed, the row is removed (a `session-removed` push,
which closes its window), and the session's folder is deleted after the exit. `end_command_terminal`
detaches the files first (`detach_preserving_files`), so the deletion after the exit is the only one.
A terminal has no task to resume into, so there is nothing to keep.

Because a terminal is ended rather than kept, being judged too early costs it everything. The start
bound above protects it: with no evidence its agent ran (its first SessionStart,
`agent_start_observed_at`, which `/clear` does not reset, or its first alt-screen entry, which no
shell makes) and no cause named, the sweep judges a terminal only once its start bound has passed. The
first output is no evidence, because a pwsh preamble makes some. The bound began as the Command
Terminal's alone and now covers every launch, a task's and a workflow's own agent included. A workflow
agent's retirement keeps an exited row, which the Workflows pane reads to start it over.

The sweep's cadence alone would leave the shell for 1 to 2.5 minutes, so a Command Terminal has a fast
path. The agent's SessionEnd hook stamps `agent_end_signaled_at` on the row
(`note_command_terminal_event`) and asks for a check, which makes the watcher list processes for that
session on its next cycles whatever the sweep's interval says, and the stamp waives the 30 s spawn
grace. The process tree still decides and two observations are still needed, so the end lands about
4 s after `/exit`. `/clear` fires SessionEnd too, but its process stays alive, and the SessionStart that
follows clears the stamp and withdraws the request (`cancel_agent_absence_check`), so the terminal is
kept. An agent with no SessionEnd hook falls back to the plain sweep.

Where the tree cannot judge, the SessionEnd is the only signal. That is a WSL shell, a session on
an SSH host ([below](#a-session-on-an-ssh-host)), and any shell while the watcher is off
(`has_agent_absence_sweep`). There the SessionEnd starts a wait of 5 s (`AGENT_END_SETTLE`) instead of
asking the sweep. A SessionStart inside it cancels the end; otherwise the terminal is ended without
haste, since nothing saw the agent's process gone: a young session that is typed into still gets its
exit sequence and grace, and a session whose console close is graceful is closed at once. This path has no
tree backstop: a SessionStart that landed after the settle would end a live agent. Measured with `scripts/probe-claude-exit-paths.js --mode clear` on
Claude Code 2.1.294, `/clear` ran SessionEnd (reason `clear`) at 574 ms and SessionStart (source
`clear`) at 722 ms, 148 ms apart, with Claude still running. In a preview on 2.1.296 under
`wsl -d Ubuntu`, 0.74.0 received the two events 240 ms apart and kept the terminal, and a later
`/exit` ended it through the settle. `--mode resume` on 2.1.294 measured the other live pair: a
`/resume` picker left open for 8 s ran no hook, and choosing a session ran SessionEnd (reason
`resume`) and SessionStart (source `resume`) 116 ms apart. Gemini CLI's hooks reference documents
a SessionEnd and a SessionStart for `/clear` as well, with no stated gap.

An agent with no SessionEnd hook, under WSL, on an SSH host or with the watcher off, still
outlives its agent until its terminal exits.

A Command Terminal whose terminal exits on its own (a crash, or the shell killed) also ends: after the
`exit` event its row is removed and its folder deleted (`on_pty_exited`), so a Command Terminal's row
exists exactly while its terminal runs. A workflow's own agent keeps its row through the same exit,
suspended after a Pause or exited, as a task's agent does (`is_command_terminal_session` decides
which). The removal is skipped while the app ends, which keeps it out of the bounded wait there.

## A shell that exits while its agent runs

The inverse case, a shell that exits while its agent keeps running, is the terminal host's to clean up,
for task sessions and Command Terminals alike. On Windows a console stays open after its shell has
ended by itself, so nothing ends the agent in it. Measured in a preview of 0.74.0, a killed shell's
`claude.exe` was still running a minute later.

### How Claude Code ends on Windows, measured

How Claude Code itself takes each way of ending it, measured on 2.1.294 with 0.74.0's terminal library
(Windows 11 build 26200, a mature idle session, a SessionEnd hook recording when it ran; reproduce with
`scripts/probe-claude-exit-paths.js`):

- `/exit` written while the shell lives: hook at 191 ms (`prompt_input_exit`), exit at 622 ms,
  three exit records added to the transcript, every line whole.
- The console closed (what a kill does to a mature session): hook at 131 ms (`other`), exit at 585 ms,
  transcript whole.
- A pause with the exit sequence, then the close at 1500 ms: hook at 169 ms
  (`prompt_input_exit`), Claude gone before the close.
- Shell dead, `/exit` written to the dead shell's console input: hook ran (`prompt_input_exit`),
  exit about 600 ms after the write, three exit records, transcript whole.
- Shell dead, then TerminateProcess: no hook and no exit records; the transcript up to the last
  finished message intact.
- Shell dead, then a write to the terminal, a kill of it, or terminating the console host: Claude kept running.

Remeasured on 2.1.302 (task #854) across the states a session can be in when it is ended, young
(its boot record still pending) and mature, with the probe's matrix (`--matrix`, or `--deciders` for the cells the exit decision rests on). A cell passes
when Claude exits by itself, runs SessionEnd, withdraws a young boot record, sends no new turn and
runs no tool:

| Way of ending | idle | thinking | draft typed | permission prompt |
|---|---|---|---|---|
| `\x03` + `/exit\r` (the old sequence) | pass | second turn, no exit | pass | tool approved, no exit |
| Console close | pass | pass | pass | pass |
| `\x03`, 300 ms, `\x03` | pass | no exit | young: 4.5 s | no exit |
| `\x04`, 300 ms, `\x04` | pass | pass | no exit | no exit |
| Esc, 400 ms, `\x03`, `/exit\r` | pass | pass | pass | pass |

"Thinking" is a turn ended 250 ms after its prompt, before any answer: Ctrl+C there puts the
prompt back in the input box, so the old sequence appended `/exit` to it and submitted the pair.
The console close exited Claude 0.3 to 0.9 s after it, tens of milliseconds after its shell, and
withdrew a young boot record within 170 ms; the Esc sequence took 0.9 to 1.3 s. With an answer
streaming every way took about 1.9 s, the close included (the shell about 1 s, SessionEnd about
1.65 s). Young streaming could not be reached: haiku's first answer to a launch prompt began about
15 s after the first frame, past the boot window.

The close held under the conditions the incident had. With a sibling holding
`~/.claude.json.lock` for 600 ms at the moment of the close (`--lock-hold-ms`), all twelve young
runs withdrew the record within 1.15 s and exited within 2.6 s; with three Claudes booting at once
(`--siblings 2`) the record went within 125 ms. On 2.1.303 with a copy of a real session's merged
settings and MCP config (`--app-settings`, `--mcp-config`), so Kangentic's own hooks and MCP
server ran in the exit, every state passed again, exiting 0.4 to 2 s after the close and once
4 s: that worst case is what `AGENT_EXIT_WAIT_MS` (8 s) is sized from. The Esc sequence,
measured under the same lock contention, overran a 1.5 s grace in ten of twelve runs.

The quit, which the probe cannot reach, was checked in a preview of 0.74.0 with Claude 2.1.304 and
fullscreen turned on through `tui` (so the record is armed): quitting with a young task session
and a young Command Terminal open, both withdrew their records about 1.5 s after the quit, before
their 10 s timers could, and both exited. So the end of the app closes such a session at once too, and
nothing is parked for it.

Through a dead shell's console input (`--channel orphan`) the Esc sequence ended Claude idle,
busy and with a permission prompt open, young and mature, 0.9 to 1.2 s after the write. The old
sequence approved the open prompt's tool there too.

No probe run on 2.1.302 or 2.1.303 wrote an `/exit` record into a transcript that already held an
exchange, though an app suspend on 2.1.303 did (`<command-name>/exit`, then "See ya!", two
seconds after its last turn). On Windows and Linux nothing types `/exit` into a live console any
more; a dead Windows shell's agent still gets it, and so does macOS, on purpose: of the typed
ways, the Esc sequence is the one that ended every state, and the Ctrl+C-only ways that leave no
record failed the thinking state.

### How Claude Code ends on Linux, measured

On Linux a kill is a SIGHUP to the shell's pid, with the terminal's master left open while the host
keeps reading it. Bash passes the hangup on to its foreground job, Claude.
`scripts/probe-claude-exit-paths-linux.py` measured it on 2.1.304 in WSL2 (Ubuntu, a Python pty under
`bash --login`, the command typed into the live shell as the host does). WSL's own Claude login had
expired, so the probe ran against a local stand-in for the
Messages API (`--fake-api`, through `ANTHROPIC_BASE_URL` and `ANTHROPIC_AUTH_TOKEN`). It answers
the idle prompt at once, stays silent 1.5 s and then streams the busy prompt's numbers, and asks
for a Bash tool for the dialog prompt, so every state is Claude's own TUI with no account:

| Way of ending (Linux) | idle | thinking | streaming | draft typed | permission prompt |
|---|---|---|---|---|---|
| Hangup (what a kill does) | pass | pass | pass | pass | pass |
| Hangup, master closed as the shell exits (the quit) | pass | pass | pass | pass | pass |
| Shell killed outright (only the kernel's hangup) | pass | pass | not run | not run | pass |
| Esc, 400 ms, `\x03`, `/exit\r` | pass | pass | pass | pass | pass |
| `\x03` + `/exit\r` (the old sequence) | pass | pass | pass | pass | tool approved, no exit |

Each state ran young and mature, thinking and streaming at least twice each. The hangup ran
SessionEnd (`other`) 33 to 162 ms after it, exited Claude 0.33 to 0.71 s after it, and withdrew
every young boot record; the Esc sequence took 1.06 to 1.31 s. A `CLAUDE_CODE_NO_FLICKER=1` session entered the alt
screen and never wrote a record. The stand-in reproduced the dialog failure of the old sequence
but not its thinking failure, which needs a real model's turn, so the old sequence's thinking pass
is not evidence for it. The hangup is a signal, not keys, so that limit does not reach it.

The probe launches Claude under bash only. The shell-killed row is why that does not narrow the
result: there bash passes nothing on, and the kernel's hangup of the terminal's foreground job
alone ended Claude gracefully, which is what any shell running Claude in the foreground (zsh,
fish, nushell) leaves it with when the shell dies.

So Claude on Linux is hung up, never typed into (`console_close_is_graceful`). macOS has not been
measured. The Linux probe reads processes with `ps` where `/proc` is missing (`--use-ps` forces
it, and two Linux cells passed that way), so one run on a Mac answers it. That run would still
launch Claude under bash, where a Mac user's shell is usually zsh; the shell-killed cells cover
the difference the same way.

### The fullscreen renderer

`CLAUDE_CODE_NO_FLICKER=1` (`--renderer no-flicker`) brought the fullscreen renderer up and never
wrote a boot record, in two runs on 2.1.302 and one on 2.1.303, and a young close left nothing
behind. That is the documented behavior: Claude's settings reference names the variable the
per-session override of `tui`, and its fullscreen page says a session started with it "renders
fullscreen even after a failed start, and doesn't count it". Kangentic turns fullscreen on that
way now (`renderer_environment` in the Claude adapter's `command_builder.rs`), so a Kangentic session no longer
arms the canary at all; the close and the grace above still give Claude its SessionEnd hooks and
its transcript.

The documented precedence held on 2.1.303 (`--env`, `--tui`): `CLAUDE_CODE_NO_FLICKER=1` drew
fullscreen over `tui: "default"`; `CLAUDE_CODE_NO_FLICKER=0` drew classic over `tui: "fullscreen"`;
`CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN=1` drew classic over `CLAUDE_CODE_NO_FLICKER=1`. So Kangentic
sets the variable only when the project's and the user's settings name no renderer or name
fullscreen, and a user's own exported `CLAUDE_CODE_NO_FLICKER` or
`CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN` is passed on instead of it (the spawn environment would
otherwise strip it with every inherited `CLAUDE_CODE_*` key). Inherited values are ignored when
Kangentic itself runs inside a Claude session (`CLAUDECODE` set): they are that session's. Either
variable in the `env` block of Claude's settings beats what the spawn sets, and
[The renderer](../../integrations/agents/claude-code.md#the-renderer) has the whole order.

So Claude on Windows is closed, never typed into (`console_close_is_graceful`, see [SessionManager.kill()
and the young-session grace](suspend-and-cleanup.md#sessionmanagerkill-and-the-young-session-grace)), and the Esc sequence is its exit sequence where a console cannot
be closed (below) and on macOS, which neither probe has measured.

### Asking the orphaned agent to exit

So the host asks first (`crates/main/pty/host/src/processes/dead_root_orphans.rs`): it writes the
session's exit sequence into the dead shell's console, waits up to 10 s for the processes it found to
exit, and terminates only what is left, each through a handle whose creation time is checked again (see
`.claude/rules/pty-teardown-grace.md` and `.claude/rules/task-process-tag.md`). It finds them by the
shell's own lifetime: the host holds a handle on every Windows terminal's root from its start until its
exit is handled (`pin_root_of`), reads the exact creation and exit times off it, and runs no clean-up
without both, so a child of an earlier or later owner of the shell's pid is never taken for the
shell's (see [Process reaping](../worktrees/process-reaping.md#parent-pids-windows-reuses)). What
outlives the grace, a dev server the agent started included, is terminated, as the tree stop after a
crash of the terminal host does.

On POSIX the kernel hangs up the terminal's foreground process group when the shell exits. On Linux that
ends Claude gracefully: with its shell killed outright (`shell-killed` in the Linux probe), 2.1.304 ran
SessionEnd about 50 ms later and exited 0.4 to 0.6 s after the kill, idle, thinking and with a
permission prompt open, young and mature.

What becomes of the dead shell's console on Windows depends on which console it is
(`crates/main/pty/host/src/system_terminals/conpty.rs`):

- **The newer console**, which ships with the app (`conpty.dll` and `OpenConsole.exe`), ends by itself
  with the last program in it.
- **The one built into Windows**, used when those files are missing, stays until the terminal host ends.
  The host does not close it, because the close would end a program that still runs in it.
  `scripts/probe-conpty-exit-race.js --mode churn` made 1,500 such consoles in one process of 0.74.0 and
  none caused a failure.

The host lets go of the console's input only once the clean-up is done, since the clean-up asks the agent
to leave through that input. A write to a console that has gone is no error there. Input that a live
terminal took and lost is logged once per run as `console_input_write`.

## WSL

The **WSL exclusion covers a different failure than the others**: there the tree signal is unreadable,
not empty. A WSL session's root is `wsl.exe`, and the agent is not a Windows descendant of it either way.
A CLI of the distro is a Linux process in another PID namespace, and the interop path Kangentic
uses ([WSL runs the Windows binary (interop)](../../platforms/shells-and-paths.md#wsl-runs-the-windows-binary-interop))
launches the Windows binary through WSL's binfmt host rather than under this `wsl.exe`. The Windows list
of processes holds neither below that root, so a healthy WSL agent shows no descendant and passes every
other guard, and the sweep would kill live work. Refusing to judge it leaves the phantom instead. This
closes only the known case. An allowlist (require that the tree showed a descendant at least once before
absence can be concluded) would close every kind of tree the list cannot see.

## A session on an SSH host

A session on an SSH host (#913) has no tree here at all. Its terminal has no pid on this computer, so the
watcher keeps the session only to read its transcript and time limits. The sweep never looks at it, and a
check asked for it goes nowhere. Before the fix for DESKTOP-4Y the start bound still asked the sweep to look at such a session, and nothing ever did. A host resume whose
conversation never took a turn printed Claude's "No conversation found", Claude exited, and the task kept
a bare remote shell until a person or the idle timeout paused it. The same gap kept a host Command Terminal
open after its agent's `/exit`.

`can_tree_judge` now answers no for a session on a host. That gives a host Command Terminal the 5 s wait
above, and a host launch with no evidence the timer for launches nobody can judge, below, which also skips
its report while the host's link is down (its hooks are held on the host, so a healthy agent looks like one
without evidence).

A host launch of an adapter that reports its start is also judged on its output alone, from the grace on
and up to its start bound, at the first read that finds a cause (`judges_by_output`). When the output
names a cause, `check_pending_launch_output` calls `retire_agentless_session` itself instead of asking the
sweep. The sweep's own path runs from there: the `never_started` report, the pause, the mark of a resume
that found no conversation, and the decision on a retry. The report keeps `judge: sweep` though no sweep
ran, since the path is the sweep's. It carries no `agent_process` tag, which only a launch ended by a pause
or kill reads, and its `typed_line_bytes` is the size of the line typed into the host's shell.

The candidate test for a host (`is_host_launch_failure_identified`) needs the session running, past the
grace, with its link up, an adapter that reports its start, no evidence its agent ran, and that stamp. An
adapter with no start signal is never judged this way: a line the classifier names can be its live agent's
own output, and no tree would catch the mistake. Silence never makes a host session a candidate, and
neither does the ceiling. No process check backs this, so it is limited to a line the classifier names, and
to one more shape below.

**The prompt back.** An agent can exit at start in words no class matches. DESKTOP-2E was a Claude on a
host that exited in under a second (`other_from=agent_exited`), and the task kept a bare remote shell for
two minutes until the timer below reported it, with nothing on its card. So a read whose class is `other`
is judged too when, after the typed line, the shell's own prompt is the newest line again, bare
(`other_from_of`, `shell_at_bare_prompt`, `is_host_prompt_back`). The prompt coming back is the shell's
word that the command ended, which is as close to a process check as a host offers. It needs the same
adapter, link and evidence guards, stamps the session and retires through the same path. Its report says
`judge: prompt_back`. A newest line that is not the prompt (`agent_running`), one that only starts with it,
as a live agent's own line can, and output with nothing to compare (`unknown`) keep waiting. The cause is
not identified, so the launch keeps its one retry, and the "The agent never reported that it started."
notice comes only when the retry exits the same way.

A link that drops while that output is read leaves the stamp in place and the retirement refused, and the
stamp stops any further read. `note_link_restored` retires such a session when its link returns, through
the same candidate test. A launch already reported (`launch_failure_noted`) was retired before the drop,
and its pause is under way, so a restore leaves it alone.

**Known gaps.** A host launch from an adapter that reports its start, whose output names no cause and whose
prompt never came back, is reported at its start bound and left running. An adapter with no start signal is
neither judged nor reported there. A host agent that exits after it ran keeps a `running` row, since only
the sweep notices that. The program on the host can list its processes, but no such request is sent to a
host (`request_route` in `crates/main/remote/hosts/src/hosting/host_routes.rs`), and the watcher keys every session
on a local root pid. A list per host, held while the link is down, is what would let the two-observation
rule judge a host session.

A host resume that found no conversation is not marked: only the host shows whether the conversation had
turns. The record keeps its one retry, because that retry's check before the resume asks the host
(`prove_conversation_gone_on_host`, [Resume](resume.md)) and starts fresh when the host proves the
conversation gone. A lineage that never reported a transcript path gives the host no folder to search, so
its retry runs the same `--resume` once more and then shows the notice.

## Cadence and what a retirement does

**Cadence.** The sweep runs on its own 60 s clock (`agent_absence_sweep_interval`), apart from the
watcher's 2, 4 and 6 s polls, and judges for free on any cycle that already listed the processes for
background shells. A list is a request to the terminal host for every process (a Toolhelp snapshot on
Windows, about 8 ms in 0.74.0, or `ps`), and the watcher skips it on idle cycles, so a check per session and cycle
would undo that saving exactly when the computer is busy. A cycle for the sweep alone neither
increments nor resets the count behind the slower polls. The confirmations count observations and not
cycles: a skipped cycle is neutral, because a reset on skips would mean the count could never reach two.

**What it does.** `retire_agentless_session` checks the guard again (the watcher decides later than it
looked) and goes through a kill, so the whole exit path runs: record marked exited, queue slot freed,
hooks removed, transcript written, and the exit marked as intended, which keeps the page from showing a
false "Session crashed" toast. Once the tab is gone the leftover shell is unreachable, so leaving it alive
would only leak a process.

**It first tells of the absence, so a failure the CLI named is not lost with it.** The intended exit also
silences the reading of a startup failure, and a CLI that ended at its start with its own account of why
(Claude's "No conversation found with session ID" on a `--resume` whose transcript was cleaned up or whose
project folder moved) reached the user as a card that went quiet: exit code 0, no toast, a dead row (#682
follow-up). So `ManagerEvent::AgentAbsent` goes out before the kill, while the host still holds the CLI's
last words. The listener (`crates/main/ipc/session-handlers/src/sessions/failed_launch.rs`) asks the
session's adapter to read them (`describe_startup_failure`, which Kilo CLI, Claude, Codex and OpenCode have)
and shows the "Agent didn't start" notice when they name a failure. A terminal that exits by itself (the CLI
was the root, or its shell ended with it) takes the same read. Most resumes of a deleted conversation never
get here: `assess_resume_conversation_with_evidence` ([Resume](resume.md#a-resume-the-cli-cannot-serve-starts-fresh-instead))
starts them fresh before the spawn. This notice covers what that check cannot prove (a conversation whose
evidence is gone, a WSL path), and it stays a notice rather than a restart.

**It reports a launch that never started.** Nothing fails when a typed command never runs, so the sweep
sees what nothing else does. `launch_showed_no_agent` (`crates/main/pty/sessions/src/reports/launch/facts.rs`)
asks for an adapter that declares `reports_agent_start`, on a session with none of the evidence of
`has_agent_own_run_evidence`: a SessionStart, an alt-screen entry, a SessionEnd signal, any other hook line or
event of the agent's own, or a session id the agent gave itself (from a hook, its status line, its output or a
file it wrote; an id a caller assigned at spawn proves nothing). The report
is `stage: never_started`, one of the stages in [Error reporting](../../telemetry/error-reporting.md).

**It also reports a run that started and ended with nothing to resume.** An agent that ran, ended on its own
under a minute later, took no prompt, left no store that holds its session and never gave a session id
reaches the launch report as `stage: agent_exited` with cause `no_conversation`. That comes from the outcome
of the session id rather than from this sweep (`exited_with_no_conversation`). The retirement's kill is not a
deliberate stop to that check: it carries exit code 0, the CLI's own end seen late, while any other kill that
keeps the row does not count.

- **The minute is counted to the shell's last output**, its prompt as the agent ended, and not to the kill,
  because a launch with no sign it ran is judged only at its start bound, 2 minutes or more in. A last output from before
  the agent ran tells nothing about its end, so the exit time stands then. Codex 0.171.0 dead 6 s in under
  PowerShell was killed 116 s after it ran (task #1182).
- **The minute can still miss one.** The sweep retires a shell only after two looks a minute apart, and a
  shell's repaints keep its last output moving (DESKTOP-36). So the output is read for every session that
  gave no id, settled at the ceiling, exited on its own and saw no prompt, whatever the clock says. Output
  that names a failure (`is_identified_failure_class`), with no store present, goes to the same report.
  Output that names nothing keeps the minute.
- **A removed row skips the ceiling**, but its read can still show the shell's prompt back after the typed
  line, and that untouched exit without a store goes to the same report. So does one someone typed into, or
  one up for minutes, when its own records prove it had no conversation: no store, no file found, no prompt
  seen, an opening prompt it was given, and status records that prove no turn ran (`never_had_conversation`).

A session whose records did read `working` keeps its capture report on every route. A session whose launch
already reported a failure sends no capture report when its outcome is "never" and no id store holds an id.

**Which agents can report this.** Only Claude and Droid declare `reports_agent_start`. The flag is fixed and
read at spawn, so it has to hold for every way an adapter launches, print and resume included, and a wrong
yes pauses a healthy task. Audited over all 16 adapters:

| Adapters | Why not |
|---|---|
| `aider`, `warp`, `ollama` | No start signal at all |
| `kimi` | No hook, and its alt screen is assumed, never measured |
| `gemini`, `goose`, `cursor` | The hook is the only signal, and it is unmeasured or conditional |
| `antigravity`, `codex`, `copilot`, `grok`, `qwen-code` | A print launch has no TUI, and its hooks are unmeasured, or skipped in an untrusted folder |
| `opencode` | Closest: always a TUI locally. A remote attach and a resumed launch are unmeasured |
| `kilo` | Same TUI and plugin as `opencode`, with the same unmeasured remote attach and resume |

Droid's SessionStart at launch is measured in the TUI on Windows (1.30.0). Its session file gives it a
second signal: the id the poll finds counts as evidence, so a run whose hook stayed silent reads as a
run.

**Any agent reports what is positive evidence of a failure.** Two things need no start signal, and
neither pauses anything or retries. A shell that exits on its own before the host saw the typed line run
reports `shell_exit`: the CLI always runs under a shell that outlives it, so this is a failed launch for any
agent. And at the sweep, a session of an adapter with no start signal reports `never_started` when its last
output is a shell's own failure (`classify_launch_output`). **Known gap.** A silent session of an adapter
with no start signal is not reported. Its silence still proves nothing.

**What the user's own setup causes takes the same path and stops at the report.** An adapter that names a
login or configuration failure from its CLI's words (`identify_user_setup_failure`) makes the class
`login_required` or `bad_configuration`, which counts as no error of the app
([Error reporting](../../telemetry/error-reporting.md)). A task whose launch failed this way still pauses, so
it keeps its Resume for after the user signs in.

**A shell the sweep cannot judge gets a timer.** Where `can_tree_judge` is false (a WSL shell, a session on
an SSH host, or the watcher off), a timer at the start bound reports `never_started` with `judge: timer`
for a launch with no evidence, from an adapter that reports its start (`arm_unjudged_launch_check`). It only
reports. Nothing here saw the agent gone, so it pauses nothing. It reports nothing for a host session whose
link is down.

**A launch that ended early reports from the terminal's exit.** Every ending but a quit passes there
(`note_launch_ended`). A shell that exited on its own is `shell_exit`, with its code and signal. Kangentic's
own end is `abandoned`, for an adapter that reports its start, past `LAUNCH_ABANDON_MS`: the launch overlay's
15 s ceiling. A cold Claude reaches its alt screen in about 3 s, so a Stop sooner than that is a quick Stop
and no failure. `ended_by` reads `pause` for a pause (a Stop, a move to Done) and `kill` for a kill (a move
to To Do, a delete). `paused_by` adds who the pause's record names (`user`, `auto`, `system`, `low_memory`, or
`none` for a move, a workflow and every kill).

The 15 s is not every shell's time to run a line: a zsh whose instant prompt draws at once can run it 19 s
after the spawn while its profile loads (DESKTOP-2J). So a pause or kill before the typed line ran, sooner
than the slowest time an earlier launch of the same shell (its path, place and host) took to run its line in
this run, is counted and not reported (`stopped_before_shells_usual_line`). A line that ran at or past the
120 s start ceiling is not kept. It came from a very slow shell or a computer that slept after the spawn, the
time cannot say which, and it would keep later stops of that shell from reporting. A launch
nobody stops still reaches `never_started`. A lost terminal host, a hidden agent and a quit are left out
here; a quit's launches are written to disk with what began it (`quit_by`).

**An abandoned report says whether an agent process was there.** Silence alone made the report: a resume can
take far longer than 15 s to show anything (one logged `agent_ran` 89 s after its line ran), so `abandoned`
mixed a slow CLI with a command that had already ended. The report now carries `agent_process`. It cannot be
read at the exit, because by then the close or hangup has ended a live agent. So a kill and a pause ask for
the host's list of processes the moment they decide to end such a launch (`note_agent_before_end`), and the
exit's report waits for the answer. Neither waits for it itself.

- **On POSIX** the host already holds a task's kill until its own listing answers (at most 250 ms,
  `KILL_SNAPSHOT_CAP_MS`), so the read sees the shell's children before the hangup moves them to another
  parent.
- **On Windows** nothing holds the kill, and the shell is already gone from the list: measured with 0.74.0 on
  Windows 11, none of 16 lists held the shell and all 16 held the agent, still closing. A child keeps its dead
  parent's pid, so the core sends the shell's pid with the request and the host marks that shell's direct
  children that were created no earlier than it (`mark_shells_children`), which tells them from a process
  whose parent reused the pid. A marked child that is not a console host reads `present`.

A list that holds neither the shell nor a marked child reads `unknown`, never `absent`, since an agent that
closed as fast as its shell leaves nothing to find.

The same decision asks for the read of what the launch printed (`launch_output_at_end`), and the exit's report
uses it. Read at the exit, the row could already be gone (a kill, then a remove, then the exit), and every
DESKTOP-2N event said `not_read`. A launch that printed nothing asks for no read.

**A task whose launch never started is paused, not retired.** An exited row has no way forward: its terminal
is gone so no key lands, and `session_toggle_offer` offers nothing for an ended session, which left a reporter
on a dead pane with the card in its agent column. So for a task, `retire_agentless_session` emits
`AgentNeverStarted` instead of killing, and the listener pauses the session with `suspended_by` `system`, after
it looked again under the task lock at whether it is still this session. Once the pause lands the task has the
Resume every paused task has, and raises the "Agent didn't start" notice, with the CLI's own account when it
gave one. For a cause an adapter identified as the user's own setup, that is the CLI's own line word for word,
read only when the report found it in this launch, because a resume's output starts with the last session's.
The notice is the raw error on an error card, which has Copy, with no diagnosis and no advice.

`system` holds nothing, so a restart resumes it too. A fresh launch with no transcript goes through
`assess_resume_conversation_with_evidence`, which starts it fresh. The watcher forgets a session once it reports it absent,
so no later sweep judges the row. A pause that does not land (declined for a newer session, no live session, a
failure, no project) therefore has the listener call `retire_agentless_session` again, which retires the row as
usual, and `launch_failure_noted` keeps it to one report. A Command Terminal still ends, and a workflow's own
agent keeps the exited row its pane restarts from. A session hidden until adopted retires too, since no
listener may learn of it.

**A shell that dies before its typed line ran takes the same path.** The sweep never sees it, because its
terminal exits: PowerShell refused to start with STATUS_DLL_INIT_FAILED under a second, having printed nothing
(DESKTOP-3X), and the task was left with an exited row. When a task's shell exits on its own with no output
and no sign its typed line ran, `note_launch_ended` marks the session `shell_died_before_launch` and still
reports `shell_exit`. The listener then parks the row under the task lock instead of pausing it, since there is
no terminal left (`park_exited_launch`). The record goes from `exited` to `suspended` with `system`, a fresh
launch is marked failed, and `park_failed_launch` turns the row `suspended` under its own id. From there it is
the never-started path: one retry, then the notice and the reason on the card. The shell's own exit proves
the agent never ran, so `may_retry_launch` allows that retry whatever the adapter reports. An intentional exit,
a lost terminal host, a quit and a session hidden until adopted are not parked.

**A failed launch gets one retry.** Once the pause lands and the task lock is free, the listener asks
`may_retry_launch`, and with no evidence the agent ran and no cause identified as the user's it resumes the task
on a fresh terminal (`LaunchStartPath::Retry`). These causes get no retry:

- **The user's own setup.** A second launch cannot sign anyone in, so it goes straight to the notice.
- **`line_too_long`**, a shell's refusal of the typed line. A second launch cannot shorten it, and the notice
  shows the shell's own sentence.
- **A resume the CLI said found no conversation** and whose record was left without a mark (see "A failed
  resume is not marked" below), except on an SSH host.
- **A launch that waited out its 4 minutes** with the line never run. The same shell would cost another 4.

A cause nobody identified retries, since it may be ours. The answer waits for the report's read of the output.
The evidence is read after the pause, because a late hook can land while the session goes down, so no prompt
runs twice and no second paid turn starts. That test is wider than the sweep's: once the typed line ran, a
stand-in counts as a sign too (`launch_owes_agent_sign`), so a Droid with nothing but a stand-in pauses and is
not retried. With no sign the line ran it retries, because no agent should have had the prompt. A shell whose
clear is not recognized gives no such sign either, so a Droid that ran there with its start hook, its alt
screen and its id all missing could get its prompt twice. The notice waits for that outcome. A retry is never retried, so a
second failure stays paused and raises it. The first failure reports at once with `attempt: 1`, a second with
`attempt: 2`. Every way out of `recover_failed_launch` also logs one word for what became of the retry
(`LaunchRetryOutcome`, [Error reporting](../../telemetry/error-reporting.md)).

**A person's gesture beats the retry.** The decision needs the output read and the retry takes the task lock
itself, so it cannot be made under the lock. The listener registers a resume controller before the pause
instead, so a Pause, a Resume, a reset or a relocation in that gap aborts it. An aborted window starts no retry
and raises the notice, unless another start is in flight, a phone's Start included. That start owns the task,
so there is no failure to show. A move to To Do or Done aborts nothing, because the resume refuses the task
there, and a refusal raises no notice.

**A failed fresh launch keeps its prompt.** Claude's session id is written to the record at spawn and the CLI
writes its conversation on the first turn, so a Resume of a launch that never ran would run `--resume` on
nothing, and the task's prompt would be lost. So the pause marks a fresh launch `sessions.launch_failed_at`,
under the task lock and before the terminal goes down. A fresh launch refused when its turn in the queue came is
marked the same way. `assess_resume_conversation_with_evidence` reads a marked record with no turns as never started, and the
resume replays that record's own `prompt` with no template over it. That string is what the launch would have
run, a column's message and held messages included, so a person's Resume and the retry do the same thing, no
enter row runs twice, and nothing held is lost. Startup recovery folds the same prompt in, since a `system`
pause resumes on a restart.

**A failed resume is not marked `launch_failed_at`, unless the CLI said the conversation does not
exist and it never had a turn.** A resume's conversation is normally still there, and it resumes with no prompt. But
0.54.0 paused launches that never ran with no mark, because `launch_failed_at` came in 0.55.0, so a
restart read them as `unknown` and ran `--resume` on an id the CLI never wrote. Measured on Claude
Code 2.1.319 under cmd in a ConPTY, that prints "No conversation found with session ID", exits,
enters no alt screen and fires no SessionStart hook. That is what this sweep reports as
`never_started`, and the retry ran the same line, so those tasks stayed paused with their prompts
undelivered (DESKTOP-2E).

So `classify_launch_output` reads the CLI's own words for a resuming launch (`names_missing_conversation` of the
adapter, class `conversation_missing`), and `crates/main/ipc/task-lifecycle/src/agents/resume_miss.rs` marks that record once
the pause lands. It needs no mark on any earlier record, which is what makes it work for rows 0.54.0 paused. The
rest is the path above: `assess_resume_conversation_with_evidence` answers never started and the retry starts fresh. The
prompt is on the oldest record of the lineage, the fresh launch, so `owed_prompt_of` reads it from there. A
newer record's own prompt stays out, because a failed resume's held messages went back on hold at its pause,
and the next start claims them again.

Startup recovery usually reaches that verdict before the launch now. A quit deletes the session folder, so a
restored session that never took a turn has no agent report left, only the path its row kept. When that path is
not there and the adapter proves the conversation gone, the check answers never started and owes the prompt,
which is replayed with no dead launch first (DESKTOP-2M, [Resume](resume.md)). The Resume button reaches the
same end through the engine. A row with no path still goes through the launch and this heal. The row keeps the
path from the status line or, for a session that line never reached, from the SessionStart hook, so that is now
a session whose agent reported neither.

Three things keep this safe:

- **The no-turns check gates the write, not only the verdict.** A moved project prints the same
  line, and that mark on a conversation that ran would replay a finished prompt into it. A lineage
  with turns gets a mark of its own, `conversation_missing_at`, and only when no transcript it recorded a path
  for is there any more. The retry then reads the conversation as expired and starts fresh with a recap
  (DESKTOP-7D). With a transcript on disk, or no path recorded, the record stays unmarked, and the next Resume
  still runs `--resume` as before. This one gets no automatic retry, because it would get the same answer
  (`ResumeMissOutcome::LeftUnmarked`), and the listener goes straight to the notice (DESKTOP-2M). Doubt answers the
  same way: no adapter, no project path, or no agent session id on the record. A record on an SSH host is
  doubt too, but it keeps its retry, because that retry's check asks the host.
- **It runs after the pause,** because the report's read of the output is still pending when the
  pause is accepted. It waits for that read itself, and it takes the task lock.
- **A newer record judges itself.** A person's start in that gap makes one, and the mark is skipped.

`marks_a_resume_that_found_no_conversation` (`crates/main/ipc/task-lifecycle/src/tests/hosts.rs`) holds the mark, and
`tries_a_failed_launch_once_more` (`crates/main/ipc/session-handlers/src/tests/sessions.rs`) the pause, the
retry and the notice.

**It must also tell that the session changed.** Measured in a live preview of 0.74.0: with the kill alone, the
session and its record were both right (`exited`, code 0) while the board kept counting the agent and the
bottom panel kept its tab, the two symptoms the sweep exists to remove. The page returns early on an intended
exit (`receive_exit` in `crates/renderer/app/src/app/sessions.rs`), because it cannot tell a pause from a hard
end before the paused status arrives. The panel and the count both read the page's store and not the database.
So the retirement sends the session itself with its status, which has no such ambiguity.

The reported exit code is forced to **0** (`override_exit_code`), which hides the system's code on purpose. A
forced kill reports an abnormal code on every platform, and `get_interrupted_exited` resumes exactly those at
the next start, so the real code would resurrect the very conversation the user ended with `/exit`.

`KANGENTIC_BG_SHELL_WATCHER=0` turns the watcher off, and the sweep with it. A phantom agent is not noticed
then. The tests are `bg_shell_watcher` in `crates/main/activity-engine/tracking/src/recordings/shells.rs` for the
sweep, and `a_launch_is_judged` in `crates/main/pty/sessions/src/recordings/manager.rs` for the candidates and the
retirement.
