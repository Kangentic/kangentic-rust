---
type: Reference
title: How the MCP server works
description: How the app's in-process MCP HTTP server authenticates (per-launch X-Kangentic-Token, loopback bind, DNS rebinding allowlist, caller URL segment), how each agent CLI receives its config, how tool annotations drive plan-mode approval, and the enable switch, permissions and 401/404 troubleshooting.
tags: [mcp, server, security, discovery, config]
sources:
  - resource: crates/main/agent/core/src/server.rs
  - resource: crates/libraries/mcp-server/src/server.rs
  - resource: crates/libraries/mcp-server/src/tool.rs
  - resource: crates/main/agent/mcp-http/src/request/caller_url.rs
  - resource: crates/main/agent/mcp-http/src/request/caller_task.rs
  - resource: crates/main/agent/mcp-http/src/request/workflow_agent_scope.rs
  - resource: crates/main/agent/mcp-http/src/tools/answer_searches.rs
  - resource: crates/main/agent/mcp-http/src/request/tool_call_logging.rs
  - resource: crates/main/agent/mcp-http/src/request/tool_result.rs
  - resource: crates/main/pty/lifecycle/src/readers/wsl_mcp_relay.rs
  - resource: crates/main/agent/launch/src/hooks/mcp_server.rs
  - resource: crates/main/agent/commands/src/columns/column_resolver.rs
  - resource: crates/main/agent/commands/src/columns/column_enums.rs
  - resource: crates/main/agent/commands/src/tasks/task_ordering.rs
  - resource: crates/main/agent/commands/src/tasks/running_work_guard.rs
  - resource: crates/main/agent/commands/src/tasks/task_resolver.rs
  - resource: crates/main/agent/commands/src/sessions/bounded_tail_read.rs
  - resource: crates/main/agent/commands/src/tasks/attachments.rs
  - resource: crates/main/ipc/task-lifecycle/src/tasks/task_running_work.rs
  - resource: crates/main/agent/launch/src/git_exclude.rs
  - resource: crates/main/agent/launch/src/running_work/approval.rs
  - resource: crates/main/agent/adapters/claude/sessions/src/claude/trust_manager.rs
  - resource: crates/main/agent/adapters/claude/adapter/src/claude/repository_root.rs
  - resource: crates/main/agent/adapters/codex/src/codex/trust_manager.rs
  - resource: crates/main/agent/adapters/gemini/src/gemini/trust.rs
  - resource: crates/main/agent/adapters/qwen-code/src/trust.rs
  - resource: crates/main/agent/adapters/grok/src/trust.rs
  - resource: crates/main/agent/adapters/antigravity/src/antigravity/trust.rs
  - resource: crates/renderer/components/settings/panel/src/settings/mcp_tool_manifest.rs
    title: MCP_TOOL_MANIFEST
---
# How the MCP server works

## Overview

