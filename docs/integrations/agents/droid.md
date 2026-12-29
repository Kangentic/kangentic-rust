---
type: Reference
title: Droid
description: Factory's Droid, a droid --cwd command whose permission modes map to --use-spec and --auto levels, a per-session --settings file of hooks for turn ends, tool calls, subagents, waits, the session id, compaction and the browser policy, a project .factory/mcp.json holding a stdio relay whose URL and token are in each session's environment, a model list read from droid exec --help, which behaviors were built from documentation, and why live telemetry is unsupported.
tags: [agents, adapter, droid]
sources:
  - resource: crates/main/agent/adapters/droid/src/droid_adapter.rs
  - resource: crates/main/agent/adapters/droid/src/detector.rs
  - resource: crates/main/agent/adapters/droid/src/command_builder.rs
  - resource: crates/main/agent/adapters/droid/src/hook_manager.rs
  - resource: crates/main/agent/adapters/droid/src/idle_prompt.rs
  - resource: crates/main/agent/adapters/droid/src/session_id_capture.rs
  - resource: crates/main/agent/adapters/droid/src/browser_servers.rs
  - resource: crates/main/agent/adapters/droid/src/capability_discovery.rs
  - resource: crates/main/agent/core/src/hook/relay.rs
---
# Droid

## CLI Detection

`crates/main/agent/adapters/droid/src/detector.rs`

Droid is Factory's coding agent CLI (the `droid` binary). Detection follows the standard `AgentDetector` flow with a `droid --version` probe. Output is either `droid <semver>` or bare `<semver>`; the version parser strips the optional `droid` product prefix and returns the trimmed version string. Standard Unix fallback paths are wired via `standard_unix_fallback_paths()` for cases where the binary is not on `PATH`. Refer to Factory's documentation for the current install command.

## Command Building

`crates/main/agent/adapters/droid/src/command_builder.rs`

```
droid --cwd <cwd> [--settings <session dir>/droid-settings.json] [--use-spec | --auto <level>]
      [--append-system-prompt <text>] [--resume <uuid>] "<prompt>"
```

