//! The windows inside the app: `src/renderer/window-manager/` of the original, one module per file under the
//! same name.
//!
//! - **A layer of windows is a [`WindowManager`].** The app has five, and [`window_managers`] gives them.
//! - **An action is a method of the layer**, under its name in the original, and needs no component:
//!   `window_managers().board.open_window(OpenWindow { anchor, title, ..OpenWindow::default() })`.
//! - **A component reads a layer's store** with `kangentic_ui_hooks::reactive::use_store(manager.store(), ...)`.

pub mod app;
pub mod bridge;
pub mod components;
pub mod context;
pub mod dnd;
pub mod hmr;
pub mod light_dismiss;
pub mod persistence;
pub mod store;
pub mod terminal;
pub mod tiling;
pub mod views;

// The names of the original's `index.ts`. `isWindowDormant` is a method of `ManagedWindow`.
pub use app::{
    AppHost, WindowsApp, WindowsHost, WindowsParts, use_windows_app, use_windows_app_provider,
};
pub use components::{WindowContent, WindowLayer, WindowManagerLayer, portal_host};
pub use context::{
    RevealTask, TaskDetailRenderInput, WindowManagerContext, WindowManagerLayerOptions,
    use_window_manager, use_window_manager_provider,
};
pub use hmr::clear_snap_preview_dom;
pub use persistence::workspace_saver::WorkspaceSaver;
pub use store::types::{
    FractionalRect, ManagedWindow, SnapEdge, TileNode, TileTree, WindowContentKind, WindowState,
};
pub use store::window_store::{OpenWindow, WindowManager, WindowManagers, window_managers};
pub use tiling::host_arrangement::{is_host_arranged, window_ids_in_reading_order};
pub use views::{
    ArtifactsViewInput, BoardTaskDetail, ConversationBodyLook, ConversationInput, ConversationView,
    TaskWorkflowPanelInput, WindowViews,
};
