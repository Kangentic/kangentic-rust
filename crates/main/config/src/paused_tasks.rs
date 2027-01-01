//! The cards whose agent is paused, of every project, which the project sidebar counts
//! (`src/main/projects/project-paused-tasks.ts`).
//!
//! Which cards are paused is in the list of sessions, which spans every project. Their number, title and column are
//! in each project's database, and so is whether they are still on the board. [`PausedTasks`] reads the databases
//! only when the paused sessions changed or a board did, because sessions change many times a second.

use std::collections::HashMap;

use indexmap::IndexMap;
use kangentic_db_repositories::{RepositoryError, SwimlaneRepository, TaskRepository};
use kangentic_shared_domain::sessions::{is_paused_task_session, prefer_session_for_task};
use kangentic_shared_types::{
    Number, OrUnknown, PausedTasksByProject, ProjectPausedTask, Session, SuspendedBy, Swimlane,
    Task,
};

use crate::databases::Databases;

/// A task's current session, when it is a pause that counts.
#[derive(Debug, Clone, PartialEq)]
struct PausedSession {
    project_id: String,
    task_id: String,
    session_id: String,
    suspended_by: Option<OrUnknown<SuspendedBy>>,
}

/// One for each task whose card reads Paused. A card whose start never reached an agent says why instead.
fn paused_sessions(sessions: &[Session]) -> Vec<PausedSession> {
    let mut current: IndexMap<&str, &Session> = IndexMap::new();
    for session in sessions {
        // The session of a Command Terminal or of a workflow's own agent belongs to no card.
        if session.transient == Some(true) || session.task_id.is_empty() {
            continue;
        }
        current
            .entry(&session.task_id)
            .and_modify(|known| *known = prefer_session_for_task(*known, session))
            .or_insert(session);
    }
    current
        .into_values()
        .filter(|session| is_paused_task_session(*session))
        .filter(|session| !matches!(session.start_blocked_reason, Some(Some(_))))
        .map(|session| PausedSession {
            project_id: session.project_id.clone(),
            task_id: session.task_id.clone(),
            session_id: session.id.clone(),
            suspended_by: session.suspended_by.clone().flatten(),
        })
        .collect()
}

/// The paused cards of every project, kept until they can have changed.
#[derive(Default)]
pub struct PausedTasks {
    /// The paused sessions of the last answer, ordered by session. None before the first one.
    sources: Option<Vec<PausedSession>>,
    is_board_changed: bool,
    answer: PausedTasksByProject,
}

impl PausedTasks {
    /// A board was written, so the next [`current`](Self::current) reads the databases again.
    pub fn mark_board_changed(&mut self) {
        self.is_board_changed = true;
    }

    /// The answer for these sessions. It can read databases, so call it where blocking is fine.
    ///
    /// A project whose database cannot be read keeps the cards it had, and `on_read_failure` is told. It is read
    /// again at the next change and not before, or a locked file would be opened several times a second.
    pub fn current(
        &mut self,
        databases: &Databases,
        sessions: &[Session],
        mut on_read_failure: impl FnMut(&RepositoryError),
    ) -> &PausedTasksByProject {
        let sources = paused_sessions(sessions);
        let mut ordered = sources.clone();
        ordered.sort_by(|left, right| left.session_id.cmp(&right.session_id));
        if !self.is_board_changed && self.sources.as_ref() == Some(&ordered) {
            return &self.answer;
        }

        let mut by_project: IndexMap<&str, Vec<&PausedSession>> = IndexMap::new();
        for source in &sources {
            by_project
                .entry(&source.project_id)
                .or_default()
                .push(source);
        }
        let mut answer = PausedTasksByProject::new();
        let mut failed = Vec::new();
        for (project_id, paused) in by_project {
            match read_cards(databases, project_id, &paused) {
                Ok(cards) if cards.is_empty() => {}
                Ok(cards) => {
                    answer.insert(project_id.to_owned(), cards);
                }
                Err(error) => {
                    failed.push(project_id);
                    on_read_failure(&error);
                }
            }
        }
        for project_id in failed {
            if let Some(kept) = self.answer.get(project_id) {
                answer.insert(project_id.to_owned(), kept.clone());
            }
        }
        self.answer = answer;
        self.sources = Some(ordered);
        self.is_board_changed = false;
        &self.answer
    }
}

