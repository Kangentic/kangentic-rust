//! What the root of the main window works with: every store, the windows inside the page, and what later crates do
//! for it.
//!
//! Whoever starts the app makes one [`MainWindow`] and keeps it in a `GlobalSignal`, so that a live update of the
//! code does not reset it.

pub mod auto_name_scheduler;
mod auto_names;
pub mod event_sound_player;
pub mod focus_top_board_terminal;
mod frame_host;
mod page;
pub mod placeholder_title;
mod sounds;

use std::ops::Deref;
use std::rc::Rc;

use crate::app::conversation_expired_toast::ConversationExpiredWindow;
use crate::hooks::use_agent_driven_invalidation::{
    AgentChange, AgentPush, AgentPushPage, AgentPushWindow,
};
use crate::main_window::auto_name_scheduler::AutoNameWindow;
use crate::main_window::event_sound_player::{EventSoundPlayer, OpenSound, SoundSource};
use crate::main_window::focus_top_board_terminal::BoardCover;
use dioxus::prelude::Element;
use futures_util::future::LocalBoxFuture;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::language;
use kangentic_shared_types::{
    AgentSummarizeInput, AgentSummarizeResult, ArtifactPublishEndedEvent, ConfigPatch,
    ConversationExpiredNotice, DesignGuideChangedEvent, LocalArtifactsChangedEvent, Task,
    TaskDetailBundle,
};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::session_update_coalescer::SessionUpdates;
use kangentic_ui_hooks::window::{Answer, HooksWindow};
use kangentic_ui_stores::toasts::{Callback, NewToast};
use kangentic_ui_stores_board::window::Window as _;
use kangentic_ui_stores_board::{Shared, Subscription, start};
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_text::open::AgentWaitKindOf;
use kangentic_ui_utils_text::terminal::terminal_webgl::WebglAttachments;
use kangentic_ui_window_manager::app::WindowsApp;
use kangentic_window_api::messages::tasks::TakeConversationExpired;
use kangentic_window_api::messages::{Push, agent, backlog, monitor, swimlanes, tasks};
use serde_json::json;

use crate::app_window::AppStores;
use crate::hooks::use_project_switch_effect::ShownProject;
use auto_names::NamesByTask;
pub use page::BrowserMainPage;
pub use sounds::SoundRoom;

/// What the root asks of parts that are ported after it. Those that draw draw one component, with no properties.
pub trait MainWindowOutside {
    /// `reopenCommandTerminalPanelAfterRestart`. Nobody waits for it.
    fn reopen_command_terminal_panel(&self, project_id: &str);
    /// `receivePopOutOpenSet`, which `ui-stores-board` has for whoever has the parts of its `PopOutApp`.
    fn pop_outs_changed(&self, open_instance_keys: Vec<String>);
    /// `handleArtifactsChanged`
    fn artifacts_changed(&self, event: &LocalArtifactsChangedEvent);
    /// `toastPublishEnded`
    fn publish_ended(&self, event: &ArtifactPublishEndedEvent);
    /// `receiveDesignGuideChanged`
    fn design_guide_changed(&self, event: &DesignGuideChangedEvent);
    /// `agentWaitKind`
    fn agent_wait_kind(&self) -> AgentWaitKindOf;

    /// `AppLayout`
    fn app_layout(&self) -> Element;
    /// `ActivityDebugOverlay`
    fn activity_debug_overlay(&self) -> Element;
    /// `DevtoolsBootstrap`. Only a development build asks for it.
    fn devtools_bootstrap(&self) -> Element;
    /// `TestHarness`. Only a preview asks for it.
    fn test_harness(&self) -> Element;
}

