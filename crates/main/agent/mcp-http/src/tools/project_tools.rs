//! The projects of this computer, a new one for a folder, a change of one's name or place in the left panel, and one that goes
//! after the user's yes.

use std::sync::Arc;

use kangentic_mcp_server::schema::{SchemaExt, number, object, string};
use kangentic_mcp_server::{Access, Definition, ToolCall, ToolResult};
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::Project;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::error::ToolError;
use crate::js::Arguments;
use crate::request::board_changes::BoardChanges;
use crate::request::delete_project::{DeletedProject, ProjectDeletes, ProjectToDelete};
use crate::request::forward::project_selector;
use crate::request::left_panel::{project_order_with, require_group};
use crate::request::owner_deed::{DeedCaller, IN_THE_LEFT_PANEL, with_owners_yes};
use crate::request::project_resolver::{PlacedProject, RequestResolver};
use crate::request::register_project::{
    BoardSource, GroupOfNewProject, RegisterProjectInput, RegisterProjectOutcome, Registrations,
};
use crate::request::toolbox::{Answer, Toolbox};

/// What the tools do to the projects, and to their groups and boards.
#[derive(Clone)]
pub struct ProjectChanges {
    pub registrations: Arc<Registrations>,
    pub deletes: Arc<dyn ProjectDeletes>,
    pub boards: Arc<dyn BoardChanges>,
}

/// `caller_session_id` is `None` for a caller whose user cannot be asked.
pub fn register(
    tools: &mut Toolbox,
    resolver: &Arc<RequestResolver>,
    changes: &ProjectChanges,
    caller_session_id: Option<&str>,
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
    add_register(tools, resolver, &changes.registrations);
    add_update(tools, resolver, &changes.registrations);
    add_delete(tools, resolver, &changes.deletes, caller_session_id);
}

