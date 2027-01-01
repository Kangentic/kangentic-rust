use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::failures::panel_error_boundary::PanelErrorBoundary;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_stores_board::{Shared, Subscription};

use super::conversation_window::ConversationWindow;
use super::task_detail_window::TaskDetailWindowProps;
use super::window_title_bar::WindowTitleBar;
use crate::app::use_windows_app;
use crate::context::{TaskDetailRenderInput, use_window_manager};
use crate::store::types::{ManagedWindow, WindowContentKind};

/// What a window shows, by its kind.
#[component]
pub fn WindowContent(
    window: Shared<ManagedWindow>,
    is_focused: bool,
    is_maximized: bool,
    title_bar_pointer_down: EventHandler<PointerEvent>,
    request_close: EventHandler<()>,
) -> Element {
    match window.kind {
        // The original loads this one when it is first needed, and shows a spinner until then.
        WindowContentKind::CommandTerminal => rsx! {
            PanelErrorBoundary { panel: "Command Terminal", message: t!("Failed to load the Command Terminal"),
                CommandTerminalContent { window, is_maximized }
            }
        },
        WindowContentKind::Conversation => rsx! {
            PanelErrorBoundary { panel: "Conversation", message: t!("Failed to load the Conversation"),
                ConversationWindow { window, is_focused, is_maximized, title_bar_pointer_down, request_close }
            }
        },
        WindowContentKind::TaskDetail => rsx! {
            PanelErrorBoundary { panel: "Task detail", message: t!("Failed to load this task"),
                TaskDetailContent { window, is_focused, is_maximized, title_bar_pointer_down, request_close }
            }
        },
    }
}

#[component]
fn CommandTerminalContent(window: Shared<ManagedWindow>, is_maximized: bool) -> Element {
    let app = use_windows_app();
    app.views.command_terminal(window, is_maximized)
}

/// A task as its layer draws one.
#[component]
fn TaskDetailContent(
    window: Shared<ManagedWindow>,
    is_focused: bool,
    is_maximized: bool,
    title_bar_pointer_down: EventHandler<PointerEvent>,
    request_close: EventHandler<()>,
) -> Element {
    let Some(render) = use_window_manager().layer.render_task_detail else {
        return rsx! {
            BoardTaskDetailContent { window, is_focused, is_maximized, title_bar_pointer_down, request_close }
        };
    };
    render.call(TaskDetailRenderInput {
        anchor: window.anchor.clone(),
        window_id: window.id.clone(),
        title: window.title.clone(),
        is_focused,
        is_maximized,
        initial_edit: window.initial_edit,
        title_bar_pointer_down,
        request_close,
    })
}

/// What the board gives the window of a task: the task as it is now, with what else the window is drawn with. `None`
/// while no task is found, and then the archive is asked for.
pub fn use_board_task_window(
    window: &ManagedWindow,
    (is_focused, is_maximized): (bool, bool),
    title_bar_pointer_down: EventHandler<PointerEvent>,
    request_close: EventHandler<()>,
) -> Option<TaskDetailWindowProps> {
    let app = use_windows_app();
    let is_retained = window.retained_project_id.is_some();
    let live_task = use_store(&app.board, {
        let anchor = window.anchor.clone();
        move |board| {
            let mut tasks = board.tasks.iter().chain(board.archived_tasks.iter());
            tasks
                .find(|task| !is_retained && task.id == anchor)
                .cloned()
        }
    });
    // The board has another project's tasks while a window is retained.
    let task = live_task.or_else(|| {
        let retained = &app.layers.retained_tasks;
        is_retained.then(|| retained.get(&window.anchor)).flatten()
    });
    use_effect_on(task.is_none() && !is_retained, {
        let app = app.clone();
        move |is_unresolved| {
            if !is_unresolved {
                return None;
            }
            // The task may be a finished one that is not loaded yet.
            app.board.set(|board| board.acquire_archive_view());
            if !app.board.get().archived_fully_loaded {
                app.host.spawn(app.host.load_archived_tasks());
            }
            Some(Subscription::new(move || {
                app.board.set(|board| board.release_archive_view());
            }))
        }
    });
    Some(TaskDetailWindowProps {
        task: task?,
        window_id: window.id.clone(),
        is_focused,
        is_maximized,
        initial_edit: window.initial_edit,
        title_bar_pointer_down,
        request_close,
        retained_project_id: window.retained_project_id.clone(),
        parked: window.parked,
    })
}

/// A task of the open project.
#[component]
fn BoardTaskDetailContent(
    window: Shared<ManagedWindow>,
    is_focused: bool,
    is_maximized: bool,
    title_bar_pointer_down: EventHandler<PointerEvent>,
    request_close: EventHandler<()>,
) -> Element {
    let look = (is_focused, is_maximized);
    if let Some(props) = use_board_task_window(&window, look, title_bar_pointer_down, request_close)
    {
        return use_windows_app().views.task_detail(props);
    }
    rsx! {
        div { class: "flex h-full w-full flex-col overflow-hidden",
            WindowTitleBar {
                title: window.title.clone(),
                window_id: window.id.clone(),
                is_maximized,
                onpress: title_bar_pointer_down,
                onclose: request_close,
            }
            div { class: "flex-1 min-h-0 flex items-center justify-center text-sm text-fg-faint",
                {t!("This task is no longer available.")}
            }
        }
    }
}
