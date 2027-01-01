---
type: Reference
title: Transient sessions
description: "Command Terminal slot claims, cold startup, saved prompt delivery, SSH ownership, restoring or resuming conversations, and rebuilding slots after a page reload."
tags: [sessions, transient, command-terminal, slots]
sources:
  - resource: crates/main/ipc/handlers/src/command_terminals/start.rs
  - resource: crates/main/ipc/handlers/src/command_terminals/messages.rs
  - resource: crates/main/ipc/handlers/src/command_terminals/restart.rs
  - resource: crates/main/ipc/handlers/src/command_terminals/restore.rs
  - resource: crates/renderer/stores/board/src/sessions/transient_recovery.rs
  - resource: crates/shared/domain/src/command_terminal.rs
  - resource: crates/main/agent/launch/src/board_prompts/send.rs
  - resource: crates/main/agent/launch/src/board_prompts/template.rs
  - resource: crates/main/core/src/git/pull_requests.rs
  - resource: crates/main/core/src/pty/command_terminals.rs
  - resource: crates/main/ipc/task-lifecycle/src/command_terminals/remote_command_terminals.rs
  - resource: crates/main/pty/sessions/src/registry/managed_session.rs
    title: ManagedSession.command_terminal_named_by_user and its mapping in to_session
---
# Transient sessions

Command Terminals start from the command bar (Ctrl+Shift+P), a saved prompt, or a paired phone's `command-terminal` start. They differ from task-bound sessions in several ways:

