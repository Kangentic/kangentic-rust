//! What a task window over the monitor knows of its task, whose project may not be the open one.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_artifact_viewer::bridge::messages::{backlog, monitor, tasks};
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    BacklogDemoteInput, Task, TaskDetailBundle, TaskMoveInput, TaskUnarchiveInput, TaskUpdateInput,
};
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields;
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores_board::screen::{BOARD, Life, Screens, use_effect_on, use_shown};
use kangentic_ui_stores_board::window::ToastVariant;
use kangentic_ui_stores_board::{Running, Shared, Subscription};

use kangentic_ui_windows::TaskDetailRenderInput;

use crate::monitor_detail_layer::MonitorDetailBody;
use crate::open::{AwayTaskDetailHost, TaskDetailWrites, Written};
use crate::resync_board_after_monitor_write::resync_board_after_monitor_write;
use crate::terminals_page::{TerminalsPage, use_terminals_page};

struct Inner {
    page: TerminalsPage,
    screens: Screens,
    project_id: String,
    task_id: String,
    /// Counts the questions. The answer to an older one is not shown.
    generation: Cell<u64>,
    bundle: Signal<Option<Shared<TaskDetailBundle>>>,
    onunavailable: Callback<()>,
    /// The component's.
    life: Life,
}

/// The task of one window. A clone is the same one.
#[derive(Clone)]
struct AwayTask(Rc<Inner>);

impl PartialEq for AwayTask {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl AwayTask {
    fn next_generation(&self) -> u64 {
        self.0.generation.set(self.0.generation.get() + 1);
        self.0.generation.get()
    }

    /// Reads the task, and shows it unless it was asked for again meanwhile.
    fn read(&self) -> Running<()> {
        let generation = self.next_generation();
        let bundle = self.0.page.ask(monitor::GetTaskDetail {
            project_id: self.0.project_id.clone(),
            task_id: self.0.task_id.clone(),
        });
        let this = self.clone();
        self.0.page.start(async move {
            match bundle.await {
                Ok(bundle) => {
                    if generation == this.0.generation.get() && !this.0.life.is_over() {
                        this.show(bundle);
                    }
                }
                Err(error) => {
                    tracing::error!(
                        error = error.message,
                        "[monitor] Failed to load task detail bundle"
                    );
                    let window = &this.0.page.window;
                    window.report_failure("monitor", "task_detail_bundle", &error);
                }
            }
        })
    }

    fn show(&self, bundle: Option<TaskDetailBundle>) {
        let _screens = self.0.screens.enter();
        match bundle {
            Some(bundle) => {
                let mut shown = self.0.bundle;
                shown.set(Some(Shared::new(bundle)));
            }
            None => self.0.onunavailable.call(()),
        }
    }

    fn resync_board(&self) {
        resync_board_after_monitor_write(&self.0.page, &self.0.project_id);
    }

    fn refresh_after_write(&self) -> Running<()> {
        self.resync_board();
        self.read()
    }

    fn project_id(&self) -> Option<String> {
        Some(self.0.project_id.clone())
    }

    /// Shows the task as it is after a write that is under way, whether that works or not.
    fn then_refresh<T: 'static>(&self, write: Running<Result<T, CaughtError>>) -> Written<()> {
        let this = self.clone();
        Box::pin(self.0.page.start(async move {
            let written = write.await;
            this.refresh_after_write().await;
            written.map(|_| ())
        }))
    }
}

impl TaskDetailWrites for AwayTask {
    fn update_task(&self, input: TaskUpdateInput) -> Written<Task> {
        let updated = self.0.page.ask(tasks::Update {
            input,
            project_id: self.project_id(),
        });
        let this = self.clone();
        Box::pin(self.0.page.start(async move {
            let updated = updated.await?;
            this.refresh_after_write().await;
            Ok(updated)
        }))
    }

