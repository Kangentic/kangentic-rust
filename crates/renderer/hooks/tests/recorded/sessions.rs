//! What waits for a session or a drag, and what the Knowledge Graph's computers can do.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_shared_types::{
    AgentSummarizeInput, AgentSummarizeResult, AppConfig, ConfigPatch, ConversationExpiredNotice,
    Session, SessionEvent, SessionUsage, Task, TaskDetailBundle,
};
use kangentic_ui_hooks::auto_name_scheduler::{AutoNameStores, AutoNameWindow, AutoNames};
use kangentic_ui_hooks::conversation_expired_toast::{
    ConversationExpiredWindow, show_conversation_expired_notices,
};
use kangentic_ui_hooks::knowledge_graph_support::{Computer, knowledge_graph_unavailable_tag};
use kangentic_ui_hooks::session_update_coalescer::{ReloadKey, SessionBatches, SessionUpdates};
use kangentic_ui_hooks::window::{Answer, WindowFocus};
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_stores::project_cache::{BoardSnapshot, ProjectCache, ProjectSnapshot};
use kangentic_ui_stores::sessions::SessionState;
use kangentic_ui_stores::{BoardState, Shared, Store, Subscription, rows};
use kangentic_ui_utils_board::page::Spawn as _;
use kangentic_ui_utils_text::page::{Microtasks, Timers};
use serde_json::{Value, json};

use crate::check;
use crate::play::{FakeWindow, maybe_text, play, read};

impl SessionBatches for FakeWindow {
    fn batch_update_usage(&self, reports: IndexMap<String, SessionUsage>) {
        let reports: Vec<Value> = reports
            .iter()
            .map(|(id, usage)| json!([id, usage.context_window.used_tokens]))
            .collect();
        self.note(json!(["usage", reports]));
    }

    fn batch_add_events(&self, events: Vec<(String, SessionEvent)>) {
        let events: Vec<Value> = events
            .iter()
            .map(|(session_id, event)| json!([session_id, event.ts]))
            .collect();
        self.note(json!(["events", events]));
    }
}

fn usage(tokens: &Value) -> SessionUsage {
    read(&json!({
        "contextWindow": {
            "usedPercentage": 0, "usedTokens": tokens, "cacheTokens": 0,
            "totalInputTokens": 0, "totalOutputTokens": 0, "contextWindowSize": 0,
        },
        "cost": { "totalCostUsd": 0, "totalDurationMs": 0 },
        "model": { "id": "m", "displayName": "M" },
    }))
}

fn event(time: &Value) -> SessionEvent {
    read(&json!({ "ts": time, "type": "tool_start" }))
}

fn reload_key(key: &Value) -> ReloadKey {
    match key.as_str().unwrap() {
        "board" => ReloadKey::Board,
        "backlog" => ReloadKey::Backlog,
        "config" => ReloadKey::Config,
        _ => ReloadKey::ApplyConfig,
    }
}

fn reload(window: &Rc<FakeWindow>, name: &Value) -> impl FnOnce() + 'static {
    let (window, name) = (Rc::clone(window), name.clone());
    move || window.note(json!(["reload", name]))
}

pub fn updates_of(window: &Rc<FakeWindow>) -> SessionUpdates {
    SessionUpdates::new(
        Rc::clone(window) as Rc<dyn SessionBatches>,
        Rc::clone(window) as Rc<dyn Timers>,
        Rc::clone(window) as Rc<dyn Microtasks>,
        Rc::clone(window) as Rc<dyn WindowFocus>,
    )
}

