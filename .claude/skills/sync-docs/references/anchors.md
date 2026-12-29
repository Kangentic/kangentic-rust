# Anchors

What the docs have to list completely, and where the code defines it. An audit counts the items in the source and in
the doc, and reports the difference. Doc paths are relative to `docs/`.

## The same in Rust

The tables below name the Electron files, because the docs do. This is where the port has each one:

| Anchor | Rust |
|--------|------|
| Types, unions and defaults of `types.ts` | `crates/shared/types/src/`, one file per subject: `permissions.rs`, `tasks.rs`, `automations.rs`, `sessions.rs`, `swimlanes.rs`, `activity.rs`, `config.rs` (`AppConfig`), `board_config.rs`, `theme.rs`, `pop_out.rs`, `knowledge_graph.rs` |
| IPC channels | `crates/shared/types/src/ipc.rs`, in `channels!` |
| Tables | `crates/main/db/database/src/schema/global.sql` and `project.sql` |
| Seed data | `crates/main/db/database/src/upkeep.rs` |
| Settings tabs and registry | `crates/renderer/components/settings/panel/src/settings/settings_tabs.rs` and `settings_registry.rs` |
| Agent adapter interface | `crates/main/agent/core/src/adapter.rs` |
| Registered agents | `crates/main/agent/core/src/registry.rs` |
| Task template variables | `crates/shared/domain/src/templates/vars.rs` |
| Automation types | `crates/shared/content/src/automations/manifest.rs` |
| MCP tools | `crates/renderer/components/settings/panel/src/settings/mcp_tool_manifest.rs` and `crates/main/agent/mcp-http/src/` |
| Pull request connectors | `crates/main/pr/src/registry.rs` |
| Activity thresholds and trigger labels | `crates/main/activity-engine/engine/src/` |
| Settings a user's counts may hold | `crates/main/analytics/src/analytics/settings_snapshot.rs` |

A Rust item has the original's name in another case (`PermissionMode::AcceptEdits` is `acceptEdits`). The text a
message or a file holds is the one to compare, and `shared-types` writes it beside the name.

Anchors are enumerable source-code structures that must be exhaustively listed in docs. A mechanical audit counts items in source, counts items in docs, and reports the diff.

## Type System Anchors (src/shared/types.ts)

