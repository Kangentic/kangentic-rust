//! The tools of the MCP server, as the settings list them. Their names and descriptions are English in
//! every language.

use kangentic_i18n::{Message, msg};
pub use kangentic_shared_types::DOCS_MCP_SERVER_URL as MCP_SERVER_DOCS_URL;

/// A group of tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum McpToolCategory {
    Tasks,
    Artifacts,
    Board,
    Workflows,
    Sessions,
    Browser,
    Diagnostics,
}

impl McpToolCategory {
    /// In the order the settings show them.
    pub const ALL: [Self; 7] = [
        Self::Tasks,
        Self::Artifacts,
        Self::Board,
        Self::Workflows,
        Self::Sessions,
        Self::Browser,
        Self::Diagnostics,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tasks => "tasks",
            Self::Artifacts => "artifacts",
            Self::Board => "board",
            Self::Workflows => "workflows",
            Self::Sessions => "sessions",
            Self::Browser => "browser",
            Self::Diagnostics => "diagnostics",
        }
    }

    #[must_use]
    pub const fn label(self) -> Message {
        match self {
            Self::Tasks => msg!("Tasks"),
            Self::Artifacts => msg!("Artifacts"),
            Self::Board => msg!("Board"),
            Self::Workflows => msg!("Workflows"),
            Self::Sessions => msg!("Sessions"),
            Self::Browser => msg!("Browser automation"),
            Self::Diagnostics => msg!("Diagnostics"),
        }
    }

    /// Whether its list is folded at first.
    #[must_use]
    pub const fn starts_closed(self) -> bool {
        matches!(self, Self::Diagnostics)
    }
}

/// One tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct McpToolManifestEntry {
    pub name: &'static str,
    pub label: &'static str,
    pub blurb: &'static str,
    pub category: McpToolCategory,
}

/// Where the docs describe a tool.
#[must_use]
pub fn mcp_tool_docs_url(tool_name: &str) -> String {
    format!("{MCP_SERVER_DOCS_URL}#{tool_name}")
}

/// `category "name" "label": "blurb";`
macro_rules! tools {
    ($($category:ident $name:literal $label:literal: $blurb:literal;)+) => {
        /// Every tool, in the order of the original's list.
        pub const MCP_TOOL_MANIFEST: &[McpToolManifestEntry] = &[$(McpToolManifestEntry {
            name: $name,
            label: $label,
            blurb: $blurb,
            category: McpToolCategory::$category,
        },)+];
    };
}

