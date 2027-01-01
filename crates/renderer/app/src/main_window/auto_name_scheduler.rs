//! Names a task whose title says nothing, half a minute after its agent started: `lib/auto-name-scheduler.ts`.
//!
//! The agent for background jobs writes the title, and it is saved when the task's own agent next waits for the
//! user. The main process renames the branch with the title, and does not while the agent works.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_content::retrieval::answer_agent::naming_agent_ready;
use kangentic_shared_domain::activity_engine::requires_user_interaction;
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{
    AgentSummarizeInput, AgentSummarizeResult, ConfigPatch, Number, Session, SessionStatus, Task,
    TaskDetailBundle,
};
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_stores::project_cache::ProjectCache;
use kangentic_ui_stores::sessions::SessionState;
use kangentic_ui_stores::toasts::{Callback, NewToast, ToastStay};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores::{BoardState, Shared, Store, Subscription, start};
use kangentic_ui_utils_text::page::{TimerId, Timers};
use serde_json::json;

use crate::main_window::placeholder_title::is_placeholder_title;
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields_or;
use kangentic_ui_hooks::window::{Answer, HooksWindow};

const WAIT_BEFORE_NAMING_MS: f64 = 30_000.0;
const RENAMED_TOAST_MS: u32 = 12_000;

/// What naming asks of the main process.
pub trait AutoNameWindow: HooksWindow {
    /// `monitor.getTaskDetail`
    fn task_detail(&self, project_id: &str, task_id: &str) -> Answer<Option<TaskDetailBundle>>;
    /// `agent.summarize`
    fn summarize(&self, input: &AgentSummarizeInput) -> Answer<AgentSummarizeResult>;
    /// `tasks.update`, with the id and the title alone.
    fn rename_task(&self, task_id: &str, title: &str, project_id: &str) -> Answer<Task>;
    /// The action of the settings store. Nobody waits for it.
    fn update_config(&self, patch: ConfigPatch);
}

/// The stores naming reads and changes.
#[derive(Clone)]
pub struct AutoNameStores {
    pub board: Store<BoardState>,
    pub config: Store<ConfigState>,
    pub sessions: Store<SessionState>,
    pub projects: ProjectCache,
}

/// A title that waits for its session to stop working.
#[derive(Debug, Clone)]
struct PendingRename {
    task_id: String,
    session_id: String,
    project_id: String,
    title: String,
}

enum IdleEdge {
    Apply,
    Wait,
    /// The session is over, so the moment never comes.
    Drop,
}

struct Inner {
    stores: AutoNameStores,
    window: Rc<dyn AutoNameWindow>,
    timers: Rc<dyn Timers>,
    waiting: RefCell<HashMap<String, TimerId>>,
    /// Tasks that had their turn since the app started.
    asked: RefCell<HashSet<String>>,
    /// What listens for the idle moment, by task.
    awaiting_idle: RefCell<HashMap<String, Subscription>>,
}

/// Names tasks. A window makes one, and a clone is the same one.
#[derive(Clone)]
pub struct AutoNames(Rc<Inner>);

/// Whether the agent for background jobs is chosen, installed and able to write a title.
#[must_use]
pub fn automation_agent_can_name(config: &ConfigState) -> bool {
    naming_agent_ready(
        &config.agent_list,
        config.global_config.automation.as_ref(),
        true,
    )
}

fn can_be_named(task: &Task) -> bool {
    is_placeholder_title(&task.title, &task.id) && !trim(&task.description).is_empty()
}

impl AutoNames {
    #[must_use]
    pub fn new(
        stores: AutoNameStores,
        window: Rc<dyn AutoNameWindow>,
        timers: Rc<dyn Timers>,
    ) -> Self {
        Self(Rc::new(Inner {
            stores,
            window,
            timers,
            waiting: RefCell::default(),
            asked: RefCell::default(),
            awaiting_idle: RefCell::default(),
        }))
    }

