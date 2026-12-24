//! `session-tools.ts`: what the sessions of a task did, the backlog, a task's ports, and read-only SQL.

use std::sync::Arc;

use kangentic_mcp_server::schema::{SchemaExt, array, number, object, one_of, string};
use kangentic_mcp_server::{Access, Definition};
use kangentic_shared_types::ValueLocation;

use crate::context::CallFacts;
use crate::forward::{Forward, project_selector};
use crate::handler_helpers::{Annotate, append_notice_line};
use crate::js::pick;
use crate::label_priority_schema::{PRIORITY_GUIDE, label_entry, label_entry_guide, priority};
use crate::project_resolver::RequestResolver;
use crate::toolbox::Toolbox;

const READ_AGENT_PARAMETER: &str = "Which of the task's agents to read. \"task\" (default) is its own agent. \"design\" is its Design \
    agent, which draws its designs and is not in kangentic_list_sessions; leave taskId out to mean your \
    own task's.";

/// `caller_task_id` is the task whose agent calls. The tools that read an agent's work or reserve ports use
/// it when a call names no task.
pub fn register(tools: &mut Toolbox, resolver: &Arc<RequestResolver>, caller_task_id: Option<&str>) {
    let caller = CallFacts {
        task_id: caller_task_id.map(str::to_owned),
        ..CallFacts::default()
    };
    let label_guide = label_entry_guide();
    tools.forward(
        resolver,
        Definition::new("kangentic_list_sessions")
            .description(
                "List all session records for a task with metadata: start/end times, exit codes, \
                suspension reasons, cost, token counts, and duration. Use this to see how many sessions a \
                task went through and their lifecycle details. Each record includes the Kangentic session \
                id, agentSessionId, cwd, sessionType, and eventsJsonlPath. Pass `project` to list sessions \
                from a different project.",
            )
            .arguments(
                object()
                    .field(
                        "taskId",
                        string().describe("Task ID (numeric display ID like \"42\" or full UUID)."),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Forward::to("list_sessions", "Failed to list sessions").pass(["taskId"]),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_get_session_history")
            .description(
                "Read the agent's native session history file for a task. Returns the raw file content \
                (Claude JSONL conversation, Codex rollout JSONL, or Gemini chat JSON) from the most recent \
                session. Use this to understand what the agent did, what decisions were made, and the full \
                conversation history. Large files are truncated to the most recent portion. Pass `project` \
                to read a session history from a different project.",
            )
            .arguments(
                object()
                    .field(
                        "taskId",
                        string().describe("Task ID (numeric display ID like \"42\" or full UUID)."),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Forward::to("get_session_history", "Failed to get session history")
            .pass(["taskId"])
            .replies_with_message_or("No session history available."),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_list_backlog")
            .description(
                "List items in the backlog staging area. The backlog holds work items before they are \
                moved to the board. Items have priority levels and labels for organization. Pass `project` \
                to list a different project's backlog.",
            )
            .arguments(
                object()
                    .field(
                        "priority",
                        priority()
                            .optional()
                            .describe(format!("Filter by priority level. {PRIORITY_GUIDE}")),
                    )
                    .field(
                        "query",
                        string().optional().describe(
                            "Search keyword to filter items by title, description, or labels \
                            (case-insensitive).",
                        ),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Forward::to("list_backlog", "Failed to list backlog").or_null(["priority", "query"]),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_promote_backlog")
            .description(
                "Move one or more backlog tasks to the board, creating tasks in the specified column. \
                Moved items are removed from the backlog. Find item IDs with kangentic_list_backlog or \
                kangentic_search_tasks (with `scope: \"backlog\"`). Pass `project` to promote items in a \
                different project.",
            )
            .arguments(
                object()
                    .field(
                        "itemIds",
                        array(string()).describe("Backlog task IDs to move to the board."),
                    )
                    .field(
                        "column",
                        string()
                            .optional()
                            .describe("Target column name. Defaults to the To Do column."),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("promote_backlog", "Failed to move backlog tasks")
            .pass(["itemIds"])
            .or_null(["column"]),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_update_backlog_item")
            .description(
                "Update a backlog item's title, description, priority, labels, or attachments. Only the \
                fields you provide are changed; omitted fields are left as-is. Note that `labels` is a \
                full replacement (not additive) - pass the complete new label set; `attachments` is \
                additive - existing attachments are kept. Find item IDs with kangentic_list_backlog or \
                kangentic_search_tasks (with `scope: \"backlog\"`). Pass `project` to update a backlog \
                item in a different project.",
            )
            .arguments(
                object()
                    .field(
                        "itemId",
                        string().describe(
                            "Backlog item UUID (from kangentic_list_backlog or kangentic_search_tasks).",
                        ),
                    )
                    .field(
                        "title",
                        string()
                            .max(200)
                            .optional()
                            .describe("New title (max 200 characters)."),
                    )
                    .field(
                        "description",
                        string()
                            .max(10_000)
                            .optional()
                            .describe("New description (max 10,000 characters)."),
                    )
                    .field(
                        "priority",
                        priority()
                            .optional()
                            .describe(format!("New priority level. {PRIORITY_GUIDE}")),
                    )
                    .field(
                        "labels",
                        array(label_entry())
                            .optional()
                            .describe(format!("Full replacement label set. {label_guide}")),
                    )
                    .field(
                        "attachments",
                        array(
                            object()
                                .field(
                                    "filePath",
                                    string().describe("Absolute path to the file to attach"),
                                )
                                .field(
                                    "filename",
                                    string().optional().describe("Override display filename"),
                                ),
                        )
                        .optional()
                        .describe(
                            "File attachments to ADD to the backlog item. This is additive - existing \
                            attachments are kept, not replaced. Each entry needs `filePath` (absolute) \
                            and may override the display `filename`. Use \
                            kangentic_remove_task_attachment to remove one.",
                        ),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("update_backlog_item", "Failed to update backlog item")
            .pass(["itemId"])
            .or_null(["title", "description", "priority", "labels", "attachments"]),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_delete_backlog_item")
            .description(
                "Permanently delete a backlog item and all of its attachments. This cannot be undone. Find \
                item IDs with kangentic_list_backlog or kangentic_search_tasks (with `scope: \
                \"backlog\"`). Pass `project` to delete a backlog item in a different project.",
            )
            .arguments(
                object()
                    .field("itemId", string().describe("Backlog item UUID to delete."))
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("delete_backlog_item", "Failed to delete backlog item").pass(["itemId"]),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_get_handoff_context")
            .description(
                "Get the most recent handoff record for a task. Returns metadata about the cross-agent \
                handoff: which agent handed off to which, when, and the path to the prior agent's native \
                session history file. Use kangentic_get_session_history to read the actual session \
                content. Pass `project` to read handoff context from a different project.",
            )
            .arguments(
                object()
                    .field(
                        "taskId",
                        string().describe("Task ID (numeric display ID like \"42\" or full UUID)."),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Forward::to("get_handoff_context", "Failed to get handoff context").or_null(["taskId"]),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_get_transcript")
            .description(
                "Inspect what the agent on another task (or another project) said - \"check the response \
                from Task #25\" or \"read the full transcript from Task #30\". Resolves the task's latest \
                session by default. format=\"structured\" (default): the parsed conversation (user \
                prompts, assistant text, tool calls and results) as clean markdown from the agent's native \
                session history (Claude, Droid, Codex, Gemini, Qwen, Kimi, OpenCode, Grok, Antigravity, \
                Cursor, Aider; agents without a parser, e.g. Copilot, report that structured is \
                unsupported and to use raw). Shape it with: view (\"full\" default, \"responses\" = \
                assistant text only, \"result\" = the final answer); tail (last N entries / most recent \
                messages); search (keep only entries containing a term). Output is capped (~50k chars) and \
                keeps the most recent entries when long - raise maxChars for the full dump. \
                format=\"raw\": the verbatim ANSI-stripped PTY scrollback (also capped). taskId accepts \
                the board's #N display id; find it with kangentic_find_task or kangentic_search_tasks. \
                Pass `project` to read a transcript from a different project.",
            )
            .arguments(
                object()
                    .field(
                        "taskId",
                        string().optional().describe(
                            "Task ID (numeric display ID like \"42\" or full UUID). Returns the \
                            transcript from the most recent session for this task (see sessionIndex \
                            for older ones).",
                        ),
                    )
                    .field(
                        "sessionId",
                        string().optional().describe(
                            "Session UUID for a specific session. Use kangentic_list_sessions to find \
                            session IDs.",
                        ),
                    )
                    .field(
                        "agent",
                        one_of(["task", "design"])
                            .optional()
                            .describe(READ_AGENT_PARAMETER),
                    )
                    .field(
                        "workflow",
                        string().optional().describe(
                            "A workflow's id or exact title: read that workflow's own agent's \
                            conversation (structured only). Use instead of taskId and sessionId.",
                        ),
                    )
                    .field(
                        "sessionIndex",
                        priority().optional().describe(
                            "When taskId is given, which session to pick: 0 = newest (default), 1 = \
                            previous, etc. Sessions are ordered started_at DESC.",
                        ),
                    )
                    .field(
                        "format",
                        one_of(["structured", "raw"]).optional().describe(
                            "\"structured\" (default) = parsed conversation as markdown from native \
                            session history; \"raw\" = verbatim ANSI-stripped terminal scrollback.",
                        ),
                    )
                    .field(
                        "view",
                        one_of(["full", "responses", "result"]).optional().describe(
                            "Structured only. \"full\" (default) = whole conversation; \"responses\" = \
                            assistant text turns only (no tool calls/results/thinking); \"result\" = \
                            just the final assistant text (the Agent SDK ResultMessage.result). \
                            Ignored for raw.",
                        ),
                    )
                    .field(
                        "tail",
                        number().int().min(1).max(2000).optional().describe(
                            "Structured only. Return just the last N transcript entries (most recent \
                            messages). Hard cap 2000. Ignored for view=\"result\" and for raw.",
                        ),
                    )
                    .field(
                        "search",
                        string().optional().describe(
                            "Structured only. Case-insensitive substring; return only entries whose \
                            content (incl. inlined tool results) contains it. Ignored for raw.",
                        ),
                    )
                    .field(
                        "aroundUuid",
                        string().optional().describe(
                            "Structured only. Center the returned entries on the turn with this uuid \
                            (the turnUuid from a kangentic_search conversation hit). Returns that turn \
                            plus `context` turns either side - the precise citation-first fetch. \
                            Ignored for raw.",
                        ),
                    )
                    .field(
                        "context",
                        number().int().min(0).max(50).optional().describe(
                            "Structured only. Turns to include either side of `aroundUuid` (default \
                            3). Ignored without aroundUuid.",
                        ),
                    )
                    .field(
                        "maxChars",
                        number().int().min(1000).max(500_000).optional().describe(
                            "Override the default ~50k-char output cap (hard ceiling 500000). Use to \
                            pull a long transcript in full. Applies to structured and raw.",
                        ),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Forward::to("get_transcript", "Failed to get transcript")
            .or_null([
                "taskId",
                "sessionId",
                "agent",
                "workflow",
                "sessionIndex",
                "format",
            ])
            .or_null(["view", "tail", "search", "aroundUuid", "context", "maxChars"])
            .by(&caller),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_get_session_files")
            .description(
                "Get the absolute paths to every per-session file: events.jsonl (activity log), \
                status.json (usage/metrics), settings.json, commands.jsonl (MCP queue), mcp.json, \
                responses/ dir, and the agent's native session history file (Claude JSONL, Codex JSONL, or \
                Gemini JSON). Session directories are keyed by Kangentic PTY session id under \
                .kangentic/sessions/<id>/. Each file entry includes an \"exists\" flag. Provide either \
                taskId or sessionId. Pass `project` to inspect session files from a different project.",
            )
            .arguments(
                object()
                    .field(
                        "taskId",
                        string().optional().describe(
                            "Task ID (numeric display ID like \"42\" or full UUID). Picks the latest \
                            session for the task by default.",
                        ),
                    )
                    .field(
                        "sessionId",
                        string().optional().describe(
                            "Kangentic session UUID (the sessions.id column). Use \
                            kangentic_list_sessions to find session ids.",
                        ),
                    )
                    .field(
                        "agent",
                        one_of(["task", "design"])
                            .optional()
                            .describe(READ_AGENT_PARAMETER),
                    )
                    .field(
                        "sessionIndex",
                        priority().optional().describe(
                            "When taskId is given, which session to pick: 0 = newest (default), 1 = \
                            previous, etc. Sessions are ordered started_at DESC.",
                        ),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Forward::to("get_session_files", "Failed to get session files")
            .pass(["taskId", "sessionId", "agent", "sessionIndex"])
            .by(&caller)
            .replies_with_data(),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_get_session_events")
            .description(
                "Read parsed events from a session's events.jsonl activity log without needing to locate \
                or open the file yourself. Each line is a JSON event emitted by the Claude Code hook \
                bridge (PreToolUse, PostToolUse, Stop, Notification, etc.). Use this for idle-detection \
                debugging, tracing tool usage, or replaying what an agent did. Filters: tail (last N \
                matching events, default 200, max 2000), since (epoch ms - drop events older than this), \
                eventTypes (only return events whose hook_event_name/type is in this list). Files over 1MB \
                are read as a bounded tail window (the last 1MB): the response sets truncated: true and \
                totalBytes, the since/eventTypes filters apply within the scanned window, and a huge file \
                may therefore return fewer than tail matches. Provide either taskId or sessionId. Pass \
                `project` to read events from a different project.",
            )
            .arguments(
                object()
                    .field(
                        "taskId",
                        string().optional().describe(
                            "Task ID (numeric display ID or UUID). Picks the latest session by default.",
                        ),
                    )
                    .field(
                        "sessionId",
                        string()
                            .optional()
                            .describe("Kangentic session UUID (sessions.id column)."),
                    )
                    .field(
                        "agent",
                        one_of(["task", "design"])
                            .optional()
                            .describe(READ_AGENT_PARAMETER),
                    )
                    .field(
                        "sessionIndex",
                        priority()
                            .optional()
                            .describe("When taskId is given, which session to pick: 0 = newest (default)."),
                    )
                    .field(
                        "tail",
                        number()
                            .int()
                            .min(1)
                            .max(2000)
                            .optional()
                            .describe("Return the last N matching events. Default 200, hard cap 2000."),
                    )
                    .field(
                        "since",
                        number()
                            .int()
                            .optional()
                            .describe("Epoch milliseconds. Only return events with timestamp >= since."),
                    )
                    .field(
                        "eventTypes",
                        array(string()).optional().describe(
                            "Only return events whose hook_event_name or type matches one of these \
                            (e.g. [\"PreToolUse\", \"Stop\", \"Notification\"]).",
                        ),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Forward::to("get_session_events", "Failed to get session events")
            .pass([
                "taskId",
                "sessionId",
                "agent",
                "sessionIndex",
                "tail",
                "since",
                "eventTypes",
            ])
            .by(&caller)
            .replies_with_data(),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_get_activity_intervals")
            .description(
                "Read the durable activity-disposition history for a task, its Design agent (agent: \
                \"design\"), or a session: every span the agent spent 'active' (working on its own) or \
                'idle' (needing the user - covering both the idle and permission states) since Kangentic \
                started tracking it. Unlike the live board indicator, this SURVIVES app restarts and \
                session end - it is written the moment the activity engine commits a transition, \
                independent of the in-memory engine state and of events.jsonl (which records raw hook \
                events, not committed transitions, and is not reliably retained). Use this to answer \"how \
                long has this task been waiting on me\" or \"how much of this session was the agent \
                actually working vs blocked on approval/input\". Returns the raw interval rows (each with \
                disposition, state, previousState, enterTrigger, exitTrigger, startedMs, startedAt, \
                endedMs, endedAt, durationMs - the `At` fields are UTC ISO 8601 mirrors of the `Ms` epoch \
                fields, stored so you do not have to convert), a `totals` rollup summing durationMs by \
                disposition across CLOSED intervals only, and `openIntervals` - any interval still in \
                progress (durationMs is null until it closes), with startedAt and a `liveElapsedMs` \
                computed at read time so a still-parked task is not silently excluded from an elapsed-time \
                question. Provide either taskId (every session the task has ever accumulated, since a \
                resume creates a new session row) or sessionId (one session only). Pass `project` to read \
                from a different project.",
            )
            .arguments(
                object()
                    .field(
                        "taskId",
                        string().optional().describe(
                            "Task ID (numeric display ID or UUID). Returns intervals across every \
                            session the task has ever had.",
                        ),
                    )
                    .field(
                        "sessionId",
                        string().optional().describe(
                            "Kangentic session UUID (sessions.id column). Returns intervals for that \
                            session only.",
                        ),
                    )
                    .field(
                        "agent",
                        one_of(["task", "design"])
                            .optional()
                            .describe(READ_AGENT_PARAMETER),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Forward::to("get_activity_intervals", "Failed to get activity intervals")
            .pass(["taskId", "sessionId", "agent"])
            .by(&caller)
            .replies_with_data(),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_reserve_dev_ports")
            .description(
                "Reserve free TCP ports before you start a dev server, so two agents working at the same \
                time never bind the same one. Kangentic does NOT decide what your ports should be - your \
                project already does, in angular.json, a vite config, a compose file - so nothing is \
                reserved until you ask. What Kangentic can do that your project cannot is see every task \
                and every project on this machine at once. Ask ONLY when your configured port might \
                already be taken (several tasks in one column run concurrently, and they all default to \
                the same port). Request every port you are about to bind in ONE call: a project needing an \
                API and a frontend asks for 2, because asking twice leaves a window where another task \
                takes the second. Each returned port has been probed as genuinely free, not merely \
                unclaimed, and on a remote project it is free on both the host and the user's computer. \
                Fewer ports than requested means the range ran out - fall back to your project's own \
                configured ports for the rest. Ports stay reserved for the task until it is deleted, so a \
                restart reuses the same ones.",
            )
            .arguments(
                object()
                    .field(
                        "taskId",
                        string().optional().describe(
                            "The task reserving the ports (numeric display ID or UUID). Defaults to \
                            your own task.",
                        ),
                    )
                    .field(
                        "count",
                        number().int().min(1).max(10).optional().describe(
                            "How many ports you are about to bind. Default 1. Ask for all of them at \
                            once.",
                        ),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("reserve_dev_ports", "Failed to reserve dev ports")
            .pass(["taskId", "count"])
            .by(&caller),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_check_dev_ports")
            .description(
                "Report what Kangentic has reserved for a task AND whether anything is actually listening \
                on those ports right now. Every port is probed, so this also answers the case the \
                reservation ledger cannot: a dev server started outside Kangentic, on a port Kangentic \
                never handed out. Pass `ports` to ask about specific numbers - your project's own \
                configured 4200 or 3000, say - and each comes back as reserved-by-you, \
                reserved-by-another-task, in-use-outside-Kangentic, or free. On a remote project a server \
                is judged on the host, and `listening` is `{ local, host }`. Use it to recover ports you \
                were given earlier in a session (after a resume, or before restarting a server) instead of \
                reserving again, and to check a port before binding it. Reserves nothing.",
            )
            .arguments(
                object()
                    .field(
                        "taskId",
                        string()
                            .optional()
                            .describe("Task ID (numeric display ID or UUID). Defaults to your own task."),
                    )
                    .field(
                        "ports",
                        array(number().int().min(1).max(65_535))
                            .max(20)
                            .optional()
                            .describe(
                                "Extra ports to check alongside this task's own reservations, for example \
                                the ports your project config pins. Each is probed, so ask about the ones \
                                you are about to bind.",
                            ),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Forward::to("check_dev_ports", "Failed to check dev ports")
            .pass(["taskId", "ports"])
            .by(&caller),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_switch_account")
            .description(
                "Move YOUR OWN task session to another of the user's accounts for this agent, as Settings \
                > Accounts lists them (for example one whose plan or claude.ai connectors this work \
                needs). Use this instead of suggesting /login: a /login replaces the login of the folder \
                this session runs in, for every session there. Name the account by its email. The call \
                answers at once; end your turn after it, and when the turn ends Kangentic restarts this \
                session on that account and resumes this conversation. A refusal lists the accounts that \
                can run.",
            )
            .arguments(object().field(
                "account",
                string().describe("The account to switch to: its email as Settings > Accounts lists it."),
            ))
            .access(Access::Mutating),
        Forward::to("switch_account", "Could not switch accounts")
            .pass(["account"])
            .by(&caller),
    );
    tools.add_in_project(
        resolver,
        Definition::new("kangentic_query_db")
            .description(
                "Run a read-only SQL query against the current project database. Only SELECT, PRAGMA, and \
                WITH (CTE) statements are allowed. Returns up to 100 rows as a markdown table. Useful for \
                debugging, inspecting internal state, and answering questions about sessions, tasks, \
                transcripts, handoffs, and other project data. Key tables: tasks, swimlanes, sessions, \
                session_transcript_chunks, handoffs, actions, swimlane_transitions, backlog_items. tasks \
                columns: id (uuid), display_id (numeric, the \"#N\" shown in UI), title, description, \
                swimlane_id, position, agent, session_id, worktree_path, branch_name (NOT \"branch\"), \
                pr_number, pr_url, base_branch, use_worktree, labels (JSON array), priority, archived_at, \
                created_at, updated_at. sessions columns: id (PTY/Kangentic session UUID, drives the \
                .kangentic/sessions/<id>/ directory name), task_id, session_type (e.g. \"claude\", \
                \"codex\"), agent_session_id (the agent CLI resume id - NOT named \"claude_session_id\"), \
                command, cwd, permission_mode, prompt, status (running/suspended/exited/queued), \
                exit_code, started_at, suspended_at, exited_at, suspended_by, isolated_swimlane_id, \
                start_head_sha, plus metrics: total_cost_usd, total_input_tokens, total_output_tokens, \
                model_id, model_display_name, total_duration_ms, tool_call_count, lines_added, \
                lines_removed, files_changed. Each session row is one run of an agent conversation, and a \
                resume adds a row: total_cost_usd and total_duration_ms are cumulative for the whole \
                conversation as of that run, so take the latest row of a conversation (same \
                agent_session_id), never a SUM across its rows; kangentic_list_sessions reports the share \
                of each row. A long value is cut in a result of several rows; select one row to read it \
                whole. To read on-disk session files, prefer kangentic_get_session_files / \
                kangentic_get_session_events instead of constructing paths manually. Use PRAGMA \
                table_info(<table>) to discover columns of any other table. Pass `project` to query a \
                different project's DB.",
            )
            .arguments(
                object()
                    .field(
                        "sql",
                        string()
                            .describe(
                                "SQL query to execute. Must be a SELECT, PRAGMA, or WITH statement. \
                                Examples: \"SELECT session_id, COUNT(*), SUM(chars) FROM \
                                session_transcript_chunks GROUP BY session_id\", \"SELECT name, sql FROM \
                                sqlite_master WHERE type='table'\", \"PRAGMA table_info(sessions)\"",
                            ),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Annotate::OtherProjects,
        |call, project| async move {
            let sql = pick(&call.arguments, &["sql"]);
            let result = project
                .call("query_db", sql, CallFacts::default(), "Query error")
                .await;
            let paths = project.context.agent_paths();
            if paths.location() != ValueLocation::Host {
                return Ok(result);
            }
            Ok(append_notice_line(
                result,
                &format!(
                    "Note: worktree_path and cwd in these rows are this computer's stand-in. {} is {} on the host.",
                    paths.shell_folder, paths.project_folder
                ),
            ))
        },
    );
}
