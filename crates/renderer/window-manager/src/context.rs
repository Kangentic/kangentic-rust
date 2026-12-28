//! Gives one layer to everything drawn in it: its windows, what is different about it, and its snap preview.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::page::ElementRef;
use kangentic_ui_stores_board::Shared;

use crate::dnd::snap_preview_controller::SnapPreviewController;
use crate::store::geometry::ContainerSize;
use crate::store::types::ManagedWindow;
use crate::store::window_store::WindowManager;

/// What is different about a layer. It cannot change while the layer is on the page. A `Callback` in it belongs to
/// the component that made it, which has to be above the layer or the layer's own wrapper.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WindowManagerLayerOptions {
    /// The person cannot make a window smaller than this, in pixels.
    pub min_size: ContainerSize,
    /// Whether a window the person closes is hidden and not removed. Without it, every one is removed.
    pub should_park_on_close: Option<Callback<Shared<ManagedWindow>, bool>>,
    /// Draws a task's window. Without it, the task comes from the open project's board.
    pub render_task_detail: Option<Callback<TaskDetailRenderInput, Element>>,
    /// Shows a task, for a conversation that offers it. Without it, the layer has no place for one, and the offer
    /// is not drawn.
    pub reveal_task_detail: Option<Callback<RevealTask>>,
    /// The Command Terminal places its windows itself, so they have nothing to resize them with.
    pub host_arranged: bool,
    /// The layer has one window, which fills a window of the operating system. Its title bar moves that one.
    pub owns_os_window: bool,
}

/// The task to show, and its project where that is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevealTask {
    pub task_id: String,
    pub project_id: Option<String>,
}

/// What [`WindowManagerLayerOptions::render_task_detail`] gets.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskDetailRenderInput {
    /// On the board, a task. On the Agent Monitor and the Workflows page, a project and a task.
    pub anchor: String,
    pub window_id: String,
    pub title: String,
    pub is_focused: bool,
    pub is_maximized: bool,
    pub initial_edit: bool,
    pub title_bar_pointer_down: EventHandler<PointerEvent>,
    pub request_close: EventHandler<()>,
}

/// The layer that a component is in. A clone is the same one.
#[derive(Clone, PartialEq)]
pub struct WindowManagerContext {
    pub manager: WindowManager,
    pub layer: Rc<WindowManagerLayerOptions>,
    pub snap: SnapPreviewController,
}

/// `WindowManagerProvider`, and `useSnapPreviewController` for its preview: gives the layer to every component below.
/// What it gets when the component is first drawn counts for as long as that lives.
pub fn use_window_manager_provider(
    manager: &WindowManager,
    layer: &WindowManagerLayerOptions,
) -> WindowManagerContext {
    use_context_provider(|| WindowManagerContext {
        manager: manager.clone(),
        layer: Rc::new(layer.clone()),
        snap: SnapPreviewController::new(ElementRef::default()),
    })
}

/// The layer this component is in. Read its windows with `use_store(use_window_manager().manager.store(), ...)`.
#[must_use]
pub fn use_window_manager() -> WindowManagerContext {
    use_context::<WindowManagerContext>()
}
