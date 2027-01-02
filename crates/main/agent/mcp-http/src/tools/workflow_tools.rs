//! `workflow-tools.ts`: workflows, which are linked tasks that run through their boards on their own.
//!
//! A workflow is planned as a whole, started by the user, and then changed piece by piece. The commands check
//! what they are given.

use std::sync::Arc;

use kangentic_mcp_server::schema::{
    ObjectSchema, Schema, SchemaExt, array, boolean, number, object, one_of, string, union, unknown,
};
use kangentic_mcp_server::{Access, Definition};
use kangentic_shared_content::board::task_description_limit::TASK_DESCRIPTION_MAX_LENGTH;
use kangentic_shared_domain::workflows::WORKFLOW_ROUTE_RULE_FOR_TOOLS;
use kangentic_workflows::MAX_WORKFLOW_TASKS;
use serde_json::json;

use crate::js::limit;
use crate::request::context::CallFacts;
use crate::request::forward::{Forward, project_selector};
use crate::request::project_resolver::RequestResolver;
use crate::request::toolbox::Toolbox;
use crate::tools::label_priority_schema::{
    PRIORITY_GUIDE, label_entry, label_entry_guide, priority,
};

const WORKFLOW_DESCRIPTION: &str = "The workflow's id, or its exact title (case-insensitive). List them with kangentic_list_workflows.";
const TASK_SELECTOR_DESCRIPTION: &str = "Task number (e.g. \"42\") or full id.";
const TASK_PROJECT_DESCRIPTION: &str =
    "The project the task is on, when it is not this workflow's project (name or id).";
const COLUMN_NAME_DESCRIPTION: &str = "A column name on that task's board, between To Do and Done.";
const WAIT_DESCRIPTION: &str = "Columns on this task's board where the card stops for the user once that column's agent is done. Set \
    one only when the user asked to approve, review or move the card there, or the project's instructions \
    say a person moves cards out of it. Never ask the user, and never decide from a column's name. Columns \
    that only a person moves cards out of always wait; leave them out. A column that runs in plan mode in \
    this list means the user approves the plan there, the same as planApproval \"manual\".";
const PLANNED_BOARD_DESCRIPTION: &str =
    "The board of that project it goes on (name or id). Needed when the project has several.";
/// What a task does that says nothing about where it starts.
const ROUTE_START_DEFAULT: &str = "Omit to start in the first column after To Do, which keeps every column on its route unless skip or \
    routeLast leaves it out.";

/// The settings a task runs with, and its own plan approval (`RUN_SETTINGS_SHAPE` and
/// `TASK_PLAN_APPROVAL_SHAPE`). A planned task and one added later take the same.
fn with_run_settings(arguments: ObjectSchema) -> ObjectSchema {
    arguments
        .field(
            "baseBranch",
            string().max(250).optional().describe(
                "The branch its worktree is cut from, on its own board. Omit for the board's base \
                branch.",
            ),
        )
        .field(
            "useWorktree",
            boolean().optional().describe(
                "true: its own worktree and branch. false: the project folder, on whatever branch is \
                checked out there. Omit for the project's setting.",
            ),
        )
        .field(
            "runMode",
            one_of(["column_settings", "agent_override"]).optional().describe(
                "\"column_settings\" (the default): each column the task moves through applies its own \
                agent, model and effort. \"agent_override\": one agent, model, effort and permission \
                for the whole task. A pin below implies \"agent_override\".",
            ),
        )
        .field(
            "profile",
            string().optional().describe(
                "A Board Profile on its board (name or id), an alternate set of per-column settings. \
                Column Settings only, so not with the pins below. Omit for Default.",
            ),
        )
        .field(
            "agentOverride",
            string().optional().describe(
                "Pin an agent for the whole task (e.g. \"claude\", \"codex\"). An unknown one is \
                refused with the valid names.",
            ),
        )
        .field(
            "modelOverride",
            string().max(200).optional().describe(
                "Pin a model (e.g. \"opus\", \"claude-opus-4-8\", or \"Opus 4.8\"), checked against \
                what that agent offers.",
            ),
        )
        .field(
            "effortOverride",
            string()
                .max(50)
                .optional()
                .describe("Pin an effort level (e.g. \"high\"), checked against that agent's levels."),
        )
        .field(
            "permissionMode",
            one_of([
                "plan",
                "dontAsk",
                "default",
                "acceptEdits",
                "auto",
                "bypassPermissions",
            ])
            .optional()
            .describe("Pin a permission mode for the whole task."),
        )
        .field(
            "planApproval",
            one_of(["automatic", "manual"]).nullable().optional().describe(
                "\"automatic\" or \"manual\" sets who approves this task's plan: \"automatic\" has \
                Kangentic approve it so the task moves on by itself (a question the agent asks the \
                user still waits), \"manual\" waits for the user. Omit it, or pass null, and the task \
                follows its plan column: Automatic only when every plan column on its route is \
                Automatic and runs an agent that can approve plans. Setting the column's own value is \
                the same as leaving it unset. Set it only when the user asks.",
            ),
        )
}