tools! {
    Tasks "kangentic_create_task" "Create Task":
        "add a task to any board column or the backlog";
    Tasks "kangentic_list_tasks" "List Tasks":
        "browse tasks, optionally filtered by column";
    Tasks "kangentic_search_tasks" "Search Tasks":
        "keyword search across board and backlog tasks";
    Tasks "kangentic_find_task" "Find Task":
        "look up a task by ID, branch, title, or PR number, with its summary, linked commits, and changed files";
    Tasks "kangentic_get_task_report" "Task Report":
        "a task's route through the columns, its span, every linked commit, and each changed file with its lines";
    Tasks "kangentic_get_current_task" "Current Task":
        "resolve the task for the current directory or branch, with its branch, PR, and what the Knowledge Graph knows about it";
    Tasks "kangentic_get_task_stats" "Task Stats":
        "token usage, cost, duration, lines changed, and the subagent-type breakdown per task";
    Tasks "kangentic_update_task" "Update Task":
        "edit title, description (full, in-place find/replace, or append), PR info, agent, model, effort, permission mode, run mode, priority, labels, base branch, worktree, attachments, and whether column automations run for it";
    Tasks "kangentic_move_task" "Move Task":
        "move a task between columns and place it at a slot, running the same lifecycle as a drag";
    Tasks "kangentic_reorder_tasks" "Reorder Tasks":
        "set the top-to-bottom order of tasks within one column";
    Tasks "kangentic_move_task_to_project" "Move Task to Project":
        "move a task to another project, once you say yes if it was started";
    Tasks "kangentic_link_pr" "Link PR":
        "resolve and attach a task pull request by its URL, number, branch, commit, or pushed branch";
    Tasks "kangentic_link_issue" "Link Issue":
        "link a tracker issue or another pull request to a task by its URL or #number, or take one off";
    Tasks "kangentic_delete_task" "Delete Task":
        "permanently remove a task, its attachments, and session records";
    Tasks "kangentic_remove_task_attachment" "Remove Attachment":
        "detach a file from a board task or backlog item by attachment ID";
    Artifacts "kangentic_artifact_save" "Save Artifact":
        "save an HTML page or a design canvas to the task as a new version, kept in the project and off the web";
    Artifacts "kangentic_artifact_original" "Save Original":
        "save the page in the agent's browser, or a screenshot, as the Original a design starts from";
    Artifacts "kangentic_artifact_kit" "Capture Design Kit":
        "keep the app's stylesheet and markup from the agent's browser as files a real drawing is built from";
    Artifacts "kangentic_artifact_list" "List Artifacts":
        "a task's local artifacts with their versions and sizes";
    Artifacts "kangentic_artifact_read" "Read Artifact":
        "where one version's files are, and the boards a canvas lists";
    Artifacts "kangentic_artifact_picture" "Artifact Picture":
        "save a PNG of a board, saved or not yet, or one part of it, as Copy image grabs one";
    Artifacts "kangentic_artifact_rename" "Rename Artifact":
        "change the title an artifact's card shows";
    Artifacts "kangentic_artifact_delete" "Delete Artifact":
        "delete an artifact, one version, or every version before one";
    Artifacts "kangentic_artifact_open" "Show Artifact":
        "switch the task's Artifacts view to an artifact and version, without opening a window";
    Artifacts "kangentic_artifact_notes" "Relay Notes":
        "send the owner's pick or notes on a saved design version to the task's Design agent";
    Artifacts "kangentic_design_guide" "Design Guide":
        "keep what you say about presenting designs as a rule in the design guide";
    Board "kangentic_list_columns" "List Columns":
        "see every board column with its task counts";
    Board "kangentic_get_column_detail" "Column Detail":
        "automation, permission mode, and config for a column";
    Board "kangentic_update_column" "Update Column":
        "rename, recolor, and configure a column automation";
    Board "kangentic_create_column" "Create Column":
        "add a board column, placed before Done by default";
    Board "kangentic_delete_column" "Delete Column":
        "remove an empty, non-role column and every reference to it";
    Board "kangentic_list_automations" "List Automations":
        "what runs when a task enters or leaves each column, and whether it can";
    Board "kangentic_set_automations" "Set Automations":
        "replace one column's ordered list of messages, scripts, webhooks, and notifications";
    Board "kangentic_get_automation_runs" "Automation Runs":
        "the run log for a task or a column: what ran, when, and why it failed";
    Board "kangentic_run_automation" "Run Automation":
        "run one automation now against a task's current state";
    Workflows "kangentic_list_workflows" "List Workflows":
        "this project's workflows with their state and progress";
    Workflows "kangentic_get_workflow" "Get Workflow":
        "one workflow's tasks, routes, links and revision";
    Workflows "kangentic_save_workflow" "Save Workflow":
        "create a workflow or replace its plan before it starts";
    Workflows "kangentic_start_workflow" "Start Workflow":
        "create its tasks and let them start as their blockers finish";
    Workflows "kangentic_pause_workflow" "Pause Workflow":
        "pause every agent in a running workflow at once";
    Workflows "kangentic_resume_workflow" "Resume Workflow":
        "resume a paused workflow where each task left off";
    Workflows "kangentic_rename_workflow" "Rename Workflow":
        "rename a workflow, started or not";
    Workflows "kangentic_add_workflow_task" "Add Workflow Task":
        "add a task to a started workflow";
    Workflows "kangentic_link_workflow_tasks" "Link Workflow Tasks":
        "make a waiting task wait for another to reach Done";
    Workflows "kangentic_unlink_workflow_tasks" "Unlink Workflow Tasks":
        "remove a link between two workflow tasks";
    Workflows "kangentic_set_task_route" "Set Task Route":
        "change which columns a workflow task visits";
    Workflows "kangentic_remove_from_workflow" "Remove from Workflow":
        "make a workflow task an ordinary task again";
    Workflows "kangentic_send_workflow_task_to_todo" "Send Back to To Do":
        "send a paused workflow's task back to To Do, keeping its links";
    Workflows "kangentic_request_project_access" "Request Project Access":
        "let a workflow agent read another project's code";
    Workflows "kangentic_delete_workflow" "Delete Workflow":
        "delete a workflow, leaving unfinished tasks as ordinary ones or deleting those never started";
    Board "kangentic_list_board_profiles" "List Board Profiles":
        "see the board's named per-column agent/model/effort presets";
    Board "kangentic_create_board_profile" "Create Board Profile":
        "add a named preset of per-column agent/model/effort settings";
    Board "kangentic_update_board_profile" "Update Board Profile":
        "rename a profile or retune its per-column settings, across projects";
    Board "kangentic_delete_board_profile" "Delete Board Profile":
        "remove a profile; tasks riding it fall back to each column's own settings";
    Board "kangentic_list_prompts" "List Prompts":
        "see the project's saved prompts in menu order, with their messages";
    Board "kangentic_create_prompt" "Create Prompt":
        "save a message the user sends often to the Prompts menu";
    Board "kangentic_update_prompt" "Update Prompt":
        "rename, rewrite, re-icon, move or rescope a saved prompt, a starter included";
    Board "kangentic_delete_prompt" "Delete Prompt":
        "remove a saved prompt from the Prompts menu";
    Board "kangentic_board_summary" "Board Summary":
        "counts, label vocabulary, active sessions, and aggregate cost across the board";
    Board "kangentic_get_usage_stats" "Usage Stats":
        "tokens, cost, burn rate, and by-model / by-agent / by-effort / by-subagent-type usage for a project or all projects over a time range";
    Board "kangentic_list_backlog" "List Backlog":
        "see items staged in the backlog";
    Board "kangentic_promote_backlog" "Promote Backlog":
        "move backlog items onto the board as tasks";
    Board "kangentic_update_backlog_item" "Update Backlog Item":
        "edit a backlog item title, description, priority, labels, or attachments";
    Board "kangentic_delete_backlog_item" "Delete Backlog Item":
        "permanently remove a backlog item and its attachments";
    Board "kangentic_list_projects" "List Projects":
        "every Kangentic project registered on this machine";
    Board "kangentic_register_project" "Register Project":
        "add an existing git folder as a new project";
    Board "kangentic_update_project" "Update Project":
        "rename a project, reorder it, or move it between groups";
    Board "kangentic_delete_project" "Delete Project":
        "delete a project and keep its repository, once you say yes";
    Board "kangentic_create_board" "Create Board":
        "add a board to a project, new or as a copy of another board";
    Board "kangentic_update_board" "Update Board":
        "rename or reorder a board";
    Board "kangentic_delete_board" "Delete Board":
        "delete a board and its tasks once you say yes";
    Board "kangentic_create_group" "Create Group":
        "add a project group to the left panel";
    Board "kangentic_update_group" "Update Group":
        "rename or reorder a group";
    Board "kangentic_delete_group" "Delete Group":
        "delete a group and keep its projects, once you say yes";
    Board "kangentic_search" "Search":
        "unified search across tasks, backlog, session events, projects, past conversations (by meaning or keyword), and commits, or tasks ranked by a topic or by how like one task they are";
    Sessions "kangentic_list_sessions" "List Sessions":
        "session records for a task with timings, cost, and exit info";
    Sessions "kangentic_get_session_history" "Session History":
        "read the native agent session transcript file for a task";
    Sessions "kangentic_get_session_files" "Session Files":
        "absolute paths to a session activity, status, and history files";
    Sessions "kangentic_get_session_events" "Session Events":
        "parsed activity events from a session log";
    Sessions "kangentic_get_activity_intervals" "Activity Intervals":
        "durable history of active vs idle time for a task, its Design agent, or a session";
    Sessions "kangentic_reserve_dev_ports" "Reserve Dev Ports":
        "claim free TCP ports before starting a dev server, so concurrent agents never collide";
    Sessions "kangentic_check_dev_ports" "Check Dev Ports":
        "which ports a task holds, and what is actually listening";
    Sessions "kangentic_switch_account" "Switch Account":
        "restart the calling task's session on another listed account, instead of a /login";
    Sessions "kangentic_get_handoff_context" "Handoff Context":
        "the most recent cross-agent handoff record for a task";
    Sessions "kangentic_get_transcript" "Get Transcript":
        "read what the agent on another task or project said";
    Sessions "kangentic_send_session_message" "Send Session Message":
        "send a message to another task's agent to steer it, held for its next agent when none is running";
    Sessions "kangentic_resume_task" "Resume Task":
        "at the owner's request, resume a paused task's agent with a message in its opening";
    Sessions "kangentic_wait_for_turn" "Wait For Turn":
        "wait until another task's agent or Design agent finishes its turn, and say how it ended";
    Sessions "kangentic_get_session_messages_sent" "Sent Session Messages":
        "log of messages sent into a session, and whether each landed";
    Sessions "kangentic_mark_background_service" "Mark Background Service":
        "let a dev server or watcher the agent left running stop keeping its task busy";
    Sessions "kangentic_get_shell_output" "Get Shell Output":
        "read the recent output of the shell pane beside the agent, never type into it";
    Browser "kangentic_browser_list_panes" "List Browser Panes":
        "open embedded Browser panes and their URLs";
    Browser "kangentic_browser_open_pane" "Open Browser Pane":
        "open the agent's own task Browser pane and load a URL, saying why: beside the terminal for you, behind it for its own work";
    Browser "kangentic_browser_close_pane" "Close Browser Pane":
        "put Browser panes and detached Browser windows away, one or all in the project";
    Browser "kangentic_browser_navigate" "Navigate":
        "point a task Browser pane at a URL";
    Browser "kangentic_browser_screenshot" "Screenshot":
        "capture the Browser pane as an image";
    Browser "kangentic_browser_screenshot_element" "Screenshot Element":
        "capture a single element in the Browser pane";
    Browser "kangentic_browser_query_dom" "Query DOM":
        "get the HTML and box of an element";
    Browser "kangentic_browser_query_all" "Query All":
        "measure every element matching a selector";
    Browser "kangentic_browser_bounding_box" "Bounding Box":
        "the CDP box model of an element";
    Browser "kangentic_browser_console" "Browser Console":
        "read recent console messages from the pane";
    Browser "kangentic_browser_wait" "Wait":
        "wait for an element or text to appear";
    Browser "kangentic_browser_click" "Click":
        "click an element or a point in the pane";
    Browser "kangentic_browser_type" "Type":
        "type text into the Browser pane";
    Browser "kangentic_browser_keypress" "Keypress":
        "send a key or chord to the pane";
    Browser "kangentic_browser_drag" "Drag":
        "drag from one element to another";
    Browser "kangentic_browser_hover" "Hover":
        "move the pointer over an element without clicking";
    Browser "kangentic_browser_scroll" "Scroll":
        "scroll the page or an element by a wheel delta";
    Browser "kangentic_browser_select_option" "Select Option":
        "choose a value in a native dropdown";
    Browser "kangentic_browser_drop_files" "Drop Files":
        "drop real files onto a drop zone or file input";
    Browser "kangentic_browser_history" "History":
        "go back or forward in the pane history";
    Browser "kangentic_browser_network" "Network Requests":
        "list the requests the page made, with status and timing";
    Browser "kangentic_browser_handle_dialog" "Handle Dialog":
        "decide how alert / confirm / prompt are answered";
    Browser "kangentic_browser_set_viewport" "Set Viewport":
        "render the pane at a chosen width and height";
    Browser "kangentic_browser_throttle" "Throttle":
        "slow the network or CPU, or hold chosen requests";
    Browser "kangentic_browser_pop_out" "Pop Out Browser":
        "detach the Browser pane into its own window";
    Browser "kangentic_browser_dock" "Dock Browser":
        "put a detached Browser window back in the task";
    Browser "kangentic_browser_eval" "Eval":
        "evaluate JavaScript in the page (off by default)";
    Diagnostics "kangentic_query_db" "Query Database":
        "run a read-only SQL query against the project database";
    Diagnostics "kangentic_tail_logs" "Tail Logs":
        "read recent lines from the Kangentic console log";
    Diagnostics "kangentic_get_recent_crashes" "Recent Crashes":
        "list recent crash records with source-mapped stacks";
    Diagnostics "kangentic_get_process_metrics" "Process Metrics":
        "memory and CPU per Electron process";
    Diagnostics "kangentic_get_ipc_log" "IPC Log":
        "recent IPC traffic with timings and errors";
    Diagnostics "kangentic_list_worktrees" "List Worktrees":
        "enumerate worktrees with branch and dirty state";
}
