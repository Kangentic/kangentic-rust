//! The projects of the web demo, registered in a preview so that the graph the demo shows is built by the app.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::paths::is_same_path;
use kangentic_database::DEFAULT_SWIMLANES;
use kangentic_db_repositories::{
    BacklogRepository, BoardRepository, SessionRepository, SwimlanePlacement, SwimlaneRepository,
    TaskRepository,
};
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    DevSeedKnowledgeGraphDemoPlan, DevSeedKnowledgeGraphDemoPlanProject,
    DevSeedKnowledgeGraphDemoPlanProjectBoard, DevSeedKnowledgeGraphDemoPlanProjectTask,
    DevSeedKnowledgeGraphDemoResult, DevSeedKnowledgeGraphDemoResultProject, Number, Secret,
    Swimlane, SwimlaneRole,
};
use serde_json::{Map, Value, json};

use super::{EndedSession, SeedApp, SeedError, Seeds, create_task, input, refused, with_role};
use crate::app_data::AppData;

type PlannedProject = DevSeedKnowledgeGraphDemoPlanProject;
type PlannedBoard = DevSeedKnowledgeGraphDemoPlanProjectBoard;

impl Seeds {
    /// `seedKnowledgeGraphDemo(context, plan)`. The whole plan is checked before the first write. This blocks.
    ///
    /// # Errors
    /// When the plan does not hold together, a project is registered already or outside the test folder, or a
    /// database fails.
    pub fn knowledge_graph_demo(
        &self,
        plan: &DevSeedKnowledgeGraphDemoPlan,
    ) -> Result<DevSeedKnowledgeGraphDemoResult, SeedError> {
        let parts = self.parts.clones.parts();
        let (app, now) = (&parts.app, self.now());
        check(app, &*self.parts.app, plan, parts.git.platform)?;
        let mut projects = Vec::with_capacity(plan.projects.len());
        for planned in &plan.projects {
            projects.push(write(app, &*self.parts.app, planned, &now)?);
        }
        Ok(DevSeedKnowledgeGraphDemoResult {
            projects,
            mcp_token: self.parts.app.mcp_token().map(Secret::from),
        })
    }
}

fn first_repeat<'a>(values: impl IntoIterator<Item = &'a String>) -> Option<&'a String> {
    let mut seen = HashSet::new();
    values.into_iter().find(|value| !seen.insert(*value))
}

/// The boards after the home board.
fn other_boards(planned: &PlannedProject) -> &[PlannedBoard] {
    planned.other_boards.as_deref().unwrap_or_default()
}

fn check(
    app: &AppData,
    outside: &dyn SeedApp,
    plan: &DevSeedKnowledgeGraphDemoPlan,
    platform: Platform,
) -> Result<(), SeedError> {
    if let Some(key) = first_repeat(plan.projects.iter().map(|planned| &planned.key)) {
        return Err(refused(format!("The plan carries project {key} twice")));
    }
    let sessions = plan.projects.iter().flat_map(|planned| &planned.sessions);
    if let Some(id) = first_repeat(sessions.filter_map(|session| session.agent_session_id.as_ref()))
    {
        return Err(refused(format!(
            "The plan points two sessions at the history {id}, so the graph would draw that conversation twice"
        )));
    }
    let registered = app.with_projects(|projects| projects.list())?;
    for (index, planned) in plan.projects.iter().enumerate() {
        let (name, path) = (&planned.name, &planned.path);
        let is_there = |other: &str| is_same_path(other, path, platform);
        if registered.iter().any(|project| is_there(&project.path)) {
            return Err(refused(format!(
                "A project is already registered at {path}; restart the preview to seed the demo graph again"
            )));
        }
        let mut earlier = plan.projects.iter().take(index);
        if let Some(shared) = earlier.find(|earlier| is_there(&earlier.path)) {
            let text = format!(
                "{name}: the plan puts it at {path}, where it also puts {}",
                shared.name
            );
            return Err(refused(text));
        }
        check_board(outside, planned)?;
        // The port's own check. The original registers a project anywhere.
        app.databases.paths().check_project(path.as_ref())?;
    }
    Ok(())
}

