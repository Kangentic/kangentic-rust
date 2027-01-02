//! Plays a recorded scenario on the port. `fixtures/record/scenario.ts` says what each part means.

use std::cell::RefCell;
use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_port_fixtures::Case;
use kangentic_shared_types::{Swimlane, Task};
use kangentic_ui_stores_board::board::{Board, BoardField, BoardState};
use kangentic_ui_stores_board::sessions::set_sessions;
use kangentic_ui_stores_board::window::{OpenProject, Window as _};
use kangentic_ui_stores_board::{Ids, Rows, SessionField, SessionState, Sessions, State, Store};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::fake_window::FakeWindow;
use super::rows::{grow, shrink};

/// What an action gave back: at once, or later. The error is the text of what it threw.
pub enum Gave {
    Now(Value),
    Later(LocalBoxFuture<'static, Result<Value, String>>),
}

impl Gave {
    pub fn nothing((): ()) -> Self {
        Self::Now(Value::Null)
    }

    pub fn now(value: impl Serialize) -> Self {
        Self::Now(json!(value))
    }

    pub fn later<T: Serialize>(work: impl Future<Output = T> + 'static) -> Self {
        Self::Later(Box::pin(async { Ok(json!(work.await)) }))
    }

    pub fn or_error<T: Serialize, E: ToString>(
        work: impl Future<Output = Result<T, E>> + 'static,
    ) -> Self {
        Self::Later(Box::pin(async {
            let result = work.await;
            result
                .map(|value| json!(value))
                .map_err(|error| error.to_string())
        }))
    }
}

/// The arguments of a step, read one by one.
pub struct Arguments(pub Vec<Value>);

impl Arguments {
    /// A missing argument reads as `null`.
    pub fn at<T: DeserializeOwned>(&self, index: usize) -> T {
        let value = grow(self.0.get(index).cloned().unwrap_or_default());
        serde_json::from_value(value.clone())
            .unwrap_or_else(|error| panic!("argument {index}, {value}: {error}"))
    }

    pub fn text(&self, index: usize) -> &str {
        self.0[index].as_str().unwrap()
    }

    pub fn maybe_text(&self, index: usize) -> Option<&str> {
        self.0.get(index).and_then(Value::as_str)
    }

