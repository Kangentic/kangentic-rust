//! `profile-tools.ts`: Board Profiles, which are named sets of settings for a board's columns.

use std::sync::Arc;

use kangentic_mcp_server::schema::{Schema, SchemaExt, boolean, object, one_of, record, string};
use kangentic_mcp_server::{Access, Definition, ToolResult};
use kangentic_shared_domain::js::stringify_pretty;
use serde_json::json;

use crate::request::context::CallFacts;
use crate::request::forward::{Forward, board_selector, project_selector};
use crate::request::handler_helpers::Annotate;
use crate::request::project_resolver::RequestResolver;
use crate::request::toolbox::Toolbox;

const COLUMNS_DESCRIPTION: &str = "Per-column settings, keyed by COLUMN NAME (e.g. {\"Planning\": {\"modelOverride\": \"opus\", \
    \"effortOverride\": \"xhigh\"}}). Use kangentic_list_columns for valid names. Sparse by design: list \
    only the columns this profile changes. An unknown column name fails the whole call rather than being \
    silently dropped. To Do and Done columns never spawn agents, so entries for them have no effect. A \
    column's message to its agent is NOT here: it is a send_message automation, and automations are shared \
    by every profile. Use kangentic_set_automations for it.";

/// `PROFILE_ENTRY_SCHEMA`: one column's settings in a profile. A setting left out keeps the column's own, and
/// `null` clears it.
fn profile_entry() -> Schema {
    object()
        .field(
            "agentOverride",
            string()
                .nullable()
                .optional()
                .describe("Agent to run this column with (e.g. \"claude\", \"codex\")."),
        )
        .field(
            "modelOverride",
            string()
                .max(200)
                .nullable()
                .optional()
                .describe("Model to run this column with (e.g. \"opus\", \"claude-opus-5\")."),
        )
        .field(
            "effortOverride",
            string().max(50).nullable().optional().describe(
                "Effort/reasoning level for this column (e.g. \"xhigh\", \"high\"). Valid values are \
                agent-specific.",
            ),
        )
        .field(
            "permissionMode",
            one_of([
                "default",
                "plan",
                "acceptEdits",
                "dontAsk",
                "bypassPermissions",
                "auto",
            ])
            .nullable()
            .optional()
            .describe("Permission mode for this column."),
        )
        .field(
            "autoSpawn",
            boolean()
                .nullable()
                .optional()
                .describe("Whether moving a task into this column spawns an agent."),
        )
        .field(
            "handoffContext",
            boolean()
                .nullable()
                .optional()
                .describe("Whether this column hands the previous session's context to the new agent."),
        )
        .field(
            "sessionTarget",
            one_of(["main", "isolated"])
                .nullable()
                .optional()
                .describe("Whether this column reuses the task's main session or gets its own isolated one."),
        )
        .field(
            "sessionSpawnStrategy",
            one_of(["create_or_resume", "always_spawn_new"])
                .nullable()
                .optional()
                .describe("Whether this column resumes an existing session or always starts a fresh one."),
        )
        .field(
            "planExitTarget",
            string()
                .nullable()
                .optional()
                .describe("Column NAME a task moves to when the agent exits plan mode in this column."),
        )
        .describe(
            "Settings this profile applies to one column. Omit a key to inherit the column's own setting; \
            pass null to clear it to the agent default.",
        )
}