fn check_board(outside: &dyn SeedApp, planned: &PlannedProject) -> Result<(), SeedError> {
    let name = &planned.name;
    if let Some(key) = first_repeat(planned.tasks.iter().map(|task| &task.key)) {
        return Err(refused(format!(
            "{name}: the plan carries task {key} twice"
        )));
    }
    if let Some(key) = first_repeat(planned.sessions.iter().map(|session| &session.key)) {
        return Err(refused(format!(
            "{name}: the plan carries session {key} twice"
        )));
    }
    let ordered = in_ticket_order(planned);
    let numbered = ordered.iter().zip(1_u32..);
    for (task, position) in numbered {
        if task.display_id != Number::from(position) {
            return Err(refused(format!(
                "{name}: the plan's tickets are not numbered 1 to {} (found #{} at position {position})",
                ordered.len(),
                task.display_id,
            )));
        }
    }
    check_other_boards(outside, planned)?;
    let is_unknown = |lane: &&String| DEFAULT_SWIMLANES.iter().all(|known| known.name != **lane);
    // JavaScript puts a column that is named like a whole number first.
    let agents = planned.column_agents.iter().flatten();
    let agents: Map<String, Value> = agents
        .map(|(lane, agent)| (lane.clone(), json!(agent)))
        .collect();
    let agents = js::in_property_order(&agents);
    let mut lanes = planned.tasks.iter().filter_map(|task| {
        let lane = task.lane.as_ref()?;
        let mut boards = other_boards(planned).iter();
        let board = boards.find(|board| Some(&board.name) == task.board.as_ref());
        let is_there = board.map_or_else(
            || !is_unknown(&lane),
            |board| board.columns.iter().any(|column| column.name == *lane),
        );
        (!is_there).then_some(lane)
    });
    let unknown = lanes.next();
    if let Some(lane) = unknown.or_else(|| agents.iter().map(|(lane, _)| *lane).find(is_unknown)) {
        return Err(refused(format!(
            "{name}: the plan names a column \"{lane}\" the new board does not have"
        )));
    }
    for (lane, agent) in agents {
        let agent = agent.as_str().unwrap_or_default();
        if outside.session_type(agent).is_none() {
            return Err(refused(format!(
                "{name}: the plan names agent \"{agent}\" on {lane}, and no adapter is registered for it"
            )));
        }
    }
    for session in &planned.sessions {
        let (agent, key, task) = (&session.agent, &session.key, &session.task_key);
        if outside.session_type(agent).is_none() {
            return Err(refused(format!(
                "No adapter is registered for agent \"{agent}\""
            )));
        }
        if planned.tasks.iter().all(|planned| planned.key != *task) {
            return Err(refused(format!(
                "{name}: session {key} names task {task}, which the plan does not carry"
            )));
        }
    }
    Ok(())
}

/// The boards beside the home board, and that each task is on one of them or on the home board.
fn check_other_boards(outside: &dyn SeedApp, planned: &PlannedProject) -> Result<(), SeedError> {
    let (name, boards) = (&planned.name, other_boards(planned));
    let home = planned.home_board_name.clone().unwrap_or_default();
    if !boards.is_empty() && home.is_empty() {
        return Err(refused(format!(
            "{name}: the plan carries {} boards and names no home board",
            boards.len() + 1
        )));
    }
    let names = boards.iter().map(|board| &board.name);
    if let Some(board) = first_repeat(std::iter::once(&home).chain(names)) {
        return Err(refused(format!(
            "{name}: the plan carries board \"{board}\" twice"
        )));
    }
    for PlannedBoard {
        name: board,
        columns,
    } in boards
    {
        for role in [SwimlaneRole::Todo, SwimlaneRole::Done] {
            if columns.iter().all(|column| column.role != Some(role)) {
                let role = role.as_str();
                return Err(refused(format!(
                    "{name}: board \"{board}\" has no {role} column"
                )));
            }
        }
        if let Some(column) = first_repeat(columns.iter().map(|column| &column.name)) {
            return Err(refused(format!(
                "{name}: board \"{board}\" carries column \"{column}\" twice"
            )));
        }
        for column in columns {
            let Some(agent) = &column.agent else {
                continue;
            };
            if outside.session_type(agent).is_none() {
                return Err(refused(format!(
                    "{name}: the plan names agent \"{agent}\" on {}, and no adapter is registered for it",
                    column.name
                )));
            }
        }
    }
    let mut named = planned.tasks.iter().filter_map(|task| task.board.as_ref());
    if let Some(board) = named.find(|named| boards.iter().all(|board| board.name != **named)) {
        return Err(refused(format!(
            "{name}: the plan puts a task on board \"{board}\", which it does not carry"
        )));
    }
    Ok(())
}

fn in_ticket_order(planned: &PlannedProject) -> Vec<&DevSeedKnowledgeGraphDemoPlanProjectTask> {
    let mut ordered: Vec<_> = planned.tasks.iter().collect();
    ordered.sort_by(|left, right| left.display_id.get().total_cmp(&right.display_id.get()));
    ordered
}

/// The columns of one board, as a planned task is placed in them.
struct PlacedLanes {
    lanes: Vec<Swimlane>,
    todo: String,
    done: String,
}

impl PlacedLanes {
    fn read(project: &str, lanes: Vec<Swimlane>) -> Result<Self, SeedError> {
        let id_of = |role| with_role(&lanes, role).map(|lane| lane.id.clone());
        let (Some(todo), Some(done)) = (id_of(SwimlaneRole::Todo), id_of(SwimlaneRole::Done))
        else {
            return Err(refused(format!(
                "{project}: the new board has no To Do or Done column"
            )));
        };
        Ok(Self { lanes, todo, done })
    }

    fn named(&self, name: &str) -> Option<&str> {
        let lane = self.lanes.iter().find(|lane| lane.name == name);
        lane.map(|lane| lane.id.as_str())
    }

