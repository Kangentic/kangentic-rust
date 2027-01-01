//! `ipc-context.ts`, and the part of `register-all.ts` that makes it: what of the app can be another one a moment
//! later. That is its main window, the server for its agents' tools and the project that is open.
//!
//! The rest of the original's `IpcContext` are parts that stay the same for as long as the app runs. Whoever needs one
//! gets it when it is made, so they are not here.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use kangentic_ipc_task_handlers::projects::{OpenedProjects, ShownProject};
use kangentic_ipc_task_lifecycle::app::ToolServer;
use kangentic_workflows::agent::agent_app::McpConnection;
use serde_json::Value;

use crate::app::{Failure, OpenProject};
use crate::register_all::send_to_renderer::Renderer;

/// The main window of the app.
pub trait AppWindow: Renderer {
    /// Whether it has the user's focus.
    fn is_focused(&self) -> bool;

    /// `flashFrame(true)`: its button asks for attention.
    fn flash_frame(&self);
}

/// The project the main window shows.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    id: String,
    path: String,
}

/// `IpcContext`. It is itself the window, the server and the open project for whoever asks for one of them, so nobody
/// keeps the one from before.
pub struct IpcContext {
    window: RefCell<Rc<dyn AppWindow>>,
    tool_server: RefCell<Option<Rc<dyn ToolServer>>>,
    shown: RefCell<Option<Shown>>,
    /// `recoveredProjects` and `snapshottedProjects`
    pub opened: OpenedProjects,
}

impl IpcContext {
    fn new(window: Rc<dyn AppWindow>, tool_server: Option<Rc<dyn ToolServer>>) -> Self {
        Self {
            window: RefCell::new(window),
            tool_server: RefCell::new(tool_server),
            shown: RefCell::default(),
            opened: OpenedProjects::default(),
        }
    }

    /// `mainWindow`
    #[must_use]
    pub fn window(&self) -> Rc<dyn AppWindow> {
        Rc::clone(&self.window.borrow())
    }

    /// `mcpServerHandle`, which is `None` until the server listens.
    #[must_use]
    pub fn tool_server(&self) -> Option<Rc<dyn ToolServer>> {
        self.tool_server.borrow().clone()
    }
}

impl OpenProject for IpcContext {
    fn id(&self) -> Option<String> {
        self.shown.borrow().as_ref().map(|shown| shown.id.clone())
    }

    fn path(&self) -> Option<String> {
        self.shown.borrow().as_ref().map(|shown| shown.path.clone())
    }

    fn close(&self) {
        self.shown.take();
    }
}

impl ShownProject for IpcContext {
    fn show(&self, project_id: &str, project_path: &str) {
        self.shown.replace(Some(Shown {
            id: project_id.to_owned(),
            path: project_path.to_owned(),
        }));
    }
}

impl Renderer for IpcContext {
    fn is_destroyed(&self) -> bool {
        self.window().is_destroyed()
    }

    fn send(&self, channel: &str, values: &[Value]) -> Result<(), Failure> {
        self.window().send(channel, values)
    }
}

impl AppWindow for IpcContext {
    /// A window that is closed has no focus.
    fn is_focused(&self) -> bool {
        let window = self.window();
        !window.is_destroyed() && window.is_focused()
    }

    fn flash_frame(&self) {
        let window = self.window();
        if !window.is_destroyed() {
            window.flash_frame();
        }
    }
}

impl ToolServer for IpcContext {
    fn connection(&self, project_id: &str) -> Option<McpConnection> {
        self.tool_server()?.connection(project_id)
    }
}

impl fmt::Debug for IpcContext {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IpcContext")
            .field("shown", &self.shown)
            .finish_non_exhaustive()
    }
}

/// Somebody asked for the app before it was registered.
#[derive(Debug, thiserror::Error)]
#[error("IPC not initialized -- call registerAllIpc first")]
pub struct NotRegistered;

/// The one registration of the app, which may not be there yet.
#[derive(Debug, Default)]
pub struct Registration(RefCell<Option<Rc<IpcContext>>>);

impl Registration {
    /// `registerAllIpc`. On macOS the app goes on without a window, and a click on its icon makes a new one. So only
    /// the first call registers, with `register`. A later one changes the window, and the server when it brings one.
    pub fn register(
        &self,
        window: Rc<dyn AppWindow>,
        tool_server: Option<Rc<dyn ToolServer>>,
        register: impl FnOnce(&Rc<IpcContext>),
    ) {
        if let Some(context) = self.context() {
            context.window.replace(window);
            if tool_server.is_some() {
                context.tool_server.replace(tool_server);
            }
            return;
        }
        let context = Rc::new(IpcContext::new(window, tool_server));
        self.0.replace(Some(Rc::clone(&context)));
        register(&context);
    }

    /// `getOptionalIpcContext`
    #[must_use]
    pub fn context(&self) -> Option<Rc<IpcContext>> {
        self.0.borrow().clone()
    }

    /// `requireContext`
    ///
    /// # Errors
    /// Before the app is registered.
    pub fn require(&self) -> Result<Rc<IpcContext>, NotRegistered> {
        self.context().ok_or(NotRegistered)
    }
}