| Anchor | What to extract | Target doc |
|--------|----------------|------------|
| `PermissionMode` | Union variants | settings/cascade.md (canonical, the user-facing setting and its resolution order), database/session-tables.md and database/board-tables.md (the same variants again as stored column values; each must enumerate all of them) |
| `TaskRunMode` | Union variants | database/board-tables.md (`tasks.run_mode`) |
| `AutomationType` | Union variants | architecture/automations/transition-engine.md (canonical, one heading per adapter), settings/cascade.md and integrations/mcp-server/automation-tools.md (the 5 stable types plus the `send_command` alias and the legacy `spawn_agent`) |
| `AutomationTrigger` | Union variants | architecture/automations/triggers.md |
| `AutomationRunStatus` | Union variants | architecture/automations/transition-engine.md (canonical), database/board-tables.md (the same variants as stored column values) |
| `ColumnAutomation` | Interface fields | database/board-tables.md (`column_automations` table) |
| `AutomationRun` | Interface fields | database/board-tables.md (`automation_runs` table) |
| `ActionType` | Union variants | RETIRED. The engine no longer branches on it; it survives only for the retired `actions` / `swimlane_transitions` tables and legacy `kangentic.json` reads. database/board-tables.md and settings/board-config.md mark it retired; do not report it as a missing-doc gap against architecture/automations/transition-engine.md |
| `SessionStatus` | Union variants | architecture/sessions/state-machine.md |
| `SessionRecordStatus` | Union variants | architecture/sessions/state-machine.md (canonical), database/session-tables.md (the same variants again as stored column values; both must enumerate all of them) |
| `SwimlaneRole` | Union variants | database/board-tables.md |
| `SuspendedBy` | Union variants | database/session-tables.md |
| `ThemeMode` | Union variants | settings/app-config.md |
| `EventType` | Object keys | architecture/activity/event-types.md |
| `EventTypeActivity` | Mapping entries | architecture/activity/event-types.md |
| `ActivityDetectionStrategy` | Discriminated union variants | architecture/activity/activity-engine.md |
| `AdapterRuntimeStrategy` | Interface fields | integrations/agents/adapter-types.md |
| `AppConfig` / `DEFAULT_CONFIG` | Flattened dot-paths + defaults | settings/app-config.md (every key, the Knowledge Graph, dictation, workflows and automation keys included) |
| `BoardConfig` | Interface fields | settings/board-config.md |
| `BoardColumnConfig` | Interface fields | settings/board-config.md |
| `KnowledgeGraphStatus` | Interface fields | architecture/ipc/session-channels.md (`knowledgeGraph:status` row) |
| `KnowledgeGraphSummaryCounts` / `KnowledgeGraphSummaryStatus` | Interface fields | architecture/ipc/session-channels.md (`knowledgeGraph:status` and `knowledgeGraph:graphSnapshot` rows), user-guide/knowledge-graph.md (the Task summaries line's states) |
| `KnowledgeGraphIndexCounts` / `KnowledgeGraphIndexSummary` | Interface fields | architecture/ipc/session-channels.md (`knowledgeGraph:graphSnapshot` row's `index`), architecture/knowledge-graph.md (what the Index card and the map's Index panel sum) |

## IPC Anchors (src/shared/ipc-channels.ts)

| Anchor | What to extract | Target doc |
|--------|----------------|------------|
| IPC channels | All string values from `IPC` object | architecture/ipc/board-channels.md, session-channels.md and app-channels.md (per-group tables; each group lives in exactly one) |
| IPC group counts | Count per section header | the same three concepts (section headers) |

## Database Anchors (src/main/db/migrations/)

| Anchor | What to extract | Target doc |
|--------|----------------|------------|
| Table schemas | All `CREATE TABLE` columns + `ALTER TABLE ADD COLUMN` | database/board-tables.md, session-tables.md and knowledge-graph-tables.md (per-project tables), database/storage-model.md (global tables) |
| Seed data | Default swimlanes, actions, transitions | database/storage-model.md (Default Seed Data) |
| Migration list | Numbered migrations with descriptions | database/migrations.md |

## UI Anchors

| Anchor | Source file | Target doc |
|--------|-----------|------------|
| Settings tabs | `src/renderer/components/settings/settings-tabs.ts` (`SETTINGS_TABS` array) | user-guide/settings.md (canonical prose), settings/settings-panel.md (groups, tiers and what each tab holds) |
| Settings registry | `src/renderer/components/settings/settings-registry.ts` entries | settings/app-config.md |
| Pop-out surfaces | `src/shared/pop-out/pop-out.ts` (`PopOutKind`) | architecture/ipc/app-channels.md (Pop-out Windows section) |

## Agent Adapter Anchors

| Anchor | Source file(s) | Target doc |
|--------|---------------|------------|
| AgentAdapter interface methods | `src/main/agent/agent-adapter.ts` | integrations/agents/adapter-interface.md (interface table) |
| AgentAdapter required properties | `src/main/agent/agent-adapter.ts` | integrations/agents/adapter-interface.md (properties table) |
| AgentAdapter optional properties | `src/main/agent/agent-adapter.ts` | integrations/agents/optional-properties.md |
| Registered adapters list | `src/main/agent/agent-registry.ts` | integrations/agents/adapter-interface.md (supported agents table) and integrations/agents/index.md (one concept per adapter) |
| Supported agents table | `src/main/agent/adapters/*/` (one adapter per agent) | integrations/agents/adapter-interface.md (supported agents table) |
| Per-agent permission modes | `src/main/agent/adapters/claude/claude-adapter.ts`, `src/main/agent/adapters/codex/codex-adapter.ts`, `src/main/agent/adapters/gemini/gemini-adapter.ts`, `src/main/agent/adapters/aider/aider-adapter.ts` | Each adapter's concept in integrations/agents/ (its Permission Modes table) |
| Per-agent CLI flag mappings | `src/main/agent/adapters/codex/command-builder.ts`, `src/main/agent/adapters/gemini/command-builder.ts`, `src/main/agent/adapters/aider/aider-adapter.ts` | Each adapter's concept in integrations/agents/ (its Permission Modes table) |
| Per-agent capability discovery | `src/main/agent/adapters/*/capability-discovery.ts` | integrations/agents/adapter-types.md (model/effort tables) |
| First-output detection strategies | All adapter files (`detectFirstOutput` method) | integrations/agents/adapter-interface.md (first-output detection table) |
| Exit sequences | All adapter files (`getExitSequence` method) | integrations/agents/adapter-interface.md (Exit Sequences table) |
| Session history file location | All adapter files (`locateSessionHistoryFile` method) | integrations/agents/adapter-interface.md (session history file location table) |
| Per-agent transcript cleanup | `src/main/agent/handoff/transcript-cleanup.ts`, `src/main/agent/adapters/*/transcript-cleanup.ts` | integrations/agents/handoff.md (per-agent transcript cleanup section) |
| Handoff DB columns | `src/main/db/repositories/handoff-repository.ts` | integrations/agents/handoff.md (database storage table) |

## Template Anchors

| Anchor | Source file | Target doc |
|--------|-----------|------------|
| Template variables | `src/renderer/utils/template-vars.ts` | settings/board-config.md (canonical, the Shortcuts section), user-guide/settings.md and integrations/agents/adapter-interface.md (cross-reference only) |
| Task template variables (auto_command / promptTemplate) | `src/shared/templates/task-template-vars.ts` | architecture/automations/transition-engine.md (canonical, "Template Variables"), architecture/system-overview.md (the same list on purpose, because `tests/unit/task-template-vars-parity.test.ts` fails unless every chip is in both) |

## Integration Anchors

| Anchor | Source file | Target doc |
|--------|-----------|------------|
| MCP tool manifest | `src/renderer/components/settings/mcp-tool-manifest.ts` (`MCP_TOOL_MANIFEST`) | integrations/mcp-server/ (one heading per tool, in the concept for its family). Also enforced mechanically by `tests/unit/mcp-tool-list-parity.test.ts`. |
| Automation adapters | `src/shared/automations/automation-manifest.ts` (`AUTOMATION_MANIFEST`) and `src/main/automations/automation-registry.ts` | architecture/automations/transition-engine.md (canonical, one heading per type with its fields, escaping, timeout and retry), architecture/system-overview.md (the folder layout beside `pr/` and `boards/`), settings/cascade.md and integrations/mcp-server/automation-tools.md (type summary tables). Registry-to-manifest parity is enforced by `tests/unit/automation-adapter-parity.test.ts`; the DOCS side is not mechanically checked. |
| Board adapters | `src/main/boards/board-registry.ts` (registered providers) | integrations/boards.md (provider table, including each provider's stable/stub status), user-guide/backlog.md (the sources a user can import from) |
| PR adapters | `src/main/pr/pr-registry.ts` (`connectors`) | integrations/pull-requests/connector-model.md (Connector Status; keep planned-but-unimplemented providers marked as such) |
| External scripts registry | `scripts/copy-external-scripts.js` (`EXTERNAL_SCRIPTS`) | No `docs/` target by design. Enforced by `tests/unit/external-scripts-parity.test.ts` and `.claude/rules/external-scripts-parity.md`; listed here so an auditor does not report it as a missing-doc gap. |

## Deliberately Not Anchored

Enumerable structures that intentionally have no `docs/` target, so an auditor does not report
them as a missing-doc gap:

| Structure | Source | Why it is not a docs anchor |
|-----------|--------|------------------------------|
| Activity marks (`ACTIVITY_MARK_NAMES`) | `src/renderer/components/ActivityMark.tsx` | The eleven names are owned upstream in `@kangentic/branding`, so no `docs/` file enumerates them and a table of them would drift from the package. `architecture/renderer/activity-marks.md` exists but records design history and measurements, deliberately not the name list; the contract is `.claude/rules/activity-marks.md` and the geometry is pinned by `tests/unit/activity-mark.test.ts`. Do not report the missing name table as a gap. |

## Anchor sources, and why each is one

This is the **canonical anchor source list**. The `doc-auditor` agent reads it from here. Never copy it.

Each entry has a one-line rationale so future edits know what the entry was protecting. Do not remove an entry without checking that its rationale no longer applies.

**Single-file anchors:**

- `src/shared/types.ts`
  WHY: union types, interfaces, and config defaults (PermissionMode, ActionType, SessionStatus, AppConfig, BoardConfig, EventType, etc.) are enumerated across settings/, database/, architecture/sessions/state-machine.md, architecture/automations/, integrations/agents/adapter-types.md, and architecture/activity/ (see the Type System Anchors table for which concept holds which).

- `src/shared/ipc-channels.ts`
  WHY: every IPC channel string is enumerated by group in architecture/ipc/ (per-group tables, group counts in section headers).

- `src/renderer/utils/template-vars.ts`
  WHY: the Shortcut template variable list is mirrored in settings/board-config.md (canonical) and cross-referenced in user-guide/settings.md and integrations/agents/adapter-interface.md.

- `src/shared/templates/task-template-vars.ts`
  WHY: the template-variable catalog every automation field, the per-task auto_command, and the legacy spawn_agent promptTemplate read (28 names: task_xml, workflow_xml, title, description, taskId, taskNumber, projectPath, projectName, worktreePath, branchName, baseBranch, prUrl, prNumber, prState, issueKey, issueUrl, labels, attachments, artifacts, design_guide, port, plus the 5 automation-only names column, fromColumn, toColumn, trigger, agentReply, plus the 2 workflow-agent-only names columns and brief_xml) is tabulated in architecture/automations/transition-engine.md "Template Variables" and cross-referenced in architecture/system-overview.md. Each entry's `contexts` decides where it is offered, and `availability` flags the ones that are usually empty; the table's PROSE (the keyword count, which context uses which interpolator) is not mechanically checked and is where this anchor has drifted before. Mechanically enforced by tests/unit/task-template-vars-parity.test.ts; see .claude/rules/task-template-vars-parity.md. Distinct from src/renderer/utils/template-vars.ts (the unrelated Shortcut command system). integrations/agents/adapter-interface.md's "Prompt Templates" section names only a few keywords (task_xml, workflow_xml, title, description, attachments) and links to transition-engine.md for the rest, so it needs a hand check only when one of those is renamed.

- `src/shared/automations/automation-manifest.ts`
  WHY: each automation type declares itself once here (label, icon, `status`, `needs`, fields with their per-field `escape`, `timeoutMs`, `retry`), and architecture/automations/transition-engine.md tabulates all of it. Also holds `RETIRED_ACTION_TYPES`, `EXIT_GROUP_BUDGET_MS` and `DEFAULT_SCRIPT_TIMEOUT_MINUTES`, each of which is quoted as a number in the docs. Registry-to-manifest parity is mechanical (`tests/unit/automation-adapter-parity.test.ts`); the docs side is not, so an added type or a changed budget needs a hand pass. See .claude/rules/automation-adapters.md.

- `src/main/agent/agent-adapter.ts`
  WHY: AgentAdapter interface methods (discoverCapabilities, getInjectionSequence, getSubmissionVerifier, summarize, answerFromContext, openAnswerSession, locateSessionHistoryFile, getExitSequence, detectFirstOutput) are tabulated in integrations/agents/adapter-interface.md and integrations/agents/optional-properties.md. Catches drift that types.ts re-exports miss.

- `src/main/agent/agent-registry.ts`
  WHY: canonical list of registered adapters; adding/removing an adapter is a docs-affecting event for integrations/agents/adapter-interface.md's "Supported Agents" table, and for a concept of its own in integrations/agents/ (listed in that folder's index.md).

- `src/main/agent/mcp-http-server.ts`
  WHY: MCP server entry point and tool registration; backs integrations/mcp-server/how-it-works.md's components table.

- `src/main/db/repositories/handoff-repository.ts`
  WHY: handoff DB column list is tabulated in integrations/agents/handoff.md "Database Storage" table.

- `src/main/transition-engine/transition-engine.ts`
  WHY: spawn/transition/handoff state machine is described in architecture/automations/transition-engine.md and architecture/system-overview.md. Action types and transition flow are enumerated here.

- `src/main/transition-engine/injection-plan.ts`
  WHY: command-injection precedence rules (per-task model/effort overrides, swimlane defaults) are described in architecture/automations/command-injection.md and architecture/system-overview.md.

- `src/main/transition-engine/terminal-submit-scheduler.ts`
  WHY: keystroke submission lifecycle wrapper enumerated in architecture/automations/command-injection.md's delivery ladder and its `'paste'` vs `'command-injection'` table.

- `src/main/transition-engine/session-lifecycle.ts`
  WHY: session state transitions enumerated in architecture/sessions/state-machine.md.

- `src/main/pty/session-manager.ts`
  WHY: session lifecycle states, events, and shell adaptations are enumerated in architecture/sessions/, architecture/system-overview.md and platforms/shells-and-paths.md.

- `src/main/pty/spawn/shell-resolver.ts`
  WHY: per-platform shell detection order is enumerated in platforms/shells-and-paths.md.

- `src/main/git/worktree-manager.ts`
  WHY: worktree lifecycle (create, cleanup, slug generation) is described in architecture/worktrees/worktree-lifecycle.md and worktree-creation.md.

- `src/main/config/config-manager.ts`
  WHY: config load/save/merge logic backs settings/cascade.md.

- `src/main/agent/event-bridge.js`
  WHY: hook → JSONL → store pipeline backs architecture/activity/activity-engine.md and event-types.md.

- `src/main/activity-engine/engine/shapes.ts`
  WHY: the TransitionTrigger label vocabulary and ActivityEngineOptions default thresholds are enumerated in architecture/activity/activity-engine.md ("Reading a transition trace", "Configuration").

- `src/main/activity-engine/engine/watchdog.ts`
  WHY: the five watchdog holds (predicates, thresholds, anchors) are enumerated in architecture/activity/watchdog.md.

- `src/renderer/components/settings/settings-tabs.ts`
  WHY: settings tab order, category/tier grouping, separator position, and visibility rules are mirrored in user-guide/settings.md and settings/settings-panel.md. This is the file that DECLARES `SETTINGS_TABS`; `AppSettingsPanel.tsx` only imports it, so anchoring on the panel misses a tab added or reordered here.

- `src/renderer/components/settings/settings-registry.ts`
  WHY: settings registry entries and their defaults are enumerated in settings/app-config.md.

- `src/main/retrieval/retrieval-service.ts`
  WHY: when task summary passes are asked for (project open, board change, the once-a-launch ask of every project, a settings change that resolves a writer, Rebuild), what the Settings Index card counts (every indexed project), and Rebuild's reach are described in architecture/knowledge-graph.md, user-guide/knowledge-graph.md's Index card paragraphs, and architecture/ipc/session-channels.md's `knowledgeGraph:status` and `knowledgeGraph:rebuildIndex` rows. None of those are enumerable, so this is a prose check: the open-project wording survived a change to all projects once before.

- `src/shared/retrieval/index-summary.ts`
  WHY: one fold and one set of line rules for both Index views, the Settings card and the map's Index panel (`sumIndexCounts` and the panel's `sumIndex`, `summaryStatusOf`, `sourceStatusOf`, and `isIndexedProject`, the set "All projects" means). user-guide/knowledge-graph.md and architecture/knowledge-graph.md say what each view counts and that the two read the same; a change here changes both.