    fn is_open_project(&self, project_id: &str) -> bool {
        self.0.window.current_project_id().as_deref() == Some(project_id)
    }

    fn task_on_board(&self, task_id: &str) -> Option<Shared<Task>> {
        let board = self.0.stores.board.get();
        board.tasks.iter().find(|task| task.id == task_id).cloned()
    }

    /// The task as its own project has it.
    async fn read_task(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<Option<Shared<Task>>, CaughtError> {
        if self.is_open_project(project_id) {
            return Ok(self.task_on_board(task_id));
        }
        let detail = self.0.window.task_detail(project_id, task_id).await?;
        Ok(detail.map(|detail| Shared::new(detail.task)))
    }

    /// Call it for each session that starts. A task has one turn.
    pub fn schedule(&self, session: &Session) {
        let task_id = &session.task_id;
        if session.transient == Some(true)
            || session.status != SessionStatus::Running
            || task_id.is_empty()
            || self.0.asked.borrow().contains(task_id)
            || self.0.waiting.borrow().contains_key(task_id)
        {
            return;
        }
        let config = self.0.stores.config.get();
        if config.config.auto_name_asked_task_ids.contains(task_id) {
            self.0.asked.borrow_mut().insert(task_id.clone());
            return;
        }
        // A task of another project is read when the time is over.
        if self.is_open_project(&session.project_id)
            && !self
                .task_on_board(task_id)
                .is_some_and(|task| can_be_named(&task))
        {
            return;
        }
        if !automation_agent_can_name(&config) {
            return;
        }
        let (this, session) = (self.clone(), session.clone());
        let timer = self.0.timers.set_timeout(
            WAIT_BEFORE_NAMING_MS,
            Box::new(move || {
                this.0.waiting.borrow_mut().remove(&session.task_id);
                this.0.asked.borrow_mut().insert(session.task_id.clone());
                let names = this.clone();
                this.run(async move { names.generate_title(&session).await });
            }),
        );
        self.0.waiting.borrow_mut().insert(task_id.clone(), timer);
    }

    fn run(&self, work: impl Future<Output = ()> + 'static) {
        drop(start(|rest| self.0.window.spawn(rest), work));
    }

    /// A title that could not be written leaves the task as it is, and nobody is told.
    async fn generate_title(&self, session: &Session) {
        let Ok(Some(task)) = self.read_task(&session.project_id, &session.task_id).await else {
            return;
        };
        if !can_be_named(&task) {
            return;
        }
        let sessions = self.0.stores.sessions.get();
        let is_running = sessions
            .sessions
            .iter()
            .find(|entry| entry.id == session.id)
            .is_some_and(|entry| entry.status == SessionStatus::Running);
        if !is_running {
            return;
        }
        self.remember_asked(&session.task_id);
        let input = AgentSummarizeInput {
            prompt: task.description.clone(),
            project_id: Some(Some(session.project_id.clone())),
            task_id: Some(Some(session.task_id.clone())),
        };
        if let Ok(AgentSummarizeResult::Ok { title, .. }) = self.0.window.summarize(&input).await
            && !title.is_empty()
        {
            self.rename_at_idle_edge(PendingRename {
                task_id: session.task_id.clone(),
                session_id: session.id.clone(),
                project_id: session.project_id.clone(),
                title,
            });
        }
    }

    /// Keeps the next start of the app from trying the task again.
    fn remember_asked(&self, task_id: &str) {
        let config = self.0.stores.config.get();
        let asked = &config.config.auto_name_asked_task_ids;
        if asked.iter().any(|asked| asked == task_id) {
            return;
        }
        let asked: Vec<&str> = asked.iter().map(String::as_str).chain([task_id]).collect();
        let mut patch = ConfigPatch::default();
        patch
            .0
            .insert("autoNameAskedTaskIds".to_owned(), json!(asked));
        self.0.window.update_config(patch);
    }

    fn idle_edge(&self, session_id: &str) -> IdleEdge {
        let state = self.0.stores.sessions.get();
        let session = state
            .sessions
            .iter()
            .find(|session| session.id == session_id);
        if session.is_none_or(|session| session.status != SessionStatus::Running) {
            IdleEdge::Drop
        } else if requires_user_interaction(state.session_activity.get(session_id).copied()) {
            IdleEdge::Apply
        } else {
            IdleEdge::Wait
        }
    }

    fn stop_waiting_for_idle(&self, task_id: &str) {
        let listening = self.0.awaiting_idle.borrow_mut().remove(task_id);
        drop(listening);
    }

    fn rename_at_idle_edge(&self, rename: PendingRename) {
        self.stop_waiting_for_idle(&rename.task_id);
        match self.idle_edge(&rename.session_id) {
            IdleEdge::Apply => self.apply(rename),
            IdleEdge::Drop => {}
            IdleEdge::Wait => {
                let (this, task_id) = (self.clone(), rename.task_id.clone());
                let listening = self.0.stores.sessions.subscribe(move |_, _| {
                    let edge = this.idle_edge(&rename.session_id);
                    if matches!(edge, IdleEdge::Wait) {
                        return;
                    }
                    this.stop_waiting_for_idle(&rename.task_id);
                    if matches!(edge, IdleEdge::Apply) {
                        this.apply(rename.clone());
                    }
                });
                self.0.awaiting_idle.borrow_mut().insert(task_id, listening);
            }
        }
    }

    fn apply(&self, rename: PendingRename) {
        let names = self.clone();
        self.run(async move { names.save_title(rename).await });
    }

    async fn save_title(&self, rename: PendingRename) {
        let PendingRename {
            task_id,
            project_id,
            title,
            ..
        } = rename;
        match self.read_task(&project_id, &task_id).await {
            // The user may have named it while the agent worked.
            Ok(Some(task)) if is_placeholder_title(&task.title, &task.id) => {}
            Ok(_) => return,
            Err(error) => {
                tracing::warn!(
                    "[AUTO-NAME] Could not read the task before renaming it: {}",
                    error.message
                );
                return;
            }
        }
        let saved = match self
            .0
            .window
            .rename_task(&task_id, &title, &project_id)
            .await
        {
            Ok(saved) => Shared::new(saved),
            Err(error) => {
                self.tell_failure(&project_id, &error);
                return;
            }
        };
        if !self.is_open_project(&project_id) {
            // The main process does not tell this window of a change the window made itself.
            self.0.stores.projects.invalidate(&project_id);
            return;
        }
        self.0.stores.board.set(|board| {
            for tasks in [&mut board.tasks, &mut board.archived_tasks] {
                tasks.change(|tasks| {
                    for task in tasks.iter_mut().filter(|task| task.id == saved.id) {
                        *task = saved.clone();
                    }
                });
            }
        });
        let message = t!(
            "\"{taskTitle}\" replaces the placeholder title.",
            taskTitle = saved.title.as_str()
        );
        let window = Rc::clone(&self.0.window);
        self.0.window.add_toast(NewToast {
            stay: ToastStay::Timed {
                duration_ms: Some(Number::from(RENAMED_TOAST_MS)),
            },
            on_open: Some(Callback::new(move || {
                window.open_task(&project_id, &task_id)
            })),
            ..NewToast::timed(ToastVariant::Info, t!("Task renamed"), message)
        });
    }

    /// Only the project on screen has a toast. In another one it would name nothing the user can see.
    fn tell_failure(&self, project_id: &str, error: &CaughtError) {
        if !self.is_open_project(project_id) {
            tracing::warn!(
                "[AUTO-NAME] Could not rename a task in a background project: {}",
                error.message
            );
            return;
        }
        let sentence = t!("The new title was not saved.");
        let text = ipc_failure_toast_fields_or(error, Some(""), Some(&sentence));
        self.0.window.add_toast(NewToast {
            reported: text.reported,
            ..NewToast::timed(
                ToastVariant::Error,
                t!("Couldn't rename task"),
                text.message,
            )
        });
    }
}
