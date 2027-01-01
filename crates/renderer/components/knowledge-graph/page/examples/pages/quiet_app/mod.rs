//! An app in which only the graph is there, filled from JSON with the names the original's stores have:
//! `{ graph, config, agentList, project, computer, settingsOpen }`. The tests use it too.

mod talk;
mod window;

use std::cell::RefCell;
use std::rc::Rc;

use kangentic_shared_types::{AppConfig, KnowledgeGraphSnapshotWire, Number};
use kangentic_ui_hooks::knowledge_graph_support::Computer;
use kangentic_ui_kit::link::Core;
use kangentic_ui_knowledge_graph::app::{KnowledgeGraphApp, KnowledgeGraphParts};
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::knowledge_graph::{
    ChatSearch, ChatTurn, ChatTurnStatus, GraphSnapshot, KnowledgeGraph, KnowledgeGraphState,
};
use kangentic_ui_stores::projects::{Projects, ProjectsState};
use kangentic_ui_stores::sessions::{SessionNeighbors, SessionReplica};
use kangentic_ui_stores::toasts::Toasts;
use kangentic_ui_stores::updater::Updater;
use kangentic_ui_stores::window::Window;
use kangentic_ui_stores::{Shared, Store};
use kangentic_ui_stores_board::Sessions;
use kangentic_ui_utils_board::board::activity_reason_start::ReasonStarts;
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::TerminalTrace;
use kangentic_ui_utils_text::terminal::terminal_webgl::WebglAttachments;
use kangentic_ui_window_manager::window_managers;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

pub use talk::Talk;
use talk::TalkingCore;
use window::Quiet;
pub use window::StoppedClock;

/// The app and its core.
#[derive(Clone)]
pub struct QuietApp {
    pub app: KnowledgeGraphApp,
    pub core: Core,
    pub window: Rc<dyn Window>,
}

impl PartialEq for QuietApp {
    fn eq(&self, other: &Self) -> bool {
        self.app == other.app
    }
}

/// Takes a value of the data. One that does not read as expected is said, and left out.
fn read<T: DeserializeOwned>(name: &str, value: &Value) -> Option<T> {
    serde_json::from_value(value.clone())
        .inspect_err(|error| tracing::error!(%error, name, "it could not be read"))
        .ok()
}

/// Lays one object over another, as `deepMergeConfig` does. A list replaces a list.
fn lay_over(under: &mut Value, over: &Value) {
    match (under, over) {
        (Value::Object(under), Value::Object(over)) => {
            for (name, value) in over {
                lay_over(under.entry(name.clone()).or_insert(Value::Null), value);
            }
        }
        (under, over) => *under = over.clone(),
    }
}

/// A map that is the same one for as long as nothing else is said of it.
pub fn snapshot(value: &Value) -> Option<Shared<GraphSnapshot>> {
    if value.is_null() {
        return None;
    }
    let wire: KnowledgeGraphSnapshotWire = read("snapshot", value)?;
    Some(Shared::new(GraphSnapshot {
        project_id: wire.project_id,
        projection: wire.projection.flatten().map(Shared::new),
        coverage: wire.coverage,
        index: wire.index,
        building: wire.building,
        build_progress: wire.build_progress,
        stale: wire.stale,
        semantic_available: wire.semantic_available,
        projection_key: wire.projection_key,
    }))
}

fn search(value: &Value) -> Option<ChatSearch> {
    Some(ChatSearch {
        query: read("query", &value["query"])?,
        doc_keys: read("docKeys", &value["docKeys"])?,
    })
}

pub fn turn(value: &Value) -> Option<Shared<ChatTurn>> {
    Some(Shared::new(ChatTurn {
        id: read("id", &value["id"])?,
        question: read("question", &value["question"])?,
        status: match value["status"].as_str()? {
            "finding" => ChatTurnStatus::Finding,
            "answering" => ChatTurnStatus::Answering,
            "done" => ChatTurnStatus::Done,
            _ => ChatTurnStatus::Failed,
        },
        related: read("related", &value["related"])?,
        handed_count: read::<Number>("handedCount", &value["handedCount"])?,
        searches: value["searches"]
            .as_array()?
            .iter()
            .filter_map(search)
            .collect(),
        text: read("text", &value["text"])?,
        rows: read("rows", &value["rows"])?,
        reason: read("reason", &value["reason"])?,
    }))
}

