//! The app as the inspection server asks for it. It answers on threads of the link, and what lives on the desk's thread is
//! asked there.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use kangentic_app_config::config::ConfigManager;
use kangentic_app_core::program::ProgramFacts;
use kangentic_app_core::running::tool_server::AgentToolServer;
use kangentic_app_core::start::DeveloperFlagKey;
use kangentic_app_messages::app::OpenProject as _;
use kangentic_app_messages::task_detail_ownership::TaskDetails;
use kangentic_app_messages_sessions::app_thread::AppThread;
use kangentic_app_services::app::ToolServer;
use kangentic_devtools::reply::Unexpected;
use kangentic_devtools::server::app::{AppContext, InspectedApp, InspectedSessions, MainWindow, NativeMenu};
use kangentic_devtools::terminal::trace::{TerminalTraceEvent, TerminalTraceListener};
use kangentic_devtools_screens::install::TerminalTrace as TraceForTools;
use kangentic_devtools_screens::worker::SyncWork;
use kangentic_pty_sessions::terminal_trace::{TerminalTrace, TerminalTraceProcess, TraceSubscription};
use kangentic_search_index::calls::{CallTimeout, call};
use kangentic_search_index::retrieval_client::RetrievalClient;
use kangentic_shared_types::{Number, ProcessMetrics};
use kangentic_tool_server::diagnostics_tools::RunningApp as _;
use kangentic_workflow_core::Workflows;
use kangentic_workflow_core::agent_app::McpConnection;
use serde_json::{Map, Value, json};
use tokio::runtime::Handle;
use tokio::sync::Notify;

use super::menus::OpenMenus;
use super::page::PageOfTheWindow;
use super::sessions::SessionsForTools;
use crate::core::shared::OpenNow;
use crate::core::tools_here::CoreItself;
use crate::core::window_link::WindowLink;
use crate::window_messages::{WindowAct, WindowCall};

/// A page that closes may still save something first.
const LAST_WORD: Duration = Duration::from_secs(10);
const LOOKS_FOR_THE_WINDOW: Duration = Duration::from_millis(50);

/// What the tools reach on the desk's thread.
pub struct OnDesk {
    pub trace: Rc<TerminalTrace>,
    /// Dropping one ends its listening.
    pub listening: RefCell<Vec<TraceSubscription>>,
    pub workflows: Rc<Workflows>,
    pub details: Rc<TaskDetails>,
    pub server: Rc<AgentToolServer>,
}

impl OnDesk {
    pub fn connection(&self, project_id: &str) -> Option<McpConnection> {
        ToolServer::connection(&*self.server, project_id)
    }
}

/// The entry as the tools have it. Both have the same fields.
fn entry_for_tools(entry: &impl serde::Serialize) -> Option<TerminalTraceEvent> {
    serde_json::from_value(serde_json::to_value(entry).ok()?).ok()
}

/// The trace of the terminals, for the listeners of the tools.
pub struct TraceAfar(pub AppThread<OnDesk>);

impl TraceForTools for TraceAfar {
    fn add_listener(&self, listener: TerminalTraceListener) {
        self.0.tell(move |here| {
            let heard = here.trace.listen(move |entry| {
                if let Some(entry) = entry_for_tools(&**entry) {
                    listener(&entry);
                }
            });
            here.listening.borrow_mut().push(heard);
        });
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "a time in milliseconds is far below 2^53"
    )]
    fn record(&self, session_id: &str, event: &str, detail: Map<String, Value>, at_ms: i64) {
        let (id, event) = (session_id.to_owned(), event.to_owned());
        self.0.tell(move |here| {
            let at = Number::new(at_ms as f64);
            here.trace
                .record(&id, &event, Some(detail), at, TerminalTraceProcess::Main);
        });
    }
}