fn add_register(
    tools: &mut Toolbox,
    resolver: &Arc<RequestResolver>,
    registrations: &Arc<Registrations>,
) {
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
                    )
                    .field(
                        "group",
                        string().optional().describe(
                            "Name or id of the left panel group to put the project in. Omit to leave it \
                            ungrouped.",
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

fn add_update(
    tools: &mut Toolbox,
    resolver: &Arc<RequestResolver>,
    registrations: &Arc<Registrations>,
) {
    let (resolver, registrations) = (Arc::clone(resolver), Arc::clone(registrations));
    tools.add(
        Definition::new("kangentic_update_project")
            .description(
                "Rename a project, put it in a left panel group or take it out of one, or move it to \
                another place there. The folder, the repository and the boards do not change. Groups: \
                kangentic_list_projects.",
            )
            .arguments(
                object()
                    .field("project", project_selector())
                    .field(
                        "name",
                        string().optional().describe(
                            "New name. Must differ from every other project's name. The folder keeps its \
                            name.",
                        ),
                    )
                    .field(
                        "group",
                        string().nullable().optional().describe(
                            "Name or id of the group to put it in. null takes it out of its group.",
                        ),
                    )
                    .field(
                        "position",
                        number().int().min(1).optional().describe(
                            "New place among the projects of its group, or among the ungrouped ones, 1 \
                            for the first.",
                        ),
                    ),
            )
            .access(Access::Mutating),
        move |call| {
            let (resolver, registrations) = (Arc::clone(&resolver), Arc::clone(&registrations));
            async move {
                let updating = async { update_project(&resolver, &registrations, &call) };
                resolver.change_places(updating).await
            }
        },
    );
}

fn update_project(
    resolver: &RequestResolver,
    registrations: &Registrations,
    call: &ToolCall,
) -> Answer {
    let asked = &call.arguments;
    let (name, position) = (asked.text("name").map(trim), asked.whole("position"));
    // `null` takes the project out of its group, and nothing at all leaves it there.
    let group = asked.get("group");
    if name.is_none() && group.is_none() && position.is_none() {
        let words = "Pass name, group, position, or several of them. The project was not changed.";
        return Err(ToolError::refused(words.to_owned()));
    }
    let project = resolver.require_project(asked.text("project"))?;
    let id = &*project.project_id;
    let app = registrations.app();
    // Everything is checked before the first write, so a refusal changes nothing.
    if let Some(name) = name {
        if name.is_empty() {
            let words = "A project needs a name. The project was not changed.";
            return Err(ToolError::refused(words.to_owned()));
        }
        registrations.refuse_taken_name(name, Some(id))?;
    }
    let group = match group {
        Some(group) => Some(match group.as_str() {
            Some(selector) => Some(require_group(&app.groups()?, selector)?.clone()),
            None => None,
        }),
        None => None,
    };

    let mut changes = Vec::new();
    if let Some(name) = name {
        app.rename_project(id, name)?;
        changes.push(format!("it is now called \"{name}\""));
    }
    if let Some(group) = group {
        app.set_group(id, group.as_ref().map(|group| &*group.id))?;
        changes.push(match group {
            Some(group) => format!("it is in the group \"{}\"", group.name),
            None => "it is in no group".to_owned(),
        });
    }
    if let Some(position) = position {
        let shown = app.projects()?;
        let is_shown = |project: &Project| shown.iter().any(|other| other.id == project.id);
        let projects = app.projects_with_hidden()?;
        app.reorder_projects(&project_order_with(&projects, id, position, is_shown))?;
        changes.push("it moved in the left panel".to_owned());
    }
    app.project_list_changed();
    Ok(ToolResult::text(format!(
        "Updated project \"{}\": {}.",
        project.project_name,
        changes.join(", ")
    )))
}

fn add_delete(
    tools: &mut Toolbox,
    resolver: &Arc<RequestResolver>,
    deletes: &Arc<dyn ProjectDeletes>,
    caller_session_id: Option<&str>,
) {
    let (resolver, deletes) = (Arc::clone(resolver), Arc::clone(deletes));
    let session = caller_session_id.map(str::to_owned);
    tools.add(
        Definition::new("kangentic_delete_project")
            .description(
                "Delete a project from Kangentic with its boards, tasks, backlog and worktrees. The \
                repository and its branches stay. Refused for the project you work in or the one open in \
                Kangentic, while anything runs in it or an unfinished workflow uses it, and when a worktree \
                has uncommitted files or cannot be read. The user has to say yes first: the first call \
                changes nothing and returns the question to ask them, and the same call after their yes \
                deletes it.",
            )
            .arguments(object().field(
                "project",
                string().min(1).describe(
                    "Name or id of the project to delete. There is no default.",
                ),
            ))
            .access(Access::Mutating),
        move |call| {
            let (resolver, deletes) = (Arc::clone(&resolver), Arc::clone(&deletes));
            let session = session.clone();
            async move {
                let asked: DeleteProjectInput = call.parse()?;
                let deleting = delete_project(&resolver, &*deletes, session, &asked.project);
                let DeletedProject { name, folder_left } = resolver.change_places(deleting).await?;
                let mut lines = vec![format!("Deleted project \"{name}\".")];
                lines.extend(folder_left.map(|folder| {
                    format!(
                        "Another program holds files in {folder} on the user's computer, so that folder is still there. Tell them."
                    )
                }));
                Ok(ToolResult::text(lines.join("\n")))
            }
        },
    );
}

#[derive(Deserialize)]
struct DeleteProjectInput {
    project: String,
}

async fn delete_project(
    resolver: &RequestResolver,
    deletes: &dyn ProjectDeletes,
    caller_session_id: Option<String>,
    selector: &str,
) -> Result<DeletedProject, ToolError> {
    // A blank one would name the caller's own project.
    if trim(selector).is_empty() {
        let words = "Nothing was deleted. Pass the project to delete.";
        return Err(ToolError::refused(words.to_owned()));
    }
    let project = resolver.require_project(Some(selector))?;
    let own = resolver.default_project();
    let asked = ProjectToDelete {
        project_id: project.project_id,
        caller_project_id: own.project_id,
        caller_session_id,
    };
    let caller = DeedCaller {
        context: &*own.context,
        session_id: asked.caller_session_id.as_deref(),
        otherwise: IN_THE_LEFT_PANEL,
    };
    let deed = deletes.describe(&asked).await?;
    with_owners_yes(caller, deed, |key| deletes.delete(&asked, &key)).await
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
    ];
    lines.extend(board.names.as_ref().map(|names| {
        let names: Vec<_> = names.iter().map(|name| format!("\"{name}\"")).collect();
        format!(
            "Those are the home board's. The project's boards: {}.",
            names.join(", ")
        )
    }));
    lines.extend(outcome.group.as_ref().map(|group| match group {
        GroupOfNewProject::In(name) => format!("Group: \"{name}\"."),
        GroupOfNewProject::Gone(name) => {
            format!("The group \"{name}\" was deleted meanwhile, so the project is in no group.")
        }
    }));
    lines.push(format!(
        "Base branch: {} (from {}).",
        base_branch.effective,
        base_branch.source.as_str()
    ));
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