    fn delete_task(&self, task_id: &str) -> Written<()> {
        let deleted = self.0.page.ask(tasks::Delete {
            id: task_id.to_owned(),
            project_id: self.project_id(),
        });
        let this = self.clone();
        Box::pin(self.0.page.start(async move {
            let deleted = deleted.await;
            if let Err(error) = &deleted {
                let fields = ipc_failure_toast_fields(error);
                let title = t!("Couldn't delete task");
                let mut toast = NewToast::timed(ToastVariant::Error, title, fields.message);
                toast.reported = fields.reported;
                this.0.page.toasts.add_toast(toast);
            }
            this.resync_board();
            deleted
        }))
    }

    fn move_task(&self, input: TaskMoveInput) -> Written<()> {
        self.then_refresh(self.0.page.ask(tasks::Move {
            input,
            project_id: self.project_id(),
        }))
    }

    fn unarchive_task(&self, input: TaskUnarchiveInput) -> Written<()> {
        self.then_refresh(self.0.page.ask(tasks::Unarchive {
            input,
            project_id: self.project_id(),
        }))
    }

    fn send_to_backlog(&self, task_id: &str) -> Written<()> {
        let demoted = self.0.page.ask(backlog::Demote {
            input: BacklogDemoteInput {
                task_id: task_id.to_owned(),
                priority: None,
                labels: None,
            },
            project_id: self.project_id(),
        });
        let this = self.clone();
        Box::pin(self.0.page.start(async move {
            let demoted = demoted.await;
            this.resync_board();
            demoted.map(|_| ())
        }))
    }

    fn refresh(&self) -> LocalBoxFuture<'static, ()> {
        Box::pin(self.refresh_after_write())
    }
}

/// The writes of one task, as the host has them.
#[derive(Clone)]
struct Writes(Rc<dyn TaskDetailWrites>);

/// Reads the task, and draws its window in its host. The window closes when there is no such task.
///
/// It has `input` itself and not a function that draws with it: a callback stays the same one when what it holds
/// changes, and then the window would not hear that another one has the focus.
#[component]
pub fn MonitorTaskDetailHost(project_id: String, task_id: String, input: TaskDetailRenderInput) -> Element {
    let request_close = input.request_close;
    let onunavailable = use_callback(move |()| request_close.call(()));
    let page = use_terminals_page();
    let bundle = use_signal(|| None);
    let life = use_hook(Life::default);
    use_hook({
        let life = life.clone();
        move || Rc::new(life.end_on_drop())
    });
    let screens = Screens::here();
    let task = use_memo_with((project_id, task_id), |(project_id, task_id)| {
        AwayTask(Rc::new(Inner {
            page: page.clone(),
            screens,
            project_id: project_id.clone(),
            task_id: task_id.clone(),
            generation: Cell::new(0),
            bundle,
            onunavailable,
            life,
        }))
    });
    let snapshot_generation = use_store(page.monitor().store(), |state| state.snapshot_generation);
    let settings_open = use_store(page.configs.store(), |state| state.settings_open);
    let board_manager_open = use_shown(&BOARD, (), |board, ()| board.board_manager_open);
    use_effect_on((task.clone(), snapshot_generation), |(task, _)| {
        drop(task.read());
        let task = task.clone();
        Subscription::new(move || {
            task.next_generation();
        })
    });
    let shown_task = use_memo_with(bundle(), |bundle| {
        bundle.as_ref().map(|bundle| Shared::new(bundle.task.clone()))
    });
    let writes = use_memo_with(task, |task| Writes(Rc::new(task.clone())));
    let (Some(bundle), Some(shown_task)) = (bundle(), shown_task) else {
        return VNode::empty();
    };
    let host = AwayTaskDetailHost {
        bundle,
        writes: writes.0,
        shortcuts_suppressed: board_manager_open || settings_open,
    };
    let drawn = rsx! {
        MonitorDetailBody { task: shown_task, input }
    };
    page.terminals().task_detail_host(host, drawn)
}
