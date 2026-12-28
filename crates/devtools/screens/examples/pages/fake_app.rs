//! An app that is not there. It writes down what the two screens do in it, and answers what a test or a walk says. The
//! tests use it too.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::poll_fn;
use std::rc::Rc;
use std::task::{Poll, Waker};

use futures_util::future::LocalBoxFuture;
use kangentic_core_link::Failure;
use kangentic_devtools_screens::actions::DevActions;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    AnnouncementArchiveEntry, ConfigPatch, Swimlane, Task, TaskCreateInput, UpdateStatus,
};
use kangentic_ui_common::page::Timeout;
use kangentic_ui_kit::link::{self, Core, CoreLink, Following, RawUpdate};
use kangentic_ui_stores::projects::ProjectsState;
use kangentic_ui_stores::window::{Answer, ToastVariant};
use kangentic_ui_stores::{Rows, Shared, Store};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// An answer, so many milliseconds after it was asked for.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Given {
    #[serde(default)]
    pub after: i32,
    #[serde(flatten)]
    pub says: Says,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Says {
    Ok(Value),
    Error(String),
}

/// What the app was made to do, each as a name and what it was given, and what it answers by that name. What has no
/// answer gives nothing back, at once.
#[derive(Default)]
pub struct Talk {
    pub said: RefCell<Vec<Value>>,
    pub says: RefCell<HashMap<String, Given>>,
}

/// Waits so many milliseconds. Where there is no page it does not wait.
async fn wait(milliseconds: i32) {
    let waiting = Rc::new(RefCell::new(None::<Waker>));
    let is_due = Rc::new(Cell::new(false));
    let timeout = Timeout::new(milliseconds, {
        let (waiting, is_due) = (waiting.clone(), is_due.clone());
        move || {
            is_due.set(true);
            if let Some(waker) = waiting.take() {
                waker.wake();
            }
        }
    });
    poll_fn(|context| {
        if is_due.get() || timeout.is_none() {
            return Poll::Ready(());
        }
        waiting.replace(Some(context.waker().clone()));
        Poll::Pending
    })
    .await;
}

impl Talk {
    pub fn say(&self, name: &str, given: impl IntoIterator<Item = Value>) {
        let said = std::iter::once(name.into()).chain(given);
        self.said.borrow_mut().push(said.collect());
    }

    fn call(
        &self,
        name: &str,
        given: impl IntoIterator<Item = Value>,
    ) -> LocalBoxFuture<'static, Result<Value, String>> {
        self.say(name, given);
        let answer = self.says.borrow().get(name).cloned();
        Box::pin(async move {
            let Some(Given { after, says }) = answer else {
                return Ok(Value::Null);
            };
            if after > 0 {
                wait(after).await;
            }
            match says {
                Says::Ok(value) => Ok(value),
                Says::Error(message) => Err(message),
            }
        })
    }
}

/// `window.electronAPI.dev`
struct Preview(Rc<Talk>);

impl CoreLink for Preview {
    fn request(&self, name: &'static str, params: Value) -> link::Answer {
        let given = params
            .as_object()
            .into_iter()
            .flat_map(|given| given.values());
        let answer = self.0.call(
            name.trim_start_matches("dev:"),
            given.cloned().collect::<Vec<_>>(),
        );
        Box::pin(async move {
            answer
                .await
                .map_err(|message| Failure::new("Error", message))
        })
    }

    fn follow(&self, _: &'static str, _: Box<dyn FnMut(RawUpdate)>) -> Following {
        Following::new(|| ())
    }
}

/// How the app is when a screen comes up.
#[derive(Debug, Default, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Scenario {
    /// As outside a preview.
    pub no_dev: bool,
    pub answers: HashMap<String, Value>,
    /// The text of the error a call ends with.
    pub fails: HashMap<String, String>,
    /// `null` is no project.
    #[serde(deserialize_with = "present")]
    pub project: Option<Option<Value>>,
    pub lanes: Option<Vec<Value>>,
    pub worktrees: Vec<Option<String>>,
    pub seed: Option<u64>,
    /// The switch of the low memory was pressed before.
    pub is_low_memory: bool,
    /// A page that cannot draw.
    pub no_canvas: bool,
}