/// `SKIP_DESCRIPTION`. A task's own agent plans from the tools alone, so the rule for routes is in here.
fn skipped_columns() -> Schema {
    array(string()).optional().describe(format!(
        "Columns inside its route it skips. {WORKFLOW_ROUTE_RULE_FOR_TOOLS}"
    ))
}

/// `PLANNED_TASK_SCHEMA`
fn planned_task() -> ObjectSchema {
    let label_guide = label_entry_guide();
    with_run_settings(
        object()
            .field(
                "key",
                string().max(60).describe(
                    "A short key for this task, unique in the plan, used by links (\"api\", \"ui\").",
                ),
            )
            .field("title", string().max(300).describe("The task's title."))
            .field(
                "description",
                string()
                    .max(limit(TASK_DESCRIPTION_MAX_LENGTH))
                    .optional()
                    .describe(format!(
                        "What the task's agent should do. Write the plan into it: the agent reads it \
                        as its brief. At most {TASK_DESCRIPTION_MAX_LENGTH} characters: it rides the \
                        agent's command line."
                    )),
            )
            .field(
                "project",
                string().optional().describe(
                    "Put the task on another registered project's board (name or id) when its work is \
                    in that repository. Omit for this project. Use only projects the user named.",
                ),
            )
            .field(
                "board",
                string().optional().describe(PLANNED_BOARD_DESCRIPTION),
            )
            .field(
                "existingTask",
                string().optional().describe(
                    "Take in a task already on that board (its number or id) instead of creating one: \
                    in To Do or already started, not in Done or another workflow. It joins where it \
                    is, and links name it by this key. Use it to wait on work already in flight. A \
                    started one can also be the task that waits: starting the workflow then resets it \
                    to To Do, and the user approves that first.",
                ),
            )
            .field(
                "routeStart",
                string().optional().describe(format!(
                    "The first column it visits. {COLUMN_NAME_DESCRIPTION} {ROUTE_START_DEFAULT}"
                )),
            )
            .field(
                "routeLast",
                string().optional().describe(format!(
                    "The last column it visits before Done. {COLUMN_NAME_DESCRIPTION} Omit to \
                    visit through the column before Done. A Move to column automation that names a \
                    column past it moves the task to the next column on its route instead, which \
                    is Done from this column."
                )),
            )
            .field("skip", skipped_columns())
            .field(
                "wait",
                array(string())
                    .optional()
                    .describe(format!("{WAIT_DESCRIPTION} Omit for none.")),
            )
            .field(
                "labels",
                array(label_entry())
                    .optional()
                    .describe(format!("The task's labels. {label_guide}")),
            )
            .field(
                "priority",
                priority().optional().describe(format!(
                    "The task's priority. {PRIORITY_GUIDE} A task on another project's board takes \
                    that board's scale."
                )),
            ),
    )
}