/// The page around the main window.
pub trait MainPage {
    /// Calls `listener` each time the computer is back on a network, until what comes back is dropped.
    fn on_online(&self, listener: Box<dyn Fn()>) -> Subscription;
    /// The same, for the moment before the page goes.
    fn on_before_unload(&self, listener: Box<dyn Fn()>) -> Subscription;
    /// Opens a sound. `on_over` tells its end, or that it broke.
    fn open_sound(&self, source: SoundSource, on_over: Rc<dyn Fn()>) -> Rc<dyn OpenSound>;
    /// Puts the keyboard in the terminal the board shows, if there is one and it is free.
    fn focus_board_terminal(&self, cover: &BoardCover<'_>);
    /// Logs how long it is from now to the next frame, which shows the root for the first time. Only a
    /// development build asks for it. Dropping what comes back stops it.
    fn time_mount(&self) -> Subscription;
}

/// The parts of a [`MainWindow`].
pub struct MainWindowParts {
    pub stores: AppStores,
    pub windows: WindowsApp,
    pub outside: Rc<dyn MainWindowOutside>,
    pub shown_project: ShownProject,
    pub page: Rc<dyn MainPage>,
    /// The updates on their way to the session store.
    pub updates: SessionUpdates,
    /// Which terminals draw with the graphics card.
    pub webgl: WebglAttachments,
    /// `dev.isEphemeralPreview`, which the window is started with.
    pub is_ephemeral_preview: bool,
}

struct Inner {
    parts: MainWindowParts,
    names: NamesByTask,
    sounds: EventSoundPlayer<SoundRoom>,
}

/// The main window, for its root. A clone is the same one.
#[derive(Clone)]
pub struct MainWindow(Rc<Inner>);

impl PartialEq for MainWindow {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for MainWindow {
    type Target = MainWindowParts;

    fn deref(&self) -> &MainWindowParts {
        &self.0.parts
    }
}

impl MainWindow {
    #[must_use]
    pub fn new(parts: MainWindowParts) -> Self {
        Self(Rc::new(Inner {
            names: NamesByTask::new(&parts.stores),
            sounds: EventSoundPlayer::new(Rc::new(SoundRoom::new(&parts))),
            parts,
        }))
    }

    /// The sounds of the notices. The settings play one through it too.
    #[must_use]
    pub fn sounds(&self) -> &EventSoundPlayer<SoundRoom> {
        &self.0.sounds
    }

    /// Names tasks whose title says nothing.
    pub(crate) fn names(&self) -> &NamesByTask {
        &self.0.names
    }

    /// The window the notices of an ended conversation show in.
    pub(crate) fn notices(&self) -> Rc<dyn ConversationExpiredWindow> {
        Rc::new(self.stores.clone())
    }

    /// What loads the board again after a change that this window did not make.
    pub(crate) fn agent_pushes(&self) -> AgentPushPage {
        AgentPushPage {
            window: Rc::new(self.stores.clone()),
            timers: Rc::clone(&self.stores.window.parts.timers),
            updates: self.updates.clone(),
            projects: self.stores.configs.project_cache().clone(),
        }
    }

    /// The open project's id.
    pub(crate) fn project_id(&self) -> Option<String> {
        self.stores.project_id()
    }

    /// The task with this id on the board that shows.
    pub(crate) fn task(&self, task_id: &str) -> Option<Shared<Task>> {
        let board = self.stores.board.get();
        board.tasks.iter().find(|task| task.id == task_id).cloned()
    }

    /// A click that opens a task, or none without a project.
    pub(crate) fn opens_task(&self, project_id: Option<&str>, task_id: &str) -> Option<Callback> {
        let project_id = project_id.filter(|id| !id.is_empty())?;
        Some(
            self.stores
                .opens_task(project_id.to_owned(), task_id.to_owned()),
        )
    }

    /// Shows a toast, and gives back its id.
    pub(crate) fn toast(&self, toast: NewToast) -> String {
        self.stores.toasts.add_toast(toast)
    }

    /// Hears what the main process tells this window, until what comes back is dropped.
    pub(crate) fn hear<Message: Push>(
        &self,
        listener: impl Fn(&Self, Message) + 'static,
    ) -> Subscription {
        let app = self.clone();
        self.stores
            .window
            .hear(move |message| listener(&app, message))
    }

    /// Runs `work` up to its first wait at once, and the rest without anybody waiting for it.
    pub(crate) fn run(&self, work: impl Future<Output = ()> + 'static) {
        drop(start(|rest| self.stores.window.spawn(rest), work));
    }

    /// Runs work that nobody waits for, and leaves its failure to the page.
    pub(crate) fn run_unhandled<T: 'static>(
        &self,
        work: impl Future<Output = Result<T, CaughtError>> + 'static,
    ) {
        self.stores.window.run_unhandled(work);
    }
}

impl Spawn for AppStores {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.window.parts.spawn.spawn(work);
    }
}

impl HooksWindow for AppStores {
    fn current_project_id(&self) -> Option<String> {
        self.project_id()
    }

    fn add_toast(&self, toast: NewToast) {
        self.toasts.add_toast(toast);
    }

