//! The rows of agents that worked on, on real tables in memory. That the agents themselves do is played in the container.

use kangentic_database::{SystemStamps, project_in_memory};
use kangentic_workflows::app::Database;

use super::*;

/// One project that is open.
struct OneProject(Rc<Connection>);

fn hold(connection: Rc<Connection>) -> Database {
    let again = Rc::clone(&connection);
    Database::new(connection, move || Ok(hold(Rc::clone(&again))))
}

impl Databases for OneProject {
    fn get(&self, project_id: &str) -> Result<Database, WorkflowError> {
        self.open(project_id).ok_or(WorkflowError::DatabaseClosed)
    }

    fn existing(&self, project_id: &str) -> Result<Option<Database>, WorkflowError> {
        Ok(self.open(project_id))
    }

    fn open(&self, project_id: &str) -> Option<Database> {
        (project_id == "project").then(|| hold(Rc::clone(&self.0)))
    }

    fn peek(
        &self,
        _: &str,
        _: &mut dyn FnMut(&Connection) -> Result<(), WorkflowError>,
    ) -> Result<(), WorkflowError> {
        unreachable!()
    }
}

/// A task whose agent the earlier version has written down as `status`.
fn left_as(status: &str) -> OneProject {
    let database = project_in_memory(&SystemStamps).unwrap();
    database
        .execute_batch(&format!(
            "INSERT INTO swimlanes (id, name, position, created_at) VALUES ('lane', 'Executing', 90, '2027-01-02T08:00:00.000Z');
             INSERT INTO tasks (id, display_id, title, swimlane_id, position, session_id, created_at, updated_at)
             VALUES ('task', 1, 'Fix the door', 'lane', 0, NULL, '2027-01-02T08:00:00.000Z', '2027-01-02T08:00:00.000Z');
             INSERT INTO sessions (id, task_id, session_type, command, cwd, status, started_at, suspended_at, suspended_by)
             VALUES ('session', 'task', 'claude_agent', '', '', '{status}', '2027-01-02T08:00:00.000Z',
                     '2027-01-02T09:00:00.000Z', 'system');"
        ))
        .unwrap();
    OneProject(Rc::new(database))
}

fn kept(project_id: &str) -> KeptRow {
    KeptRow {
        project_id: project_id.to_owned(),
        task_id: "task".to_owned(),
        session_id: "session".to_owned(),
    }
}

/// The status of the session, who paused it, and the session that the task names.
fn rows(project: &OneProject) -> (String, Option<String>, Option<String>) {
    let sql = "SELECT s.status, s.suspended_by, t.session_id FROM sessions s JOIN tasks t ON t.id = s.task_id";
    let read = |row: &rusqlite::Row<'_>| Ok((row.get(0)?, row.get(1)?, row.get(2)?));
    project.0.query_row(sql, [], read).unwrap()
}

#[test]
fn the_row_of_an_agent_that_worked_on_says_that_it_runs() {
    let project = left_as("suspended");
    assert!(kept("project").is_running_again(&project, &SystemStamps));
    let session = Some("session".to_owned());
    assert_eq!(rows(&project), ("running".to_owned(), None, session));
}

#[test]
fn an_agent_that_ended_after_all_is_paused_for_the_next_start() {
    let project = left_as("suspended");
    assert!(kept("project").is_running_again(&project, &SystemStamps));
    kept("project").is_paused_again(&project, &SystemStamps);
    let by_the_app = Some("system".to_owned());
    assert_eq!(rows(&project), ("suspended".to_owned(), by_the_app, None));
}

/// Somebody has changed the row since, so it is theirs.
#[test]
fn a_session_that_is_not_paused_is_not_taken_over() {
    let project = left_as("exited");
    assert!(!kept("project").is_running_again(&project, &SystemStamps));
    assert_eq!(rows(&project).0, "exited");
    assert_eq!(rows(&project).2, None);
}

#[test]
fn a_project_that_does_not_open_has_no_agent_taken_over() {
    let project = left_as("suspended");
    assert!(!kept("gone").is_running_again(&project, &SystemStamps));
    assert_eq!(rows(&project).0, "suspended");
}