- `electron-builder.yml`
  WHY: native deps allowlist, asarUnpack, signing, and packaging targets are described in platforms/packaging-and-security.md and contributing/developer-guide.md.

- `package.json`
  WHY: version, native deps, build scripts surface in contributing/developer-guide.md.

**Glob anchors** (any file in the directory tree):

- `src/main/db/migrations/**`
  WHY: every CREATE TABLE column, ALTER TABLE, and seed data block is enumerated in the database/ table concepts and database/migrations.md. Glob covers global-schema.ts, project-schema.ts, default-data.ts, spawn-agent-config-migration.ts, and any future migration file. (Note: `src/main/db/migrations.ts` is a 2-line re-export shim - do not rely on it.)

- `src/main/agent/adapters/**`
  WHY: per-adapter capability declarations (claude-adapter.ts, codex-adapter.ts, etc.), command-builders, capability-discovery.ts, detectors, hook-managers, trust-managers, transcript-cleanup.ts all drive the per-adapter concepts in integrations/agents/, integrations/agents/session-history.md, architecture/automations/command-injection-support-matrix.md, and integrations/agents/handoff.md. Glob covers all 16 adapters and all their internal files.

- `src/main/agent/handoff/**`
  WHY: handoff (session-history-reference.ts, transcript-cleanup.ts) backs integrations/agents/handoff.md. Small directory; safe to glob.