fn present<'de, D: serde::Deserializer<'de>>(given: D) -> Result<Option<Option<Value>>, D::Error> {
    Option::deserialize(given).map(Some)
}

/// A record with these fields, and with nothing in the others.
fn record<T: DeserializeOwned>(mut whole: Value, nulls: &str, fields: &Value) -> T {
    for name in nulls.split_whitespace() {
        whole[name] = Value::Null;
    }
    for (name, value) in fields.as_object().into_iter().flatten() {
        whole[name] = value.clone();
    }
    match serde_json::from_value(whole) {
        Ok(record) => record,
        Err(error) => unreachable!("a made-up record: {error}"),
    }
}

fn project(fields: &Value) -> kangentic_shared_types::Project {
    let whole = json!({
        "id": "", "name": "", "path": "", "default_agent": "claude", "position": 0, "last_opened": "",
        "created_at": "",
    });
    record(
        whole,
        "github_url default_model default_effort group_id",
        fields,
    )
}

fn swimlane(fields: &Value) -> Swimlane {
    let whole = json!({
        "id": "", "name": "", "position": 0, "color": "", "is_archived": false, "is_ghost": false,
        "auto_spawn": false, "auto_command_mode": "", "first_message_enabled": false, "plan_approval": "",
        "handoff_context": false, "session_target": "", "session_spawn_strategy": "", "created_at": "",
    });
    let nulls = "description role icon permission_mode auto_command first_message first_message_filter \
        first_message_condition plan_exit_target_id agent_override model_override effort_override max_agents";
    record(whole, nulls, fields)
}

fn task(fields: &Value) -> Task {
    let whole = json!({
        "id": "", "display_id": 1, "title": "", "description": "", "issue_links": [], "artifacts": [],
        "swimlane_id": "", "position": 0, "labels": [], "priority": 0, "run_mode": "agent",
        "automations_disabled": false, "skipped_swimlane_ids": [], "wait_swimlane_ids": [],
        "attachment_count": 0, "created_at": "", "updated_at": "",
    });
    let nulls = "agent session_id worktree_path worktree_folder worktree_skip_reason branch_name pr_number pr_url \
        pr_state pr_merge_readiness pr_head_sha pr_head_branch pr_head_repository pr_maintainer_can_push \
        pr_head_local_sha head_sha pushed_branch external_id external_source external_url base_branch \
        resolved_base_branch use_worktree model_override effort_override agent_override permission_mode \
        auto_command profile_id workflow_id workflow_project_id route_start_swimlane_id route_last_swimlane_id \
        canvas_x canvas_y plan_approval auto_command_state auto_command_text auto_command_error auto_command_at \
        detail_view_state archived_at";
    record(whole, nulls, fields)
}

fn rows<T>(records: impl Iterator<Item = T>) -> Rows<T> {
    Shared::new(records.map(Shared::from).collect())
}

fn caught(message: String) -> CaughtError {
    CaughtError {
        name: Some("Error".to_owned()),
        message,
        ..CaughtError::default()
    }
}

fn as_json(value: impl serde::Serialize) -> Value {
    serde_json::to_value(value).unwrap_or_default()
}

pub struct FakeApp {
    talk: Rc<Talk>,
    dev: Option<Core>,
    projects: Store<ProjectsState>,
    lanes: Rows<Swimlane>,
    tasks: Rows<Task>,
}

impl FakeApp {
    pub fn new(scenario: &Scenario, talk: Rc<Talk>) -> Self {
        let given = |says| Given { after: 0, says };
        let answers = scenario.answers.iter();
        let answers = answers.map(|(name, answer)| (name.clone(), given(Says::Ok(answer.clone()))));
        let fails = scenario.fails.iter();
        let fails =
            fails.map(|(name, message)| (name.clone(), given(Says::Error(message.clone()))));
        talk.says.borrow_mut().extend(answers.chain(fails));

        let lanes = scenario.lanes.clone().unwrap_or_else(|| {
            vec![
                json!({ "id": "lane-plan" }),
                json!({ "id": "lane-todo", "role": "todo" }),
                json!({ "id": "lane-second", "role": "todo" }),
            ]
        });
        let worktrees = scenario.worktrees.iter();
        let app = Self {
            dev: (!scenario.no_dev).then(|| Core::new(Preview(talk.clone()))),
            projects: Store::default(),
            lanes: rows(lanes.iter().map(swimlane)),
            tasks: rows(worktrees.map(|path| task(&json!({ "worktree_path": path })))),
            talk,
        };
        let open = scenario.project.clone();
        let open = open.unwrap_or_else(|| Some(json!({ "id": "project-1", "path": "/work/app" })));
        app.open(&open.unwrap_or_default());
        app
    }

