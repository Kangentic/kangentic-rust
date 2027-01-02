---
type: Reference
title: Spawn flow
description: The two ways to start an agent (AgentSpawns::spawn and prepare_agent_spawn) and every entry point into them, the steps of the engine and the session manager, an agent started hidden during the worktree's setup script and adopted by the spawn, a prompt too long for its command line, the concurrency queue and a column's agent limit, isolated session tracks (session_target, session_spawn_strategy), calling a start off, and cross-agent handoff.
tags: [sessions, spawn, queue, isolated-sessions, handoff]
sources:
  - resource: crates/main/transition-engine/engine/src/spawn/spawn_preamble.rs
  - resource: crates/main/ipc/task-lifecycle/src/agents/agent_spawn.rs
  - resource: crates/main/ipc/task-lifecycle/src/agents/agent_spawn/spawn.rs
  - resource: crates/main/ipc/task-lifecycle/src/agents/agent_spawn/run.rs
  - resource: crates/main/ipc/task-lifecycle/src/agents/agent_spawn/auto.rs
  - resource: crates/main/transition-engine/engine/src/transition_engine.rs
  - resource: crates/main/transition-engine/engine/src/transition_engine/start.rs
  - resource: crates/main/transition-engine/engine/src/transition_engine/launch.rs
  - resource: crates/main/transition-engine/engine/src/transition_engine/early.rs
  - resource: crates/main/transition-engine/session-startup/src/prepare.rs
  - resource: crates/main/transition-engine/session-startup/src/auto_spawn.rs
  - resource: crates/main/pty/sessions/src/manager/spawning.rs
  - resource: crates/main/pty/sessions/src/queue.rs
  - resource: crates/main/transition-engine/engine/src/sessions/session_isolation.rs
  - resource: crates/shared/content/src/board/task_description_limit.rs
  - resource: crates/main/pty/lifecycle/src/spawn/typed_launch.rs
  - resource: crates/main/pty/lifecycle/src/spawn/typed_launch_input.rs
  - resource: crates/main/pty/lifecycle/src/spawn/pty_spawn.rs
  - resource: crates/main/pty/lifecycle/src/spawn/agent_start_refused.rs
  - resource: crates/main/transition-engine/engine/src/spawn/agent_cwd.rs
  - resource: crates/main/pty/lifecycle/src/lifecycle/session_spawn_flow.rs
  - resource: crates/main/transition-engine/engine/src/resume/resume_prompt_delivery.rs
  - resource: crates/shared/domain/src/sessions.rs
  - resource: crates/main/automations/src/runner/abort.rs
  - resource: crates/main/ipc/task-handlers/src/sessions/session_resume_controllers.rs
  - resource: crates/main/ipc/task-handlers/src/task_move.rs
  - resource: crates/main/agent/adapters/codex/src/handoff/session_history_reference.rs
  - resource: crates/main/transition-engine/engine/src/spawn/early_agent.rs
  - resource: crates/main/transition-engine/engine/src/spawn/column_capacity.rs
  - resource: crates/shared/domain/src/sessions/run_order.rs
  - resource: crates/main/ipc/task-lifecycle/src/agents/column_run_groups.rs
  - resource: crates/renderer/utils/board/src/board/column_run_groups.rs
  - resource: crates/main/ipc/task-lifecycle/src/agents/queue_snapshot.rs
---
# Spawn flow

## Spawn entry points

Every way a task agent can be spawned goes through one of TWO places, and both run the shared spawn
preamble `run_spawn_preamble` (`crates/main/transition-engine/engine/src/spawn/spawn_preamble.rs`): lock
the Advanced overrides (`lock_advanced_overrides_on_first_spawn`) on a first-ever spawn, or
whenever the task is leaving a todo-role settings lane, then resolve the target agent
(`resolve_target_agent`), in that order. Permission mode is resolved by the same module's
`resolve_effective_permission_mode` (a lane forcing `plan` always wins, else task -> lane ->
global). The rule is in `.claude/rules/rust-agents.md`. The recordings of
`crates/main/transition-engine/engine/tests/recordings/starts.rs` and
`crates/main/transition-engine/session-startup/tests/recordings/startup.rs` hold what a first start
locks.

