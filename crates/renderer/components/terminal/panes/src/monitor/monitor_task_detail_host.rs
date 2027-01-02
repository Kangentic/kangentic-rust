//! What a task window over the monitor knows of its task, whose project may not be the open one.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_types::{
    BacklogDemoteInput, BoardConfigGetShortcutsResultItem, BoardConfigGetShortcutsResultItemSource,
    Task, TaskDetailBundle, TaskDetailBundleShortcut, TaskDetailBundleShortcutSource,
    TaskMoveInput, TaskUnarchiveInput, TaskUpdateInput,
};
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields;
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores_board::screen::{BOARD, Life, Screens, use_effect_on, use_shown};
use kangentic_ui_stores_board::window::ToastVariant;
use kangentic_ui_stores_board::{Running, Shared, Subscription, rows};
use kangentic_ui_task_detail::task_detail_host::TaskDetailActions;
use kangentic_ui_task_detail::{TaskDetailHost, TaskDetailHostProvider};
use kangentic_ui_window_manager::TaskDetailRenderInput;
use kangentic_window_api::messages::{backlog, monitor, tasks};

use crate::monitor::monitor_detail_layer::MonitorDetailBody;
use crate::monitor::resync_board_after_monitor_write::resync_board_after_monitor_write;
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
    fn then_refresh<T: 'static>(
        &self,
        write: Running<Result<T, CaughtError>>,
    ) -> Running<Result<bool, CaughtError>> {
        let this = self.clone();
        self.0.page.start(async move {
            let written = write.await;
            this.refresh_after_write().await;
            written.map(|_| true)
        })
    }
}

impl TaskDetailActions for AwayTask {
    fn update_task(&self, input: TaskUpdateInput) -> Running<Result<Shared<Task>, CaughtError>> {
        let updated = self.0.page.ask(tasks::Update {
            input,
            project_id: self.project_id(),
        });
        let this = self.clone();
        self.0.page.start(async move {
            let updated = updated.await?;
            this.refresh_after_write().await;
            Ok(Shared::new(updated))
        })
    }

    fn delete_task(&self, task_id: &str) -> Running<Result<(), CaughtError>> {
        let deleted = self.0.page.ask(tasks::Delete {
            id: task_id.to_owned(),
            project_id: self.project_id(),
        });
        let this = self.clone();
        self.0.page.start(async move {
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
        })
    }

    /// It never asks the person first.
    fn move_task(&self, input: TaskMoveInput, _: bool) -> Running<Result<bool, CaughtError>> {
        self.then_refresh(self.0.page.ask(tasks::Move {
            input,
            project_id: self.project_id(),
        }))
    }

    fn unarchive_task(&self, input: TaskUnarchiveInput) -> Running<Result<bool, CaughtError>> {
        self.then_refresh(self.0.page.ask(tasks::Unarchive {
            input,
            project_id: self.project_id(),
        }))
    }

    fn send_to_backlog(&self, task_id: &str) -> Running<Result<(), CaughtError>> {
        let demoted = self.0.page.ask(backlog::Demote {
            input: BacklogDemoteInput {
                task_id: task_id.to_owned(),
                priority: None,
                labels: None,
            },
            project_id: self.project_id(),
        });
        let this = self.clone();
        self.0.page.start(async move {
            let demoted = demoted.await;
            this.resync_board();
            demoted.map(|_| ())
        })
    }

    fn archive_task(&self, _: &str) {}

    fn update_attachment_count(&self, _: &str, _: i32) {}

    fn refresh(&self) -> Running<()> {
        self.refresh_after_write()
    }

    fn is_move_confirm_pending(&self) -> bool {
        false
    }

    fn open_column_manager(&self, _: &str) {}

    /// No title is newer than the one the core gave.
    fn use_live_task_title(&self, _: &str) -> Option<String> {
        None
    }
}

fn shortcut(shortcut: &TaskDetailBundleShortcut) -> BoardConfigGetShortcutsResultItem {
    BoardConfigGetShortcutsResultItem {
        id: shortcut.id.clone(),
        label: shortcut.label.clone(),
        icon: shortcut.icon.clone(),
        command: shortcut.command.clone(),
        source: match shortcut.source {
            TaskDetailBundleShortcutSource::Team => BoardConfigGetShortcutsResultItemSource::Team,
            TaskDetailBundleShortcutSource::Local => BoardConfigGetShortcutsResultItemSource::Local,
        },
    }
}

/// The host of a task's window from what the core gave.
#[derive(Clone, PartialEq)]
struct Given {
    host: TaskDetailHost,
    task: Shared<Task>,
}

fn given(bundle: &TaskDetailBundle, task: &AwayTask) -> Given {
    let host = TaskDetailHost {
        project_id: bundle.project_id.clone(),
        project_path: bundle.project_path.clone(),
        default_agent: bundle.default_agent.clone(),
        swimlanes: rows(bundle.swimlanes.clone()).into(),
        boards: bundle.boards.clone(),
        shortcuts: Shared::new(bundle.shortcuts.iter().map(shortcut).collect()),
        config: Rc::new(bundle.config.clone()),
        shortcuts_suppressed: false,
        can_open_conversation: false,
        has_column_manager: false,
        actions: Rc::new(task.clone()),
    };
    Given {
        host,
        task: Shared::new(bundle.task.clone()),
    }
}

/// Reads the task, and draws its window in its host. The window closes when there is no such task.
///
/// It has `input` itself and not a function that draws with it: a callback stays the same one when what it holds
/// changes, and then the window would not hear that another one has the focus.
#[component]
pub fn MonitorTaskDetailHost(
    project_id: String,
    task_id: String,
    input: TaskDetailRenderInput,
) -> Element {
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
    let given = use_memo_with((bundle(), task), |(bundle, task)| {
        bundle.as_ref().map(|bundle| given(bundle, task))
    });
    let Some(Given { host, task }) = given else {
        return VNode::empty();
    };
    let value = TaskDetailHost {
        shortcuts_suppressed: board_manager_open || settings_open,
        ..host
    };
    rsx! {
        TaskDetailHostProvider { value,
            MonitorDetailBody { task, input }
        }
    }
}
