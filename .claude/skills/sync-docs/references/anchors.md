# Anchors

What the docs have to list completely, and where the code defines it. An audit counts the items in the source and in
the doc, and reports the difference. Doc paths are relative to `docs/`.

This is the only list of anchors. The `doc-auditor` agent reads it from here, so never copy it.

A Rust item has another case than its text: `PermissionMode::AcceptEdits` is `acceptEdits`. Compare the text that a message or a
file holds. `crates/shared/types` writes it beside the name.

**The original of a file** is named by the `[package.metadata.port]` of its crate, or in the file's own `//!` lines.
`node scripts/docs-bundle.mjs sources <file>` prints both. As long as `src/` is there, its list is the one to compare the Rust list with.

## Types

Files are in `crates/shared/types/src/`.

| Anchor | File | Target doc |
|--------|------|------------|
| `PermissionMode` | `permissions.rs` | settings/cascade.md (canonical, the setting and how it is found), database/session-tables.md and database/board-tables.md (the same variants as stored values, all of them in each) |
| `TaskRunMode` | `tasks.rs` | database/board-tables.md (`tasks.run_mode`) |
| `AutomationType` | `automations.rs` | architecture/automations/transition-engine.md (canonical, one heading for each), settings/cascade.md and integrations/mcp-server/automation-tools.md (the 5 stable types, the `send_command` alias and the legacy `spawn_agent`) |
| `AutomationTrigger` | `automations.rs` | architecture/automations/triggers.md |
| `AutomationRunStatus` | `automations.rs` | architecture/automations/transition-engine.md (canonical), database/board-tables.md (as stored values) |
| `ColumnAutomation`, `AutomationRun` | `automations.rs` | database/board-tables.md (`column_automations` and `automation_runs`) |
| `SessionStatus` | `sessions.rs` | architecture/sessions/state-machine.md |
| `SessionRecordStatus` | `sessions.rs` | architecture/sessions/state-machine.md (canonical), database/session-tables.md (as stored values) |
| `SuspendedBy` | `sessions.rs` | database/session-tables.md |
| `SwimlaneRole` | `swimlanes.rs` | database/board-tables.md |
| `ThemeMode` | `theme.rs` | settings/app-config.md |
| `EventType` and the activity of each | `activity.rs` | architecture/activity/event-types.md |
| `AppConfig` and its defaults | `config.rs` | settings/app-config.md (every key with its default, those of the Knowledge Graph, dictation, workflows and automations included) |
| `BoardConfig`, `BoardColumnConfig` | `board_config.rs` | settings/board-config.md |
| `KnowledgeGraphStatus`, its counts and its summaries | `knowledge_graph.rs` | architecture/ipc/session-channels.md (`knowledgeGraph:status` and `knowledgeGraph:graphSnapshot`), user-guide/knowledge-graph.md (the states of the Task summaries line), architecture/knowledge-graph.md (what the Index card and the map's Index panel add up) |
| `PopOutKind` | `pop_out.rs` | architecture/ipc/app-channels.md (Pop-out Windows) |

`ActionType` is retired. It is there for the retired tables `actions` and `swimlane_transitions` and for old `kangentic.json` files.
database/board-tables.md and settings/board-config.md say so. It is no gap in architecture/automations/transition-engine.md.

## Messages

| Anchor | File | Target doc |
|--------|------|------------|
| Every channel, and the count of each group | `crates/shared/types/src/ipc.rs` (`channels!`, a comment heads each group, but the `artifacts:` channels stand among those of `// Tasks` without one) | architecture/ipc/board-channels.md, session-channels.md and app-channels.md. Each group is in one of them |

## Database

| Anchor | File | Target doc |
|--------|------|------------|
| Tables | `crates/main/db/database/src/schema/project.sql` and `global.sql` | database/board-tables.md, session-tables.md and knowledge-graph-tables.md (a project's), database/storage-model.md (the global ones) |
| First rows | `crates/main/db/database/src/upkeep.rs` | database/storage-model.md (Default Seed Data) |
| Repairs on each open | `crates/main/db/database/src/upkeep.rs` (rows), `schema.rs` (indexes and triggers made again or dropped) | database/migrations.md |
| Handoff columns | `crates/main/db/repositories/src/handoffs.rs` | integrations/agents/handoff.md (Database Storage) |

## Settings and tools

Files are in `crates/renderer/components/settings/panel/src/settings/`.

| Anchor | File | Target doc |
|--------|------|------------|
| Tabs, with order, category and tier | `settings_tabs.rs` | user-guide/settings.md (canonical), settings/settings-panel.md (groups, tiers and what each tab holds) |
| Registered settings | `settings_registry.rs` | settings/app-config.md |
| Tools for agents | `mcp_tool_manifest.rs` | integrations/mcp-server/ (a heading for each, in the concept of its family). `cargo tools docs` checks it |

## Agents

| Anchor | File | Target doc |
|--------|------|------------|
| Methods of `AgentAdapter` and the fields of `AgentFacts` | `crates/main/agent/core/src/adapter.rs` and `adapter/facts.rs` beside it | integrations/agents/adapter-interface.md |
| Its optional members (`Feature`, and methods with a default) | the same two | integrations/agents/optional-properties.md |
| How an adapter tells activity (`ActivitySource`, `SessionParser`) | `crates/main/activity-engine/tracking/src/session_telemetry/host.rs`, chosen in `crates/main/agent/bridge/src/agents/` and `claude.rs` beside it | architecture/activity/activity-engine.md |
| Its runtime (`AgentRuntime`) | `crates/main/agent/bridge/src/runtime.rs` | integrations/agents/adapter-types.md |
| Registered agents | `crates/main/agent/core/src/registry.rs` | integrations/agents/adapter-interface.md (Supported Agents) and integrations/agents/index.md (one concept for each) |
| Permission modes and the flags of each | the agent's crate in `crates/main/agent/adapters/` | the agent's concept in integrations/agents/ (Permission Modes) |
| Models and efforts it finds | the same | integrations/agents/adapter-types.md |
| First output, exit sequence, place of the session file | the same | integrations/agents/adapter-interface.md (a table for each) |
| Cleaning of a transcript | the same, and `crates/main/agent/common/src/agent/prompt/handoff.rs` | integrations/agents/handoff.md |

## Templates

| Anchor | File | Target doc |
|--------|------|------------|
| Variables of a shortcut | `crates/renderer/utils/text/src/tasks/template_vars.rs` | settings/board-config.md (canonical, Shortcuts). user-guide/settings.md and integrations/agents/adapter-interface.md link to it |
| Variables of a task | `crates/shared/domain/src/templates/vars.rs` | architecture/automations/transition-engine.md (canonical, Template Variables), architecture/system-overview.md (the same list). `cargo tools docs` checks both |

## Services

| Anchor | File | Target doc |
|--------|------|------------|
| Automation types with fields, escaping, time limit and tries | `crates/shared/content/src/automations/manifest.rs` | architecture/automations/transition-engine.md (canonical), architecture/system-overview.md (the folders), settings/cascade.md and integrations/mcp-server/automation-tools.md (tables of the types) |
| Board services | `crates/main/boards/registry/src/boards.rs`, and `status()` of each adapter | integrations/boards.md (with stable or stub), user-guide/backlog.md (what can be imported) |
| Pull request connectors | `crates/main/pr/src/registry.rs` | integrations/pull-requests/connector-model.md (planned ones stay marked as planned) |
| Events, properties and closed lists of the usage counts | `crates/main/analytics/src/analytics/usage.rs`, `run_uptime.rs`, `event.rs` | telemetry/usage-analytics.md |
| Settings a user's counts may hold | `crates/main/analytics/src/analytics/settings_snapshot.rs` | telemetry/usage-analytics.md, and the Privacy paragraphs of user-guide/settings.md and settings/settings-panel.md. Users read there what is collected, so a gap is worse than a stale line |

## No anchor, on purpose

- **The names of the activity marks** (`crates/renderer/components/common/src/marks/data.rs`) belong to `@kangentic/branding`. A table of them in the docs would drift from the
  package. architecture/renderer/activity-marks.md holds the history and the measurements.

## What is text and not a list

A change of one of these can make a sentence wrong that no count finds. Read the doc beside the change.

| Source | What the doc tells of it |
|--------|--------------------------|
| `crates/main/transition-engine/engine/src/transition_engine.rs` and the folder beside it | How a move starts, keeps or ends an agent: architecture/automations/transition-engine.md, architecture/system-overview.md |
| `crates/main/transition-engine/engine/src/messages/injection_plan.rs`, `terminal_submit_scheduler.rs` | Which command comes first, and how it is typed: architecture/automations/command-injection.md |
| `crates/main/transition-engine/engine/src/sessions/session_lifecycle.rs`, `crates/main/pty/sessions/src/manager.rs` | architecture/sessions/, architecture/system-overview.md |
| `crates/main/pty/lifecycle/src/spawn/shell_resolver.rs` | The order shells are tried in: platforms/shells-and-paths.md |
| `crates/main/git/worktrees/src/worktree_manager.rs` | architecture/worktrees/worktree-lifecycle.md and worktree-creation.md |
| `crates/main/config/src/config/manager.rs` | What a project overrides: settings/cascade.md |
| `crates/main/activity-engine/engine/src/` | Words of a trace, thresholds and the watchdog's holds: architecture/activity/activity-engine.md and watchdog.md |
| `crates/main/retrieval/index/src/retrieval_service.rs` and the folder beside it | When summaries are asked for, what the Index card counts, how far Rebuild reaches: architecture/knowledge-graph.md, user-guide/knowledge-graph.md, architecture/ipc/session-channels.md |
| `crates/shared/content/src/retrieval/index_summary.rs` | Both views of the index add up the same way: user-guide/knowledge-graph.md, architecture/knowledge-graph.md |
| `crates/main/retrieval/embedder/src/summary/` | How many summaries at once, the waits and the retries: settings/app-config.md (`knowledgeGraph.taskSummaries`), architecture/knowledge-graph.md, user-guide/knowledge-graph.md |
| `crates/main/agent/mcp-http/src/`, `crates/main/agent/commands/src/` | integrations/mcp-server/how-it-works.md and the concept of each tool |
| `crates/main/agent/common/src/` | settings/app-config.md, integrations/agents/, platforms/shells-and-paths.md |
| `crates/main/analytics/src/analytics/`, `crates/main/error-sender/src/` | telemetry/error-reporting.md, telemetry/rust-error-reports.md |
| `crates/app/tauri*.conf.json`, `crates/app/src/tooling/package/` | platforms/packaging-and-security.md, contributing/rust-app.md |
