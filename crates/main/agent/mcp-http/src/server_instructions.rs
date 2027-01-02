//! `server-instructions.ts`: what an agent reads about the server before its first call.

use kangentic_artifacts::artifacts::design_roles::{DesignRole, design_instructions_line};
use kangentic_browser_sessions::registry::BrowserPaneStatus;
use kangentic_browser_sessions::registry::surface_reach::surface_is_listed_for;
use kangentic_shared_domain::browser::is_design_agent_browser_owner;
use kangentic_shared_domain::js::length;
use kangentic_shared_types::ValueLocation;

use crate::js::cut;
use crate::request::handler_helpers::sanitize_project_name;
use crate::request::project_mention::PROJECT_TARGETING_PHRASES;
use crate::request::project_resolver::ProjectSummary;

/// How many projects are listed at most.
pub const INSTRUCTIONS_PROJECT_LIST_CAP: usize = 20;
/// How many open Browser panes are listed at most.
pub const INSTRUCTIONS_PANE_LIST_CAP: usize = 5;
/// A client cuts instructions longer than this.
pub const MCP_INSTRUCTIONS_CHARACTER_CAP: usize = 4096;
const PANE_URL_CAP: usize = 80;

const BROWSER_HEADING: &str = "BROWSER (kangentic_browser_* tools):";
const BROWSER_POLICY: &str = "The Kangentic browser is the only browser you drive, for any page (localhost, staging, production or a third-party site) and any purpose: checking the app, screenshots or DOM for your own work or an artifact, comparing sites, scraping. Do NOT use mcp__playwright__* or mcp__claude-in-chrome__* tools, chrome-devtools or puppeteer MCP servers, computer use, or a Playwright/Puppeteer/Selenium script: each drives a different browser from the pane the user watches. Open a browser only when the work needs one.";
const HIDDEN_PAGE: &str = "YOUR BROWSER IS A HIDDEN PAGE OF YOUR OWN. Nobody sees it, and it is never the task's Browser pane, which stays with the owner and the task's agent. kangentic_artifact_kit and kangentic_artifact_original open it when none is open, or call kangentic_browser_open_pane with a url, a purpose and a reason. Omit sessionId and taskId on every call. Where a tool description says \"the task's Browser pane\" or \"your pane\", read this page. It closes when your turn ends, and the next open reloads the address it was on, so redo the clicks that led to your view. kangentic_browser_screenshot, _screenshot_element, _query_dom and _eval take saveToFile for large output. Copy or publish a screenshot from the filePath it names, never from the path your client gives the image, which needs approval. With no filePath, use saveToFile.";
const HIDDEN_PAGE_SIGN_IN: &str = "SIGN-IN. Nobody can sign in on a hidden page, so stop at a sign-in page. Ask the owner to sign in at that address in the task's Browser pane, which shares your cookies, then try again.";
const OPEN_THE_PANE: &str = "OPEN THE PANE. If none is open, call kangentic_browser_open_pane with a url, a purpose and a reason; you do not need to ask the user, even if they closed it. A task, and a Command Terminal, has exactly ONE browser surface. Omit sessionId and taskId to drive your own surface, or pass a handle from kangentic_browser_list_panes as sessionId. kangentic_browser_screenshot, _screenshot_element, _query_dom and _eval take saveToFile for large output. Copy or publish a screenshot from the filePath it names, never from the path your client gives the image, which needs approval. With no filePath, use saveToFile. Call kangentic_browser_close_pane when done.";
const LET_THE_USER_ACT: &str = "LET THE USER ACT. After asking the user to act in the pane, call only tools that say they do not lock it until they finish.";

const LEAD: &str = "Kangentic MCP server. Provides task, column, backlog, and session tools for one or more Kangentic projects on this machine.";
const BOARDS_LINE: &str = "A project can hold several boards, so \"the X board\" may mean a project or a board. A tool that needs one says so and lists them.";
const LABELS_RULE: &str = "LABELS WITH A LONG DESCRIPTION: a create or update call with a description of about 1KB or more can lose its labels. Set them in a separate labels-only kangentic_update_task call. Pass `labels: []` for none.";
const DESCRIPTION_RULE: &str = "EDITING A LONG DESCRIPTION: use kangentic_update_task's `descriptionEdits` (exact find/replace) or `appendDescription`, not the whole `description` again.";
/// An agent that is shown only the names of tools, and has a workflow feature of its own, takes "put these in a workflow"
/// for that one.
const WORKFLOWS_LINE: &str = "WORKFLOWS: when the user asks to put board tasks in a workflow, or to run tasks in order, use kangentic_save_workflow (`existingTask` for a task already on the board), then kangentic_start_workflow once they ask to start. This is not your own multi-agent workflow feature.";

/// What the instructions say of the Kangentic browser.
#[derive(Debug, Clone, Copy)]
pub struct BrowserInstructions<'a> {
    /// The surface the caller drives, when it is known.
    pub owner: Option<&'a str>,
    /// Every pane that is open now.
    pub panes: &'a [BrowserPaneStatus],
}

fn shorten_url(url: &str) -> String {
    if length(url) > PANE_URL_CAP {
        format!("{}...", cut(url, PANE_URL_CAP - 3))
    } else {
        url.to_owned()
    }
}

