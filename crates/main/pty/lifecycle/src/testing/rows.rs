//! Rows as the session manager keeps them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kangentic_shared_types::SessionStatus;
use serde_json::{Map, Value, json};

use super::log::StoryLog;
use super::pty::FakePty;
use crate::agent_parser::AgentParser;
use crate::pty_handle::{PtyDisposable, PtyHandle};
use crate::session_row::{AdapterAttachment, NewSession, NewSessionState, SessionRow, SessionRows};

/// A row the test reads and changes directly.
pub struct FakeRow {
    pub id: String,
    pub task_id: String,
    pub project_id: String,
    pub started_at: String,
    pub command_cwd: String,
    pub agent: Option<Rc<dyn AgentParser>>,
    pub status: RefCell<SessionStatus>,
    pub pty: RefCell<Option<Rc<dyn PtyHandle>>>,
    pub attachment: RefCell<Option<AdapterAttachment>>,
    pub disposables: Cell<usize>,
    pub is_intentional_exit: Cell<bool>,
    pub override_exit_code: Cell<Option<i64>>,
    pub exit_code: Cell<Option<i64>>,
    pub exited_at: Cell<Option<f64>>,
    pub is_removed_at_exit: Cell<bool>,
    pub label: Option<String>,
    pub is_named_by_user: Option<bool>,
}

impl FakeRow {
    pub fn new(id: &str, status: SessionStatus) -> Self {
        Self {
            id: id.to_owned(),
            task_id: "task-1".to_owned(),
            project_id: "project-1".to_owned(),
            started_at: String::new(),
            command_cwd: "/project".to_owned(),
            agent: None,
            status: RefCell::new(status),
            pty: RefCell::default(),
            attachment: RefCell::default(),
            disposables: Cell::default(),
            is_intentional_exit: Cell::default(),
            override_exit_code: Cell::default(),
            exit_code: Cell::default(),
            exited_at: Cell::default(),
            is_removed_at_exit: Cell::default(),
            label: None,
            is_named_by_user: None,
        }
    }

    pub fn with_agent(id: &str, command_cwd: &str, agent: Option<Rc<dyn AgentParser>>) -> Rc<Self> {
        Rc::new(Self {
            command_cwd: command_cwd.to_owned(),
            agent,
            pty: RefCell::new(Some(FakePty::failing(None))),
            ..Self::new(id, SessionStatus::Running)
        })
    }
}

impl SessionRow for FakeRow {
    fn id(&self) -> String {
        self.id.clone()
    }

    fn project_id(&self) -> String {
        self.project_id.clone()
    }

    fn started_at(&self) -> String {
        self.started_at.clone()
    }

    fn command_cwd(&self) -> String {
        self.command_cwd.clone()
    }

    fn agent_parser(&self) -> Option<Rc<dyn AgentParser>> {
        self.agent.clone()
    }

    fn status(&self) -> SessionStatus {
        *self.status.borrow()
    }

    fn set_status(&self, status: SessionStatus) {
        *self.status.borrow_mut() = status;
    }

    fn pty(&self) -> Option<Rc<dyn PtyHandle>> {
        self.pty.borrow().clone()
    }

    fn clear_pty(&self) {
        *self.pty.borrow_mut() = None;
    }

    fn set_pty_disposables(&self, disposables: Vec<PtyDisposable>) {
        self.disposables.set(disposables.len());
    }

    fn set_adapter_attachment(&self, attachment: AdapterAttachment) {
        *self.attachment.borrow_mut() = Some(attachment);
    }

    fn take_adapter_attachment(&self) -> Option<AdapterAttachment> {
        self.attachment.borrow_mut().take()
    }

    fn is_intentional_exit(&self) -> bool {
        self.is_intentional_exit.get()
    }

    fn override_exit_code(&self) -> Option<i64> {
        self.override_exit_code.get()
    }

    fn set_exit_code(&self, exit_code: i64) {
        self.exit_code.set(Some(exit_code));
    }

    fn set_exited_at(&self, now_ms: f64) {
        self.exited_at.set(Some(now_ms));
    }