    fn open_task(&self, project_id: &str, task_id: &str) {
        Self::open_task(self, project_id, task_id);
    }

    fn local_time(&self) -> LocalTime {
        LocalTime {
            now: self.window.now() as f64,
            zone: self.window.parts.page.time_zone(),
            locale: language(),
        }
    }
}

impl ConversationExpiredWindow for AppStores {
    fn take_conversation_expired(
        &self,
        project_id: &str,
    ) -> Answer<Vec<ConversationExpiredNotice>> {
        self.window.ask(TakeConversationExpired {
            project_id: project_id.to_owned(),
        })
    }
}

impl AutoNameWindow for AppStores {
    fn task_detail(&self, project_id: &str, task_id: &str) -> Answer<Option<TaskDetailBundle>> {
        self.window.ask(monitor::GetTaskDetail {
            project_id: project_id.to_owned(),
            task_id: task_id.to_owned(),
        })
    }

    fn summarize(&self, input: &AgentSummarizeInput) -> Answer<AgentSummarizeResult> {
        self.window.ask(agent::Summarize {
            input: input.clone(),
        })
    }

    fn rename_task(&self, task_id: &str, title: &str, project_id: &str) -> Answer<Task> {
        let input = json!({ "id": task_id, "title": title });
        self.window
            .ask_json::<tasks::Update>(json!({ "input": input, "projectId": project_id }))
    }

    fn update_config(&self, patch: ConfigPatch) {
        self.window.run_unhandled(self.configs.update_config(patch));
    }
}

impl AgentPushWindow for AppStores {
    fn on_agent_push(&self, hear: Rc<dyn Fn(AgentPush)>) -> Subscription {
        let on = |hear: &Rc<dyn Fn(AgentPush)>| {
            let hear = Rc::clone(hear);
            move |change, project_id| hear(AgentPush { change, project_id })
        };
        let window = &self.window;
        let (created, updated, deleted, column) = (on(&hear), on(&hear), on(&hear), on(&hear));
        let (resync, pr_link, mobile, automation) = (on(&hear), on(&hear), on(&hear), on(&hear));
        let (other_window, backlog, colors) = (on(&hear), on(&hear), on(&hear));
        let hearing = [
            window.hear(move |task: tasks::OnCreatedByAgent| {
                let change = AgentChange::TaskCreated {
                    task_id: task.task_id,
                    title: task.task_title,
                    column_name: task.column_name,
                };
                created(change, task.project_id);
            }),
            window.hear(move |task: tasks::OnUpdatedByAgent| {
                let change = AgentChange::TaskUpdated {
                    task_id: task.task_id,
                    title: task.task_title,
                };
                updated(change, task.project_id);
            }),
            window.hear(move |task: tasks::OnDeletedByAgent| {
                let change = AgentChange::TaskDeleted {
                    title: task.task_title,
                };
                deleted(change, task.project_id);
            }),
            window.hear(move |push: tasks::OnSessionResync| {
                resync(AgentChange::SessionResync, push.project_id);
            }),
            window.hear(move |push: tasks::OnPrLinkChanged| {
                pr_link(AgentChange::PrLinkChanged, push.project_id);
            }),
            window.hear(move |push: tasks::OnMovedByMobile| {
                mobile(AgentChange::MovedByMobile, push.project_id);
            }),
            window.hear(move |push: tasks::OnMovedByAutomation| {
                automation(AgentChange::MovedByAutomation, push.project_id);
            }),
            window.hear(move |push: tasks::OnChangedInOtherWindow| {
                other_window(AgentChange::ChangedInOtherWindow, push.project_id);
            }),
            window.hear(move |changed: swimlanes::OnUpdatedByAgent| {
                let change = AgentChange::ColumnChanged {
                    name: changed.swimlane_name,
                };
                column(change, changed.project_id);
            }),
            window.hear(move |push: backlog::OnChangedByAgent| {
                backlog(AgentChange::BacklogChanged, push.project_id);
            }),
            window.hear(move |_: backlog::OnLabelColorsChanged| {
                colors(AgentChange::LabelColorsChanged, None);
            }),
        ];
        Subscription::new(move || drop(hearing))
    }

    fn load_board(&self) {
        drop(self.board.load_board());
    }

    fn load_backlog(&self) {
        drop(self.backlog.load_backlog());
    }

    fn load_config(&self) {
        drop(self.configs.load_config());
    }
}