- **No task association** - run at the project root with no Kanban task
- **Separate persistence** - conversation history and SSH ownership use their own project tables
- **No resume in place** - a suspend ends the terminal, since no task record keeps its place. What survives is the conversation: `CommandTerminalHistory` records each one the terminal held (`command_terminal_history`), and a later start can resume it by id (see [Resume](#resume)). Closing the window ends no terminal. When the core ends, that is not an end either: the next launch brings a running terminal back as itself (see [Restored after a restart](#restored-after-a-restart))
- **Queued like any spawn** - at the concurrency limit the row starts `queued` and already holds its slot

A workflow's own agent is transient too. It has no task association, queues like any spawn, and
stores its conversation identity with the workflow. Pause keeps its row and Resume brings back
its conversation.
Everything in this section that is a Command Terminal's alone (the slot, the cap, the end) is
decided by `is_command_terminal_session()`, never by `transient`. See
[Workflow agent](../workflows/workflow-agent.md) for the workflow agent.

A shell pane's session is the third transient kind: the user's own shell with no agent, owned by a
task or a Command Terminal slot (`shell_for`). It holds no slot, never queues, and its row goes when
its PTY exits. `is_command_terminal_session()` excludes it. See
[Shell pane](../renderer/command-terminal.md#shell-pane).

## Identity survives a page reload

Which Command Terminal window owns which terminal is a pair of project and slot, held in the
page's `transient_sessions` map. Only the page's memory has that map, and a page that loads again
starts without it. The core keeps every terminal running, also while no window is open. So without
recovery a live conversation would have nothing pointing at it, and its window would come back
empty.

The core decides the pairing. `ManagedSession` holds `command_terminal_slot`,
`command_terminal_branch`, `command_terminal_label` and `command_terminal_named_by_user` (in memory, not
in a database row, so this does not make a transient session persistent), and `to_session()` puts
them on every session row the page gets. The flag marks a label the user set or cleared by hand
(`session:renameTransient`), which the namer and the resume seed then leave alone. A row the core ends
only to start it again in its slot (a move to another account, `restart_on()`, or an
update of an SSH host's program, `program_update.rs`, both through `end_for_restart()`) also
carries `commandTerminalRespawn` on its removal's snapshot: the window stays and adopts the slot's
next terminal, and closes after 60 s if none arrives. `plan_transient_recovery()`
(`crates/renderer/stores/board/src/sessions/transient_recovery.rs`) rebuilds the map from that on every
`sync_sessions()`, for every project:

1. An entry already pointing at a running session is kept verbatim, which preserves the branch
   the HEAD tracker corrected. The name needs no recovery: the core holds it on the session row.
2. Every other survivor claims the slot the core recorded for it.
3. A survivor whose slot is taken, or that carries none, takes the lowest free slot, so no live
   terminal is left unreachable.

Step 3 is the one case where a terminal is renumbered; see
`crates/shared/domain/src/command_terminal.rs` for why that is preferred to orphaning it. A window that
mounts before recovery runs adopts an unpaired live terminal for its slot rather than spawning
(`find_adoptable_transient_session()`), so the duplicate cannot be recreated by a race.

## Spawn Flow

The message `session:spawnTransient` and the phone's `command-terminal` start both run `start()` of
`crates/main/ipc/handlers/src/command_terminals/start.rs`. It first claims a slot: the window's requested
one (`slot-1` to `slot-4`) when it is free, else the lowest free one. The project's non-exited
Command Terminal rows, in-flight reservations and recorded SSH slots count as occupied. Workflow
agents and shell panes have no Command Terminal slot. A start past
`MAX_COMMAND_TERMINALS` is refused (`command-terminal-limit`). The reservation is taken before the
start waits for anything and released once the terminal's row registers, which holds the slot from then on. A
start that fails before that releases it too.

`resolve_spawn_cli()` finds the agent on the registered project's host, or uses local CLI detection for
a local project. An unavailable host refuses the launch before local detection. The following
steps use the registered path for configuration and adapter path mapping.

1. Resolve the target branch: the picker's choice, else the project default base
   (`resolve_project_default_base_branch()`: board default for the path, then `git.defaultBaseBranch`,
   then `main`), after a throttled `fetch_if_stale()` of that branch. When the tree is on another
   branch, no branch was picked, and there are uncommitted TRACKED changes, it stays put and the
   answer carries a `checkoutError` the page shows as a toast ("Staying on ..."); nothing else runs.
   Otherwise the handler checks out the target if needed, then fast-forwards it onto
   `origin/<target>` (`--ff-only`, failure ignored) whenever the fetch produced a remote start
   point. A checkout git did not finish falls back to the current branch with a `checkoutError`,
   and git's own reason goes to the log rather than the toast. One where only the repository's
   `post-checkout` hook failed keeps the target branch, with no `checkoutError`. This runs
   on a cold spawn only; a reattach never fetches or checks out
2. Create a session directory at `.kangentic/sessions/<sessionId>/` for bridge files. It is named by the session, not by the tag: a restored terminal keeps its tag, and the project-open sweep running in the same cold open would delete last run's directory
3. The adapter's `ensure_trust()` - trust pre-population, `kangentic` MCP enablement,
   and for Claude the diff-panel write (see
   [Global Config Writes](../../integrations/agents/claude-code.md#global-config-writes-claudejson)). The Command
   Terminal does not go through `agent_spawn` or `prepare_agent_spawn()`, but it does this: every path that builds an agent
   command applies the adapter's pre-spawn global-config state first. SSH starts pull the adapter's
   declared host files before trust and push changes after building the command
4. Build the agent command (with MCP server if enabled), asking the prompt hook to report
   the first prompt's text for `crates/main/agent/launch/src/terminal_namer.rs`, and tagging its
   processes with the terminal's own made-up task id
5. Call the `SessionManager`'s `spawn()` as a transient session with the claimed slot. An SSH start records
   its ownership first and gives the relay the host checkout path and shell
6. If `spawn()` returns an exited row (the shell did not start, and its exit
   was already announced), end that row through `end_command_terminal()` and fail the
   start with `CommandTerminalStartError` code `spawn-failed`. A local refusal names the shell and
   points at Settings > Terminal. An SSH refusal points at the host connection and shell.
   The desktop window toasts the refusal and closes, and a phone's start gets
   `command-terminal-start-failed`. A shell that failed to start is never returned as a success

An unattended (phone) start runs the same steps with a non-interactive 5 s fetch, one 6 s git
budget, and no checkout while another running or queued session's cwd is the project root.

The start reads everything from the project its input names, never from the main window's
current project, so it needs no project open there: a phone and the detached Command
Terminal window both rely on that.

### Saved prompt delivery

A prompt picked in the board toolbar's Prompts menu sends the project and saved prompt IDs to the same
start handler, with the slot of the window the panel opened for it. A start with no panel to show it names no slot, and the core picks one. The core reads that
project's prompts from its board files, snapshots the text, and refuses a removed prompt before
starting a PTY. A Command Terminal has no task, so the prompt's task template variables are
dropped (`interpolate_prompt_without_task()`). The new conversation counts as used. Its slot cannot be
replaced by an Earlier selection.

The adapter puts the opening text on the command line when it can preserve it. An opening too long
for its command line, or one a `.cmd` shim would refuse, is typed in where the adapter's
`first_prompt_may_be_typed()` allows and refused otherwise
([A prompt too long for its command line](spawn-flow.md#a-prompt-too-long-for-its-command-line)). A typed opening
waits through queue promotion and for the agent's input to accept bracketed paste. It submits
once. If the app cannot confirm delivery, it leaves the terminal open and reports uncertainty.
The start answers only then, but it stops holding the slot once its terminal registers, so a branch
switch meanwhile can start the next terminal there.
Reattachment and restart carry the conversation ID. Only a new saved prompt selection carries
the saved text.

A saved prompt can also go to an agent that is already running. `crates/main/agent/launch/src/board_prompts/send.rs` reads
the prompt, `crates/main/core/src/pty/command_terminals.rs` sends it to a Command Terminal and
`crates/main/core/src/git/pull_requests.rs` to a task. A Command Terminal's menu sends it over `session:sendBoardPrompt`, refused unless the session is a
running, writable Command Terminal whose agent has shown it started. A task's header and menu send it over `task:sendBoardPrompt`
with the project stamped at the click. A live, writable session gets the text pasted, with the
task's template variables filled in (`prompt_template_vars_for_task()`),
and answers `sent`. One whose agent is still starting also answers `sent`, and gets it from
held-messages once the agent runs. Any other task holds it through held-messages and answers `held`, and its
next agent gets it in its opening message. A held prompt is stored as written with the row's
`template` flag set, and its variables are filled in when the row is claimed, from the task as it
is then. A held message a person wrote has no flag and is never interpolated. Both read the text
from the project's board files at the send, so a prompt removed since the menu opened is
refused. A starter goes in the UI language, as a prompt the user typed would.

### Resume

A start with `resumeAgentSessionId` resumes an earlier conversation instead of a fresh one. It
reads the conversation's row from the project's history (`conversation_to_resume()`), refusing
with `conversation-gone` when the row is missing or its agent cannot resume by id
(`can_resume_conversation_by_id()`). It then claims the conversation (`claim_resume()`), refusing with
`conversation-open` while a live terminal or another resume holds it, so two agents never write
one transcript. The command is built with the conversation's id and `resume`, the spawn is marked
`resuming` and touched (`has_user_input`), and the terminal's label is seeded from the row so the
namer skips it. The command starts on the model and effort the conversation's context bar last
set, else the project's defaults. A picked model is saved only once the agent's status shows it
(a declined switch saves nothing, and a typed `/model` is never seen), see the
[`command_terminal_history` table](../../database/session-tables.md#command_terminal_history-table). The claim settles however the start ends: a start that made no terminal
releases it at once, and one that did keeps it until the agent reports the conversation's id or the
terminal ends.

### Restored after a restart

SSH Command Terminals retain their session ID, project, host, task tag and slot in the project's
ownership table. The end of the core leaves the host's terminal running. When the project opens, and again when
its host connects, the app matches the record to the live terminal on that host and adopts it
through the relay. Only the host can confirm that the recorded terminal is gone. A record this app can
never take back is ended, so it does not hold its slot at every launch: its agent is one this
version does not know, its slot is unreadable, or the project now lives elsewhere. The process
below describes local conversation restoration.

`crates/main/ipc/handlers/src/command_terminals/restore.rs` brings back what was running when the core
last ended. The signal is a used `command_terminal_history` row with no `ended_at`. A quit
stamps no such row, so a terminal open at a quit leaves its row open, a crash or an OS kill
leaves the same state, and the quit has nothing to write for it. The pass is gated on
`agent.autoResumeSessionsOnRestart`, with no setting of its own (an SSH host program update's restart in
a slot, below, is not: it brings back a terminal it ended itself), and runs for every project, so the
sidebar count and a phone see the terminals. The cost is real: up to four idle agents per project at
about 1.15 GB of commit each, and no pause reaches them.

Reading Earlier erases the signal: the list deletes untouched open rows and stamps the rest ended.
So the pass has two halves:

- **The claim** (`claim_restore()`) waits for nothing and runs once per launch, on the first
  touch from any caller: a cold open, the Earlier list, a phone's `list-earlier`, the panel's wait. It reads
  the newest `MAX_COMMAND_TERMINALS` open rows and claims each, so the list reads them as
  live. The list calls it and waits for nothing more, since the spawn phase can run past a phone's
  10 s budget.
- **The start** (`start_restore()`) runs once, only from the cold-open paths in
  `crates/main/ipc/task-handlers/src/projects/`, after `resume_suspended_sessions()` and also when that failed, so tasks
  keep first claim on `maxConcurrentSessions` and the claims are settled in every case. It starts one
  row at a time, saved slots first, through the same `start()` with a
  `CommandTerminalRestoreStart` that neither a window nor a phone can send. So the cap, the reservation,
  the name seed, the rule that a resume never fetches or checks out, and the stop of a `/bg`
  background session all hold, and there is no new spawn path.

That value takes the claim as held, keeps the saved process tag so the terminal's Stop still
reaches what it left running, starts at the saved grid (`restored_grid()`) so an agent restored with
the panel closed composes at it, and skips the `command_terminal` feature count. A `slot-taken`
falls back to the lowest free slot. Any other refusal logs one line and settles the claim, and the
conversation stays in Earlier. A fresh terminal never takes the place of one that cannot resume:
it would run a cold start's checkout with nobody at the desk.

With the panel closed a restored terminal behaves like a phone's. The toolbar button, the rail's item and the sidebar count
update live, and the next open adopts it. Opening the panel (`use_command_bar.rs`) and the detached window's first draw
wait on `commandTerminalRestore:wait` first, because an empty panel would otherwise offer a
new conversation, which could take a slot the restore is about to fill. The wait has a 10 s ceiling, so a wedged pass never
leaves the shortcut dead, and past 150 ms the toolbar button and the rail's item show a spinner, so a press at boot
is answered. A panel left showing at quit reopens (`reopen_panel.rs`, see
[Command Terminal](../renderer/command-terminal.md#after-a-restart)).

At the session cap a restored terminal starts `queued` and holds its slot, so the reconcile,
`find_adoptable_transient_session()` and `plan_transient_recovery()` count a queued terminal as live. Its
promotion replaces the placeholder row, so `perform_spawn()` carries the name and its
`command_terminal_named_by_user` mark across.

A crash of the terminal host takes the same route. A terminal's row goes as its exit is reported, before
the core hears that the host is lost. So a listener in
`crates/main/ipc/handlers/src/register_all/listeners.rs` knows it by `PTY_HOST_LOST_EXIT_CODE` and claims
the conversation at once, or the rail would offer it in
Earlier while the host restarts. `recover_after_host_loss()` restores them after the tasks,
even when task recovery fails, and `commandTerminalRestore:wait` holds a panel open until then, or
its default window would start fresh in a slot the restore is about to take. The leftover reaper
skips such a terminal (`will_restore()`), since what it left running
is still its own. One that does not come back has ended, so `restore_lost()` reaps it
the way the reaper would have: the agent CLI's background session first, then its leftovers. A
refused restore at boot reaps nothing, as a quit reaps nothing. The crash closes the terminals'
windows, so the panel hides and the next open adopts them.

## Kill Flow

The message `session:killTransient` calls the `SessionManager`'s `end_command_terminal()`, as a phone's
stop, the agent-absence sweep and the end settle do, and fails for a session that is not a Command Terminal.

1. `kill()` the session (a young typed-into one gets its exit sequence and the 1500 ms grace; a Claude session on Windows or Linux is closed at once) and start to wait for its exit, then detach the session files without deleting them (`detach_preserving_files()`) and remove the row, which the core announces as `session:removed`; the call returns at once, so the window closes immediately
2. Once the process has exited, delete the session directory from disk (best-effort). This is the only delete, so the agent's SessionEnd hook still has a directory to write into

A move to another account (`restart_on()`) ends a terminal through the same call as a respawn, which marks the removal's snapshot `commandTerminalRespawn` and starts the slot's next terminal on the same conversation and tag. An update of an SSH host's program ends a used terminal on that host the same way (`end_for_restart()`), holds its slot and conversation while the host's program is replaced, and starts it again in its slot on the same account once the new program runs; a terminal nobody typed into has nothing to resume and ends without a restart ([Updating the program](../../platforms/ssh-remote.md#updating-the-program)). The leftover reaper then waits on the outcome (`respawn_outcome()`): while the next start is in flight it checks again, once a terminal runs under the tag again it reaps nothing, and when the restart gave up the end is an ordinary one and is reaped as any other.

Transient sessions are counted by the `session_spawn` analytics event with `isTransient: true`
(volume) and by `feature_used: command_terminal` (adoption); see [Usage analytics](../../telemetry/usage-analytics.md).