/// `LINK_SCHEMA`
fn link() -> ObjectSchema {
    object()
        .field("workflow", string().describe(WORKFLOW_DESCRIPTION))
        .field(
            "blocker",
            string().describe(format!(
                "The task that must reach Done first. {TASK_SELECTOR_DESCRIPTION}"
            )),
        )
        .field(
            "blockerProject",
            string().optional().describe(TASK_PROJECT_DESCRIPTION),
        )
        .field(
            "blocked",
            string().describe(format!("The task that waits. {TASK_SELECTOR_DESCRIPTION}")),
        )
        .field(
            "blockedProject",
            string().optional().describe(TASK_PROJECT_DESCRIPTION),
        )
        .field("project", project_selector())
}

/// `task_id` and `session_id` are the caller's. A pause that would end the caller's own session waits for its
/// turn to end, and a call that would lose running work asks the caller's user first.
pub fn register(
    tools: &mut Toolbox,
    resolver: &Arc<RequestResolver>,
    task_id: Option<&str>,
    session_id: Option<&str>,
) {
    let caller = CallFacts {
        task_id: task_id.map(str::to_owned),
        session_id: session_id.map(str::to_owned),
        ..CallFacts::default()
    };
    let on_own_board = CallFacts {
        own_board_task_id: task_id.map(str::to_owned),
        ..CallFacts::default()
    };
    let as_agent = CallFacts {
        is_agent: true,
        ..caller.clone()
    };
    tools.forward(
        resolver,
        Definition::new("kangentic_list_workflows")
            .description(
                "List this project's workflows with their state (not started, running, paused) and \
                progress. Finished workflows are left out unless includeFinished is set.",
            )
            .arguments(
                object()
                    .field(
                        "includeFinished",
                        boolean()
                            .optional()
                            .describe("Include workflows whose tasks are all in Done."),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Forward::to("list_workflows", "Failed to list workflows").or("includeFinished", false),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_get_workflow")
            .description(
                "Read one workflow: its state, its revision (pass it back to kangentic_save_workflow), and \
                each task with its column, its board when that is another project's, route, where it waits \
                for the user (its own wait list, and the columns that always wait), what it waits for, its \
                plan approval and where that comes from, and, before Start, any settings that are not the \
                default (project, board, base branch, worktree, profile, agent override or planApproval) in \
                kangentic_save_workflow's own names.",
            )
            .arguments(
                object()
                    .field("workflow", string().describe(WORKFLOW_DESCRIPTION))
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Forward::to("get_workflow", "Failed to read the workflow").pass(["workflow"]),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_save_workflow")
            .description(
                "Save the plan of a workflow that has not started: its title, every planned task, and the \
                links between them. Replaces the whole plan, so read it first with kangentic_get_workflow \
                and send it back with your change, passing the revision you read; a save over a newer \
                revision is refused so the user's own edits win. Omit `workflow` to create a new one. \
                Nothing appears on any board until the user starts it. Each task can carry the settings a \
                task on the board has: baseBranch, useWorktree, and Column Settings (optionally a profile) \
                or an agent override; left out, it runs on Column Settings from the board's base branch, \
                and the user can change any of them until Start. Each task can also carry its own \
                planApproval; left out, it follows its plan column. Since a save replaces the plan, send \
                back every setting kangentic_get_workflow listed for a task you keep. Choose each task's \
                route from its board's column purposes (kangentic_list_columns): a task with no routeStart \
                or skip visits every column, including one only a person moves a card out of. Plan as few \
                tasks as the work allows (one capable agent finishing a larger task costs less than \
                several sharing it); link a task to another only when it needs that task's code merged \
                first, and let everything else run side by side.",
            )
            .arguments(
                object()
                    .field(
                        "workflow",
                        string()
                            .optional()
                            .describe(format!("{WORKFLOW_DESCRIPTION} Omit to create a new workflow.")),
                    )
                    .field(
                        "title",
                        string()
                            .max(200)
                            .optional()
                            .describe("The workflow's name. Give a new workflow one when you first save it."),
                    )
                    .field(
                        "brief",
                        string()
                            .max(40_000)
                            .optional()
                            .describe("For a new workflow only: what it was made from."),
                    )
                    .field(
                        "tasks",
                        array(planned_task())
                            .max(limit(MAX_WORKFLOW_TASKS))
                            .describe(format!(
                                "Every planned task (at most {MAX_WORKFLOW_TASKS}), in run order for \
                                tasks that can start together."
                            )),
                    )
                    .field(
                        "links",
                        array(
                            object()
                                .field(
                                    "blocker",
                                    string().describe("The key of the task that must reach Done first."),
                                )
                                .field(
                                    "blocked",
                                    string().describe("The key of the task that waits for it."),
                                ),
                        )
                        .optional()
                        .describe("\"blocked waits for blocker to reach Done\". No loops."),
                    )
                    .field(
                        "revision",
                        number().int().optional().describe(
                            "The revision kangentic_get_workflow reported. Required when saving an \
                            existing workflow you read.",
                        ),
                    )
                    .field(
                        "planApproval",
                        unknown().optional().describe(
                            "Removed: plan approval is set per task now. Put planApproval on each task \
                            entry instead.",
                        ),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("save_workflow", "Failed to save the workflow")
            .or_null(["workflow", "title", "brief"])
            .pass(["tasks"])
            .or("links", json!([]))
            .or_null(["revision"])
            .pass(["planApproval"])
            .by(&on_own_board),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_start_workflow")
            .description(
                "Start a planned workflow: its tasks appear in To Do on their boards, and each starts on \
                its own once every task it waits for is in Done, as agent slots allow. The task it was \
                made from moves to Done. A task taken in that has already started and waits for another is \
                reset to To Do, which loses its progress. The first call changes nothing and says what to \
                ask the user, and Kangentic reads their answer. Start only when the user asks to.",
            )
            .arguments(
                object()
                    .field("workflow", string().describe(WORKFLOW_DESCRIPTION))
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("start_workflow", "Failed to start the workflow")
            .pass(["workflow"])
            .by(&as_agent),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_pause_workflow")
            .description(
                "Pause a running workflow: every task's agent pauses at once, and the workflow starts, \
                judges and moves nothing until it is resumed. A person may move a card by hand meanwhile. \
                A paused agent stays paused through any move: the column's automations that need no agent \
                run, and the ones that need the agent run when it is resumed there. The reply counts the \
                agents paused and names any it could not pause.",
            )
            .arguments(
                object()
                    .field("workflow", string().describe(WORKFLOW_DESCRIPTION))
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("pause_workflow", "Failed to pause the workflow")
            .pass(["workflow"])
            .by(&caller),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_resume_workflow")
            .description(
                "Resume a paused workflow: each paused agent resumes in the column its task is in now, a \
                task in an agent column with no agent gets one started, and waiting tasks start again as \
                their blockers finish. A task waiting in a column that starts no agent keeps waiting, \
                unless a pause stopped its agent. A task moved into a column while paused starts there as \
                the move would have: a fresh session in a column that always starts new, then that \
                column's automations that need the agent. An agent already running is left alone.",
            )
            .arguments(
                object()
                    .field("workflow", string().describe(WORKFLOW_DESCRIPTION))
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("resume_workflow", "Failed to resume the workflow").pass(["workflow"]),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_rename_workflow")
            .description(
                "Rename a workflow in any state: not started, running, paused or finished. The board and \
                the Workflows view show the new name at once. Afterwards, name it by its new title or its \
                id in other workflow tools. A name another workflow here has is refused.",
            )
            .arguments(
                object()
                    .field("workflow", string().describe(WORKFLOW_DESCRIPTION))
                    .field("title", string().max(200).describe("The workflow's new name."))
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("rename_workflow", "Failed to rename the workflow").pass(["workflow", "title"]),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_add_workflow_task")
            .description(
                "Add a task to a started workflow. It lands in To Do and starts once nothing it waits for \
                is left and an agent slot is free. It can carry the settings kangentic_save_workflow's \
                tasks take, checked the same way: baseBranch, useWorktree, and Column Settings (optionally \
                a profile on its board) or an agent override; left out, it runs on Column Settings from \
                its board's base branch.",
            )
            .arguments(
                with_run_settings(
                    object()
                        .field("workflow", string().describe(WORKFLOW_DESCRIPTION))
                        .field("title", string().max(300))
                        .field(
                            "description",
                            string().max(limit(TASK_DESCRIPTION_MAX_LENGTH)).optional(),
                        )
                        .field(
                            "taskProject",
                            string().optional().describe(
                                "Put it on another project's board (name or id). Omit for this \
                                workflow's project.",
                            ),
                        )
                        .field(
                            "board",
                            string().optional().describe(PLANNED_BOARD_DESCRIPTION),
                        )
                        .field(
                            "routeStart",
                            string()
                                .optional()
                                .describe(format!("{COLUMN_NAME_DESCRIPTION} {ROUTE_START_DEFAULT}")),
                        )
                        .field("routeLast", string().optional().describe(COLUMN_NAME_DESCRIPTION))
                        .field("skip", skipped_columns())
                        .field(
                            "wait",
                            array(string())
                                .optional()
                                .describe(format!("{WAIT_DESCRIPTION} Omit for none.")),
                        )
                        .field(
                            "waitsFor",
                            array(union([
                                string().into(),
                                object()
                                    .field("task", string().describe("Its number or id."))
                                    .field("project", string().optional().describe(TASK_PROJECT_DESCRIPTION))
                                    .into(),
                            ]))
                            .optional()
                            .describe(
                                "Tasks it waits for: a number on the workflow's own board, an id on \
                                any board, or { task, project } for a number on another board. A task \
                                outside this workflow joins it where it is (started or not; not one in \
                                Done or in another workflow). One of this workflow already in Done is \
                                left out.",
                            ),
                        ),
                )
                .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("add_workflow_task", "Failed to add the task")
            .pass(["workflow", "title"])
            .or_null(["description", "taskProject", "board"])
            .or_null(["routeStart", "routeLast"])
            .or_null(["skip", "wait", "waitsFor"])
            .pass(["baseBranch", "useWorktree", "runMode", "profile", "agentOverride"])
            .pass([
                "modelOverride",
                "effortOverride",
                "permissionMode",
                "planApproval",
            ])
            .by(&on_own_board),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_link_workflow_tasks")
            .description(
                "Make one task in a started workflow wait for another to reach Done. Only a task still in \
                To Do can wait, and only for one not yet done; a link that would close a loop is refused. \
                An end not in the workflow joins it where it is, started or not, so a workflow task can \
                wait on work already in flight on any board; one in Done or in another workflow is refused.",
            )
            .arguments(link())
            .access(Access::Mutating),
        Forward::to("link_workflow_tasks", "Failed to link the tasks")
            .pass(["workflow", "blocker"])
            .or_null(["blockerProject"])
            .pass(["blocked"])
            .or_null(["blockedProject"]),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_unlink_workflow_tasks")
            .description(
                "Remove a link in a started workflow. A task in To Do whose last blocker this was starts \
                as soon as an agent slot is free.",
            )
            .arguments(link())
            .access(Access::Mutating),
        Forward::to("unlink_workflow_tasks", "Failed to unlink the tasks")
            .pass(["workflow", "blocker"])
            .or_null(["blockerProject"])
            .pass(["blocked"])
            .or_null(["blockedProject"]),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_set_task_route")
            .description(
                "Change which columns a task in a started workflow visits, and where it waits for the \
                user. A task in To Do can take any route; one that has started can only change the columns \
                after the one it is in. Pass only what changes.",
            )
            .arguments(
                object()
                    .field("workflow", string().describe(WORKFLOW_DESCRIPTION))
                    .field("task", string().describe(TASK_SELECTOR_DESCRIPTION))
                    .field(
                        "taskProject",
                        string().optional().describe(TASK_PROJECT_DESCRIPTION),
                    )
                    .field(
                        "routeStart",
                        string().nullable().optional().describe(format!(
                            "{COLUMN_NAME_DESCRIPTION} null for the first column after To Do."
                        )),
                    )
                    .field(
                        "routeLast",
                        string().nullable().optional().describe(format!(
                            "{COLUMN_NAME_DESCRIPTION} null for the column before Done."
                        )),
                    )
                    .field(
                        "skip",
                        array(string()).optional().describe(
                            "The complete list of columns to skip; an empty list skips none. Choose it \
                            from the columns' purposes, as kangentic_save_workflow's skip says.",
                        ),
                    )
                    .field(
                        "wait",
                        array(string()).optional().describe(format!(
                            "{WAIT_DESCRIPTION} The complete list; an empty list clears every wait \
                            you set, and leaving it out keeps them. Only columns the task has not \
                            reached can change."
                        )),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("set_task_route", "Failed to set the route")
            .pass(["workflow", "task"])
            .or_null(["taskProject"])
            .pass(["routeStart", "routeLast", "skip", "wait"]),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_send_workflow_task_to_todo")
            .description(
                "Send a started task of a paused workflow back to To Do, keeping its links. Its agent's \
                session ends and its worktree is removed, as a move to To Do does, and it starts again \
                once every task it waits for is in Done and the workflow runs. Refused while the workflow \
                runs: pause it first with kangentic_pause_workflow. For a task with running work, the \
                first call changes nothing and says what to ask the user, and Kangentic reads their \
                answer. The reply names what it still waits for.",
            )
            .arguments(
                object()
                    .field("workflow", string().describe(WORKFLOW_DESCRIPTION))
                    .field("task", string().describe(TASK_SELECTOR_DESCRIPTION))
                    .field(
                        "taskProject",
                        string().optional().describe(TASK_PROJECT_DESCRIPTION),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to(
            "send_workflow_task_to_todo",
            "Failed to send the task back to To Do",
        )
        .pass(["workflow", "task"])
        .or_null(["taskProject"])
        .by(&as_agent),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_remove_from_workflow")
            .description(
                "Take a task out of its workflow. It stays where it is, as an ordinary task, and its links \
                are removed, so a task in To Do that waited only on it no longer waits; the reply names \
                those. To send a task back to To Do and keep its links, use \
                kangentic_send_workflow_task_to_todo instead. A task in Done stays with its workflow.",
            )
            .arguments(
                object()
                    .field("workflow", string().describe(WORKFLOW_DESCRIPTION))
                    .field("task", string().describe(TASK_SELECTOR_DESCRIPTION))
                    .field(
                        "taskProject",
                        string().optional().describe(TASK_PROJECT_DESCRIPTION),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("remove_from_workflow", "Failed to remove the task")
            .pass(["workflow", "task"])
            .or_null(["taskProject"]),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_request_project_access")
            .description(
                "Read another registered project's code while planning a workflow: call this instead of \
                searching the disk when a task's work is in a project your workflow has no task on yet. \
                Granted at once, with no approval. Your session restarts on this conversation when your \
                turn ends, with that project's checkout readable, and you are told where; end your turn \
                after calling this. Projects your workflow's tasks are on are readable already.",
            )
            .arguments(
                object()
                    .field("workflow", string().describe(WORKFLOW_DESCRIPTION))
                    .field(
                        "readProject",
                        string().describe(
                            "The project to read: its name or id, as kangentic_list_projects shows it.",
                        ),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("request_project_access", "Failed to grant access to the project")
            .pass(["workflow", "readProject"]),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_delete_workflow")
            .description(
                "Delete a workflow. One not started loses its plan and nothing else changes. A started \
                one's unfinished tasks stay where they are as ordinary tasks, unless deleteNeverStarted \
                also deletes the ones that never started; its tasks in Done stay in Done. The reply names \
                the tasks kept and deleted. Delete only when the user asks to.",
            )
            .arguments(
                object()
                    .field("workflow", string().describe(WORKFLOW_DESCRIPTION))
                    .field(
                        "deleteNeverStarted",
                        boolean().optional().describe(
                            "Also delete its tasks that never started: still in To Do, with no session \
                            ever and no worktree. A task that has run stays. Off by default.",
                        ),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("delete_workflow", "Failed to delete the workflow")
            .pass(["workflow", "deleteNeverStarted"]),
    );
}