The app exposes a [Model Context Protocol (MCP)](https://modelcontextprotocol.io/) server that gives spawned agents tools to interact with the Kanban board. Agents can create tasks, search the board, view session statistics, and more - all through structured tool calls during their work.

Most supported agents are wired automatically; the mechanism differs per CLI. See [Discovery](#discovery) for the per-adapter delivery table.

This enables a key workflow: while working on a task, an agent identifies follow-up work (bugs, refactoring opportunities, improvements) and creates Kangentic tasks for them directly, without the user manually entering each one.

## How It Works

### Architecture

```
A Kangentic-spawned agent calls an MCP tool (e.g. kangentic_create_task)
  -> HTTP POST http://127.0.0.1:<port>/mcp/<projectId>
     (X-Kangentic-Token header, JSON-RPC body)
  -> The core's own HTTP server (crates/libraries/mcp-server)
  -> The tools that caller may call, for that project (crates/main/agent/mcp-http)
  -> Tool handler runs in the same HTTP request against project DB
  -> Response returned in same HTTP request (no file polling)
  -> The core sends the open window a message: the board refreshes and shows a toast
```

### Components

| Component | File | Purpose |
|-----------|------|---------|
| MCP HTTP Server | `crates/libraries/mcp-server/`, `crates/main/agent/core/src/server.rs` | The app's own Streamable HTTP server, which keeps no session. Binds 127.0.0.1 by default (configurable via `mcpServer.bindAddress`), a random port, and a random token made at each start of the core, validated via `X-Kangentic-Token` or `Authorization: Bearer`. It closes an idle connection after 30 s (0.74.0: 6 s after an answer). A request body that never ends is waited for (0.74.0 answered `408` after 5 minutes). A malformed request can get another status than in 0.74.0, such as 403 in place of 400 for a `Host` that is no address, and 400 for JSON nested deeper than 127 levels or a number like `1e999`. Half of an emoji in a text arrives as U+FFFD. It starts after the board can be used, or after 5 s, and runs in the core, so it goes on when the window closes. See [Network Access](#network-access). |
| Task Tools | `crates/main/agent/mcp-http/src/tools/task_tools.rs` | Board/task/column mutations + related reads (`kangentic_create_task`, `kangentic_move_task`, `kangentic_reorder_tasks`, `kangentic_update_task`, `kangentic_link_pr`, `kangentic_link_issue`, `kangentic_update_column`, `kangentic_create_column`, `kangentic_delete_column`, `kangentic_delete_task`, `kangentic_list_columns`, `kangentic_find_task`, `kangentic_get_current_task`, etc.). |
| Label and Priority Schema | `crates/main/agent/mcp-http/src/tools/label_priority_schema.rs` | The schemas and guide text for the `labels` and `priority` parameters, shared by the task, backlog and workflow tools. The label guide is built from the shared label palette, and a priority is an index into the project's own scale, so no tool hardcodes one. |
| Spawn Override Validation | `crates/main/agent/mcp-http/src/tools/spawn_override_validation.rs` | `validate_spawn_overrides`: checks a task's agent, model and effort pins at call time against the registry of agents and what each was found to offer, so a typo is refused when the agent makes it instead of hours later at spawn. An agent that lists no values accepts any. See [Task tools](task-tools.md). |
| Profile Tools | `crates/main/agent/mcp-http/src/tools/profile_tools.rs` | Board Profile read + authoring (`kangentic_list_board_profiles`, `kangentic_create_board_profile`, `kangentic_update_board_profile`, `kangentic_delete_board_profile`). Entries are keyed by column NAME so a profile can be copied between projects; see [Board Profiles](profile-tools.md#board-profiles). |
| Automation Tools | `crates/main/agent/mcp-http/src/tools/automation_tools.rs` | Column automation read, write, run log, and re-run (`kangentic_list_automations`, `kangentic_set_automations`, `kangentic_get_automation_runs`, `kangentic_run_automation`). See [Column automations](automation-tools.md#column-automations). |
| Artifact Tools | `crates/main/agent/mcp-http/src/tools/artifact_tools.rs` | Registers the ten `kangentic_artifact_*` tools and `kangentic_design_guide`, with their input schemas, over the handlers in the next two rows. See [Artifact tools](artifact-tools.md). |
| Artifact Commands | `crates/main/agent/commands/src/artifacts.rs` | The handlers behind the `kangentic_artifact_*` tools: save, original, kit, list, read, picture, rename, delete, open and notes. See [Artifact tools](artifact-tools.md). |
| Design Guide Commands | `crates/main/agent/commands/src/artifacts/design_guide.rs` | The handler behind `kangentic_design_guide`: reads the guide, and changes one rule when the owner's words back it. See [Artifact tools](artifact-tools.md#kangentic_design_guide). |
| Prompt Tools | `crates/main/agent/mcp-http/src/tools/prompt_tools.rs` | Saved prompt read and authoring (`kangentic_list_prompts`, `kangentic_create_prompt`, `kangentic_update_prompt`, `kangentic_delete_prompt`). See [Prompt tools](prompt-tools.md). |
| Workflow Tools | `crates/main/agent/mcp-http/src/tools/workflow_tools.rs` | Plan, start and change a workflow of linked tasks (`kangentic_list_workflows`, `kangentic_get_workflow`, `kangentic_save_workflow`, `kangentic_start_workflow`, `kangentic_pause_workflow`, `kangentic_resume_workflow`, `kangentic_rename_workflow`, `kangentic_add_workflow_task`, `kangentic_link_workflow_tasks`, `kangentic_unlink_workflow_tasks`, `kangentic_set_task_route`, `kangentic_remove_from_workflow`, `kangentic_send_workflow_task_to_todo`, `kangentic_request_project_access`, `kangentic_delete_workflow`). See [Workflows](workflow-tools.md#workflows). |
| Session Tools | `crates/main/agent/mcp-http/src/tools/session_tools.rs` | Session inspection, backlog, read-only SQL (`kangentic_list_sessions`, `kangentic_get_transcript`, `kangentic_get_session_files`, `kangentic_get_session_events`, `kangentic_get_activity_intervals`, `kangentic_query_db`, `kangentic_list_backlog`, etc.). |
| Steering Tools | `crates/main/agent/mcp-http/src/tools/steering_tools.rs` | The write side of the session surface (`kangentic_send_session_message` and `kangentic_resume_task`) plus its debugging read (`kangentic_get_session_messages_sent`). Kept out of `session_tools.rs` because the send needs the live terminals, which `CommandContext` does not carry. |
| Turn Wait Tools | `crates/main/agent/mcp-http/src/tools/turn_wait_tools.rs` | `kangentic_wait_for_turn`: waits until a task's agent or its Design agent ends a turn, over the pure wait in `turn_wait.rs`. Registered beside the steering tools because it reads the live activity engine and the send coordinator, which `CommandContext` does not carry. See [Session tools](session-tools.md#kangentic_wait_for_turn). |
| Background Shell Tools | `crates/main/agent/mcp-http/src/tools/background_shell_tools.rs` | `kangentic_mark_background_service`: the calling agent marks background shells it started as services, so they stop holding its session. Acts only on the session in the caller URL, through the session manager, so it is registered beside the steering tools rather than in `session_tools.rs`. |
| Shell Pane Tools | `crates/main/agent/mcp-http/src/tools/shell_pane_tools.rs` | `kangentic_get_shell_output`: the calling agent reads the recent output of the plain shell pane beside its task window or Command Terminal. It reads only the caller's own shell, owned by the session in its MCP URL, and never types into it. See [Session tools](session-tools.md#kangentic_get_shell_output). |
| Session Send Coordinator | `crates/main/agent/mcp-http/src/tools/session_send.rs` | Delivery + guards behind the steering tools: per-target serialization, the sliding-window ceiling, the steer-chain depth backstop, deferred `deliverWhen: "idle"` delivery, and out-of-band provenance recording (the message itself carries no in-band prefix). |
| Project Tools | `crates/main/agent/mcp-http/src/tools/project_tools.rs` | Multi-project discovery (`kangentic_list_projects`) and registration of an existing git folder as a project (`kangentic_register_project`). |
| Register Project | `crates/main/agent/mcp-http/src/request/register_project.rs` | The logic behind `kangentic_register_project`: its refusals, the base branch choice, applying `kangentic.json` at registration, the SSH host import and the sidebar notice. See [Project tools](project-tools.md). |
| Project Resolver | `crates/main/agent/mcp-http/src/request/project_resolver.rs` | The per-request `RequestResolver`: the project the URL path names is the default, and a tool's optional `project` argument resolves by id first, then by case-insensitive name. An ambiguous or unknown name is an error that lists the candidates. See [Project tools](project-tools.md). |
| Project Mention | `crates/main/agent/mcp-http/src/request/project_mention.rs` | Finds where a task's title and description name another registered project, each hit rated strong or weak, for `kangentic_create_task`'s routing check. It reads no database. The PROJECT ROUTING RULE in the server instructions prints its list of targeting phrases. See [Task tools](task-tools.md). |
| Search Tools | `crates/main/agent/mcp-http/src/tools/search_tools.rs` | The single unified search (`kangentic_search`): tasks, backlog, session events, projects, past conversations (keyword or, with `mode:"hybrid"`, semantic) and commits, with `groupBy: "task"` and `relatedToTask`. The ranking runs in the search worker. The board-scoped `kangentic_search_tasks` lives in `task_tools.rs`. |
| Caller URL | `crates/main/agent/mcp-http/src/request/caller_url.rs` | Appends the calling session to the MCP URL as a path segment. An `answer-<chatId>` caller is a Knowledge Graph answer run, which the server gives `kangentic_search` alone. A `workflow-<workflowId>` caller is a workflow's own agent. |
| Caller Task | `crates/main/agent/mcp-http/src/request/caller_task.rs` | The calling agent's own task, looked up once per request from the session in the URL. The browser tools scope their default pane to it, `kangentic_move_task`'s workflow lock lets a task's own agent move it, and the running-work guard exempts an agent's own task from its check. A Command Terminal's session (whose MCP URL names it too) resolves to its slot through `resolve_mcp_caller`, never to its synthetic task id: every task-keyed consumer sees no task, and the browser tools key its own surface by its owner key (`caller_browser_owner`). A task's Design agent keeps the task it designs for as its caller task, with `design_agent_for` set, and `caller_browser_owner` gives it `design-agent::<taskId>`, so its browser calls reach a hidden page of its own and never the task's pane. |
| Workflow Agent Scope | `crates/main/agent/mcp-http/src/request/workflow_agent_scope.rs` | For a `workflow-` caller, registers only the read-only tools and the planning tools (save, add task, link, unlink, set route, remove from workflow, request project access), never start, pause, resume, rename, delete or any browser or steering tool. The planning tools lose their `project` argument, and `workflow` becomes optional. They always act on the caller's own workflow, whatever `workflow` names. `kangentic_get_workflow` reads the caller's own workflow when `workflow` is left out, and the one it names otherwise. |
| Answer Search Trace | `crates/main/agent/mcp-http/src/tools/answer_searches.rs` | For an `answer-` caller, enforces the per-question search budget and publishes each search's query and hits, which the Ask handler forwards to the map as a step line and rings. |
| Diagnostics Tools | `crates/main/agent/mcp-http/src/tools/diagnostics_tools.rs` | Read-only product tools backing crash records, persistent console logs, process metrics, message traffic recordings, and worktree state. |
| Tool Annotations | `crates/libraries/mcp-server/src/tool.rs` | `Access::ReadOnly` or `Access::Mutating`, which every tool declares (see [Tool annotations](#tool-annotations)). |
| Handler Helpers | `crates/main/agent/mcp-http/src/request/handler_helpers.rs` | What the tool files share around a command handler: `run` reports a handler's failure and returns it as `{ success: false }`, `call` wraps that response as the MCP text result, `with_project` resolves the `project` argument first, and `PROJECT_SELECTOR_DESCRIPTION` is that argument's one description. See [Task tools](task-tools.md). |
| Tool Reporting | `crates/main/agent/mcp-http/src/reports.rs` | The `mcp_tool`, `mcp_command` and `mcp_request` reporters, so a defect a tool throws is reported. See [Error reporting](../../telemetry/error-reporting.md). |
| Tool-Call Logging | `crates/main/agent/mcp-http/src/request/tool_call_logging.rs` | Logs the arguments the server received for `kangentic_create_task` and `kangentic_update_task`, and records a call that arrived with no `labels` beside a description of `LARGE_DESCRIPTION_WARN_THRESHOLD` (1000) characters or more, so the tool can tell the agent its labels may have been dropped. |
| Server Instructions | `crates/main/agent/mcp-http/src/server_instructions.rs` | Builds the `instructions` string agents read at initialize: the routing rule, the long-description label note, which tools put board tasks in a workflow and start it (left out for a workflow's own planning agent, which cannot start one), the rule that a design or a mockup is drawn and never coded, and the BROWSER section (the Kangentic browser is the only browser, naming `mcp__playwright__*`, `mcp__claude-in-chrome__*`, chrome-devtools, puppeteer, computer use and hand-written scripts). The section is omitted while Browser automation is off. The result is kept under `MCP_INSTRUCTIONS_CHARACTER_CAP` (4096, where Claude Code cuts a server's instructions) by shortening the project list. See [Browser panes](browser-panes.md#the-only-browser-an-agent-drives). |
| Browser Tools | `crates/main/agent/mcp-http/src/tools/browser_tools.rs` | Shipped `kangentic_browser_*` MCP tool family driving the embedded Browser pane via CDP from the core (no HTTP bridge, no lockfile). Gated by the global `browserAutomation.*` policy. Its `saveToFile` option writes to the caller's capture folder (next row). |
| Browser Capture Files | `crates/main/agent/mcp-http/src/tools/browser_capture_file.rs` | Writes `saveToFile` captures to a gitignored `.kangentic/` folder inside the caller's working directory, copies them to the host for a remote project, and prunes only its own `screenshot-`, `element-`, `dom-`, `eval-` and `artifact-` files. It also writes each screenshot's copy to a `copies/` subfolder of the same captures folder, with a prune of its own. See [Browser actions](browser-actions.md#kangentic_browser_screenshot). |
| Browser Tool Results | `crates/main/agent/mcp-http/src/request/tool_result.rs` | Maps the browser driver's `{ ok, data }` or `{ ok: false, error }` result to MCP content blocks. A screenshot comes back as an `image` or `resource_link` block, so it does not spend the agent's text budget. |
| Usage Tools | `crates/main/agent/mcp-http/src/tools/usage_tools.rs` | Aggregated usage statistics (`kangentic_get_usage_stats`): tokens, cost, burn rate, and by-model / by-agent / by-effort / by-subagent-type breakdowns, per project or app-wide, over the shared time ranges. Reads the same usage-stats service as the in-app dashboard. |
| Command Handlers | `crates/main/agent/commands/` | Per-domain handlers shared by the HTTP tools: task, column, profile (`profiles.rs`: the four `*_board_profile` commands plus the shared `resolve_profile_selector` used by create/update task), inventory, search, analytics, usage, backlog, handoff, inspect (`get_transcript`, `query_db`), session-files (`get_session_files`, `get_session_events`), activity-interval (`get_activity_intervals`), task-report (`task_report.rs`: `get_task_report`, which reads the completed task view's report and git changes through `CommandContext` callbacks), automation (`automations.rs`: `list_automations`, `set_automations`, `get_automation_runs`, `run_automation`), dev-port (`dev_ports.rs`: `reserve_dev_ports`, `check_dev_ports`), account (`accounts.rs`: `switch_account`), prompt (`prompts.rs`: the saved prompt tools), and workflow (`workflows.rs`: the fifteen workflow tools, thin shells over `crates/main/workflows/src/service.rs`) commands. |
| Column Resolver | `crates/main/agent/commands/src/columns/column_resolver.rs` | Shared case-insensitive column name to swimlane lookup used by multiple handlers, and the single place that decides how the done column is treated: `list_active_swimlanes` (Done excluded; search, profiles, task stats, and the post-delete remaining-columns list), `list_board_columns` / `is_board_column` (Done included; the board read tools), and `resolve_column`'s `include_archived_done` and `refuse_done` options, which every by-name lookup of Done goes through. The two lists hold the columns of every board of the project. `resolve_column`, for what writes, finds a column of the home board alone, and `columns_named`, for the reads that take a column name, finds every column of that name on the boards they cover. |
| Task Ordering | `crates/main/agent/commands/src/tasks/task_ordering.rs` | Pure ordinal-slot arithmetic shared by the same-column reposition of a move and by the reorder tool: slot clamping, prefix-merge reordering, and ordinal-to-raw-position translation. |
| Column Task Order | `crates/main/agent/commands/src/columns/column_task_order.rs` | A column's tasks top to bottom as the board draws them (`column_tasks_in_order`): by position, or by run group first in a column with an agent limit. The groups arrive through `run_groups`. |
| Running-Work Guard | `crates/main/agent/commands/src/tasks/running_work_guard.rs` | The refusal an agent's delete, its move into To Do or Done, or its run of a Move to column row aimed at To Do or Done gets when the target task holds running work: a live agent, commits not on its base branch, uncommitted files, or a worktree git cannot read. A move into To Do goes ahead once the owner says yes in the caller's conversation (`crates/main/agent/launch/src/running_work/approval.rs`). Decision logic over the reads its caller supplies. The reads arrive through `read_task_running_work`, built from `crates/main/ipc/task-lifecycle/src/tasks/task_running_work.rs`. See [Running-work guard](task-tools.md#running-work-guard). |
| Column Enums | `crates/main/agent/commands/src/columns/column_enums.rs` | The valid value sets for a column's enum fields (`COLUMN_ENUM_FIELDS`: `permissionMode`, `sessionTarget`, `sessionSpawnStrategy`, `autoCommandMode`) and the `parse_enum_param` helper that narrows them, shared by the column handlers and the profile handlers. This is the only narrowing on the mobile-bridge path, which calls the command handlers directly and validates just that `params` is an object, so none of the tool files' schemas are in front of it. |
| MCP Config Delivery | Per-adapter, under `crates/main/agent/adapters/<agent>/` | Each adapter delivers the per-launch URL + token through its own CLI's mechanism. See the [Discovery](#discovery) table. |
| Trust Managers | The trust file of each of the `claude`, `codex`, `gemini`, `qwen-code`, `grok` and `antigravity` crates under `crates/main/agent/adapters/` | Pre-approve the spawn directory so the session is not blocked at startup: Claude in `~/.claude.json` (the repository root too), Codex via `[projects.'<path>'] trust_level` in `~/.codex/config.toml`, Gemini and Qwen via `trustedFolders.json`, Grok via `[folders.'<path>']` in `~/.grok/trusted_folders.toml` (an untrusted folder disables every configured MCP server; Grok's trust cascades to subdirectories, so only worktrees under an undecided root get their own entry), Antigravity via `trustedWorkspaces` in `~/.gemini/antigravity-cli/settings.json` (exact-path entries only - agy does not inherit ancestor trust, and an untrusted workspace disables hook execution). All six leave an explicit user decision alone, in either direction. |
| Board Refresh | `crates/main/agent/core/src/project_context/board.rs` | Sends the window a message when a tool made or changed a task or a backlog item. |
| Dev-only DevTools | `crates/devtools/screens/src/mcp.rs` | The `kangentic_devtools_*` tools. They are only in a build with the `devtools` feature, never in a build for users. |

### Discovery

Delivery is per-adapter, because no two of these CLIs accept MCP config the same way. What every path has in common: the URL and token are per-launch, the user's global config is never mutated, and the entry is additive so the user's own MCP servers keep working. An agent on an SSH host is the one exception to the per-launch rule: its messages go through a relay on this computer that posts to the running server with the current address and token, so a restart of the app does not strand it ([SSH hosts](../../platforms/ssh-remote.md)).

| Agent | Mechanism | Token lands in |
|-------|-----------|----------------|
| Claude Code | `--mcp-config <sessionDir>/mcp.json` | session file (gitignored) |
| Codex CLI | `-c mcp_servers.kangentic.*` per-invocation overrides | process env (`KANGENTIC_MCP_TOKEN`) |
| Kimi Code | `<cwd>/.kimi-code/mcp.json`, a stdio relay to this server (see [Bridge scripts](../agents/bridge-scripts.md#mcp-relay-bridgejs)), merged, git-excluded, removed with the folder's last session | process env, which the relay inherits with the URL ([Kimi Code](../agents/kimi-code.md#kangentic-mcp)) |
| GitHub Copilot CLI | `--additional-mcp-config @<path>` | session-adjacent file |
| Gemini CLI | `mcpServers` in `<cwd>/.gemini/settings.json` (`httpUrl`) | process env: the file holds only `${KANGENTIC_MCP_URL}` and `${KANGENTIC_MCP_TOKEN}` references, and the entry is stripped when the folder's last session exits |
| Qwen Code | `--mcp-config <sessionDir>/mcp.json` (0.16+); `mcpServers` in `<cwd>/.qwen/settings.json` (`httpUrl`) before 0.16 | session file (gitignored) on 0.16+; the project file before, stripped when the folder's last session exits |
| Droid | `<cwd>/.factory/mcp.json` with a stdio relay to this server (see [Bridge scripts](../agents/bridge-scripts.md#mcp-relay-bridgejs)) | process env, which the relay inherits with the URL. The entry is stripped when the folder's last session exits ([Droid](../agents/droid.md#mcp-setup)) |
| Grok Build | `[mcp_servers.kangentic]` sentinel block in `<cwd>/.grok/config.toml` with `${KANGENTIC_MCP_URL}` + `${KANGENTIC_MCP_TOKEN}`, plus `--allow "MCPTool(kangentic__*)"` pre-approval | process env (file holds only var names - the URL too, so the block is fully static) |
| OpenCode | `OPENCODE_CONFIG_CONTENT` env var | process env (local spawns only) |
| Kilo CLI | `KILO_CONFIG_CONTENT` env var, with an `agent.plan`/`agent.ask` allow rule for `kangentic_*` tools | process env (local spawns only) |
| Antigravity CLI | Workspace plugin `<cwd>/.agents/plugins/kangentic/`, whose `mcp_config.json` starts a stdio relay to this server (see [Bridge scripts](../agents/bridge-scripts.md#mcp-relay-bridgejs)); its tools appear from the session's second turn ([Antigravity](../agents/antigravity.md#mcp)) | process env, which the relay inherits with the URL. The plugin is removed when the folder's last session exits |
| Cursor CLI | `<cwd>/.cursor/mcp.json` entry with `${env:KANGENTIC_MCP_URL}` + `${env:KANGENTIC_MCP_TOKEN}`, plus `--approve-mcps` | process env (file holds only var references; stripped when the folder's last session exits) |
| Oz CLI | `--mcp <sessionDir>/mcp.json` (`url` + `X-Kangentic-Token` header; for a NAT-networked WSL distro, a stdio entry with `command`, `args` and the token in `env`, see [Oz CLI](../agents/oz-cli.md#wsl); built from Warp's docs, not yet run against a real `oz`) | session file (gitignored) |
| Goose CLI | `--with-extension` naming the app's own hook program, a stdio relay to this server (see [Bridge scripts](../agents/bridge-scripts.md#mcp-relay-bridgejs)) | process env, which the relay inherits with the URL. Goose saves the flag's command with the session, so a resume passes it only when that list has no relay ([Goose CLI](../agents/goose-cli.md#kangentics-mcp-tools)) |
| Aider, Ollama | Not possible - neither CLI is an MCP client | n/a |

Each adapter declares its row as `kangenticMcp` (`'per-session'` or `'shared-folder'`). No adapter of the app
declares `'shared-folder'`. On this computer
the relay is the app's own hook program, so no agent needs `node` for it. 0.74.0 ran a script with `node`,
and wrote the URL into a shared project file when there was none. Gemini's, Grok's and Cursor's files are
static and their URLs are per-process env references, Goose's, Droid's, Kimi's and Antigravity's relay reads its
URL from the session's environment, and Qwen's config is a per-session file, so they are `'per-session'`.
Antigravity cannot be a workflow's agent, since its first turn has no MCP tools
([Antigravity](../agents/antigravity.md#mcp)).

A session's environment is the only source of that URL and token. An app started from an agent's
terminal holds that agent's pair, and `build_spawn_env` drops both unless the spawn sets its own, so
no session or shell acts on the outer app's board.

A project-file row's entry is held per session (`SharedFolderHolds`, keyed by the session's own id
and recording the folder the build wrote), and the folder's last session to end strips it. A
session that ends while a later session of the same task runs releases only its own hold.

The project-file rows (Gemini, Qwen, Droid, Grok, Antigravity, Cursor) are additionally hidden from git while untracked: when the app creates the file, the builder seeds it into the local `.git/info/exclude` so it never shows in `git status` and cannot ride a `git add -A` (shared mechanism in `crates/main/agent/launch/src/git_exclude.rs`; a pre-existing user file keeps its git visibility).

Full per-adapter detail, including the Codex quoting contract and the Gemini folder-trust requirement, lives in each agent's concept, listed in the [agents index](../agents/index.md).

#### Claude Code

Claude Code supports a `--mcp-config` flag that accepts a path to a JSON file containing MCP server definitions. The app uses this to deliver its MCP server config without modifying `.mcp.json` (which may be tracked in git). When the app spawns a session:

1. The command builder (`claude/sessions/src/claude/command_builder.rs`) writes the server config to `.kangentic/sessions/<sessionId>/mcp.json`. The entry is an HTTP MCP server pointing at `http://127.0.0.1:<port>/mcp/<projectId>` with the `X-Kangentic-Token` header. It also appends `mcp__kangentic` to the merged settings' `permissions.allow` (append-if-absent) so the spawned agent does not prompt for kangentic tools in default mode (see Permissions).
2. It adds `--mcp-config <path>` to the CLI command
3. Before the start, the adapter adds "kangentic" to `enabledMcpjsonServers` in Claude's state file (`~/.claude.json`, or the `.claude.json` inside `CLAUDE_CONFIG_DIR` when that is set), in the same write that trusts the working directory and the repository root it belongs to
4. Claude Code starts, reads both `.mcp.json` (user servers) and the `--mcp-config` file (kangentic), and connects to the core's MCP server over loopback. No child process is spawned for kangentic itself.
5. Claude Code calls `tools/list` and discovers all kangentic tools

This approach keeps `.mcp.json` completely untouched - no injection, no cleanup, no git noise. The `--mcp-config` flag is additive (not `--strict-mcp-config`, which only a read-only run and a Knowledge Graph answer pass), so user-configured servers like context7 continue to work normally. The token is new at every start of the app, so a stale `mcp.json` from a previous run cannot be reused. Only a start after Restart to update that takes running agents over keeps the address and the token they know ([Agents work on through an update](../../architecture/sessions/shutdown.md#agents-work-on-through-an-update)).


## Tool list and annotations

Each tool family has its own concept, listed in the [MCP server index](index.md). The
**Settings -> MCP Server** tab lists every tool in one collapsible group per
category. Every visit opens with each group open except Diagnostics, which starts closed. Each
tool's cell opens that tool's entry on the live docs page
(`https://kangentic.com/mcp-server/`, anchored by the tool name) in the default
browser, and its tooltip says what the tool does.

### What the tool list costs an agent

Measured on 2026-12-04 for #1069, against a packaged build of the Electron app from before 0.73.1. The full list was 94 tools and about
211 KB of names, descriptions and input schemas. It is 110 tools in 0.73.1, which the figures below
predate. A build with the `devtools` feature also registers the
`kangentic_devtools_*` tools, so it costs more. What an agent pays depends on whether its CLI
defers MCP schemas:

- **Gemini CLI sends every schema.** On Gemini CLI 0.67.0 with `gemini-3.8-flash`, a one-line
  first prompt read 69,179 prompt tokens with the server and 10,408 without it. That is about
  58.8k tokens for Kangentic, at about 3.6 characters per token. The Gemini API is stateless, so
  the CLI sends the declarations again with each request. A second turn was not measured.
- **Every other wired CLI defers by default** (Claude Code, Codex, Qwen Code, OpenCode, Droid,
  Copilot, Kimi Code, Grok, Warp, Antigravity). It pays for the tool names and the server
  instructions: about 2.5 KB of names and 2.1 to 3.4 KB of instructions, which matches the 1.4k
  tokens measured on Grok in discussion #1072. Codex, Copilot and OpenCode send everything only on
  a model or setting without tool search. Cursor CLI is unmeasured.

After measuring, #1069 cut text that repeated across tools: the `project` selector's description (on 62
tools), the browser tools' `sessionId` and `taskId` descriptions (on 22 each), and
`kangentic_create_task`'s description. That took the list from 211 KB to 196 KB, about 4.1k
tokens less where every schema loads.

Per category after that cut, derived from each category's schema bytes at the measured ratio
(only the total was measured on Gemini):

| Category | Tools | Schema bytes | Tokens where every schema loads |
|---|---|---|---|
| Tasks | 15 | 44,445 | about 12.3k |
| Board | 21 | 50,964 | about 14.2k |
| Workflows | 13 | 23,724 | about 6.6k |
| Sessions | 13 | 22,770 | about 6.3k |
| Browser | 26 | 45,507 | about 12.6k |
| Diagnostics | 6 | 8,814 | about 2.4k |

The table is the snapshot from that cut. The browser family has grown since: on 2026-12-17, after
`kangentic_browser_throttle` landed, its 27 tools measured 52,720 schema bytes, about 14.6k tokens
at the same ratio. Turning off Browser automation saves that much. A few tools carry much of the
rest:
`kangentic_create_task` (12.1 KB) and `kangentic_update_task` (11.8 KB) together cost about 6.6k
tokens, more than the whole diagnostics group twice over.

### Tool annotations

Every registered tool declares what it may do, `Access::ReadOnly` or `Access::Mutating`
(`crates/libraries/mcp-server/src/tool.rs`): read-only tools carry
`readOnlyHint: true, idempotentHint: true`; mutating tools carry
`readOnlyHint: false, idempotentHint: false`. Mutating covers both the board/backlog writers
(`create` / `update` / `delete` / `move` / `promote` / `link`) and the `kangentic_browser_*` tools
that change the loaded page (navigate, click, type, keypress, drag, eval). This is load-bearing for
plan mode: Claude Code auto-approves read-only-annotated tools without a permission prompt while
planning, so the plan-mode auto-approval surface for Kangentic's own tools is exactly the read-only
set. Its mutating tools still prompt in plan mode by design (allow rules do not punch through the
plan-mode gate, and the plan tool approval hook, which answers other servers' allowed tools under
automatic plan approval, never covers `mcp__kangentic__*`). The lists of tools and their
annotations are compared with recordings of 0.74.0 (`crates/main/agent/mcp-http/tests/recordings/`).

## Configuration

### Project Setting

The MCP server is enabled by default. To turn it off, for every project:

**Settings > MCP Server** - turn off the switch of the tab's card.

When disabled:
- No `--mcp-config` flag is added to the CLI command
- No session `mcp.json` is created, and `.kangentic/mcp-config.json` is deleted
- The server still listens, but answers every project with `404`

Config key: `mcpServer.enabled` (boolean, default `true`)

### Network Access

Two advanced config keys, both read once when the core starts (changing either requires a restart), are not exposed in the Settings UI - set them by hand-editing the global `config.json`: `mcpServer.bindAddress` (string, default `'127.0.0.1'`) is the interface the HTTP server listens on - widening this beyond loopback (`0.0.0.0` for every interface) is what actually exposes the server to other machines; `mcpServer.callbackHost` (string, optional, default unset) is allowlisted alongside `bindAddress` for the DNS-rebinding-protection check (see Security below), so a real client naming that host in its request is not rejected.

Both default to today's exact loopback-only behavior. The URL every local consumer gets (`.kangentic/mcp-config.json`, per-session `mcp.json`) always stays on `127.0.0.1` regardless of `bindAddress`.

That keeps locally-spawned agents working for the default and for a **wildcard** bind, since `0.0.0.0` (and `::`) bind loopback along with every other interface. Known limitation: it does **not** hold for a bind to one specific non-loopback interface (e.g. `bindAddress: '10.0.0.5'`). That leaves loopback unbound, so every local agent gets a `127.0.0.1` URL the server is not listening on and its MCP calls fail with a connection error. Prefer a wildcard `bindAddress` plus a `callbackHost` naming the reachable address.

Widening `bindAddress` alone is not enough for an external client to actually connect: `bindAddress: '0.0.0.0'` binds every interface, but a real client's request carries a `Host` header naming the machine's actual LAN/VPN address (e.g. `10.0.0.5`), not `0.0.0.0` - so `mcpServer.callbackHost` also needs to be set to that same reachable address, or the request is rejected by DNS-rebinding protection even though the socket accepted the connection.

To point an external MCP client (a manually-run remote OpenCode server's own `opencode.json`, a second machine's Claude Desktop, etc.) at the app: read the URL and token the app already writes to `.kangentic/mcp-config.json` for that project (see Discovery above) and substitute the reachable `callbackHost` for that file's `127.0.0.1`. There is no separate delivery mechanism - The app does not push this config anywhere itself, and the port and token both change at every restart, so this is not a durable setup.

**An agent CLI installed in a WSL distro** reaches the server without either key. On WSL's default NAT network the distro's `127.0.0.1` is its own, so the session's MCP entry is a stdio server instead of the URL: `sh <session>/wsl-hooks/wsl-hook.sh mcp <url>`, the hook transport's script (`wsl_hook_transport.rs`). It writes each JSON-RPC line into the session's `wsl-hooks/requests/` folder with the token from its environment (`KANGENTIC_MCP_TOKEN`; Claude sets it in the server's `env`, Codex forwards it by name through `env_vars`, so it never travels in argv). The app's `WslHookInbox` posts each one to this server over loopback exactly as an HTTP client would (`McpRelay::relay`, `crates/main/pty/lifecycle/src/readers/wsl_mcp_relay.rs`), so the token check and the DNS-rebinding allowlist decide as for any client, and the relay posts nowhere but `/mcp/` paths on `127.0.0.1`. Messages are relayed concurrently, so a long tool call never holds up a hook's answer, and every request and answer file is deleted as soon as it is read. Measured on 0.74.0 from Ubuntu on Windows 11: 30 to 70 ms a message once the bridge is up. A listener on the WSL adapter was the alternative, rejected because Windows classes that adapter as a Public network, blocks inbound traffic there by default, and asks the user to allow the app (an administrator, on Public) the first time it listens; a dismissed prompt blocks it for good. A distro on mirrored networking shares this machine's loopback and gets the URL as a local agent does. One helper makes that choice for every adapter (`kangentic_mcp_server`, `crates/main/agent/launch/src/hooks/mcp_server.rs`) and prepares the transport folder whether or not the CLI has hooks; each adapter only writes the result in its CLI's config format. A CLI whose MCP entry is the same for every session in a folder (Goose, Kimi Code, Antigravity) runs the folder's copy of the script with no URL, and the script reads `KANGENTIC_MCP_URL`; with neither it connects and lists no tools. A session's relay starts with the session. A headless run, such as a Knowledge Graph answer that may search, has no session, so it starts its own relay on its run folder for as long as the run lasts (`start_run_mcp_relay`).

**Whether agents can reach it** is the MCP connection row's question, first in Settings > MCP Server (`crates/main/agent/core/src/server/connection_check.rs`). It posts an authenticated `initialize` to the open project's loopback URL, which also catches a server that never started (the start records that; the row shows its error), then checks from each WSL distro the project's CLI paths point into: through the stdio bridge on NAT networking, a connect to the loopback port on mirrored. The row reads Connected, or Failed with the error the check hit, and nothing more. Opening the tab skips a stopped distro, since reaching it would start it; Test connection checks it anyway. The same check runs at an agent session's first output (`McpConnectionWatch`), each place once until it answers, and the first failure in a run raises one persistent toast, "Couldn't reach the MCP server", with the same error and an Open settings button.

**Remote OpenCode sessions are not automatically wired**, and widening these settings does not change that: `opencode attach <url>` (which the app spawns in OpenCode's remote-execution mode) is a stateless HTTP client to a server that was started, and had its config fixed, independently and earlier. It has no config-push mechanism (`opencode attach --help` lists only `--dir`, `--continue`, `--session`, `--fork`, `--username`, `--password`), so env vars the app sets on the attach process are never read by the already-running server. This holds even when the target server is on the same machine.

### Permissions

Claude Code sessions the app spawns never see a permission prompt for the app's own tools, and Grok Build's do not either (`--allow "MCPTool(kangentic__*)"`). Every other agent applies its own approval rules to Kangentic's tools as to any MCP server, so it may ask before a call in its terminal. For Claude, three layers cover the axes (which mode, which project):

1. **Auto-allow injection (all projects, default / acceptEdits mode).** Whenever the MCP server is attached, the command builder appends `mcp__kangentic` to `permissions.allow` in the per-session merged `settings.json` (`.kangentic/sessions/<sessionId>/settings.json`). This is gated on the same condition as the session `mcp.json` write and is append-if-absent, so a committed project rule or a Claude "always allow" grant is not duplicated. It lives only in the regenerated per-session settings, never written back to the user's own settings files, and an explicit user `deny` of `mcp__kangentic` still wins (deny outranks allow). So the no-prompt behavior holds for every project, not just ones that committed a rule.
2. **Read-only annotations (all projects, plan mode).** Allow rules do not punch through plan mode. Plan-mode auto-approval comes from the tools' `readOnlyHint` annotations (see [Tool annotations](#tool-annotations)): read-only tools run without a prompt while planning; mutating tools still prompt, by design. While a plan is approved automatically, the plan approval hook answers a planning prompt for ANOTHER server's tool the allow rules in the project's or the user's Claude settings name, so an unattended Planning session does not stall on it ([Bridge scripts](../agents/bridge-scripts.md#plan-approval-bridgejs)). It always leaves Kangentic's own tools out, so this layer is unchanged.
3. **Auto-mode classifier allow rule (all projects, auto mode).** `--permission-mode auto` runs its OWN natural-language classifier that does not honor `permissions.allow`, so the command builder also appends a plain-language rule (`KANGENTIC_AUTO_MODE_ALLOW_RULE`) to `autoMode.allow`, seeding the array with `$defaults` when absent so the classifier's built-in rules are preserved. Without it a headless, board-driven auto-mode session (e.g. a Code Review column) could soft-deny Kangentic's own board/session tools even though they are allowed by default. Append-if-absent, per-session only, and the built-in `$defaults` stay in effect.

The committed `.claude/settings.json` `mcp__kangentic` entry remains for humans running `claude` outside Kangentic; inside Kangentic the injection makes it redundant but harmless (deduped).

## Tools on a remote host

The server runs in the app's core on this computer. An agent in a remote project (an SSH host) runs on the host, so a tool answers from the layer its fact belongs to. A fact about where the agent works (a worktree or project path, a session `cwd`, a git or process fact, a port its server listens on) is the host's value. A fact about this computer (the Browser pane, a forwarded local port, the app's logs, the app's own process metrics) is returned as it is and labeled `location: 'local'`. A path the agent passes in is a host path. The rule and the full mapping are in [Remote hosts](../../platforms/ssh-remote.md#what-an-agents-tools-report); a new or changed tool follows `.claude/rules/mcp-tool-host-values.md`.

## Security

- **Loopback bind by default** - the HTTP server binds to `127.0.0.1:0` (random port) unless a user opts into a wider `mcpServer.bindAddress` (see Network Access above). Loopback is not reachable from other machines and does not trigger a Windows Defender Firewall prompt. Not `localhost` (which can resolve to `::1` on IPv6-preferring systems) and not `0.0.0.0` unless explicitly configured.
- **Per-launch token** - every start of the core generates a fresh 32-byte random `X-Kangentic-Token`, but for a start that takes over the agents of the version before an update. A client that can only send a bearer token from its environment (Kimi Code) sends the same token as `Authorization: Bearer`. Clients without the token get `401`. Comparison is constant-time so a local timing oracle cannot byte-by-byte recover the token. This becomes the primary defense once a user widens `bindAddress`.
- **DNS rebinding protection** - the server enforces a `Host` header allowlist (`127.0.0.1`, `localhost`, `[::1]`, plus the configured `bindAddress`/`callbackHost` when set) on top of the bind.
- **Project routing via URL path** - the URL embeds the project ID (`/mcp/<projectId>`). A stale `mcp.json` for a different project cannot be reused against the current launch.
- **Caller identity via URL path** - a spawned TASK session's URL carries a third segment, `/mcp/<projectId>/<callerSessionId>`, stamped into that session's own `mcp.json` at spawn where a task's agent is started or resumed (`append_caller_session`). A Command Terminal's spawn (`command_terminals/start.rs`) stamps its session the same way, so its agent can drive its own Browser pane; it resolves to its slot, never to a task. The agent never chooses it through a tool parameter, so `kangentic_send_session_message` can refuse self-sends, track a steer chain, and attribute a sent message truthfully without trusting a caller-supplied field. This is honesty-by-default, not cryptographic attribution: the bearer token is one shared per-launch secret every spawned agent holds, and the segment is not validated against a real or connected session, so a process with the token (an agent has both it and shell access) can dial any caller id via a raw HTTP request. The guards it feeds are circuit breakers against a looping or careless agent, not a defense against a deliberately lying one. The segment is optional: a human-driven client and the per-project `.kangentic/mcp-config.json` dial the two-segment URL and are treated as unattributed callers, and the send guards never refuse them. The running-work guard does refuse an agent's delete, or its move into To Do or Done, of another task's running work from them, because it keys on the call being an agent's, not on a task ([Running-work guard](task-tools.md#running-work-guard)). An unattributed caller records `caller_session_id: null` and resets the steer-chain depth. A Command Terminal records its session id and `caller_task_id: null`, and since it names a session it is also offered `kangentic_mark_background_service` for the dev servers it starts.
- **Runaway-loop safeguard** - task creations are capped at a fixed 500 per app launch, enforced atomically by the shared `TaskCounter`. This is an internal circuit breaker against a looping agent, not a user-tunable knob; the count resets on restart.
- **Input validation** - The tools' input schemas enforce title (200 chars) and description (27500 chars for tasks, what a Windows command line can carry; 10000 chars for backlog item descriptions) limits at the protocol level, and the command handlers validate again. `kangentic_update_task` leaves the description to its handler, because a task already past the limit may keep or lose length. A backlog item created via `kangentic_create_task` shares the task 27500-char schema, so the create handler enforces the 10000 backlog cap itself and rejects an over-cap backlog description rather than truncating it.
- **Column safety** - `kangentic_create_task` defaults to the To Do column; creating in an auto_spawn column intentionally triggers agent spawn. `kangentic_move_task_to_project` follows the same rule on the destination board: landing in an auto_spawn `column` there spawns an agent.
- **Destructive operations are explicit** - `kangentic_delete_task`, `kangentic_delete_backlog_item`, `kangentic_delete_column`, `kangentic_remove_task_attachment`, `kangentic_move_task`, and `kangentic_move_task_to_project` mutate the board. Agents must invoke them by name; there is no implicit fallback. An agent's delete of another task, its move of another task into To Do or Done, and its `kangentic_run_automation` of a Move to column row aimed at To Do or Done are also refused while that task holds running work, though the owner can approve a move into To Do in the conversation ([Running-work guard](task-tools.md#running-work-guard)).
- **Column deletion never touches a task** - `kangentic_delete_column` refuses a column that still holds tasks, and refuses a role column (To Do / Done). Emptying a column is the caller's explicit, separate step; there is no `force` or bulk-move escape hatch.
- **Cross-project relocation of a started task needs the user's yes** - a session and a worktree cannot leave the source project's repo, so `kangentic_move_task_to_project` ends them. It asks first, naming what would be lost. A Done task is refused.
- **Honest mutating annotations** - mutating tools carry `readOnlyHint: false`, so the plan-mode auto-approval surface for Kangentic's own tools is exactly the read-only set. Deletes, moves, and creates always prompt while planning, even though the auto-allow injection pre-approves them in default mode, and even under automatic plan approval: the plan tool approval hook excludes `mcp__kangentic__*`.

## Build

The MCP server is part of the app's core. There is no separate server program and no child process for it.
The `kangentic_devtools_*` tools are only in a build with the `devtools` feature.

## Troubleshooting

### MCP tools not showing up

1. Check the session's MCP config: `.kangentic/sessions/<sessionId>/mcp.json` should contain a `kangentic` entry under `mcpServers` with a `type: "http"`, a `url` pointing at `http://127.0.0.1:<port>/mcp/<projectId>`, and an `X-Kangentic-Token` header.
2. Check the CLI command includes `--mcp-config` pointing to the session's `mcp.json`.
3. Check `~/.claude.json` (or the `.claude.json` inside `CLAUDE_CONFIG_DIR` when you set that): the project path should have `"kangentic"` in `enabledMcpjsonServers`.
4. Verify the server is listening: look for `the MCP server listens` in the core's log.
5. The token rotates on every launch - if you started the app after the agent was spawned, the agent's `mcp.json` still references the old token. Restart the session.

### Agent uses TodoWrite instead of kangentic_create_task

The agent may not know about the MCP tools. Ask explicitly: "Use the kangentic_create_task tool to create a task called X". Claude Code discovers the tools but may default to its built-in task system without prompting.

### Tool call returns 401

The agent is sending the wrong token. The token is new at each launch, unless an update left the agents at work. Close and respawn the session so its `mcp.json` is rewritten with the current token.

### Tool call returns 404

Either the URL path doesn't match `/mcp/<projectId>` (probably a malformed `mcp.json`), or the server is off (`mcpServer.enabled`), or the project ID is no longer registered (deleted while the agent was running). Check `kangentic_list_projects`.