fn fill_graph(state: &mut KnowledgeGraphState, data: &Map<String, Value>) {
    for (name, value) in data {
        match name.as_str() {
            "graphOpen" => state.graph_open = value == &json!(true),
            "snapshot" => state.snapshot = snapshot(value),
            "projectId" => state.project_id = value.as_str().map(str::to_owned),
            "projects" => state.projects = read::<Vec<_>>(name, value).unwrap_or_default().into(),
            "scopeProjectIds" => {
                state.scope_project_ids = read::<Option<Vec<String>>>(name, value)
                    .flatten()
                    .map(Into::into);
            }
            "scopeSnapshots" => state.scope_snapshots.change(|snapshots| {
                let given = value.as_object().into_iter().flatten();
                *snapshots = given
                    .map(|(id, value)| (id.clone(), snapshot(value)))
                    .collect();
            }),
            "loaded" => state.loaded = value == &json!(true),
            "thread" => state.thread.change(|thread| {
                *thread = value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(turn)
                    .collect();
            }),
            "focusedTurnId" => state.focused_turn_id = value.as_str().map(str::to_owned),
            "draftQuestion" => state.draft_question = value.as_str().unwrap_or_default().to_owned(),
            "followUpDraft" => {
                state.follow_up_draft = value.as_str().unwrap_or_default().to_owned()
            }
            "queuedQuestion" => state.queued_question = value.as_str().map(str::to_owned),
            _ => tracing::error!(name, "nothing fills this"),
        }
    }
}

fn fill_config(configs: &Configs, over: &Value) {
    drop(configs.set(|state| {
        let mut config = serde_json::to_value(&*state.config).unwrap_or_default();
        lay_over(&mut config, over);
        if let Some(config) = read::<AppConfig>("config", &config) {
            state.config = config.into();
        }
    }));
}

impl QuietApp {
    /// Call it where the screens run.
    pub fn new(data: &Value, talk: Rc<Talk>) -> Self {
        let project_store = Store::<ProjectsState>::default();
        let quiet = Rc::new(Quiet::new(project_store.clone(), Rc::clone(&talk)));
        let trace = Rc::new(TerminalTrace::new(false, Rc::new(StoppedClock)));
        let failures = Rc::new(RendererFailures::new(String::new));
        let configs = Configs::new(Store::default(), quiet.clone());
        let session_store = Store::default();
        let neighbors = SessionNeighbors {
            configs: configs.clone(),
            updater: Updater::new(Store::default(), quiet.clone()),
            reasons: Rc::new(ReasonStarts::default()),
        };
        let computer =
            |name: &str, usual: &str| data["computer"][name].as_str().unwrap_or(usual).to_owned();
        let app = KnowledgeGraphApp::new(KnowledgeGraphParts {
            graph: KnowledgeGraph::new(Store::default(), quiet.clone()),
            projects: Projects::new(project_store, quiet.clone(), configs.clone()),
            sessions: Sessions::new(session_store.clone(), quiet.clone()),
            replica: SessionReplica::new(session_store, quiet.clone(), neighbors),
            toasts: Toasts::new(Store::default(), quiet.clone(), configs.clone()),
            windows: window_managers().knowledge_graph,
            computer: Computer {
                platform: computer("platform", "win32"),
                arch: computer("arch", "x64"),
            },
            webgl: WebglAttachments::new(quiet.clone(), trace, failures),
            configs,
        });
        let quiet = Self {
            app,
            core: Core::new(TalkingCore(Rc::clone(&talk))),
            window: quiet,
        };
        quiet.hear_toasts(talk);
        quiet.fill(data);
        quiet
    }

    /// Notes each new toast, for as long as the app lives.
    fn hear_toasts(&self, talk: Rc<Talk>) {
        let known = RefCell::new(Vec::<String>::new());
        std::mem::forget(self.app.toasts.store().subscribe(move |state, _| {
            for toast in state.toasts.iter() {
                if known.borrow().contains(&toast.id) {
                    continue;
                }
                known.borrow_mut().push(toast.id.clone());
                talk.note("toast", json!([toast.title, toast.message, toast.variant]));
            }
        }));
    }

    /// Puts what the data has in the stores.
    pub fn fill(&self, data: &Value) {
        let app = &self.app;
        if let Some(graph) = data["graph"].as_object() {
            drop(app.graph.set(|state| fill_graph(state, graph)));
        }
        if let Some(config) = data.get("config") {
            fill_config(&app.configs, config);
        }
        if let Some(agents) = data
            .get("agentList")
            .and_then(|agents| read("agentList", agents))
        {
            drop(app.configs.set(|state| state.agent_list = agents));
        }
        if let Some(is_open) = data["settingsOpen"].as_bool() {
            drop(app.configs.set(|state| state.settings_open = is_open));
        }
        if let Some(project) = data
            .get("project")
            .and_then(|project| read("project", project))
        {
            drop(app.projects.set(|state| state.current_project = project));
        }
    }
}