| Entry point | Trigger | Route |
|---|---|---|
| Task move (Phase 3 deferred spawn) | drag into an auto_spawn column | `AgentSpawns::spawn` (`crates/main/ipc/task-lifecycle/src/agents/agent_spawn/spawn.rs`), `settings_source_lane` = source lane. A task whose agent is held paused spawns nothing: Priority 4 runs the column's enter rows with `agent_paused` instead, after the cross-agent override clear. The exception is the owner's move of an idle-paused task (`'auto'`): a person's move, or an agent's move the owner asked for (`owner_requested`): any Command Terminal's, one from a client outside Kangentic, or one in a turn the owner started. That move keeps the plan, and Phase 3 passes `lifts_idle_pause`, which `AgentSpawns::spawn` honors only while `is_liftable_idle_pause` (`crates/main/ipc/task-lifecycle/src/agents/idle_pause_lift.rs`) still holds under the lock: no paused workflow, no workflow recovery, no failed launch. When that re-check declines, `AgentSpawns::spawn` runs the enter rows with `agent_paused`, as Priority 4's held branch would have. A recovery move out of Done keeps the plan, so the worktree Done removed comes back and `AgentSpawns::spawn` refuses the pause, as an unarchive does |
| Create into a spawn column | New Task dialog / `TASK_CREATE` | `AgentSpawns::spawn`, with no `from_swimlane_id` |
| Backlog promote | promote from Backlog panel | `AgentSpawns::spawn`, with no `from_swimlane_id` |
| MCP create (`kangentic_create_task`) | `AutoSpawns::start` | `AgentSpawns::spawn` |
| Column auto-spawn switched on | a column edit or a Board Profile edit, from either the Board Manager or the MCP `update_column` / profile tools, via `AutoSpawnReconcile::reconcile` | `AutoSpawns::start` then `AgentSpawns::spawn` (sequential, skips user-paused, active project only) |
| Unarchive (single + bulk) | Completed Tasks restore / `TASK_UNARCHIVE` | `AgentSpawns::spawn`, `skip_prompt_template` + `suppress_auto_command` (recovery move) |
| Phone Start (`start-session` verb) | "Start again" from the phone's ended state, via `SessionStarts::start` (`crates/main/ipc/task-handlers/src/sessions/session_start.rs`), for a task with no session or an exited one | `AutoSpawns::start` -> `AgentSpawns::spawn`, `explicit_start` (lifts the column's `auto_spawn` default and a user pause, as the desktop Resume button does; the role gate stays) |
| Phone Resume (`start-session` verb) | the same verb for a PAUSED task (a `suspended` registry row), via `SessionStarts::start` | `SessionResumes::resume` (`crates/main/ipc/task-handlers/src/sessions/session_resume.rs`), the Resume button's own path: no enter automations, no column message, unless the task entered its column after the pause (the next row) |
| Resume after an entry while paused | any Resume (desktop, phone, workflow) of a task that entered its auto_spawn column after its pause | `SessionResumes::resume` -> `AgentSpawns::spawn`, `resumes_entry` (lifts only the held-pause check; the column's own strategy and its enter rows that need the agent). An entry out of Done, a drag back or an unarchive, adds `suppress_auto_command`, because a recovery move sends the agent nothing |
| Startup crash recovery | project open, `resume_suspended_sessions`; the same pass over its own records after a crash of the terminal host (`recover_after_host_loss`) and after an SSH host program update (`resume_after_program_update`, with `resume_regardless`, which skips the auto-resume and `auto_spawn` gates, never To Do or Done) | `prepare_agent_spawn` (`crates/main/transition-engine/session-startup/src/prepare.rs`) |
| Startup reconcile | project open, `auto_spawn_tasks` | `prepare_agent_spawn` for a task with session history; a task with none goes to `AutoSpawns::start` -> `AgentSpawns::spawn` (worktree, then the column's prompt and enter automations), unless those automations already ran this visit. A task a move or a resume is working on is left to it, and so is a task in a paused workflow, except in the pass after a lost terminal host and for a task a person reopened out of Done (`is_task_held_by_pause`). See [Crash recovery](crash-recovery.md) step 8 |

In-place restarts of an existing session (`SessionResumes::resume`, which `SESSION_RESUME` and a
phone Resume share, and `SessionReconcile::restart_for_settings_change`) call the engine directly;
they are not first-spawn entry points. A Switch to on an account, and the continuation at a usage
limit, restart a task's session in place through `SessionReconcile::restart_for_settings_change`
(phase `switching-account`). No in-place restart names an agent of its own. The engine runs the
agent `resolve_spawn_overrides` resolved the model and effort for (`SpawnOverrides::agent`: the
task's override, else the column's, else the project default), so a column's model never reaches
another agent's CLI. An explicit `agent_override` still wins over it. Transient Command Terminal
sessions bypass all of this (not task agents).

Startup recovery guards the same mismatch from the record's side. It picks a record by the record's
own `session_type`, while the agent comes from the task and its column. When the two differ,
`prepare_agent_spawn` resumes the column agent's own latest conversation on the same track
(`resume_for_agent`), and starts fresh when there is none. That lookup runs only when the gathered
record has a conversation to resume: a record of another agent with no agent session id starts
fresh without looking for the column agent's own.

Three account processes start the agent CLI without being sessions at all, so none goes through
either place: the sign-in terminal (`crates/main/accounts/src/login.rs`), a terminal through
`spawn_off_main_pty` with no registry row, hooks or task tag; the idle usage reader
(`ClaudeAccounts::read_idle_usage`), a `claude -p /usage --no-session-persistence --safe-mode` run
through `crates/main/agent/adapters/claude/adapter/src/claude/launch/cli_run.rs`; and the Codex signed-in
check (`CodexAccounts::login_status`), built and not enabled. See [Agent
accounts](../../integrations/accounts.md).

## Engine spawn (board-driven path)

1. `AgentSpawns::spawn` runs the spawn preamble, claims what is held for the task, and calls
   `AgentStarts::start` (`crates/main/transition-engine/engine/src/transition_engine.rs`). The
   column's enter rows run around that start through `ColumnAutomations::run`.
2. `AgentStarts::start_agent`:
   - Detect the agent CLI via the resolved adapter
   - Resolve permission mode via `resolve_effective_permission_mode` (lane `plan` always wins,
     else task pin -> lane -> global)
   - Determine CWD (worktree path or project path, `agent_cwd_for` in
     `crates/main/transition-engine/engine/src/spawn/agent_cwd.rs`). A task whose worktree folder is gone
     and which gets no worktree was already moved to the project path by `ensure_worktree`, so this
     is never a stale path that `perform_spawn` would refuse
   - Apply agent-specific pre-spawn global-config state via the adapter's `ensure_trust`. The call
     is generic (no agent-name branching); each adapter writes its own store: Claude
     `~/.claude.json`, Codex `~/.codex/config.toml` `[projects]`, Gemini and Qwen
     `trustedFolders.json`. Adapters with no such state implement it as a no-op. Trust
     pre-population for the worktree path is the main job, but not the only one: Claude also writes
     `diffSidebarOpen: false` here to keep its fullscreen diff panel closed (see [Global Config
     Writes](../../integrations/agents/claude-code.md#global-config-writes-claudejson)). Every path
     that builds an agent command calls this first, including the Command Terminal.
   - Check for previous suspended session (can resume?)
   - If resuming: reconcile the stored `agent_session_id` against the record's own `status.json` (see [Resume](resume.md#resume)), then use it with `--resume`. The opening message (the column's message, held messages) rides the resume command when the adapter's `resume_prompt_delivery` is `command-line`, and is typed in once the agent is ready otherwise ([How the resume prompt arrives](resume.md#how-the-resume-prompt-arrives))
   - If fresh: resolve the opening prompt first (a task's first agent in the column opens on the column's first message, `SpawnOverrides::first_message`; the handoff pointer and a joined follow-up are in it, one typed in after launch is not), then the `agent_session_id` from `resolve_fresh_agent_session_id`, which depends on that prompt: a new UUID with `--session-id` for a CLI that takes an id of Kangentic's, a chat the CLI creates before launch and the command opens (Cursor's `create-chat`) when the launch will not report its own id, or none, which the agent reports after launch. The prompt rides the command only where it fits ([How the resume prompt arrives](resume.md#how-the-resume-prompt-arrives) for a resume, the typed paths below for a fresh start)
   - Create session directory at `.kangentic/sessions/<agent session id>/`
   - Build agent CLI command through the adapter (`ClaudeCommandLines` for Claude)
   - For an isolated column's session, read the checkout's HEAD (`StartApp::start_head`) before the spawn, since the agent may commit in its first seconds, and record it as `sessions.start_head_sha`. A failed read records NULL and never fails the spawn. The main conversation's return recap counts commits from it ([Resume](resume.md#a-return-to-the-main-conversation-opens-on-a-recap)); startup recovery copies it onto the record it writes
   - Call `SessionManager::spawn`
3. `SessionManager::spawn` (`crates/main/pty/sessions/src/manager/spawning.rs`):
   - Check concurrency limit; queue if full (returns `queued` placeholder). A shell pane runs no agent and a Design agent runs beside the cap, so neither is ever queued (`should_queue` returns false for a `shell_for` or `design_agent_for` input, through `takes_no_agent_slot`)
   - If under limit, call `do_spawn`, which runs `perform_spawn` (`crates/main/pty/lifecycle/src/lifecycle/session_spawn_flow.rs`):
     - Check the folder and the launch first (`StartRefusal`), so a refused start ends nothing
     - Drain EVERY existing registry row for the task, not just the first match (`SessionRegistry::list_by_task_id`): kill each terminal and detach its files while preserving them on disk. The scrollback and size come from the most recently started row that is not the id being reused (a queued placeholder being promoted reuses its own id and has no scrollback). The rows and their caches go once the start has an outcome. This is what keeps the registry at one row per task. A spawn that evicted only the first match left a second stale row listed ahead of the live terminal.
     - Resolve shell and arguments (platform-specific). On Windows the app's own start lines are not written to PowerShell's history file, and 0.74.0 wrote them. The arrow keys of that terminal still find them (`KEEP_AGENT_LINES_OUT_OF_HISTORY` in `crates/main/pty/lifecycle/src/spawn/pty_spawn.rs`)
     - Start the terminal in the terminal host (`PtyHostClient::spawn`, see [PTY
       host](crash-recovery.md#pty-host)). The host reads the scrollback before it drops the task's
       earlier session. A start that fails gets an exited placeholder whose terminal says why
       (`handle_spawn_failure`). One that was cancelled while the host worked on it is ended.
     - Taking back a terminal that a host still runs restores its relay and screen under the
       original session id. The live CLI keeps its files, state and input, and nothing is copied
       from an earlier session.
     - A start an SSH host refused because the task's earlier PTY is still alive there
       (`SPAWN_REFUSED_LIVE`) is settled before the host drops the scrollback of the task's earlier
       sessions (`crates/main/remote/hosts/src/sessions/live_spawn_refusal.rs`, see [SSH remote
       hosts](../../platforms/ssh-remote.md)): a wait for this app's own exiting PTY, or a hangup of
       one no `running` record names that nothing here holds, or that this app let go of and that
       outlived its grace. Only a settle that cleared the refusal is followed by one more start. A refusal that still stands carries its outcome to the
       report and sets the card's reason to `host-terminal-live`. The drain then treats each
       sibling's host session by `sibling_host_removal`: one whose PTY this app holds is removed
       when that PTY's exit lands here (unless a later start has taken the id back), one the host
       may hold alive that nothing here holds is kept, and every other one is removed now. An older
       host program deletes even a live entry on `remove_session`, which would disarm its
       one-terminal-per-task guard.
     - Start the status file watcher (100 ms debounce) and the events file watcher (50 ms debounce)
     - The host collects the output (a flush every 16 ms, 512 KB of scrollback)
     - Type the CLI command into the terminal when the shell reads (it turns bracketed paste on), 100 ms after its start at the latest. On Windows and on hosts it is always 100 ms.
     - The typed line is the command (a command past the typed-line budget, 900 bytes or 7,000 under cmd on Windows, goes in a launcher file the typed line runs; PowerShell and Git Bash on Windows type the whole command, except a `.cmd` shim head past 7,000 bytes, which they type as the target the shim starts; see [A command too long to type](../../platforms/shells-and-paths.md#a-command-too-long-to-type)), prefixed with the shell's own clear via `build_spawn_clear_prelude` (every typed command launches an agent, a transient session's included: a Command Terminal or a workflow's agent)

## An agent started during the setup script

A move or an auto-spawn into a new worktree with a Post-Worktree Script starts the agent while the
script runs, and the spawn after the script adopts it instead of launching a second one (the two
modes and their failure handling: [Worktree
creation](../worktrees/worktree-creation.md#the-agent-starts-while-the-script-runs)).

1. **Launch.** `EarlyLauncher` (`crates/main/ipc/task-lifecycle/src/agents/agent_spawn.rs`) runs inside the
   creation's hold, without the task lock. It checks what the spawn will check (no session, the
   column spawns, no held pause, no handoff, the column's first enter row needs the agent or there
   is none), resolves the agent, permission and overrides with `preview_spawn_preamble` (the
   preamble's lock computed on a copy and written nowhere), and calls `AgentStarts::start_early`.
   That launches only a fresh spawn of an agent whose adapter's `first_prompt_may_be_typed` answers
   true for this launch (Claude's does on its fullscreen renderer), with a free concurrency slot and
   no session row for the task: `ensure_trust` for the worktree, the command built with no prompt
   (`resolve_launch`, the same options a spawn builds), and `SessionManager::spawn` with
   `hidden_until_adopted`, `seed_idle`, `input_in_alternate_screen` and `minted_agent_session_id`
   (it is a fresh launch, so the id it was given is minted for it and its record, once adopted, is
   marked when it ends before its CLI ran). Nothing is written to the database. Every spawn the
   engine makes carries that last flag when the adapter answers true, so a later background paste
   waits for the alternate screen too, or for a sign the agent is past its boot screens
   (`await_input_ready`).
2. **Hidden.** `SessionManager` keeps every event of a hidden session from listeners except
   the raw output signals. Its exit reaches `await_exit` alone. It is left out of
   `list_sessions`, the lists a page syncs from, `find_live_session_by_task_id` and the idle sweep,
   and `is_writable` is false, so a held-message flush, an MCP send or a phone holds its message
   for the opening prompt. `kill_by_task_id`, `remove_by_task_id` and `kill_all` still reach it, so a
   delete or a quit leaves nothing running.
3. **Adopt.** `AgentSpawns::spawn` passes the handle through `SpawnOverrides::early_agent`.
   `AgentStarts::start_agent` adopts it only for a fresh spawn with no handoff prefix whose launch,
   built with the early agent's ids and no prompt, has the same `launch_key`: same agent, CLI
   target, permission mode, model, effort, folder, launch options. It must also be at its input box:
   its TUI has entered the alternate screen (`await_alt_screen`, waiting at most until 15 s after
   its launch), since a screen it shows first, such as Claude's approval of a new project MCP
   server, is drawn outside it and would take the typed prompt's Enter. Adopting commits it as a
   spawn commits a new session (`session_id`, the session record with the prompt), then
   `adopt_session` restarts its idle clock and announces it with one `session-changed`. The
   outcome's `typed_opening` is the prompt the command line would have carried.
4. **Type the opening.** `deliver_opening_prompt` waits for the agent to be on screen, at its input
   box (`await_input_ready`) and its screen to be quiet, then sends the prompt the way every
   delivery decides (`should_paste`): a bracketed paste for the column's first message (the task
   template by default), keystrokes for one line or a slash command. It is awaited, so the column's
   later messages and held messages go after it. An `immediate` column message that is not a slash
   command is already in it, after the first message (`carried_message_joins_template`, #1138),
   unless the first message is itself a slash command. Where that row is off or its Condition misses
   the task, the opening is the column's own message ([The column's first
   message](../automations/transition-engine.md#the-columns-first-message)). A CLI whose interactive
   session takes no starting prompt (`fresh_prompt_delivery` is `typed`) takes this step on every
   fresh spawn, with no early agent: the engine hands its prompt back as `typed_opening` too. So
   does a [prompt too long for its command line](#a-prompt-too-long-for-its-command-line).
5. **Discard.** Every path that does not adopt it discards it: a spawn whose launch changed, an
   agent that exited, a Phase 3 re-check that skips the spawn, the end of `AgentSpawns::spawn`, a
   move that failed, and a failed or cancelled script inside the creation's hold. A discard is a
   kill, an exit wait taken while the row exists, then a removal, and it runs at most once. The row
   stays hidden until its exit lands, so that exit reaches `await_exit` alone. A start that reaches
   the task lock before the move does (an MCP or phone start, once the script ends) spawns normally,
   and `SessionManager::spawn` ends the task's hidden agent the same way before it starts its own.

## A prompt too long for its command line

A fresh start puts its prompt on the command line, and Windows limits that line: 32,766 characters
for a process, and 8,191 through cmd.exe, whether cmd.exe is the shell or a `.cmd` or `.bat` shim
runs the agent. `command_line_limit` (`crates/main/pty/lifecycle/src/spawn/typed_launch.rs`) is the
one answer. Linux limits one argument to 131,072 bytes, on its own and in a WSL distro
(`launch_runs_on_linux`), which a description under the limit cannot reach and an imported one can.
macOS has no limit per argument. `TASK_DESCRIPTION_MAX_LENGTH`
(`crates/shared/content/src/board/task_description_limit.rs`, 27,500) is set so a task at the limit
fits a native program or an npm `.ps1` or sh sibling. It covers MCP, the New Task dialog and the
task window. `crates/main/ipc/session-handlers/src/task_crud.rs` refuses a save that goes past it or
grows a description already over it, so a longer older task keeps its other edits. A board import
has no limit, and takes the paths below.

The limit does not fit a `.cmd` shim, which an npm install keeps when PowerShell's execution policy
blocks its `.ps1` or the sibling is missing. So:

1. **It fits.** The prompt rides the command line. `fresh_prompt_rides_command_line` reads the same
   limit less `COMMAND_LINE_RESERVE`, what the rest of a command takes.
2. **It does not fit, and the agent can take it typed.** `resolve_launch` keeps it off the command
   and hands it back as `typed_opening`, the path an adopted early agent uses. That needs
   `first_prompt_may_be_typed`, because a paste's Enter would answer a boot screen on an agent whose
   input box cannot be told from one ([First prompt
   typed](../../integrations/agents/adapter-interface.md#first-prompt-typed-firstpromptmaybetyped)).
   Print mode has no input box, and a slash command runs only as keystrokes, too slow at this
   length, so neither is typed. `AgentSpawns::spawn` waits `OPENING_INPUT_WAIT_MS` for the input box
   under the task lock. Past that a screen needs a person, so the opening waits in the background
   (`deferred_opening`, as a queued session's does) and goes in once they answer. A queued session
   makes the same two waits once it is promoted. Every later message waits behind it
   (`after_recap_turn`), since a row's Enter would answer the same screen. If the opening does not
   land, those messages are not sent, because that screen may still be up, and held messages go back
   on hold. A move during the wait is a cancel (`track_delivery`), and so is a pause, with no
   notice. A move while the session is still queued is not: the row stays queued, and its agent
   needs the prompt when its turn comes. Measured on Claude 2.1.319 through a `.cmd` shim: its
   approval of external imports held a 28,000 character opening until Enter answered it, then the
   paste landed whole and the agent quoted the prompt's last line. A workflow's own agent decides
   the same way: its first message holds the task it was made from, so a long brief passes the limit
   by itself, and it goes in by `paste_in_background`.

   A `.cmd` shim that cannot be read past limits the whole line, not the prompt, and the whole line
   exists only once the command is built. So each caller then asks `unread_shim_start`
   (`crates/main/pty/lifecycle/src/spawn/typed_launch_input.rs`), which builds the same launch
   `perform_spawn` will. When the line is at such a shim, the caller takes the prompt off and builds
   the command again: a fresh prompt that may be typed is typed, and a resume's prompt is handed
   back as any other the line cannot carry. A print-mode prompt stays on the line. The engine does
   it in `prepare_launch`, and `crates/main/workflows/src/agent/start.rs` and the Command Terminal's
   saved prompt do the same. Before this the prompt was measured alone in characters and the whole
   line was refused in bytes. A plain ASCII prompt within about 200 characters of the first limit
   passed that check and failed the second, and so did much shorter text in other scripts (Sentry
   DESKTOP-3Y, on 0.74.0). A shim that can be read past is unchanged. So is a line under the budget,
   unless its shim cannot be read past and cmd would act on its arguments, when a prompt that may be
   typed is typed too.
3. **Neither.** The prompt stays on the command, and `perform_spawn` refuses it with
   `StartRefusal::CommandTooLong` before it has a PTY and ahead of the sibling drain.
   `command_fits_shell` measures what the process would receive, so PowerShell's backtick escapes
   count for nothing. The check covers every path into a spawn, startup recovery and a queued
   promotion included. The task pauses with the reason `prompt-too-long`, and a person reads that on
   the card and in a toast. For a startup replay of a failed launch, Resume then types what startup
   could not. Both refusals come from `launch_refusal`
   (`crates/main/pty/lifecycle/src/spawn/typed_launch.rs`). The second is a launch past cmd's typed
   budget, in any shell, whose `.cmd` shim cannot be read past (`StartRefusal::BatchShimUnresolved`,
   card reason `prompt-too-long`), which used to type a named refusal into its terminal and show a
   working agent until the absence sweep found it (Sentry DESKTOP-3R). An agent's line past that
   budget only in bytes goes through the shim, since cmd's limit counts characters. Under PowerShell
   and Git Bash it must also hold nothing the shim's cmd would act on. So a multi-byte prompt that
   cannot be typed (the classic renderer, a slash command) can still start. The same error, with its
   own card reason `shim-unreadable`, refuses a PowerShell or Git Bash launch under that budget
   whose `.cmd` shim cannot be read past and whose arguments hold something the shim's cmd would act
   on: any of `< > & | ^ %` in a value with no space, which reaches cmd bare, or a `%` in a quoted
   one, and every value counts as bare once one holds a `"` (`cmd_would_act_on`, Sentry DESKTOP-4Z).
   A shim whose target is itself a `.cmd` or `.bat` shim (a global bin calling the package's
   `node_modules\.bin\<name>.cmd`) is read through, up to `MAX_SHIM_HOPS` shims, and the launch
   starts what the last one starts (Sentry DESKTOP-3Y). A shim whose target is a `.ps1` starts the
   PowerShell the shim names, with the shim's own flags, when its text names one such start and no
   shim of the chain sets `NODE_PATH` or a variable of its own that cannot be carried. Any other
   `.ps1` shim is still refused (the same issue again, on 0.60.0). A shim whose target has no
   extension starts node when the shim's own line hands it to node, and is refused for any other
   program (the same issue again, on 0.75.0). A variable the chain sets for
   what it starts is carried: the launch returns it (`TypedLaunch::environment`), and
   `perform_spawn` puts it on the PTY's environment after the adapter's and before the task tag and
   `build_spawn_env`, which keeps a `CLAUDE_CODE_*` it names (the same issue again, on 0.66.0; what
   is carried is in [Shells and paths](../../platforms/shells-and-paths.md)). An empty `SET NAME=`
   is carried as an unset (`TypedLaunch::unset`), and `perform_spawn` takes that name off the PTY's
   environment (the same issue again, on 0.72.0). Emptying `PATH`, `SystemRoot`, `ComSpec` or
   `windir` refuses the start instead (`empty_value`), and `KANGENTIC_TASK_ID` and
   `KANGENTIC_EVENTS_PATH` are never removed. A wrapper that quotes its target in full, or under a
   `%NAME%` (scoop's, a hand-written `"C:\tools\claude\claude.exe" %*`, or
   `"%LOCALAPPDATA%\Programs\codex\codex.exe" %*`) starts that `.exe`, Node script or `.ps1`, or
   follows a `.cmd` or `.bat` under a variable, when its line says exactly what it starts, and is
   refused otherwise (the same issue again, on 0.65.0, and on 0.77.0 for the variable; see [Shells and paths](../../platforms/shells-and-paths.md)). The shim refusal is reported,
   unlike a prompt too long, because a shim the launcher cannot resolve is the launcher's gap; a
   queued promotion reports it too, since no caller does. A prompt too long is never reported, on
   any path: `report_preflight_failure` counts it (and counts nothing once a quit has begun) and
   returns before it spends a key (Sentry DESKTOP-3Z).

A column message that follows the column's first message (`carried_message_joins_template`, #1138) is
measured with it, and it never decides the third path. `resolve_launch` joins it only when the
whole opening still reaches the agent, on the command line or typed (the second path), and
`prepare_launch` drops it again from a line a `.cmd` shim would refuse. Otherwise
the launch starts on the first message alone, as it would have without the message, and the message
comes back in `SpawnOutcome::unsent_prompt` to go out after the spawn. A message too long for the
line therefore costs the early delivery, never the start.

Measured on Windows 11 with a mock CLI and a 40,000 character task, before the refusal: PowerShell
printed "The filename or extension is too long" through a `.cmd` shim and an npm `.ps1` alike, and a
40,000 character line reached the shell whole, so the limit is process creation's. The card showed a
working agent with a spinner for about four minutes, through the absence sweep and a retry of the same
command, and then "Didn't start" with the tip "The agent never reported that it started."

## Queue

- The setting `agent.maxConcurrentSessions` (default 16) limits the agents that run at once. It reaches the `SessionQueue` through `set_max_concurrent` when the settings load. Every reader goes through `agent_session_cap`, which has no value while `agent.maxConcurrentSessionsEnabled` is off. No value is no limit.
- When the limit is reached, the session receives a `queued` status placeholder. A shell pane is exempt, since it runs no agent, and so is a Design agent, which runs beside the limit.
- When a running session exits or is suspended, `notify_slot_freed` promotes the next queued entry.
- Reentrancy-safe: `is_processing` prevents a second promotion at the same time, and `is_dirty` makes the queue look again when it changed while a start was under way.
- A queued session's model or effort change rebuilds its waiting command through `SessionManager::rebuild_queued_command` and `SessionQueue::replace_command`, and the entry keeps its place in line. The rebuild is `StartInput::rebuild_command`, which `AgentStarts::prepare_launch` sets. An entry with no rebuild (a startup spawn), a rebuild that throws, or a promotion already spawning keeps its command, and the settings apply from its next spawn.
- A promotion looks at its folder again. An agent session's `cwd` can go while it waits, and `perform_spawn` refuses an agent whose folder is gone with `StartRefusal::CwdMissing`, ahead of the sibling drain. A plain shell keeps its fallback to the home directory, but an agent there is a run nobody asked for, in a folder its trust was never granted for. At a promotion the refusal becomes `agent-start-refused`: the listener in `crates/main/ipc/session-handlers/src/sessions.rs` pauses the task (`suspended_by='system'`), marks a fresh launch failed so Resume starts it with its prompt, puts the reason on the row, and raises the Agent didn't start notice. Resume recreates a worktree. The queue itself runs no git, so a post-worktree script never holds a slot. A row no task can hold (a Command Terminal, a workflow's agent, or a pause that did not land) is retired by `retire_refused_start`, so nothing stays `queued`. A direct start that is refused still rejects for its caller, which raises the same notice, and `show_refused_start` leaves a suspended row with the reason, or puts the reason on the paused row the task already has, so the card keeps saying why after the toast closes. A running agent is left alone: it kept running through the refusal. A command too long for its shell takes the same path with `StartRefusal::CommandTooLong`: both are a `StartRefusal` inside `AgentStartRefusedError`, whose `reason()` is what the card shows.

### A column's agent limit

`swimlanes.max_agents` limits one column. It shares the one queue through an injected gate (`ColumnCapacityGate` in `crates/main/transition-engine/engine/src/spawn/column_capacity.rs`, installed in `crates/main/ipc/handlers/src/register_all/answers/projects.rs`, because the crates below `crates/main/pty/` read no database). With no gate the queue is first in, first out.

- **`tasks.position` is the line.** The column runs in the order its cards are drawn, so a drag within it changes who is next, and the reorder drains the queue. A column with a limit draws its cards in three groups, each by `position` (`crates/shared/domain/src/sessions/run_order.rs`): agents holding the column, tasks in line, then paused tasks and tasks with no agent. Pausing and resuming never write `position`, which is how a resumed task returns to its place. A move that names no position goes to the end, past the column's highest position, never to a task count: positions have gaps, and a count can name a place mid-line. The core reads the groups from the registry (`RunGroups::read`) for the phone and the MCP tools. The board reads them from its session store (`crates/renderer/utils/board/src/board/column_run_groups.rs`), with three rules that stop a card crossing the column and coming back: a card on top stays there through a restart in place, a card that arrives running in a full column is in line until the core queues it, and one whose move is still on its way is drawn in the group it joins.
- **`must_wait`** decides a new start: true when other agents fill its column, or a task whose card is above it is already queued there. `spawn()` checks it with the global limit and reserves its slot in the same tick, so two starts cannot both take a column. Command Terminals, Design agents, a workflow's own agent and shell panes belong to no column.
- **`pick`** chooses the next entry: it walks queue order, skips a full column, and takes the entry whose card is highest in a column rather than its first queued one (`list_capped_column_tasks`).
- **Holders** come from the registry, not the database, whose status is unreliable after startup (`column_holders`): running rows, spawns in flight, and a restart in place keeping its slot (`hold_column_slot`). A paused or queued session holds nothing. An agent waiting on the user holds its slot.
- **`count_blocked`** keeps `free_agent_slots` honest: an entry waiting on its column claims no global slot. The workflow planner also reads `column_room`, so a full column leaves tasks in To Do rather than the in-memory queue.
- **A running agent arriving in a full column** pauses in `TaskMover::move_task` (`'system'`, phase `queuing-for-column`) and Phase 3's `AgentSpawns::spawn` queues its resume. It holds only the mover's own task lock, and nothing ever pauses another task.
- **A queued resume keeps its conversation.** The record it resumed was retired when it queued, so `settle_queued` suspends it rather than exiting it on a quit, a pause or a move. It tells a resume from a fresh start by the row (`queued_record_kind`: an `agent_session_id` with no `agent_never_ran_at` mark is a resume), never by the session's `resuming` flag. A queued fresh start a move ends still exits and gives up its minted `agent_session_id`, since the destination builds its own opening. One a quit or a pause interrupts is kept `suspended` with its id, its mark and its `prompt`: the mark makes the resume guard rule `never-started`, so the next start runs it fresh on that prompt instead of resuming a conversation no CLI wrote. A queued resume also keeps its column's message, which only its command carried: the record names the column it owes it in (`prompt_owed_swimlane_id`) until its promotion, and a quit, a crash or a pause keeps that, so the next start opens on it (see [Resume](resume.md#a-queued-resume-owes-its-columns-message)). A message still to be typed once the agent is up, such as a column's slash command on a task's first start, is kept on the record the same way (`owed_messages`, see [Resume](resume.md#a-queued-start-owes-the-messages-it-was-to-type)).
- **Drains:** the end of a move's Phase 1 (a task that kept its agent frees its old column with no process ending, and a drag within a column changes its line), an MCP reorder, a restore from Done, a rollback, `StrategyPropagation::propagate`, an MCP column update, and an applied `kangentic.json`.
- **Startup** spawns a project's tasks from each column's top card down (`order_by_column_line`), with the agents that were running at quit ahead of the tasks that were only waiting (`queued_at` or `agent_never_ran_at` is set), since a waiting card can be dragged above a running one in `position`. A closed project's tasks are admitted, since a limit nothing can read must not strand them.
- **Known order gaps:** a task still building its worktree can be overtaken on an idle column, and the loss of the terminal host can reorder a column. The limit and the conversations hold in both.

## Isolated Sessions (Per-Column Session Model)

A task can run on multiple parallel, independently-resumable sessions. Two orthogonal column fields control the behavior; the pure rules live in `crates/main/transition-engine/engine/src/sessions/session_isolation.rs`. Only the first is offered in the UI, on the Column Manager's Sessions card: `session_spawn_strategy` is derived from it by `resolve_force_fresh` and is settable by hand in `kangentic.json` only (see [Swimlane-Level Configuration](../../settings/cascade.md#swimlane-level-configuration) for why the two combinations that derivation does not reach are both bad).

- **`session_target`** (`main` | `isolated`, default `main`) says which session track a task runs on. `main` is the task's shared main conversation (resumed as the task moves between normal columns); `isolated` is this column's own separate, context-isolated session, keyed by the swimlane id. Resolved by `resolve_session_target` / `resolve_isolated_swimlane_id`; the discriminator is `sessions.isolated_swimlane_id` (`NULL` = main, swimlane id = isolated).
- **`session_spawn_strategy`** (`create_or_resume` | `always_spawn_new`, default `create_or_resume`) says what to do with that track on entry. `create_or_resume` resumes the track's session if one exists, else spawns it; `always_spawn_new` always spawns fresh, retiring the prior session for that `(task, target)`. Read by `resolve_force_fresh`, which is a plain comparison for any stored column: the DB column is `NOT NULL DEFAULT 'create_or_resume'` and `SwimlaneRepository::create` writes a concrete string, so the context-aware fallback in that function never evaluates for a real lane and survives only for a partial object.

  **"Isolated means a fresh pass each entry" is enforced by the WRITERS, not the resolver.** The two interactive writers pair the fields through one shared rule, `snap_spawn_strategy_to_target` (`crates/shared/domain/src/sessions.rs`): moving a column to `isolated` carries its strategy to `always_spawn_new`, and back to `main` returns it to `create_or_resume`, in both cases only when the strategy still sits at the outgoing track's default, so a deliberate pairing survives. The Column Manager's conversation control and the MCP `create_column` / `update_column` handlers both call it, which is what keeps an agent-created review column identical to a hand-made one. The `kangentic.json` sync does NOT pair them: `crates/main/config/src/config/board/apply.rs` applies each key as written. An app-written file always carries both, since `crates/main/config/src/config/board/columns.rs` emits both whenever either is non-default, but a hand-edited one naming only `sessionTarget: isolated` lands as `isolated` + `create_or_resume`.

The four combinations:

| `session_target` | `session_spawn_strategy` | Behavior |
|---|---|---|
| `main` | `create_or_resume` | Resume the task's main session, or start it (the default) |
| `main` | `always_spawn_new` | Restart the main session from scratch each entry (reset-main) |
| `isolated` | `create_or_resume` | Resume this column's isolated session, or start it (a persistent isolated track) |
| `isolated` | `always_spawn_new` | A fresh, independent pass every entry (the reviewer archetype) |

Both fields are enums so future tracks/strategies need no schema migration.

**An isolated session is context-isolated.** It does NOT inherit the main session's conversation. This is the point of the feature: pairing `session_target: isolated` (with the default `always_spawn_new`) and `auto_command: /code-review` yields an independent reviewer that judges the current diff without the generator's reasoning trail. (This is distinct from Claude Code's own `/fork` / `--fork-session`, which *inherit* the conversation; we deliberately do not.) "Restart the conversation" within a session is otherwise left to the agent's native `/clear` / `/compact`.

**One active PTY per task** is preserved. The worktree is shared across a task's sessions (same `task.worktree_path`), so an isolated session's edits are real and persist; the main session sees the changed tree but not the isolated conversation. When the main conversation resumes after one, its opening message says what the isolated sessions committed and the final message each ended on (the return recap, see [Resume](resume.md#a-return-to-the-main-conversation-opens-on-a-recap)).

**`always_spawn_new` applies on column entry only.** An app restart / pause-resume of an in-progress session still resumes it (the recovery path is unaffected), so a crash never discards active work. The Resume path (`SessionResumes::resume`) and the in-place settings restart (`SessionReconcile::restart_for_settings_change`) pass `force_fresh` off over what `resolve_spawn_overrides` derives from the column. They used to forward the column's `true`, so a Resume in a reviewer column retired the paused conversation and started a blank one.

Lifecycle on task move (`crates/main/ipc/task-handlers/src/task_move.rs`, the session switch branch inside Priority 3):

- **Enter an isolated column from a live main session**: suspend the main session (preserve `agent_session_id`), then Phase 3 spawns/resumes the isolated session and runs its `auto_command`. With `always_spawn_new` (the isolated default) it spawns fresh each entry, retiring the prior pass.
- **Leave an isolated column for a normal column**: suspend the isolated session (resumable), then Phase 3 resumes the **main** session, which opens on the return recap when the isolated session left a commit or a final message.
- **Reset-main / recycle**: an `always_spawn_new` column forces a fresh spawn on its target track even when the live session is already on that track, so the switch asks `resolve_force_fresh` of the column it enters, not only on a target change.
- The target + spawn policy are derived from the destination column in `resolve_spawn_overrides`, threaded through `SpawnOverrides::isolated_swimlane_id` / `SpawnOverrides::force_fresh` (and `SpawnOverrides::agent`, which the engine runs when no `agent_override` is passed) into `resolve_spawn_intent` (which retires the prior record on a forced-fresh entry) and into the new session record. The terminal tab badges an isolated session as "Isolated".
- **A switch the live session asked for itself** (its own `kangentic_move_task`, the way a main session sends its task to Code Review) suspends that session only once the turn that made the move ends, so the move stays in its conversation. The new track's spawn waits behind it. See [A call that ends the caller's own session](suspend-and-cleanup.md#a-call-that-ends-the-callers-own-session).

## Cross-Agent Handoff

When a task moves to a column where `resolve_target_agent` returns a different agent than the current session:

1. The current session is suspended (Priority 3a in the [Transition Engine](../automations/transition-engine.md))
2. `AgentSpawns::spawn` (`crates/main/ipc/task-lifecycle/src/agents/agent_spawn/handoff.rs`) asks the source agent's adapter for its native session history file (`locate_session_history_file`)
3. `build_session_history_reference` turns that path into a `handoff_prompt_prefix` that tells the target agent to read the file, and the target agent is spawned with it prepended to the task prompt
4. A `handoffs` record tracks the from and to agents and sessions

The full flow, the per-agent file locations and the passthrough toggle are in [Cross-agent handoff](../../integrations/agents/handoff.md).

The task card shows spawn progress phases (`packaging-handoff`, `detecting-agent`, `starting-agent`) and the shimmer overlay lifts when the new agent is on screen (`SessionManager::mark_agent_ready`, see [The launch overlay](../../integrations/agents/adapter-interface.md#the-launch-overlay)).

## AbortSignal Pattern

When a task moves rapidly between columns (a corrected drag, for example), a start of an earlier move can be out of date before it is done. The engine calls such a start off with an `AbortSignal` (`crates/main/automations/src/runner/abort.rs`):

1. Each move of a task makes an `AbortController`
2. If the same task moves again before the move is done, the old controller is aborted
3. The signal goes with the move through `ColumnAutomations::run` and `AgentStarts::start_agent`
4. After each wait (finding the CLI, making the worktree, starting the terminal) the code asks whether the signal is aborted
5. If it is, the start stops there and no terminal is made

`is_abort_error` (`crates/main/agent/common/src/shared/abort_utils.rs`) tells an aborted start from a real error.

A phone Resume of a paused task (`start-session` through `SessionResumes::resume`) is a `SESSION_RESUME` in every respect, including the abort: it cancels an in-flight resume for the task exactly as a second desktop Resume click does, by decision, so the phone mirrors the desktop. A resume the task's row already refuses (To Do, Done, archived) cancels nothing: `SessionResumes::refusal_before_lock` rejects it before the abort. The one difference is how a failure shows. On the desktop the page's own message fails and the page shows a toast. The phone was answered on acceptance, so its `SessionStarts::start` passes an `on_failed` hook that sends the desktop spawn-blocked notice for a worktree or engine failure, as a failed phone Start does. A cancelled resume cleans up no session state, for the reason `AutoSpawns::start`'s abort gives below, and each canceller settles the task under its own lock. It used to call `remove_by_task_id`, which dropped the task's paused row while the newer resume was still in its git phase: a paired phone's feed on that row ended with no `successorSessionId`, and a Pause that cancelled the resume lost the row it meant to keep.

`AutoSpawns::start` (`crates/main/ipc/task-lifecycle/src/agents/agent_spawn/auto.rs`) starts the agent for the MCP create, the auto-spawn reconcile, and the phone's `start-session` verb for a task with no session or an exited one. It can be called off the same way. It registers an `AbortController` on the per-task registry `SESSION_RESUME` uses (`crates/main/ipc/task-handlers/src/sessions/session_resume_controllers.rs`). So `SESSION_SUSPEND`, `SESSION_RESET`, a newer `SESSION_RESUME` and a project relocation cancel its Git phase through `ResumesInFlight::abort`. The signal reaches `ensure_worktree`, `ensure_branch_checkout` and `AgentSpawns::spawn`. It registers WITHOUT aborting an existing controller first, unlike `SESSION_RESUME`: a phone Start never cancels desktop work, and two starts converge on one session through the gates below. The registry holds every in-flight controller per task (a list, not one slot), so that second registration does not displace the desktop resume's controller: the next Pause reaches both. Its lock is split the way `SESSION_RESUME`'s is: Phase 1 runs the gates (column re-check, live-session check, profile fold, `auto_spawn`, role) under the task lock (`TaskLifecycleLocks`), Phase 2 releases it for the worktree ensure and branch checkout (one Git job of a project at a time, `crates/main/git/worktrees/src/git/git_queue.rs`, and a new worktree's setup script runs after that, held per worktree path by the creation registry), and Phase 3 re-acquires it, re-runs the same gates as the compare-and-swap, and spawns. Holding the lock across the fetch used to make a desktop Pause or move on the same task wait behind a phone Start. An abort is logged and swallowed, never counted as a spawn failure, and cleans up no session state: the engine's last abort checkpoint precedes the PTY spawn, and the `session_id` write follows it with no further checkpoint, so an abort never leaves a half-written session for the aborter to trip over.