    /// Another project is open from now on, or none for `null`.
    pub fn open(&self, fields: &Value) {
        let open = fields.is_object().then(|| project(fields).into());
        self.projects.set(|state| state.current_project = open);
    }

    fn done(&self, name: &str, given: Vec<Value>) -> Answer<()> {
        let done = self.talk.call(name, given);
        Box::pin(async move { done.await.map(drop).map_err(caught) })
    }

    fn always(&self, name: &str, given: Vec<Value>) -> LocalBoxFuture<'static, ()> {
        let done = self.talk.call(name, given);
        Box::pin(async move { drop(done.await) })
    }
}

impl DevActions for FakeApp {
    fn dev(&self) -> Option<Core> {
        self.dev.clone()
    }

    fn projects(&self) -> &Store<ProjectsState> {
        &self.projects
    }

    fn swimlanes(&self) -> Rows<Swimlane> {
        self.lanes.clone()
    }

    fn tasks(&self) -> Rows<Task> {
        self.tasks.clone()
    }

    fn create_task(&self, input: TaskCreateInput) -> Answer<Shared<Task>> {
        let created = self.talk.call("createTask", [as_json(input)]);
        Box::pin(async move {
            created.await.map_err(caught)?;
            Ok(task(&json!({ "id": "task-9", "display_id": 41 })).into())
        })
    }

    fn load_board(&self) -> LocalBoxFuture<'static, ()> {
        self.always("loadBoard", Vec::new())
    }

    fn load_projects(&self) -> LocalBoxFuture<'static, ()> {
        self.always("loadProjects", Vec::new())
    }

    fn open_project(&self, project_id: &str) -> LocalBoxFuture<'static, ()> {
        self.always("openProject", vec![project_id.into()])
    }

    fn add_toast(&self, variant: ToastVariant, title: &str, message: String) {
        let variant = match variant {
            ToastVariant::Info => "info",
            ToastVariant::Success => "success",
            ToastVariant::Warning => "warning",
            ToastVariant::Error => "error",
        };
        self.talk
            .say("toast", [variant.into(), title.into(), message.into()]);
    }

    fn show_conversation(&self, session_id: &str) {
        self.talk.say("showConversation", [session_id.into()]);
    }

    fn reload_usage(&self) {
        self.talk.say("reloadUsage", [json!({ "force": true })]);
    }

    fn update_config(&self, patch: ConfigPatch) -> Answer<()> {
        self.done("updateConfig", vec![as_json(patch)])
    }

    fn open_artifacts_view(&self, task_id: &str) {
        self.talk
            .say("openArtifactsView", [task_id.into(), Value::Null]);
    }

    fn reset_onboarding(&self, project_id: &str) -> Answer<()> {
        self.done("resetOnboarding", vec![project_id.into()])
    }

    fn open_onboarding_checklist(&self) {
        self.talk.say("openChecklist", [true.into()]);
    }

    fn show_update(&self, status: UpdateStatus) {
        self.talk.say("updateStatus", [as_json(status)]);
        self.talk.say("openUpdates", []);
    }

    fn receive_announcements(&self, history: Vec<AnnouncementArchiveEntry>) {
        self.talk.say("announcements", [as_json(history)]);
    }
}

/// The recording's `Math.random`.
#[must_use]
pub fn next_random(state: &Cell<u64>) -> f64 {
    const MODULUS: u32 = 2_147_483_647;
    state.set((state.get() * 16_807) % u64::from(MODULUS));
    u32::try_from(state.get()).map_or(0.0, f64::from) / f64::from(MODULUS)
}