- `src/main/agent/shared/**`
  WHY: shared agent helpers (cli-print.ts, cli-answer.ts, auto-name.ts, prompt-xml.ts, agent-detector.ts, bridge-utils.ts, hook-utils.ts, exec-version.ts) back multiple concepts (settings/app-config.md, the integrations/agents/ concepts, platforms/shells-and-paths.md). Small directory; safe to glob.

- `src/main/agent/mcp-http/**`
  WHY: MCP tool registrations (task-tools.ts, session-tools.ts, search-tools.ts, project-tools.ts, diagnostics-tools.ts, browser-tools.ts) are enumerated in the integrations/mcp-server/ concepts. Adding a new tool is a docs-affecting event. The settings panel renders the same tools from `src/renderer/components/settings/mcp-tool-manifest.ts` (`MCP_TOOL_MANIFEST`); `tests/unit/mcp-tool-list-parity.test.ts` asserts every registered tool is in the manifest and has a heading in one of those concepts (see `.claude/rules/mcp-tool-list-parity.md`).

- `src/main/agent/commands/**`
  WHY: MCP command implementations (column-resolver.ts, handoff-commands.ts, task-commands.ts, backlog-commands.ts, search-commands.ts, etc.) are cited in integrations/mcp-server/how-it-works.md's components table and the tool concepts. Adding or renaming a command file is a docs-affecting event. Small directory; safe to glob.

