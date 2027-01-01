//! The names an agent gives to tasks, and which titles ask for one.

use std::rc::Rc;

use kangentic_shared_types::{
    AgentSummarizeInput, AgentSummarizeResult, AppConfig, ConfigPatch, Session, Task,
    TaskDetailBundle,
};
use kangentic_ui_app::main_window::auto_name_scheduler::{
    AutoNameStores, AutoNameWindow, AutoNames,
};
use kangentic_ui_app::main_window::placeholder_title::is_placeholder_title;
use kangentic_ui_hooks::window::Answer;
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_stores::project_cache::{BoardSnapshot, ProjectCache, ProjectSnapshot};
use kangentic_ui_stores::sessions::SessionState;
use kangentic_ui_stores::{BoardState, Shared, Store, rows};
use kangentic_ui_utils_text::page::Timers;
use serde_json::{Value, json};

use crate::check;
use crate::play::{FakeWindow, maybe_text, play, read};

impl AutoNameWindow for FakeWindow {
    fn task_detail(&self, project_id: &str, task_id: &str) -> Answer<Option<TaskDetailBundle>> {
        self.call(
            "monitor.getTaskDetail",
            &[json!(project_id), json!(task_id)],
        )
    }

    fn summarize(&self, input: &AgentSummarizeInput) -> Answer<AgentSummarizeResult> {
        self.call("agent.summarize", &[json!(input)])
    }

    fn rename_task(&self, task_id: &str, title: &str, project_id: &str) -> Answer<Task> {
        let input = json!({ "id": task_id, "title": title });
        self.call("tasks.update", &[input, json!(project_id)])
    }

    fn update_config(&self, patch: ConfigPatch) {
        self.note(json!(["config", patch]));
    }
}

/// A cache in which each of these projects is up to date, so that one that is not any more shows.
pub fn warm_projects(ids: &[&str]) -> ProjectCache {
    let projects = ProjectCache::default();
    for id in ids {
        let snapshot = ProjectSnapshot {
            board: BoardSnapshot::default(),
            backlog: Shared::default(),
            config: Shared::new(AppConfig::default()),
            detail_task_id: None,
        };
        projects.save(id, snapshot);
        projects.mark_seen(id);
    }
    projects
}

#[test]
fn names_a_task_whose_title_says_nothing() {
    check("auto-names", |case| {
        let world: Value = case.argument(0);
        let window = Rc::new(FakeWindow::default());
        window.project.replace(maybe_text(&world["project"]));
        let stores = AutoNameStores {
            board: Store::<BoardState>::default(),
            config: Store::<ConfigState>::default(),
            sessions: Store::<SessionState>::default(),
            projects: warm_projects(&["project-1", "project-2"]),
        };
        let tasks = |tasks: &Value| rows(read::<Vec<Task>>(tasks)).into();
        let sessions = |sessions: &Value| rows(read::<Vec<Session>>(sessions)).into();
        stores.board.set(|state| {
            state.tasks = tasks(&world["tasks"]);
            state.archived_tasks = tasks(&world["archived"]);
        });
        stores.sessions.set(|state| {
            state.sessions = sessions(&world["sessions"]);
            state.session_activity = read(&world["activity"]);
        });
        stores.config.set(|state| {
            state.agent_list = read(&world["agents"]);
            state
                .config
                .change(|config| config.auto_name_asked_task_ids = read(&world["asked"]));
            state
                .global_config
                .change(|config| config.automation = read(&world["automation"]));
        });
        let names = AutoNames::new(
            stores.clone(),
            Rc::clone(&window) as Rc<dyn AutoNameWindow>,
            Rc::clone(&window) as Rc<dyn Timers>,
        );
        let session = |change: &Value| -> Session {
            let mut session = json!({
                "id": "session-1", "taskId": "task-1", "projectId": "project-1", "pid": 100,
                "status": "running", "shell": "bash", "cwd": "/repo", "startedAt": "2026-04-30T00:00:00Z",
                "exitCode": null, "resuming": false, "agentSessionId": null,
            });
            for (key, value) in change.as_object().unwrap() {
                session[key] = value.clone();
            }
            read(&session)
        };
        json!(play(
            &window,
            &case.argument::<Vec<_>>(1),
            |name, values| match name {
                "schedule" => names.schedule(&session(&values[0])),
                "project" => {
                    window.project.replace(maybe_text(&values[0]));
                }
                "tasks" => {
                    stores.board.set(|state| state.tasks = tasks(&values[0]));
                }
                "sessions" => {
                    stores
                        .sessions
                        .set(|state| state.sessions = sessions(&values[0]));
                }
                "activity" => {
                    let activity = json!({ "session-1": values[0] });
                    stores
                        .sessions
                        .set(|state| state.session_activity = read(&activity));
                }
                "churn" => {
                    stores
                        .sessions
                        .set(|state| state.session_first_output = Shared::default());
                }
                "look" => {
                    let board = stores.board.get();
                    let titles = |tasks: &[Shared<Task>]| -> Vec<String> {
                        tasks.iter().map(|task| task.title.clone()).collect()
                    };
                    let out_of_date: Vec<&str> = ["project-1", "project-2"]
                        .into_iter()
                        .filter(|id| !stores.projects.is_warm(id))
                        .collect();
                    window.note(json!([
                        "titles",
                        titles(&board.tasks),
                        titles(&board.archived_tasks),
                        "out of date",
                        out_of_date,
                    ]));
                }
                other => unreachable!("no step {other}"),
            }
        ))
    });
}

#[test]
fn knows_a_placeholder_title() {
    check("is-placeholder-title", |case| {
        is_placeholder_title(
            &case.argument::<Option<String>>(0).unwrap_or_default(),
            &case.argument::<String>(1),
        )
    });
}