The cwd, resume and prompt shape was validated against Droid 0.109.1 (see `scripts/probe-droid.js`). Every other flag comes from Droid 0.218.0's own `droid --help` and Factory's [CLI reference](https://docs.factory.com/droid-cli/cli-reference.md). `--settings`, `--use-spec` and `--auto` have since run in 1.30.0's TUI on Windows:

- `--settings <path>`: "Path to runtime settings file merged for this process only". The one file Kangentic passes holds its hooks and nothing else (see [Hooks](#hooks)). Model, BYOK `customModels[]` and the rest of the user's `~/.factory/settings.json` stay theirs.
- `--use-spec` and `--auto <level>`: the column's permission mode (see [Permission Modes](#permission-modes)).
- `--append-system-prompt <text>`: the browser policy while Browser automation is on (see [Browser policy](#browser-policy)), and a Design agent's prompt before it.

Interactive `droid` 0.218.0 lists no `--model` or `--reasoning-effort` flag; only `droid exec --help` does. So a column's model and effort overrides stay hidden (`supports_model_override: false`, `effort_levels` empty), and the user picks the session's model in the TUI (`/model`, Ctrl+N) and its effort with Tab. An effort set for a task another way (the MCP `effortOverride`, which accepts any value for an agent that lists no levels) is not passed on: the interactive command builder has no effort option, so it is dropped. Only the headless runs take `-r` (see [Model list](#model-list)).

## Permission Modes

`droid_permission_flags` maps each permission mode to Droid's launch flags. 0.218.0's `droid --help` lists `--use-spec` ("Start in spec mode") and `--auto <level>` ("Autonomy level: low|medium|high"); Factory's CLI reference describes the levels and [Specification Mode](https://docs.factory.com/autonomy-and-safety/specification-mode.md) describes Spec Mode.

| Permission mode | Flag | What Droid does |
|-----------------|------|-----------------|
| `default` | none | Asks before each action |
| `plan` | `--use-spec` | Starts in Spec Mode: plans first, then asks for approval through `ExitSpecMode` |
| `dontAsk` | `--use-spec` | Read-only, as Gemini's and Qwen's builders map it (not offered in the selector) |
| `acceptEdits` | `--auto low` | Safe edits and non-destructive commands |
| `auto` | `--auto medium` | Local development: installs, builds, tests, local commits |
| `bypassPermissions` | `--auto high` | Push and deploy as well |

Interactive Droid has no `--skip-permissions-unsafe` (only `droid exec` does), so bypass maps to the highest level, which still blocks what Droid blocks at every level. The TUI still changes either choice mid-session: Shift+Tab toggles Spec Mode and Ctrl+L cycles the autonomy level.

Until 2026-11-03 Droid offered one "Default" entry and left autonomy to the TUI. The decision that day was to map every launch flag its CLI documents. These are Droid's own flags, not a settings layer Kangentic writes, so `cli-features-over-custom-layers.md` allows them.

A Droid plan does not move its task on approval. Kangentic recognizes an approved plan by the plan tool's result, and no Factory doc gives what `ExitSpecMode` returns for an approved plan versus a rejected one. Factory 0.242.0 also lets an approved spec "continue in a new chat". Whether that chat's SessionStart is one Kangentic follows was not measured (see [Session ID Capture](#session-id-capture)).

## Hooks

`crates/main/agent/adapters/droid/src/hook_manager.rs`

Droid reports its turns, tool calls, subagents, the waits on the user (GitHub #452) and its session lifecycle through hooks. Kangentic writes them to a per-session settings file, `droid-settings.json` in the session's own folder beside `events.jsonl`, and passes it with `--settings`. The user's `~/.factory/settings.json` is never touched.

| Droid hook | Kangentic event |
|------------|-----------------|
| `PreToolUse` (`*`) | `tool_start` (tool, command or file path) |
| `PreToolUse` (browser servers only) | the browser policy's deny (see [Browser policy](#browser-policy)) |
| `PreToolUse` (`Create`, `Edit`, `ApplyPatch`, a Design agent only) | a deny outside its drawing folder (see [`design-edit-bridge.js`](bridge-scripts.md#design-edit-bridgejs)) |
| `PostToolUse` (`*`) | `tool_end`, the end of a wait on that tool |
| `UserPromptSubmit` | `prompt`, which also ends a wait whose tool never ended (a rejected prompt). A Command Terminal's session (`capture_prompt_text`) also gets the prompt text, to name itself |
| `Notification` | the permission `idle`, only for `notification_type` `elicitation_dialog` (the AskUser tool's question, `waitKind: 'question'`) or `permission_prompt` (a tool to allow, `'approval'`); every other type (`idle_prompt`, `auth_success`) writes nothing |
| `Stop` | a plain `idle`, the turn's end (see [Turn ends](#turn-ends)) |
| `SessionStart` | `session_start`, which carries the session id (see [Session ID Capture](#session-id-capture)). A subagent's is `subagent_start` |
| `SubagentStop` | `subagent_stop` |
| `SessionEnd` | `session_end` for the session's own end, `subagent_stop` for any other (see below) |
| `PreCompact` | `compact`, which counts the compaction in the session's usage |

The hooks' events reach the engine through `runtime.status_file` (`parse_event`; Droid writes no status line).

**Which SessionEnd counts.** Droid 1.30.0 also fires SessionEnd for each subagent that ends, and a second, late one for the conversation a `/clear` or `/new` left, after the new one has started. A SessionEnd with no SessionStart after it ends a Command Terminal, so a late one would close a terminal whose agent is running. Both carry a `message_id`, which the session's own end never does, so the hook takes `message_id` as the event's detail ahead of `reason`. A SessionEnd with no `message_id` and one of Factory's four reasons is the session's own end. One with a `message_id` becomes a `subagent_stop` for the `session_id` beside it. The engine ignores that for a subagent already stopped. For the conversation a `/clear` left, which never took a slot, it releases one if any is held, so a background subagent still running across a `/clear` would lose its slot early (not measured). Measured for `/quit`, two Ctrl+C, `/clear` and `/new`.

**Windows.** Droid runs a hook command through cmd (`DROID_HOOK_SHELL`). Measured on 1.30.0: a hook given `%OS%` and `$HOME` had the first filled in and the second left as written.

What was measured on Droid 0.218.0 in `droid exec`:

- A hook in the `--settings` file and one in the project's `.factory/settings.json` for the same event both ran, the runtime file's first: Droid concatenates hooks per event, so a user's own hooks keep running in a Kangentic session. (The user layer, `~/.factory/settings.json`, was not tested separately.)
- The 0.218.0 payloads for SessionStart, PreToolUse and PostToolUse are committed fixtures, beside whole sequences the 1.30.0 TUI sent.

Measured in 1.30.0's TUI on Windows (2026-12-10), against a local stand-in model: every hook carries `session_id`, `transcript_path`, `cwd`, `permission_mode` and `hook_event_name`. UserPromptSubmit fires for a typed prompt and for one on the command line, and adds `prompt`. Notification adds `message` and `notification_type`, and carries no question text. SessionStart adds `source`, and `calling_session_id` when it is a subagent's. SessionEnd adds `reason`.

From Factory's [hooks reference](https://docs.factory.com/reference/hooks-reference) and [hooks guide](https://docs.factory.com/harness/hooks.md) alone, and not run: PreCompact and its `trigger`, the `auth_success` notification, and the SessionStart source `compact`. The reference shows `transcript_path` under `~/.factory/projects/`, where every captured payload has `~/.factory/sessions/<slug>/`. Kangentic reads its transcripts from the measured path.

## Turn ends

`crates/main/agent/adapters/droid/src/hook_manager.rs`, `crates/main/agent/adapters/droid/src/idle_prompt.rs`

Droid's Stop ends a turn (`reports_turn_end: true`), so a Droid column runs On agent turn end automations and a workflow's step check. Activity is `hooks_and_pty`: the hooks drive it, and the PTY silence timer takes over for a session whose hooks never fire. Until 2026-12-10 the silence timer alone ended a turn, and a quiet compile looked the same.

Stop fires for the main agent, after a turn of text and after one with tools. What a replay of captured hooks through the engine of 0.74.0 reported:

| The turn | Its turn end |
|----------|--------------|
| Text, tools, or a question the user answered | Reported at Stop |
| A permission prompt rejected with Esc | Not reported. Stop fires, but it takes the task from the wait straight to idle, and the engine reports a turn end only from working to idle |
| Esc anywhere else | Not reported. Droid fires nothing (below) |
| A Stop the user's own hook blocks | Reported at the first Stop. The Stop after Droid works on carries `stop_hook_active: true` and reports nothing more, because no hook says the turn resumed. Tool calls in between start a turn of their own |
| A background subagent | Reported at the Stop of the turn its result wakes |

**Subagents.** The Task tool returns at once and its subagent works in the background, so the main agent's Stop fires while a subagent still runs. Droid has no SubagentStart, but a subagent is a session of its own: its SessionStart names the session that called it (`calling_session_id`), and its SubagentStop carries its own `session_id`. Those two take and release a subagent slot in the engine, which ends no turn while a slot is held. Droid then wakes the main agent with the result, and that turn's Stop ends it. A subagent the user kills fires only a SessionEnd, which releases the slot too. Droid also fires a SessionStart with the source `resume` when it reads a finished subagent back. No SubagentStop follows that one, so it takes no slot.

A background subagent cancelled with Esc fires no hook at all. Its slot is held until the engine's stuck-subagent watchdog drops it, 5 minutes on, and that turn's end is not reported.

**Esc.** An Esc during a turn fires neither Stop nor PostToolUse, so the hooks alone would hold the turn open. The empty input box paints its cursor on a blank only between turns. During one it reads "Enter to steer", and a draft, an approval or a cancel in progress draws the box another way. So `draws_droid_idle_prompt` is the adapter's `detect_idle`, and `idle_prompt_ends_open_turn` lets it end the open turn as an interrupt after the 3 second settle window. Droid prints nothing new once it has drawn that box, so the window runs out, 3.4 to 3.9 seconds after the key in three captured turns ([Activity engine](../../architecture/activity/activity-engine.md#the-idle-prompt-arms-the-same-window)).

## Session ID Capture

`crates/main/agent/adapters/droid/src/hook_manager.rs`, `crates/main/agent/adapters/droid/src/session_id_capture.rs`

The SessionStart hook names the session (`parse_droid_session_id_from_hook`, `runtime.session_id.from_hook`). The hook program keeps at most 2048 characters of the payload, and `transcript_path` alone can run to hundreds, so a payload cut short is read with a pattern for `session_id`, which comes first. Only a UUID is accepted.

The folder poll stays as the fallback, for a Droid that ignores `--settings` or a hook that never ran. The first id to arrive wins. `capture_session_id_from_filesystem` polls `~/.factory/sessions/<cwd-slug>/` (up to 20 attempts at 500ms) for `<uuid>.jsonl` files whose mtime is at or above `spawnedAt - 30s`, and returns the UUID with the newest qualifying mtime. The cwd slug normalizes path separators and the drive-letter colon to `-` (e.g. `C:\Users\dev\project` -> `-C-Users-dev-project`). The poll alone could hand a session a concurrent Droid's id in the same cwd within the 30s floor; the hook closes that case when it fires.

A `/clear` or `/new` starts a conversation with a new id, and its SessionStart carries `source: "clear"`. `parse_droid_session_start` reads that (`status_file.parse_session_start`), and `session_id.follows_session_start_moves` switches the session to the new id, so a later resume reopens the conversation the user was in. A subagent's SessionStart carries `calling_session_id`, and both readers ignore it.

## MCP Setup

Droid has no per-spawn `--mcp-config` flag, and its `--settings` file carries no servers. It reads `<cwd>/.factory/mcp.json`, one file for every session in the folder ([MCP docs](https://docs.factory.com/harness/mcp.md)). Kangentic writes a stdio entry there that names no session: the hook program as the relay ([`mcp-relay-bridge.js`](bridge-scripts.md#mcp-relay-bridgejs)).

```json
{
  "mcpServers": {
    "kangentic": { "type": "stdio", "command": "<app>/agent-hook", "args": ["mcp-relay-bridge"] }
  }
}
```

A stdio server inherits Droid's environment, so the adapter sets `KANGENTIC_MCP_URL` and `KANGENTIC_MCP_TOKEN` and the relay reads them. Neither reaches disk, though the file lives inside the user's repo, and `~/.factory/mcp.json` is never touched. Measured on 1.30.0: several TUI sessions in one folder each reached their own URL through one entry, and still did after `/new`. So the adapter declares `kangentic_mcp: 'per-session'`, and Droid can be a [Workflow agent](../../architecture/workflows/workflow-agent.md).

The agent sees each tool as `kangentic___<tool>`, with three underscores. Droid defers them, so the model loads one through `ToolSearch` first.

User-defined servers in that file are preserved. The entry is the same for every session, so a session that starts beside others leaves the file untouched, and `remove_hooks` strips the `kangentic` entry once the folder's last session ends (deleting the file when nothing else remains).

**Approvals.** A read-only Kangentic tool runs with no prompt at `--auto low` and in Spec Mode. One that changes something asks at `--auto low` and `--auto medium`, and runs at `--auto high` (measured on 1.30.0). A Workflow agent starts at `default`, so it asks before it saves its plan. Factory's docs say an approval can be kept across sessions and is tied to the server's configuration, which the one unchanging entry keeps the same. `droid mcp permissions list`, `revoke` and `clear` manage them. Keeping one was not measured.

**Org policy.** Factory's `mcpPolicy` matches a stdio server by its command and an HTTP one by its URL. An org that allows Kangentic's URL may block the relay, and then has to allow the command.

**No node.** The relay is the app's own program, so the entry is the same on every computer. 0.74.0 ran it with the user's `node`, and wrote a URL entry that the folder's sessions shared when there was none.

Cleanup runs from the PTY exit and suspend paths, so a hard kill (Task Manager, crash, OS reboot) leaves the entry behind until the folder's next session ends. A Droid the user starts by hand then runs a leftover relay with no URL, so it lists no tools. The entry holds no secret, but it is a file Kangentic wrote inside the user's tree, so when Kangentic creates it the builder seeds `.factory/mcp.json` and `.kangentic/` into `.git/info/exclude` via the shared `git_exclude.rs` mechanism (see [Antigravity](antigravity.md)) - the file never shows as untracked and cannot ride a `git add -A`. A pre-existing user `mcp.json` keeps its normal git visibility (the created-by-us carve-out), so while sessions run git shows Kangentic's entry in it, with this install's path to `agent-hook`. A Droid session on a project with worktrees disabled writes it into the project root rather than a worktree, which is what makes that entry matter.

## Browser policy

`crates/main/agent/adapters/droid/src/browser_servers.rs`, `crates/main/agent/adapters/droid/src/hook_manager.rs`

While Browser automation is on, the Kangentic browser is the only browser an agent drives (see [Browser panes](../mcp-server/browser-panes.md#the-only-browser-an-agent-drives)). Droid gets the same two halves Claude does:

- `--append-system-prompt` with `BROWSER_POLICY_PROMPT`, only while the switch is on. A Design agent's prompt shares the flag. The flag is in 0.218.0's `droid --help`.
- A PreToolUse hook on every spawn, through the hook program's [`browser-policy-bridge.js`](bridge-scripts.md#browser-policy-bridgejs) mode, that denies a third-party browser server's tool. It reads the switch on each call. Factory's hooks reference documents the same deny reply Claude reads (`hookSpecificOutput.permissionDecision: "deny"` with a reason), and case-sensitive regex matchers. It gives MCP tool names as `mcp__<server>__<tool>`, but 1.30.0 sends `<server>___<tool>`, so the spec has an empty `toolPrefix` and `___` for its `serverSeparator`. Until 2026-12-10 it had the documented form, which matched no tool, so nothing was denied. `droid_browser_server_names` finds the browser servers in the user's `~/.factory/mcp.json` and the working directory's `.factory/mcp.json`. Servers from an ancestor folder's `.factory/mcp.json`, a plugin or the org are not read, and the shared name fragments (`playwright`, `puppeteer`, ...) cover the common ones.

Not verified: the hook's matcher keeps Kangentic's own server out with a `(?!kangentic___)` lookahead, which holds only if Droid's matcher regex supports lookahead. If it does not, the hook program still never denies Kangentic's server; the hook just runs for more calls.

## Model list

`crates/main/agent/adapters/droid/src/capability_discovery.rs`

`droid exec --help` ends with an "Available Models:" block and a "Custom Models:" block (the user's BYOK `customModels[]`), one `<id>  <Display Name>` row each. `parse_droid_exec_help_models` reads both into `models` and `modelDisplayNames`, dropping the `(default)` marker, and the result is cached per CLI path until a model dropdown forces a refresh. A Droid in a WSL distro is asked through `wsl.exe`. The list feeds the pickers of the headless runs that take `--model` (`droid exec`: the title summary and the Knowledge Graph answer).

Effort is per model. The help's "Model details:" block gives each one's levels (`- <Display Name>: supports reasoning: Yes; supported: [off, low, ...]; default: high`), and `droid exec -r, --reasoning-effort <level>` takes them ("defaults per model"). The parser keys them by id through the display name into `effort_levels_by_model`, and skips a model that does not reason. `effort_levels` stays empty, so no agent-wide list offers a level some model refuses. The Knowledge Graph and Automation agent Effort rows offer the chosen model's levels (`effort_levels_for_model`), a run passes `-r` only for a level that model lists, and with no level set no `-r` is passed and Droid uses the model's default (`answer_capabilities.effort`, no `default_effort`).

## File-changing tools

`file_change_tools` names `Create`, `Edit` and `ApplyPatch`, each by `tool_input.file_path`, which Factory's hooks guides read from all three (a `Create|Edit|ApplyPatch` matcher piping `.tool_input.file_path`). The captured transcript fixture holds only a `Read` call, so the field is from the docs alone.

## Accounts

Each extra Droid account in Settings > Accounts is a key file the user owns ([accounts](../accounts.md)). A session on one gets the file's `FACTORY_API_KEY` in its env, and Kangentic stores only the file's path and the names in it. The browser login is one per machine and stays account #1. A key file adds one variable to a session and moves nothing, so conversations stay where they are. Built from the documented variable and not run with a second key.

## WSL

A Droid installed in a WSL distro runs there (`supports_wsl_cli`) when its CLI path names it (`\\wsl.localhost\<distro>\...`). The session starts Droid's Linux path in a `wsl -d <distro>` shell, with `--cwd` and `--settings` in the distro's form (`/mnt/c/...`). Its hooks run in the distro, so they publish through the WSL hook transport the builder prepares in the session's own folder (`prepare_wsl_hook_transport`, `wsl_hook_event_command`, and `wsl_hook_reply_command` for the browser policy and a Design agent's file edits), and Kangentic does the bridges' work on what they publish. The settings file is per session, so no folder copy of the script is needed. Its session files are in the distro's `~/.factory/sessions/`, under the slug of that cwd (`-mnt-c-...`), and Kangentic reads them over the distro's share for the session id, the transcript and the Conversation viewer. The MCP entry is `{"type": "stdio", "command": "sh", "args": ["<cwd>/.kangentic/droid-wsl-hook.sh", "mcp"]}`, the folder's copy of the transport's script, which relays through the session's own folder and so needs a session with an events file. It is the same on NAT and mirrored networking, and needs no node in the distro. A title summary, a Knowledge Graph answer and the model list run through `wsl.exe`. Not yet run against a Droid installed in a distro.

## Built from documentation

These behaviors were built on 2026-11-03 from Factory's docs (CLI v1.2.0) and Droid 0.218.0's `--help`, and have not been run:

- The PreCompact hook.
- The browser policy's system prompt, and Droid's answer to its PreToolUse deny. The tool names the deny matches were measured.
- Hooks for a Droid in a WSL distro.
- The model list and each model's effort levels read from `droid exec --help`, and the `-r` the headless runs pass.
- `file_change_tools`.

Each is built so a Droid that ignores it runs as it did before. The turn ends, hooks and MCP setup above were measured on Windows only.

## SSH

A Droid on a remote host over SSH (#913) runs as `droid`, found by the host's login `PATH` (`remote_cli_name`), so it must be installed and signed in there. Its command is checked against a fake host. In a Linux container, 0.74.0 saw that `droid exec` 1.5.0 with a BYOK model fired its real SessionStart hook through the transport script, and its session file crossed the real helper and relay, a resume by `-s` included. The TUI needs a Factory sign-in, so `--resume` in a TUI on a host has not been run.

- **Synced files.** `remote_files()` declares the project's `.factory/mcp.json`, and the user's `~/.factory/mcp.json`, which is only read so the browser policy sees the servers there. Kangentic's entry is merged beside the user's servers in the project's file on the host. It runs the folder's copy of the WSL hook transport's script (`.kangentic/droid-wsl-hook.sh`, synced with it), and the URL and token ride the spawn environment. The file is restored when the session releases, and removed again if Kangentic created it. The pulled copy of the user's file stays in the mirror folder on this computer, and it can hold a server's credentials.
- **Hooks do not reach the host yet.** `--settings` names a `droid-settings.json` on the host, whose hooks publish through the WSL hook transport's script there. 0.74.0 sends that file with the session's files. The app does not (`DROID_REMOTE_SESSION_FILES` is never handed to the relay), so a session on a host has the silence timer alone.
- **Resume over SSH needs that file.** The SessionStart hook reports the session's id, which is stored and named by `--resume`. The filesystem pass answers nothing on a host, so without the hook there is no id, and the next session starts fresh, with no error and no wait.
- **The conversation is copied.** Once the id is known, `~/.factory/sessions/<slug>/<id>.jsonl` is copied to this computer's mirror under the slug of the folder on the host, and the Conversation viewer and the search index read it there. A locator looks at what has arrived, once, and never polls. Droid has no token ledger reader, so the copy feeds no totals.

## Limitations

### No live telemetry (model, cost, tokens, context window)

Droid has no per-session telemetry channel that Kangentic can subscribe to. The documented surfaces all sit outside the live-streaming contract that `ContextBar` requires:

- **`/cost` and `/context` slash commands** - post-hoc and user-initiated inside the TUI, not a stream Kangentic can read.
- **`OTEL_TELEMETRY_ENDPOINT`** - out-of-band OpenTelemetry export to a collector. Not a per-session signal we can subscribe to from the core.
- **`statusLine`** - Factory's [settings reference](https://docs.factory.com/droid-cli/settings.md) documents a custom status line (`{ "command": string, "padding"?: number, "maxRows"?: number }`) whose stdout renders above the input, but not what the command receives on stdin. Claude's status line pipeline reads its telemetry from that stdin, so it cannot be built from the docs. Setting it through `--settings` would also replace a status line the user configured.
- **`~/.factory/sessions/<cwd-slug>/<uuid>.settings.json`** - written post-hoc, schema undocumented and unstable. Empirical parsing was evaluated and rejected (see "Out of scope" below).

As a result, `SessionUsage` is never populated for Droid sessions. The Droid adapter declares `live_telemetry_unsupported` (carrying a label and tooltip) on `AgentAdapter`, the field flows to the page through `AgentDetectionInfo`, and `ContextBar` reads the generic capability and renders a "Telemetry: TUI only" pill (with the adapter-supplied tooltip) in place of the loading spinner. The board card and the Agent Monitor card show the same label in their footer, in place of "Starting agent...". The page never branches on agent name. Users get live telemetry by running `/cost` or `/context` directly inside the Droid TUI.

Tracked upstream at [Factory-AI/factory#TBD](https://github.com/Factory-AI/factory/issues) - once a per-session streaming channel ships (a documented status line input, a named pipe, or `stream-json` on interactive `droid`), wire a `session_history`, `status_file` or `stream_parser` in `crates/main/agent/adapters/droid/` and remove `live_telemetry_unsupported` from the Droid adapter. The page falls back to the standard model / cost / token pills automatically.

### Other gaps

- A background subagent the user cancels with Esc holds its task working for up to 5 minutes (see [Turn ends](#turn-ends)).
- No trust dialog. Droid does not prompt for directory approval.
- No transcript usage or tool counts: Factory does not document the session JSONL's schema, so `transcript_usage` and `transcript_tool_counts` are not built. `parse_transcript` and `read_transcript_page` read the message shape measured on 0.109.1 (`transcript_parser.rs`), and `locate_session_history_file` returns the session file for handoffs.
- No background commands: an `Execute` with `fireAndForget` detaches (see [Background commands](background-commands.md#background-commands)).
- No warm answer session (`open_answer_session`). `droid exec --input-format stream-jsonrpc` runs a long-lived process, but the [droid exec docs](https://docs.factory.com/droid-exec/overview.md) leave its JSON-RPC methods undocumented and point at Factory's SDKs instead. A session cannot be built from them without reading an SDK's source or capturing a run.

### Out of scope: post-hoc JSONL replay

Reading `<uuid>.settings.json` after session exit was considered as a "good enough" fallback for cost/token totals. Rejected because (a) the file schema is undocumented and observed to differ across Droid 0.10x point releases, (b) post-hoc data does not solve the live-spinner UX, only the final-row UX, and (c) Factory has signaled willingness to add a streaming channel - see upstream FR.