- `src/main/ipc/handlers/**`
  WHY: handler files register IPC channels, emit event payloads, and define handler-level behavior. A new handler that registers a channel without changing ipc-channels.ts (e.g., event-only ipcMain.on) would slip through the channel-constants anchor. The glob avoids list-rot as handlers are added.

- `src/main/retrieval/summary/**`
  WHY: the summary scheduler and pass (one pass at a time, three calls of ten, the gap, the app-wide backoff after a failed agent call, the per-project one after a failed read, the one-task-per-call retry of a reply with no usable label, the reply-gap log line) are described in settings/app-config.md's `knowledgeGraph.taskSummaries` row, architecture/knowledge-graph.md, and user-guide/knowledge-graph.md's Task summaries paragraph, with their numbers. Small directory; safe to glob.

- `src/main/analytics/**`
  WHY: telemetry/usage-analytics.md tabulates every event name, every property, and the closed vocabularies behind them (usage.ts's ANALYTICS_FEATURES and ONBOARDING_MILESTONES, settings-snapshot.ts's SETTINGS_SNAPSHOT_ALLOWLIST, run-uptime.ts's exit kinds and uptime buckets), and telemetry/error-reporting.md the Sentry side. An added event or a renamed property is a docs-affecting event with no other mechanical check. The allowlist in particular is a privacy control the doc enumerates for users, so drift there is worse than stale: user-guide/settings.md's and settings/settings-panel.md's Privacy paragraphs describe the same collection.