    fn is_removed_from_host_at_exit(&self) -> bool {
        self.is_removed_at_exit.get()
    }

    fn remove_from_host_at_exit(&self) {
        self.is_removed_at_exit.set(true);
    }

    fn command_terminal_label(&self) -> Option<String> {
        self.label.clone()
    }

    fn command_terminal_named_by_user(&self) -> Option<bool> {
        self.is_named_by_user
    }
}

/// The registry, which keeps its rows in the order they were first added.
pub struct FakeRows {
    pub log: StoryLog,
    pub rows: RefCell<Vec<Rc<FakeRow>>>,
    /// The line that the newest row was typed, and what its shell shows of it.
    pub typed: RefCell<Option<Value>>,
}

impl FakeRows {
    pub fn new(log: &StoryLog) -> Self {
        Self {
            log: log.clone(),
            rows: RefCell::default(),
            typed: RefCell::default(),
        }
    }

    pub fn find(&self, id: &str) -> Option<Rc<FakeRow>> {
        self.rows.borrow().iter().find(|row| row.id == id).cloned()
    }

    pub fn put(&self, row: Rc<FakeRow>) {
        let mut rows = self.rows.borrow_mut();
        match rows.iter_mut().find(|held| held.id == row.id) {
            Some(held) => *held = row,
            None => rows.push(row),
        }
    }
}

/// `plainRow` of the recordings: the keys in order, without what is empty or off. 0.74.0 does not know `typedLineEcho`.
fn plain_row(session: &NewSession) -> Value {
    let has_pty = matches!(session.state, NewSessionState::Running(_));
    let mut plain = Map::new();
    plain.insert("hasAgent".to_owned(), session.agent_parser.is_some().into());
    plain.insert("hasPty".to_owned(), has_pty.into());
    let Value::Object(fields) = json!(session) else {
        unreachable!("a struct is an object")
    };
    let mut fields: Vec<(String, Value)> = fields
        .into_iter()
        .filter(|(key, value)| {
            key != "typedLineEcho"
                && *value != Value::Bool(false)
                && (!value.is_null() || key == "isolatedSwimlaneId")
        })
        .collect();
    if !has_pty {
        fields.push(("exitCode".to_owned(), json!(-1)));
    }
    fields.sort_by(|(left, _), (right, _)| left.cmp(right));
    plain.extend(fields);
    Value::Object(plain)
}

impl SessionRows for FakeRows {
    fn get(&self, session_id: &str) -> Option<Rc<dyn SessionRow>> {
        self.find(session_id).map(|row| row as Rc<dyn SessionRow>)
    }

    fn list_by_task_id(&self, task_id: &str) -> Vec<Rc<dyn SessionRow>> {
        let rows = self.rows.borrow();
        let of_task = rows.iter().filter(|row| row.task_id == task_id);
        of_task
            .map(|row| row.clone() as Rc<dyn SessionRow>)
            .collect()
    }

    fn add(&self, session: NewSession) -> Rc<dyn SessionRow> {
        self.log
            .push(json!(["add", session.id, plain_row(&session)]));
        let all = json!(session);
        let typed = json!({ "line": all["typedLine"], "echo": all["typedLineEcho"] });
        *self.typed.borrow_mut() = Some(typed);
        let (status, pty, exit_code) = match session.state {
            NewSessionState::Running(running) => (SessionStatus::Running, Some(running.pty), None),
            NewSessionState::Failed { .. } => (SessionStatus::Exited, None, Some(-1)),
        };
        let row = Rc::new(FakeRow {
            task_id: session.task_id,
            project_id: session.project_id,
            started_at: session.started_at,
            command_cwd: session.command_cwd,
            agent: session.agent_parser,
            pty: RefCell::new(pty),
            exit_code: Cell::new(exit_code),
            ..FakeRow::new(&session.id, status)
        });
        self.put(row.clone());
        row
    }

    fn delete(&self, session_id: &str) {
        self.log.push(json!(["delete", session_id]));
        self.rows.borrow_mut().retain(|row| row.id != session_id);
    }
}
