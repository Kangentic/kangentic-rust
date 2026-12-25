//! How the developer tools come up with the app, follow its settings and end with it (`index.ts`,
//! `install.ts`).
//!
//! The app has one [`Devtools`], and only a development build calls its [`Devtools::install`]. It calls
//! [`Devtools::refresh`] when a project opens or a setting changes, and [`Devtools::quit`] as it ends.
//!
//! The original also has each process that starts written down, by changing Node's own functions. Nothing can
//! be changed in here after the fact, so the app wraps what it starts processes with in
//! [`TracedProcesses`](kangentic_devtools::spawn_tracer::TracedProcesses) before it hands it out.

mod system;

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use indexmap::IndexMap;
use tokio::runtime::Handle;
use tokio::task::yield_now;

pub use system::{Launch, SystemMachinery, TerminalRecorders, TerminalTrace};

/// What the developer tools ask the app: `DevtoolsContext`. The rest of it is what the inspection server asks,
/// [`InspectedApp`](kangentic_devtools::server::app::InspectedApp).
pub trait DevtoolsContext: Send + Sync {
    fn project_root(&self) -> Option<String>;

    fn project_id(&self) -> Option<String>;

    /// The checkout the app runs from.
    fn worktree_path(&self) -> Option<String>;

    /// Settings, Developer, Inspection server.
    fn is_inspection_server_enabled(&self) -> bool;

    fn is_stall_profiler_enabled(&self) -> bool;

    fn is_ephemeral_preview(&self) -> bool;

    /// Every switch of the Developer settings, by its name.
    fn developer_flags(&self) -> IndexMap<String, bool>;
}

/// Where the inspection server listens, and for whom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bridge {
    pub project_root: String,
    pub port: u16,
    pub worktree_path: String,
    pub project_id: String,
}

/// The parts that are started and stopped. [`SystemMachinery`] has the real ones.
pub trait Machinery: Send + Sync {
    /// Keeps the trace of the terminals on disk, and samples the width an agent draws at.
    fn listen_to_terminals(&self);

    /// Drops the samples that wait.
    fn stop_sampling(&self);

    fn start_journal(&self, is_ephemeral_preview: bool, developer_flags: IndexMap<String, bool>);

    fn stop_journal(&self, reason: &str);

    fn is_profiling(&self) -> bool;

    fn start_profiler(&self);

    fn stop_profiler(&self);

    /// The port it listens on, or None when it found none.
    fn start_server(&self) -> Option<u16>;

    fn stop_server(&self);

    fn write_lockfile(&self, bridge: &Bridge);

    fn remove_lockfile(&self, project_root: &str);

    /// Attaches to the page of the main window, when there is one.
    fn attach_page(&self);

    fn detach_page(&self);
}

#[derive(Default)]
struct State {
    /// The project whose folder says where the server is, while it runs.
    active_project_root: Option<String>,
    has_quit: bool,
}

struct Installed {
    context: Arc<dyn DevtoolsContext>,
    machinery: Arc<dyn Machinery>,
    state: Mutex<State>,
}

/// The developer tools of the running app. They do nothing until they are installed.
#[derive(Default)]
pub struct Devtools {
    installed: OnceLock<Arc<Installed>>,
}

impl Devtools {
    /// `installDevtools(context)`. The journal starts one turn later, so it does not hold up the start of the
    /// app. A second call does nothing.
    pub fn install(
        &self,
        context: Arc<dyn DevtoolsContext>,
        machinery: Arc<dyn Machinery>,
        runtime: &Handle,
    ) {
        let installed = Arc::new(Installed {
            context,
            machinery,
            state: Mutex::default(),
        });
        if self.installed.set(Arc::clone(&installed)).is_err() {
            return;
        }
        installed.machinery.listen_to_terminals();
        runtime.spawn(async move {
            yield_now().await;
            let state = installed.state();
            if !state.has_quit {
                installed.start_journal();
                installed.reconcile_stall_profiler();
            }
        });
    }

    /// `notifyDevtoolsRefresh()`: starts and stops what the settings and the open project ask for.
    pub fn refresh(&self) {
        let Some(installed) = self.installed.get() else {
            return;
        };
        let mut state = installed.state();
        installed.reconcile_stall_profiler();
        let is_enabled = installed.context.is_inspection_server_enabled();
        let is_running = state.active_project_root.is_some();
        if is_enabled && !is_running {
            installed.start_bridge(&mut state);
        } else if !is_enabled && is_running {
            installed.tear_down_bridge(&mut state);
        }
    }

    /// The end of the app. It waits for nothing.
    pub fn quit(&self) {
        let Some(installed) = self.installed.get() else {
            return;
        };
        let mut state = installed.state();
        state.has_quit = true;
        installed.machinery.stop_sampling();
        installed.machinery.stop_profiler();
        installed.machinery.stop_journal("quit");
        installed.tear_down_bridge(&mut state);
    }
}

impl Installed {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn start_journal(&self) {
        let context = &self.context;
        (self.machinery).start_journal(context.is_ephemeral_preview(), context.developer_flags());
    }

    fn reconcile_stall_profiler(&self) {
        let is_wanted = self.context.is_stall_profiler_enabled();
        let is_running = self.machinery.is_profiling();
        if is_wanted && !is_running {
            self.machinery.start_profiler();
        } else if !is_wanted && is_running {
            self.machinery.stop_profiler();
        }
    }

    fn start_bridge(&self, state: &mut State) {
        let context = &self.context;
        let some_text = |text: Option<String>| text.filter(|text| !text.is_empty());
        let (Some(project_root), Some(project_id), Some(worktree_path)) = (
            some_text(context.project_root()),
            some_text(context.project_id()),
            some_text(context.worktree_path()),
        ) else {
            return;
        };
        let Some(port) = self.machinery.start_server() else {
            return;
        };
        let bridge = Bridge {
            project_root,
            port,
            worktree_path,
            project_id,
        };
        self.machinery.write_lockfile(&bridge);
        state.active_project_root = Some(bridge.project_root);
        self.machinery.attach_page();
    }

    fn tear_down_bridge(&self, state: &mut State) {
        if let Some(project_root) = state.active_project_root.take() {
            self.machinery.remove_lockfile(&project_root);
        }
        self.machinery.detach_page();
        self.machinery.stop_server();
    }
}