    /// Where a task goes. One that is done goes to Done, and one that names no column to To Do.
    fn place_of(&self, task: &DevSeedKnowledgeGraphDemoPlanProjectTask) -> &str {
        if task.done {
            return &self.done;
        }
        let named = task.lane.as_deref().and_then(|lane| self.named(lane));
        named.unwrap_or(&self.todo)
    }
}

/// Makes a board with its columns.
fn create_board(
    project: &str,
    boards: &BoardRepository<'_>,
    swimlanes: &SwimlaneRepository<'_>,
    planned: &PlannedBoard,
) -> Result<PlacedLanes, SeedError> {
    let board = boards.create(planned.name.clone(), None)?;
    for (column, position) in planned.columns.iter().zip(0_u32..) {
        let fields = json!({
            "board_id": board.id, "name": column.name, "color": column.color, "icon": column.icon,
            "description": column.description, "permission_mode": column.permission_mode,
            "is_archived": column.role == Some(SwimlaneRole::Done), "auto_spawn": column.auto_spawn,
            "agent_override": column.agent,
        });
        let placement = SwimlanePlacement {
            role: column.role,
            position: Some(position.into()),
            ..SwimlanePlacement::default()
        };
        swimlanes.create(input(fields)?, placement)?;
    }
    PlacedLanes::read(project, swimlanes.list_for_board(&board.id)?)
}

fn write(
    app: &AppData,
    outside: &dyn SeedApp,
    planned: &PlannedProject,
    now: &str,
) -> Result<DevSeedKnowledgeGraphDemoResultProject, SeedError> {
    let name = &planned.name;
    let fields =
        json!({ "name": name, "path": planned.path, "default_agent": planned.default_agent });
    let fields = input(fields)?;
    let project = app.with_projects(|projects| projects.create(&fields))?;
    let database = app.databases.project(&project.id)?;
    let swimlanes = SwimlaneRepository::new(&database, &*app.stamps);
    let boards = BoardRepository::new(&database, &*app.stamps);
    let home = PlacedLanes::read(name, swimlanes.list_home()?)?;
    for (lane, agent) in planned.column_agents.iter().flatten() {
        let fields = json!({ "id": home.named(lane), "agent_override": agent });
        swimlanes.update(input(fields)?)?;
    }
    let home_name = planned.home_board_name.as_deref();
    if let Some(home_name) = home_name.filter(|name| !name.is_empty()) {
        boards.rename(&boards.home()?.id, home_name)?;
    }
    let mut others = HashMap::new();
    for board in other_boards(planned) {
        let lanes = create_board(name, &boards, &swimlanes, board)?;
        others.insert(board.name.as_str(), lanes);
    }

    let tasks = TaskRepository::new(&database, &*app.stamps);
    let mut task_keys = IndexMap::new();
    let mut id_by_key = HashMap::new();
    // The board numbers its tasks in the order they are made.
    for task in in_ticket_order(planned) {
        let board = task.board.as_deref().and_then(|board| others.get(board));
        let created = create_task(
            &tasks,
            &task.title,
            &task.description,
            board.unwrap_or(&home).place_of(task),
            Some(&task.labels),
        )?;
        if created.display_id != task.display_id {
            return Err(refused(format!(
                "{name}: \"{}\" was numbered #{}, the dataset says #{}",
                task.title, created.display_id, task.display_id
            )));
        }
        let mut changes = Map::new();
        for (field, value) in [
            ("branch_name", &task.branch_name),
            ("base_branch", &task.base_branch),
            ("worktree_path", &task.worktree_path),
        ] {
            if let Some(value) = value {
                changes.insert(field.to_owned(), json!(value));
            }
        }
        if !changes.is_empty() {
            changes.insert("id".to_owned(), json!(created.id));
            tasks.update(input(changes.into())?)?;
        }
        if task.archived {
            tasks.archive(&created.id)?;
        }
        task_keys.insert(created.id.clone(), task.key.clone());
        id_by_key.insert(&task.key, created.id);
    }

    let backlog = BacklogRepository::new(&database, &*app.stamps);
    for item in &planned.backlog {
        backlog.create(input(json!(item))?, &IssueLinkServers::default())?;
    }

    let sessions = SessionRepository::new(&database, &*app.stamps);
    let mut session_keys = IndexMap::new();
    for session in &planned.sessions {
        let Some(task_id) = id_by_key.get(&session.task_key) else {
            continue;
        };
        let ended = EndedSession {
            id: app.stamps.new_id(),
            task_id,
            session_type: &outside.session_type(&session.agent).unwrap_or_default(),
            agent_session_id: session.agent_session_id.as_deref(),
            cwd: &session.cwd,
            now,
        };
        let created = sessions.insert(ended.input())?;
        session_keys.insert(created.id, session.key.clone());
    }
    Ok(DevSeedKnowledgeGraphDemoResultProject {
        key: planned.key.clone(),
        mcp_url: outside.mcp_url(&project.id),
        project_id: project.id,
        task_keys,
        session_keys,
    })
}