#[test]
fn holds_back_what_disturbs_a_drag() {
    check("session-updates", |case| {
        let window = Rc::new(FakeWindow::default());
        let updates = updates_of(&window);
        let stops: Rc<RefCell<HashMap<String, Subscription>>> = Rc::default();
        let stop = |stops: &RefCell<HashMap<String, Subscription>>, name: &str| {
            let stopped = stops.borrow_mut().remove(name);
            drop(stopped);
        };
        let take = |kind: &Value, session_id: &Value, value: &Value| {
            let session_id = session_id.as_str().unwrap();
            if kind == "usage" {
                updates.enqueue_usage(session_id, usage(value));
            } else {
                updates.enqueue_event(session_id, event(value));
            }
        };
        json!(play(
            &window,
            &case.argument::<Vec<_>>(0),
            |name, values| match name {
                "usage" | "event" => take(&json!(name), &values[0], &values[1]),
                "together" => {
                    values
                        .iter()
                        .for_each(|update| take(&update[0], &update[1], &update[2]));
                    window.note(json!(["taken"]));
                }
                "reload" =>
                    updates.enqueue_reload(reload_key(&values[0]), reload(&window, &values[1])),
                "reload that drags" => {
                    let (again, drags) = (updates.clone(), reload(&window, &json!("drags")));
                    let late = reload(&window, &json!("late"));
                    updates.enqueue_reload(reload_key(&values[0]), move || {
                        drags();
                        again.begin_board_drag();
                        again.enqueue_reload(ReloadKey::Board, late);
                    });
                }
                "begin" => updates.begin_board_drag(),
                "end" => updates.end_board_drag(),
                "begin with usage" => {
                    take(&json!("usage"), &values[0], &values[1]);
                    updates.begin_board_drag();
                    updates.end_board_drag();
                    window.note(json!(["over"]));
                }
                "blur" => window.blur(),
                "active" => window.note(json!(["active", updates.is_board_drag_active()])),
                "listen" => {
                    let name = values[0].as_str().unwrap().to_owned();
                    let stops_too = values.get(1).and_then(maybe_text);
                    let (window, stops_later, asked) =
                        (Rc::clone(&window), Rc::clone(&stops), updates.clone());
                    let told = name.clone();
                    let listening = updates.on_board_drag_end(move || {
                        window.note(json!(["drag ended", told, asked.is_board_drag_active()]));
                        if let Some(other) = &stops_too {
                            stop(&stops_later, other);
                        }
                    });
                    stops.borrow_mut().insert(name, listening);
                }
                "stop" => stop(&stops, values[0].as_str().unwrap()),
                other => unreachable!("no step {other}"),
            }
        ))
    });
}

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

impl ConversationExpiredWindow for FakeWindow {
    fn take_conversation_expired(
        &self,
        project_id: &str,
    ) -> Answer<Vec<ConversationExpiredNotice>> {
        self.call("tasks.takeConversationExpired", &[json!(project_id)])
    }
}

#[test]
fn tells_of_expired_conversations() {
    check("conversation-expired-notices", |case| {
        let window = Rc::new(FakeWindow::default());
        window.project.replace(Some("project-1".to_owned()));
        json!(play(
            &window,
            &case.argument::<Vec<_>>(0),
            |name, values| match name {
                "show" => {
                    let shows = Rc::clone(&window) as Rc<dyn ConversationExpiredWindow>;
                    let shown =
                        show_conversation_expired_notices(&shows, values[0].as_str().unwrap());
                    let notes = Rc::clone(&window);
                    window.spawn(Box::pin(async move {
                        shown.await;
                        notes.note(json!(["over"]));
                    }));
                }
                "project" => {
                    window.project.replace(maybe_text(&values[0]));
                }
                other => unreachable!("no step {other}"),
            }
        ))
    });
}

#[test]
fn knows_where_the_local_model_runs() {
    check("knowledge-graph-support", |case| {
        let computer = Computer {
            platform: case.argument(0),
            arch: case.argument(1),
        };
        let config: Option<kangentic_shared_types::AppConfigKnowledgeGraph> = case.argument(2);
        (
            computer.knowledge_graph_supported(),
            computer.knowledge_graph_on(config.as_ref()),
            knowledge_graph_unavailable_tag(),
            computer.knowledge_graph_unsupported_line(),
        )
    });
}