    pub fn flag(&self, index: usize) -> bool {
        self.0[index].as_bool().unwrap()
    }
}

/// Puts what a scenario starts with in the fields of a state, by their names in the original.
macro_rules! fill {
    ($state:ident, $start:expr; $($field:ident $name:literal),+ $(,)?) => {
        for (name, value) in $start {
            match name.as_str() {
                $($name => {
                    $state.$field = serde_json::from_value(grow(value))
                        .unwrap_or_else(|error| panic!("{name}: {error}"));
                })+
                _ => panic!("fill {name}"),
            }
        }
    };
}

pub fn members(value: &Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

/// Puts the fields that a scenario names in the session state.
pub fn fill_sessions(state: &mut SessionState, fields: &Value) {
    fill!(state, members(fields);
        sessions "sessions",
        active_session_id "activeSessionId",
        session_activity "sessionActivity",
        session_first_output "sessionFirstOutput",
        transient_sessions "transientSessions",
        spawn_progress "spawnProgress",
        pending_command_label "pendingCommandLabel",
        changes_open_tasks "changesOpenTasks",
        changes_view_mode "changesViewMode",
        browser_open_tasks "browserOpenTasks",
        browser_crashed_tasks "browserCrashedTasks",
        browser_offscreen_tasks "browserOffscreenTasks",
        shell_open_entities "shellOpenEntities",
        shell_view_mode "shellViewMode",
        artifacts_link "artifactsLink",
        command_bar_visible "commandBarVisible",
        pending_open_command_terminal "_pendingOpenCommandTerminal",
        mounted_shell_panes "mountedShellPanes",
        hydrated_detail_view_tasks "hydratedDetailViewTasks",
    );
    if fields.get("sessions").is_some() {
        let sessions = state.sessions.to_vec();
        set_sessions(state, sessions);
    }
}

/// Puts the fields that a scenario names in the board.
pub fn fill_board(state: &mut BoardState, fields: &Value) {
    fill!(state, members(fields);
        tasks "tasks",
        swimlanes "swimlanes",
        archived_tasks "archivedTasks",
        archived_total_count "archivedTotalCount",
        older_label_counts "olderLabelCounts",
        older_count_by_board "olderCountByBoard",
        open_board_id "openBoardId",
        active_view "activeView",
        hydrated "hydrated",
    );
}

/// The state a scenario starts with.
pub fn started<S: Default>(fill: impl FnOnce(&mut S, &Value), start: &Value) -> S {
    let mut state = S::default();
    fill(&mut state, start);
    state
}

/// A list of rows as a recording shows it: a row the list had before is only its id.
fn rows_since<T: Serialize>(now: &Rows<T>, before: &Rows<T>) -> Value {
    let known: HashSet<*const T> = before
        .iter()
        .map(|row| std::ptr::from_ref::<T>(row))
        .collect();
    now.iter()
        .map(|row| {
            let shown = json!(row);
            if known.contains(&std::ptr::from_ref::<T>(row)) {
                json!(format!("={}", shown["id"].as_str().unwrap()))
            } else {
                shrink(shown)
            }
        })
        .collect()
}

pub fn session_changes(now: &SessionState, before: &SessionState) -> Map<String, Value> {
    let mut written = json!(now);
    now.changes_since(before)
        .into_iter()
        .map(|field| {
            let shown = match field {
                SessionField::Sessions => rows_since(&now.sessions, &before.sessions),
                SessionField::SessionByTaskId => now
                    .session_by_task_id
                    .iter()
                    .map(|(task_id, session)| (task_id.clone(), json!(session.id)))
                    .collect(),
                _ => shrink(written[field.as_str()].take()),
            };
            (field.as_str().to_owned(), shown)
        })
        .collect()
}

fn board_changes(now: &BoardState, before: &BoardState) -> Map<String, Value> {
    let mut written = json!(now);
    now.changes_since(before)
        .into_iter()
        .map(|field| {
            let shown = match field {
                BoardField::Tasks => rows_since(&now.tasks, &before.tasks),
                BoardField::Swimlanes => rows_since(&now.swimlanes, &before.swimlanes),
                BoardField::ArchivedTasks => {
                    rows_since(&now.archived_tasks, &before.archived_tasks)
                }
                _ => kind_first(shrink(written[field.as_str()].take())),
            };
            (field.as_str().to_owned(), shown)
        })
        .collect()
}

/// A question about Done says its kind first in the original. Nothing reads that order.
fn kind_first(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(kind_first).collect(),
        Value::Object(mut members) => {
            if let Some(kind) = members.shift_remove("kind") {
                members.shift_insert(0, "kind".to_owned(), kind);
            }
            Value::Object(members)
        }
        other => other,
    }
}

pub fn project(value: &Value) -> Option<OpenProject> {
    let text = |key: &str| Some(value.get(key)?.as_str()?.to_owned());
    Some(OpenProject {
        id: text("id")?,
        path: text("path")?,
    })
}

/// The stores a scenario acts on.
pub struct Stage {
    pub board: Board,
    pub sessions: Sessions,
    /// The lists of the open board that were read last.
    pub read_last: RefCell<Option<OpenLists>>,
}

pub type OpenLists = (Rows<Swimlane>, Rows<Task>, Rows<Task>, Ids);

/// Plays every scenario, and names all that differ.
pub fn play_all(cases: &[Case], act: impl Fn(&Stage, &str, &Arguments) -> Gave) {
    let differ = cases
        .iter()
        .filter(|case| catch_unwind(AssertUnwindSafe(|| play(case, &act))).is_err())
        .count();
    assert_eq!(differ, 0, "of {} scenarios, this many differ", cases.len());
}

fn play(case: &Case, act: impl Fn(&Stage, &str, &Arguments) -> Gave) {
    let scenario: Value = case.argument(0);
    let session_store = Store::new(started(fill_sessions, &scenario["sessions"]));
    let window = Rc::new(FakeWindow::new(session_store.clone(), &scenario));
    let first_project = json!({ "id": "project-1", "path": "/repo" });
    window
        .project
        .replace(project(scenario.get("project").unwrap_or(&first_project)));
    let stage = Stage {
        board: Board::new(
            Store::new(started(fill_board, &scenario["board"])),
            session_store.clone(),
            window.clone(),
        ),
        sessions: Sessions::new(session_store, window.clone()),
        read_last: RefCell::default(),
    };

    let settled: Rc<RefCell<Vec<Value>>> = Rc::default();
    let mut parts = Vec::new();
    for step in scenario["steps"].as_array().unwrap() {
        let board_before = stage.board.get();
        let sessions_before = stage.sessions.get();
        if let Some(name) = step["do"].as_str() {
            let arguments = Arguments(step["with"].as_array().cloned().unwrap_or_default());
            let (settles, action) = (Rc::clone(&settled), name.to_owned());
            match act(&stage, name, &arguments) {
                Gave::Now(value) => settled
                    .borrow_mut()
                    .push(json!([name, "gave", shrink(value)])),
                Gave::Later(work) => window.spawn(Box::pin(async move {
                    let entry = match work.await {
                        Ok(value) => json!([action, "gave", shrink(value)]),
                        Err(message) => json!([action, "threw", message]),
                    };
                    settles.borrow_mut().push(entry);
                })),
            }
        } else if let Some(next) = step.get("project") {
            window.project.replace(project(next));
        } else if let Some(milliseconds) = step["wait"].as_i64() {
            window.wait(milliseconds);
        } else if step["answer"] == "bulk progress" {
            window.tell_bulk_progress(&step["value"]);
        } else {
            let (name, outcome) = match step["answer"].as_str() {
                Some(name) => (name, Ok(step.get("value").cloned().unwrap_or_default())),
                None => {
                    let name = step["fail"].as_str().unwrap();
                    let message = step["message"].as_str().unwrap();
                    let message = match name {
                        "projects.open" => message.to_owned(),
                        _ => format!("Error invoking remote method '{name}': {message}"),
                    };
                    (name, Err(message))
                }
            };
            let answered = window.settle_call(name, outcome);
            assert!(
                answered || step["maybe"] == true,
                "nothing waits for {name} in {}",
                scenario["about"]
            );
        }
        window.run();

        let mut part = Map::new();
        let log = window.log.take();
        if !log.is_empty() {
            part.insert("log".to_owned(), log.into());
        }
        let stale = window.stale.take();
        if !stale.is_empty() {
            part.insert("stale".to_owned(), stale.into());
        }
        let board = board_changes(&stage.board.get(), &board_before);
        if !board.is_empty() {
            part.insert("board".to_owned(), board.into());
        }
        let sessions = session_changes(&stage.sessions.get(), &sessions_before);
        if !sessions.is_empty() {
            part.insert("sessions".to_owned(), sessions.into());
        }
        let settled = settled.take();
        if !settled.is_empty() {
            part.insert("settled".to_owned(), settled.into());
        }
        if let Some(claim) = window.claim.take() {
            part.insert("claim".to_owned(), claim.into());
        }
        parts.push(Value::Object(part));
    }
    case.assert_returns(&parts);
}