/// The cards of one project's paused sessions, in the order of the board. A card in Done or gone is left out. No
/// cards when the project's database is gone, which this never makes again.
fn read_cards(
    databases: &Databases,
    project_id: &str,
    paused: &[&PausedSession],
) -> Result<Vec<ProjectPausedTask>, RepositoryError> {
    let Some(connection) = databases.existing_project(project_id)? else {
        return Ok(Vec::new());
    };
    let tasks = TaskRepository::new(&connection, databases.stamps());
    let mut on_board: Vec<(Task, &PausedSession)> = Vec::new();
    for source in paused {
        if let Some(task) = tasks.get_by_id(&source.task_id)? {
            on_board.push((task, source));
        }
    }
    let lanes = SwimlaneRepository::new(&connection, databases.stamps()).list_all()?;
    let lanes: HashMap<&str, &Swimlane> =
        lanes.iter().map(|lane| (lane.id.as_str(), lane)).collect();
    let lane_of = |task: &Task| lanes.get(task.swimlane_id.as_str()).copied();

    on_board.retain(|(task, _)| task.archived_at.as_deref().is_none_or(str::is_empty));
    // A card whose column is not in the list comes last, with no name for it.
    let place = |task: &Task| {
        let lane = lane_of(task).map_or(f64::INFINITY, |lane| Number::get(lane.position));
        (lane, task.position.get())
    };
    on_board.sort_by(|(left, _), (right, _)| {
        let (left, right) = (place(left), place(right));
        left.0.total_cmp(&right.0).then(left.1.total_cmp(&right.1))
    });
    let cards = on_board
        .into_iter()
        .map(|(task, source)| ProjectPausedTask {
            column_name: lane_of(&task)
                .map(|lane| lane.name.clone())
                .unwrap_or_default(),
            board_id: lane_of(&task).map(|lane| lane.board_id.clone()),
            task_id: task.id,
            display_id: task.display_id,
            title: task.title,
            suspended_by: source.suspended_by.clone(),
        });
    Ok(cards.collect())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kangentic_port_fixtures::load;
    use serde_json::{Value, json};

    use super::*;
    use crate::config::{AppPaths, LaunchEnvironment};
    use crate::databases::ProjectAccess;
    use crate::disk::LocalDisk;
    use crate::outside::caught_error;

    /// Repeats the lists of steps in `fixtures/record/paused-tasks.ts`, and the newer ones, on real databases.
    #[test]
    fn lists_the_paused_cards() {
        let recorded = ["paused-tasks", "newer/paused-tasks-on-boards"];
        let cases = recorded.map(|name| load(env!("CARGO_MANIFEST_DIR"), name));
        for case in cases.into_iter().flatten() {
            let folder = tempfile::tempdir().unwrap();
            let text = |name: &str| folder.path().join(name).to_string_lossy().into_owned();
            let paths = AppPaths::new(&LaunchEnvironment {
                arguments: Vec::new(),
                data_dir: Some(text("data")),
                app_data: Some(text("settings")),
                home: text("home"),
            })
            .unwrap();
            let stamps = Arc::new(kangentic_database::SystemStamps);
            let databases =
                Databases::new(paths, Arc::new(LocalDisk), stamps, ProjectAccess::Owner);
            let mut tracker = PausedTasks::default();
            let mut sessions: Vec<Session> = Vec::new();
            let mut answers = Vec::new();
            for step in case.argument::<Vec<Vec<Value>>>(0) {
                let word = |index: usize| step[index].as_str().unwrap();
                match word(0) {
                    "sql" => databases
                        .project(word(1))
                        .unwrap()
                        .execute_batch(word(2))
                        .unwrap(),
                    "sessions" => sessions = serde_json::from_value(step[1].clone()).unwrap(),
                    "boardChanged" => tracker.mark_board_changed(),
                    "current" => {
                        let mut failures = Vec::new();
                        let answer = tracker.current(&databases, &sessions, |error| {
                            failures.push(caught_error(error).name)
                        });
                        answers.push(json!([answer, failures]));
                    }
                    other => panic!("no step {other}"),
                }
            }
            case.assert_returns(&answers);
            assert!(!databases.paths().project_database("gone").exists());
        }
    }
}