/// The running app.
pub struct RunningCore {
    pub page: Arc<PageOfTheWindow>,
    pub desk: AppThread<OnDesk>,
    pub settings: ConfigManager,
    pub facts: ProgramFacts,
    pub open: OpenNow,
    pub sessions: Option<Arc<SessionsForTools>>,
    pub context: AppContext,
    pub itself: Arc<CoreItself>,
    pub retrieval: RetrievalClient,
    pub window: WindowLink,
    pub runtime: Handle,
    pub menus: Arc<OpenMenus>,
    /// Asks the core to end.
    pub stop: Arc<Notify>,
}

#[async_trait]
impl InspectedApp for RunningCore {
    fn main_window(&self) -> Option<MainWindow> {
        self.page.window()
    }

    fn allows_unsafe_operations(&self) -> bool {
        self.facts
            .developer_flag(&self.settings.load(), DeveloperFlagKey::PreviewEvalEnabled)
    }

    fn sessions(&self) -> Option<Arc<dyn InspectedSessions>> {
        self.sessions.clone().map(|sessions| sessions as _)
    }

    fn project_root(&self) -> Option<String> {
        self.open.path()
    }

    fn project_id(&self) -> Option<String> {
        self.open.id()
    }

    fn context(&self) -> Option<AppContext> {
        Some(self.context.clone())
    }

    fn version(&self) -> String {
        self.facts.version.clone()
    }

    /// `app.quit()`. The window goes first, because its program starts a new core when it loses this one.
    fn quit(&self) {
        let (window, stop) = (self.window.clone(), Arc::clone(&self.stop));
        self.runtime.spawn(async move {
            let (page, act) = (None, WindowAct::Close);
            window.tell(WindowCall::OnWindow { page, act });
            let gone = async {
                while window.has_window() {
                    tokio::time::sleep(LOOKS_FOR_THE_WINDOW).await;
                }
            };
            if tokio::time::timeout(LAST_WORD, gone).await.is_err() {
                tracing::warn!("[devtools] the window did not close, and the core ends without it");
            }
            stop.notify_one();
        });
    }

    fn run_on_main(&self, work: Box<dyn FnOnce() + Send>) {
        self.desk.tell(move |_| work());
    }

    fn process_metrics(&self) -> ProcessMetrics {
        self.itself.process_metrics()
    }

    fn native_menu(&self) -> Option<NativeMenu> {
        self.menus.current()
    }

    fn close_native_menu(&self) -> bool {
        self.menus.close(&self.window)
    }

    fn detail_owners(&self) -> Value {
        let read = self
            .desk
            .ask(|here| serde_json::to_value(here.details.snapshot()).ok());
        read.flatten().unwrap_or(Value::Null)
    }

    fn workflow_engine_stats(&self) -> Option<Map<String, Value>> {
        let stats = self.desk.ask(|here| {
            let engine = here.workflows.engine()?;
            Some(engine.stats())
        });
        let stats = stats.flatten()?;
        let numbers = [
            ("samples", json!(stats.samples)),
            ("p95Ms", json!(Number::new(stats.p95_ms))),
            ("maxMs", json!(Number::new(stats.max_ms))),
        ];
        Some(
            numbers
                .map(|(name, value)| (name.to_owned(), value))
                .into_iter()
                .collect(),
        )
    }

    async fn retrieval_sync_work(&self) -> Option<Result<Value, Unexpected>> {
        if !self.retrieval.is_running() {
            return None;
        }
        let asked = call(&self.retrieval, &SyncWork {}, CallTimeout::default());
        let answered = asked.await.map_err(|error| Unexpected(error.to_string()));
        Some(answered.map(|work| json!(work)))
    }

    fn terminal_trace(&self, session_id: Option<&str>) -> Vec<TerminalTraceEvent> {
        let id = session_id.map(str::to_owned);
        let read = self.desk.ask(move |here| {
            let entries = here.trace.read(id.as_deref()).into_iter();
            entries.filter_map(|entry| entry_for_tools(&*entry)).collect()
        });
        read.unwrap_or_default()
    }
}