fn browser_section(
    active_project_id: Option<&str>,
    browser: BrowserInstructions<'_>,
) -> Vec<String> {
    if browser.owner.is_some_and(is_design_agent_browser_owner) {
        return [
            BROWSER_HEADING,
            BROWSER_POLICY,
            HIDDEN_PAGE,
            HIDDEN_PAGE_SIGN_IN,
        ]
        .map(str::to_owned)
        .into();
    }
    let mut lines: Vec<String> = [
        BROWSER_HEADING,
        BROWSER_POLICY,
        OPEN_THE_PANE,
        LET_THE_USER_ACT,
    ]
    .map(str::to_owned)
    .into();
    let panes: Vec<_> = browser
        .panes
        .iter()
        .filter(|pane| {
            pane.alive
                && active_project_id.is_none_or(|active| pane.project_id.as_deref() == Some(active))
                && surface_is_listed_for(browser.owner, &pane.task_id)
        })
        .collect();
    let url_of = |pane: &BrowserPaneStatus| {
        pane.url
            .as_deref()
            .filter(|url| !url.is_empty())
            .map(shorten_url)
    };
    match panes.as_slice() {
        [] => {}
        [pane] => {
            let at = url_of(pane).map_or_else(String::new, |url| format!(" at {url}"));
            lines.push(format!(
                "A Browser pane is currently open{at} (task {}). Drive this pane, not a separate external browser.",
                pane.task_id
            ));
        }
        several => {
            let listed: Vec<_> = several
                .iter()
                .take(INSTRUCTIONS_PANE_LIST_CAP)
                .map(|pane| {
                    let at = url_of(pane).map_or_else(String::new, |url| format!(" ({url})"));
                    format!("task {}{at}", pane.task_id)
                })
                .collect();
            lines.push(format!(
                "{} Browser panes are currently open: {}. Drive one by passing its handle as sessionId or its taskId - drive these panes, not a separate external browser.",
                several.len(),
                listed.join(", ")
            ));
        }
    }
    lines
}

/// Who the instructions are for, and what the server of that caller can do.
#[derive(Debug, Clone, Copy)]
pub struct ServerInstructionsOptions<'a> {
    /// `None` when agents may not drive the browser.
    pub browser: Option<BrowserInstructions<'a>>,
    /// Who draws a design for this caller.
    pub design_role: DesignRole,
    /// Not for the agent that plans one workflow: its server has no tool to start it.
    pub can_start_workflows: bool,
}

/// The instructions for one caller.
#[must_use]
pub fn build_server_instructions(
    projects: &[ProjectSummary],
    options: ServerInstructionsOptions<'_>,
) -> String {
    let active = projects.iter().find(|project| project.is_active);
    let active_line = active.map_or_else(
        || "No active project is bound to this connection.".to_owned(),
        |project| {
            format!(
                "Active project (URL-path default when `project` is omitted): \"{}\".",
                sanitize_project_name(&project.name)
            )
        },
    );
    let phrases = PROJECT_TARGETING_PHRASES
        .map(|phrase| format!("\"{phrase}\""))
        .join(", ");
    let routing_rule = format!(
        "Tools that accept an optional `project` argument default to the active project above. Set `project` to the target project name whenever the user names a different registered project, however they phrase it. This includes phrase-embedded references: {phrases}. A create without `project` that names another project is still made here, flagged with the kangentic_move_task_to_project call that relocates it; a Backlog or non-To-Do create is refused instead."
    );
    let mut lines: Vec<String> = [
        LEAD,
        "",
        &active_line,
        "",
        "PROJECT ROUTING RULE (important):",
        &routing_rule,
        BOARDS_LINE,
        "",
        LABELS_RULE,
        "",
        DESCRIPTION_RULE,
        "",
    ]
    .map(str::to_owned)
    .into();
    if options.can_start_workflows {
        lines.extend([WORKFLOWS_LINE.to_owned(), String::new()]);
    }
    lines.push(design_instructions_line(options.design_role).to_owned());
    if let Some(browser) = options.browser {
        lines.push(String::new());
        lines.extend(browser_section(
            active.map(|project| project.id.as_str()),
            browser,
        ));
    }
    if let Some(project) = active.filter(|project| project.location == ValueLocation::Host) {
        lines.push(String::new());
        lines.push("REMOTE PROJECT:".to_owned());
        lines.push(format!(
            "This project runs on a host over SSH: you are on the host, in {}, and Kangentic, its board and its Browser pane are on the user's computer. Paths and git facts in tool results are the host's, and a path you pass is read from the host, beneath your home folder. Anything marked `location: local` (app logs, process metrics, Browser pane URLs) is the user's computer, not yours. localhost in the Browser pane is their computer too, so reserve your dev server's port with kangentic_reserve_dev_ports: only a reserved port reaches the pane.",
            project.path
        ));
    }
    lines.push(String::new());
    if projects.is_empty() {
        lines.push(
            "Call kangentic_list_projects at any time to discover registered projects.".to_owned(),
        );
        return lines.join("\n");
    }
    lines.push(
        "Registered projects (use any name or id below as the `project` argument):".to_owned(),
    );
    append_projects(lines.join("\n"), projects)
}

/// Lists as many projects as fit under the cap, and says how many are left out.
fn append_projects(fixed_text: String, projects: &[ProjectSummary]) -> String {
    let entries: Vec<_> = projects
        .iter()
        .take(INSTRUCTIONS_PROJECT_LIST_CAP)
        .map(|project| {
            let mark = if project.is_active { " [active]" } else { "" };
            format!("- {}{mark}", sanitize_project_name(&project.name))
        })
        .collect();
    let list_of = |count: usize| {
        let mut list = entries[..count].to_vec();
        if projects.len() > count {
            list.push(format!(
                "- ... and {} more. Call kangentic_list_projects for the full list.",
                projects.len() - count
            ));
        }
        list.join("\n")
    };
    let mut listed = entries.len();
    let fixed_length = length(&fixed_text) + 1;
    while listed > 0 && fixed_length + length(&list_of(listed)) > MCP_INSTRUCTIONS_CHARACTER_CAP {
        listed -= 1;
    }
    format!("{fixed_text}\n{}", list_of(listed))
}
