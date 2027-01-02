//! `project-tools.ts`: the projects of this computer, and a new one for a folder.

use std::sync::Arc;

use kangentic_mcp_server::schema::{SchemaExt, object, string};
use kangentic_mcp_server::{Access, Definition, ToolResult};
use serde_json::{Map, Value, json};

use crate::request::project_resolver::{PlacedProject, RequestResolver};
use crate::request::register_project::{
    BoardSource, RegisterProjectInput, RegisterProjectOutcome, Registrations,
};
use crate::request::toolbox::Toolbox;

pub fn register(
    tools: &mut Toolbox,
    resolver: &Arc<RequestResolver>,
    registrations: &Arc<Registrations>,
) {
    let projects = Arc::clone(resolver);
    tools.add(
        Definition::new("kangentic_list_projects")
            .description(
                "List every Kangentic project registered on this machine. Returns name, id, path, and \
                last-opened timestamp for each project, its group, its boards when it has several, plus an \
                isActive flag marking the project the MCP client is bound to. A project on a remote host \
                shows its path on that host. Use the returned name or id as the `project` argument on any \
                other kangentic_* tool to route that call to a different project.",
            )
            .arguments(object())
            .access(Access::ReadOnly),
        move |_| {
            let places = projects.list_places();
            async move {
                let (groups, projects) = places?;
                if projects.is_empty() {
                    return Ok(ToolResult::text("No projects registered."));
                }
                let mut lines: Vec<_> = projects.iter().map(line_of).collect();
                let mut structured = items(json!(projects));
                if !groups.is_empty() {
                    let names: Vec<_> = groups
                        .iter()
                        .map(|group| format!("\"{}\" (id: {})", group.name, group.id))
                        .collect();
                    lines.push(format!(
                        "Groups, in order: {}. A group is not a `project` argument.",
                        names.join(", ")
                    ));
                    structured.insert("groups".to_owned(), json!(groups));
                }
                Ok(ToolResult {
                    structured: Some(structured),
                    ..ToolResult::text(lines.join("\n"))
                })
            }
        },
    );
    let (resolver, registrations) = (Arc::clone(resolver), Arc::clone(registrations));
    tools.add(
        Definition::new("kangentic_register_project")
            .description(
                "Register an existing git repository folder as a new Kangentic project, without opening it \
                or asking the user. The folder is looked for where you work: on this computer for a local \
                project, on the SSH host for a project on a host (pass `host` to name another host). \
                Refuses a relative or missing path, a folder that is not a git repository, a Kangentic \
                task worktree, a folder already registered, and a name another project has. The folder's \
                kangentic.json, when it has one, sets up the board now. Returns the new project's name and \
                id: pass either as `project` to any other kangentic_* tool in this same session.",
            )
            .arguments(
                object()
                    .field(
                        "path",
                        string().describe(
                            "Absolute path of the repository folder, on the host for a project on an \
                            SSH host.",
                        ),
                    )
                    .field(
                        "name",
                        string().optional().describe(
                            "Project name. Defaults to the folder name. Must differ from every other \
                            project's name.",
                        ),
                    )
                    .field(
                        "baseBranch",
                        string().optional().describe(
                            "Branch new task worktrees start from. Defaults to kangentic.json's \
                            defaultBaseBranch, else the checked-out branch, else main.",
                        ),
                    )
                    .field(
                        "host",
                        string().optional().describe(
                            "SSH host id or name the folder is on. Omit to use the host of the project \
                            you work in, or this computer.",
                        ),
                    ),
            )
            .access(Access::Mutating),
        move |call| {
            let (resolver, registrations) = (Arc::clone(&resolver), Arc::clone(&registrations));
            async move {
                let input: RegisterProjectInput = call.parse()?;
                Ok(match resolver.register_project(&registrations, input).await {
                    Ok(outcome) => ToolResult {
                        structured: Some(registration_data(&outcome)),
                        ..ToolResult::text(describe_registration(&outcome))
                    },
                    Err(error) => {
                        resolver
                            .reports()
                            .command_failed("register_project", error.caught());
                        ToolResult::error(error.to_string())
                    }
                })
            }
        },
    );
}

/// `{ items }`
pub(crate) fn items(items: Value) -> Map<String, Value> {
    Map::from_iter([("items".to_owned(), items)])
}

fn line_of(placed: &PlacedProject) -> String {
    let project = &placed.project;
    let active = if project.is_active { " [active]" } else { "" };
    let host = project
        .host_id
        .as_ref()
        .map_or_else(String::new, |host_id| format!(" on host {host_id}"));
    let group = placed.group.as_ref();
    let group = group.map_or_else(String::new, |group| format!(", group: \"{group}\""));
    let boards = placed.boards.as_ref().map_or_else(String::new, |boards| {
        let names: Vec<_> = boards.iter().map(|board| format!("\"{board}\"")).collect();
        format!(", boards: {}", names.join(", "))
    });
    format!(
        "- {}{active} (id: {}, path: {}{host}, lastOpened: {}{group}{boards})",
        project.name, project.id, project.path, project.last_opened
    )
}

/// What the agent reads about its new project.
#[must_use]
pub fn describe_registration(outcome: &RegisterProjectOutcome) -> String {
    let RegisterProjectOutcome {
        project,
        board,
        base_branch,
        ..
    } = outcome;
    let host = outcome.host.as_ref();
    let host = host.map_or_else(String::new, |host| format!(" on host {}", host.name));
    let columns = board.columns.join(", ");
    let mut lines = vec![
        format!(
            "Registered \"{}\" (id: {}) at {}{host}.",
            project.name, project.id, outcome.agent_path
        ),
        format!(
            "It is routable now: pass project: \"{}\" to any kangentic_* tool. The user's open board did not change.",
            project.name
        ),
        match board.source {
            BoardSource::TeamFile => {
                format!("Board: set up from kangentic.json. Columns: {columns}.")
            }
            BoardSource::DefaultColumns => format!("Board: the default columns ({columns})."),
        },
        format!(
            "Base branch: {} (from {}).",
            base_branch.effective,
            base_branch.source.as_str()
        ),
    ];
    if let Some(team_branch) = &base_branch.overrode_team_file {
        lines.push(format!(
            "kangentic.json names {team_branch}, so {} was written to kangentic.local.json, which git ignores.",
            base_branch.effective
        ));
    }
    let warnings = board.warnings.iter().chain(&base_branch.warnings);
    lines.extend(warnings.map(|warning| format!("Warning: {warning}")));
    lines.push(
        "The project list in this session's server instructions updates when the MCP client reconnects. kangentic_list_projects shows it now."
            .to_owned(),
    );
    lines.join("\n")
}

fn registration_data(outcome: &RegisterProjectOutcome) -> Map<String, Value> {
    let host = outcome.host.iter().flat_map(|host| {
        [
            ("shellFolder", json!(host.shell_folder)),
            ("hostId", json!(host.id)),
        ]
    });
    let members = [
        ("id", json!(outcome.project.id)),
        ("name", json!(outcome.project.name)),
        ("path", json!(outcome.agent_path)),
        ("location", json!(outcome.location)),
    ];
    let members = members.into_iter().chain(host).chain([
        ("board", json!(outcome.board)),
        ("baseBranch", json!(outcome.base_branch)),
    ]);
    members
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
}