pub fn register(tools: &mut Toolbox, resolver: &Arc<RequestResolver>) {
    tools.add_in_project(
        resolver,
        Definition::new("kangentic_list_board_profiles")
            .description(
                "List the board's Board Profiles - named alternate sets of per-column agent/model/effort \
                settings that a task can ride as it moves across the board. Returns each profile's id, \
                name, description, and its per-column settings keyed by column name (only the columns it \
                overrides; every other column uses its own settings). \"Default\" is not listed: it is the \
                synthetic profile meaning \"every column uses its own settings\", and a task on it simply \
                has no profile. Pass `project` to read another project's profiles - call twice to compare \
                two boards.",
            )
            .arguments(
                object()
                    .field("board", board_selector())
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Annotate::OtherProjects,
        |mut call, project| async move {
            let board = call.arguments.shift_remove_entry("board");
            let params = board.into_iter().collect();
            let response = project
                .run("list_board_profiles", params, CallFacts::default())
                .await;
            if !response.success {
                return Ok(ToolResult::error(format!(
                    "Failed to list board profiles: {}",
                    response.error.as_deref().unwrap_or("undefined")
                )));
            }
            if response.data.as_array().is_some_and(Vec::is_empty) {
                return Ok(ToolResult::text(
                    "No Board Profiles on this board. Every task runs each column's own settings (\"Default\").",
                ));
            }
            Ok(ToolResult::text(stringify_pretty(&response.data)))
        },
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_create_board_profile")
            .description(
                "Create a Board Profile on the board: a named alternate set of per-column \
                agent/model/effort settings a task can ride. Only list the columns the profile changes - \
                every column you omit keeps its own settings. Names must be unique on the board. Pass \
                `project` to create it on another project's board (the usual way to copy a profile between \
                projects: read it with kangentic_list_board_profiles, then create it there by column name).",
            )
            .arguments(
                object()
                    .field(
                        "name",
                        string()
                            .max(100)
                            .describe("Profile name, unique on this board (e.g. \"Heavy\", \"Frugal\")."),
                    )
                    .field(
                        "description",
                        string().max(500).optional().describe("What this profile is for."),
                    )
                    .field(
                        "columns",
                        record(string(), profile_entry())
                            .optional()
                            .describe(COLUMNS_DESCRIPTION),
                    )
                    .field("board", board_selector())
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("create_board_profile", "Failed to create board profile")
            .pass(["name"])
            .or_null(["description"])
            .or("columns", json!({}))
            .pass(["board"])
            .always_annotated(),
    );
    let update = Arc::new(
        Forward::to("update_board_profile", "Failed to update board profile")
            .pass(["profile"])
            .or_null(["name"])
            .pass(["description"])
            .or_null(["columns"])
            .or("replaceColumns", false)
            .pass(["board"])
            .always_annotated(),
    );
    let of_request = Arc::clone(resolver);
    tools.add(
        Definition::new("kangentic_update_board_profile")
            .description(
                "Update a Board Profile: rename it, change its description, or change its per-column \
                settings. `columns` MERGES by default, so you can retune one column without restating the \
                rest - which is what makes a sweep like \"change every profile's Opus 4.8 to Opus 5\" \
                safe. Pass replaceColumns: true to swap the whole set instead (use when copying a profile \
                wholesale from another board). Within a column, omit a key to leave it alone, or pass null \
                to clear it to the agent default. Pass `project` to update a profile on another project's \
                board.",
            )
            .arguments(
                object()
                    .field(
                        "profile",
                        string().describe(
                            "Profile name (case-insensitive) or id. Use kangentic_list_board_profiles \
                            to see them.",
                        ),
                    )
                    .field(
                        "name",
                        string()
                            .max(100)
                            .optional()
                            .describe("New profile name. Must stay unique on the board."),
                    )
                    .field(
                        "description",
                        string()
                            .max(500)
                            .optional()
                            .describe("New description. Pass an empty string to clear it."),
                    )
                    .field(
                        "columns",
                        record(string(), profile_entry())
                            .optional()
                            .describe(COLUMNS_DESCRIPTION),
                    )
                    .field(
                        "replaceColumns",
                        boolean().optional().describe(
                            "Replace the profile's entire column set with `columns` instead of merging \
                            into it. Default false (merge).",
                        ),
                    )
                    .field("board", board_selector())
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        move |call| {
            let (update, resolver) = (Arc::clone(&update), Arc::clone(&of_request));
            async move {
                if !["name", "description", "columns"]
                    .iter()
                    .any(|name| call.arguments.contains_key(*name))
                {
                    return Ok(ToolResult::error(
                        "Provide at least one of name, description, or columns to update.",
                    ));
                }
                update.run(&resolver, call).await
            }
        },
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_delete_board_profile")
            .description(
                "Delete a Board Profile from the board. Tasks currently riding it are left alone and fall \
                back to each column's own settings (\"Default\"); the response reports how many. Pass \
                `project` to delete from another project's board.",
            )
            .arguments(
                object()
                    .field(
                        "profile",
                        string().describe("Profile name (case-insensitive) or id."),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("delete_board_profile", "Failed to delete board profile")
            .pass(["profile"])
            .always_annotated(),
    );
}
