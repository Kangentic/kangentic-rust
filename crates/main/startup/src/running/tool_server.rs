//! The server that gives agents their tools, as the running app has it: the real [`ToolServer`] over the one of
//! `agent-core`.

use std::cell::RefCell;
use std::error::Error;
use std::io::ErrorKind;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures_util::future::LocalBoxFuture;
use kangentic_agent_core::server::{
    AgentServer, AgentServerParts, BrowserConfigReader, LiveAppReader, McpServerAddress,
    ProjectsOfRequest,
};
use kangentic_agent_core::server_start_failure::McpServerStartFailure;
use kangentic_agent_mcp_http::tools::session_send::SessionSends;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_config::config::{ConfigManager, Values, app_config};
use kangentic_error_reporting::handled_error_copy::ErrorCode;
use kangentic_ipc_task_lifecycle::app as app_services;
use kangentic_mcp_server::{EarlierServer, NetworkConfig, StartError};
use kangentic_pty_lifecycle::readers::wsl_mcp_relay::McpRelayServer;
use kangentic_shared_domain::browser::resolve_browser_automation_config;
use kangentic_shared_types::Secret;
use kangentic_workflows::agent::agent_app::McpConnection;

use super::outside::{ToolServer, caught};
use crate::program::{Later, Program, ToolServerAddress, serves_tools};
use crate::quit::clean_up::StepError;

/// Whether the app has registered its messages, for the threads that answer agents. The server listens before that.
#[derive(Debug, Clone, Default)]
pub struct Registered(Arc<AtomicBool>);

impl Registered {
    /// From here on the server answers for the projects.
    pub fn set(&self) {
        self.0.store(true, Ordering::Release);
    }

    #[must_use]
    pub fn is_set(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// The settings as they are now, from any thread.
type SettingsNow = Arc<dyn Fn() -> Arc<Values> + Send + Sync>;

/// The projects of a request. There are none before the app is registered, or once the user turned the server off.
fn projects_when_served(
    projects: ProjectsOfRequest,
    registered: Registered,
    settings: SettingsNow,
) -> ProjectsOfRequest {
    Arc::new(move |project_id| {
        if !registered.is_set() || !serves_tools(&settings()) {
            return Ok(None);
        }
        projects(project_id)
    })
}

fn live_app_when_registered(live_app: LiveAppReader, registered: Registered) -> LiveAppReader {
    Arc::new(move || registered.is_set().then(|| live_app()).flatten())
}

fn browser_config(settings: SettingsNow) -> BrowserConfigReader {
    Arc::new(move || {
        resolve_browser_automation_config(app_config(&settings()).browser_automation.as_ref())
    })
}

/// A failed start of the server as a report takes it. An address that this computer does not have is a setting of the
/// user, and the report knows it by its code.
#[must_use]
pub fn caught_start_failure(error: &(dyn Error + 'static)) -> Caught {
    let failure = caught(error);
    let Some(code) = error.downcast_ref().and_then(code_of) else {
        return failure;
    };
    let mut facts = failure.facts().clone();
    facts.error.code = Some(ErrorCode::Text(code.to_owned()));
    facts.error.syscall = Some("listen".to_owned());
    Caught::new(facts, None)
}

fn code_of(error: &StartError) -> Option<&'static str> {
    let source = match error {
        StartError::UnknownAddress(_) => return Some("ENOTFOUND"),
        StartError::Listen { source, .. } => source,
        StartError::Token(_) => return None,
    };
    match source.kind() {
        ErrorKind::AddrInUse => Some("EADDRINUSE"),
        ErrorKind::AddrNotAvailable => Some("EADDRNOTAVAIL"),
        ErrorKind::PermissionDenied => Some("EACCES"),
        // Looking up a name fails with one of Windows' codes `WSAHOST_NOT_FOUND`, `WSATRY_AGAIN` and `WSANO_DATA`,
        // and elsewhere with none at all.
        _ if matches!(source.raw_os_error(), None | Some(11001 | 11002 | 11004)) => {
            Some("ENOTFOUND")
        }
        _ => None,
    }
}

/// A server that listens.
trait Listening {
    fn address(&self) -> McpServerAddress;
    fn sends(&self) -> Option<Arc<SessionSends>>;
    fn close(&self);
}

impl Listening for AgentServer {
    fn address(&self) -> McpServerAddress {
        self.address()
    }

    fn sends(&self) -> Option<Arc<SessionSends>> {
        self.sends()
    }

    fn close(&self) {
        self.close();
    }
}

/// Starts a server, in the place of an earlier one when there is one.
type Start = Box<
    dyn Fn(
        NetworkConfig,
        Option<EarlierServer>,
    ) -> LocalBoxFuture<'static, Result<Rc<dyn Listening>, StartError>>,
>;

/// `mcpServerHandle`: the server for the agents' tools, while it runs. The app has one.
pub struct AgentToolServer {
    start: Start,
    running: Rc<RefCell<Option<Rc<dyn Listening>>>>,
    failure: Arc<McpServerStartFailure>,
}

impl AgentToolServer {
    /// `parts` answer for the app as it is. Whether the server may answer at all, and what an agent may do in the
    /// browser, is read here, so the `config` of its browser is not used.
    #[must_use]
    pub fn new(
        mut parts: AgentServerParts,
        settings: &ConfigManager,
        registered: &Registered,
        failure: Arc<McpServerStartFailure>,
    ) -> Rc<Self> {
        let settings = settings.clone();
        let settings: SettingsNow = Arc::new(move || settings.load());
        parts.projects = projects_when_served(parts.projects, registered.clone(), settings.clone());
        parts.live_app = live_app_when_registered(parts.live_app, registered.clone());
        parts.browser.config = browser_config(settings);
        let start = move |network: NetworkConfig, earlier: Option<EarlierServer>| {
            let parts = parts.clone();
            Box::pin(async move {
                let server = match earlier {
                    Some(earlier) => AgentServer::start_again(parts, &network, earlier).await?,
                    None => AgentServer::start(parts, &network).await?,
                };
                Ok(Rc::new(server) as Rc<dyn Listening>)
            }) as LocalBoxFuture<'static, _>
        };
        Rc::new(Self::with_start(Box::new(start), failure))
    }

    fn with_start(start: Start, failure: Arc<McpServerStartFailure>) -> Self {
        Self {
            start,
            running: Rc::default(),
            failure,
        }
    }

    fn running(&self) -> Option<Rc<dyn Listening>> {
        self.running.borrow().clone()
    }

    #[must_use]
    pub fn is_running(&self) -> bool {
        self.running.borrow().is_some()
    }

    /// Starts it without a [`Program`]. It fails when it cannot listen.
    pub fn start_at(&self, address: ToolServerAddress) -> Later<()> {
        self.start_in_place_of(None, address)
    }

    /// Starts it where the one of an earlier app was, for agents that worked on. It fails when that place is taken.
    pub fn start_again(&self, earlier: EarlierServer, address: ToolServerAddress) -> Later<()> {
        self.start_in_place_of(Some(earlier), address)
    }

    fn start_in_place_of(
        &self,
        earlier: Option<EarlierServer>,
        address: ToolServerAddress,
    ) -> Later<()> {
        let network = NetworkConfig {
            bind_address: address.bind_address,
            callback_host: address.callback_host,
        };
        let starting = (self.start)(network, earlier);
        let running = self.running.clone();
        Box::pin(async move {
            let server = starting.await?;
            running.replace(Some(server));
            Ok(())
        })
    }

    /// `setMcpRelayServer`: how terminals in WSL reach the server. They ask each time.
    #[must_use]
    pub fn relay_server(&self) -> Option<McpRelayServer> {
        let McpServerAddress { base_url, token } = self.running()?.address();
        Some(McpRelayServer { base_url, token })
    }

    /// The messages from one agent to another. The session manager tells them of each `activity` and `exit`.
    #[must_use]
    pub fn sends(&self) -> Option<Arc<SessionSends>> {
        self.running()?.sends()
    }
}

impl ToolServer for AgentToolServer {
    fn start(&self, _program: &Rc<Program>, address: ToolServerAddress) -> Later<()> {
        self.start_at(address)
    }

    fn note_start_failure(&self, error: &StepError) {
        if let Some(error) = error.downcast_ref::<StartError>() {
            self.failure.record(error);
        }
    }

    fn close(&self) {
        if let Some(server) = self.running.take() {
            server.close();
        }
    }
}

impl app_services::ToolServer for AgentToolServer {
    fn connection(&self, project_id: &str) -> Option<McpConnection> {
        let address = self.running()?.address();
        Some(McpConnection {
            url: address.url_for_project(project_id),
            token: Secret(address.token),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::Mutex;

    use futures_util::FutureExt as _;
    use kangentic_analytics::analytics::handled_report::is_expected_failure;
    use kangentic_ipc_task_lifecycle::app::ToolServer as _;
    use serde_json::{Value, json};

    fn settings_of(value: &Mutex<Value>) -> Arc<Values> {
        Arc::new(value.lock().unwrap().as_object().unwrap().clone())
    }

    fn changing_settings() -> (Arc<Mutex<Value>>, SettingsNow) {
        let value = Arc::new(Mutex::new(json!({})));
        let read = value.clone();
        (value, Arc::new(move || settings_of(&read)))
    }

    #[test]
    fn a_report_of_a_failed_start_has_the_code_of_its_cause() {
        let listen = |source| StartError::Listen {
            address: "192.0.2.1".to_owned(),
            source,
        };
        let of_kind = |kind: ErrorKind| listen(kind.into());
        let of_system = |code| listen(std::io::Error::from_raw_os_error(code));
        let unknown = StartError::UnknownAddress("nowhere".to_owned());
        let lookup = listen(std::io::Error::other("failed to lookup address"));
        for (error, code, is_expected) in [
            (of_kind(ErrorKind::AddrInUse), Some("EADDRINUSE"), false),
            (of_kind(ErrorKind::PermissionDenied), Some("EACCES"), false),
            (
                of_kind(ErrorKind::AddrNotAvailable),
                Some("EADDRNOTAVAIL"),
                true,
            ),
            (unknown, Some("ENOTFOUND"), true),
            (of_system(11001), Some("ENOTFOUND"), true),
            (lookup, Some("ENOTFOUND"), true),
            (of_system(8), None, false),
            (getrandom::Error::UNSUPPORTED.into(), None, false),
        ] {
            let caught = caught_start_failure(&error);
            let expected = code.map(|code| ErrorCode::Text(code.to_owned()));
            assert_eq!(caught.error().code, expected, "{error:?}");
            assert_eq!(
                is_expected_failure(&caught, false),
                is_expected,
                "{error:?}"
            );
        }
    }

    #[test]
    fn a_request_has_no_project_before_the_app_is_registered_or_with_the_server_turned_off() {
        let (value, settings) = changing_settings();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        let registered = Registered::default();
        let projects = projects_when_served(
            Arc::new(move |project_id| {
                seen.lock().unwrap().push(project_id.to_owned());
                Ok(None)
            }),
            registered.clone(),
            settings,
        );
        let asks = |project_id: &str| {
            assert!(projects(project_id).unwrap().is_none());
            std::mem::take(&mut *asked.lock().unwrap())
        };
        assert!(asks("early").is_empty());
        registered.set();
        assert_eq!(asks("shown"), ["shown"]);
        *value.lock().unwrap() = json!({ "mcpServer": { "enabled": false } });
        assert!(asks("off").is_empty());
        // It is read at each request, so it needs no restart.
        *value.lock().unwrap() = json!({ "mcpServer": { "enabled": true } });
        assert_eq!(asks("on"), ["on"]);
    }

    #[test]
    fn the_running_app_is_asked_for_only_once_it_is_registered() {
        let asked = Arc::new(AtomicBool::new(false));
        let seen = asked.clone();
        let registered = Registered::default();
        let live_app = live_app_when_registered(
            Arc::new(move || {
                seen.store(true, Ordering::Release);
                None
            }),
            registered.clone(),
        );
        assert!(live_app().is_none() && !asked.load(Ordering::Acquire));
        registered.set();
        assert!(live_app().is_none() && asked.load(Ordering::Acquire));
    }

    #[test]
    fn what_agents_may_do_in_the_browser_follows_the_settings() {
        let (value, settings) = changing_settings();
        let config = browser_config(settings);
        assert!(config().enabled && !config().allow_eval);
        *value.lock().unwrap() =
            json!({ "browserAutomation": { "enabled": false, "allowEval": true } });
        assert!(!config().enabled && config().allow_eval);
    }

    #[derive(Default)]
    struct Server {
        closed: Cell<u32>,
    }

    impl Listening for Server {
        fn address(&self) -> McpServerAddress {
            McpServerAddress {
                base_url: "http://127.0.0.1:4000/mcp".to_owned(),
                token: "token".to_owned(),
            }
        }

        fn sends(&self) -> Option<Arc<SessionSends>> {
            None
        }

        fn close(&self) {
            self.closed.set(self.closed.get() + 1);
        }
    }

    fn start(tools: &AgentToolServer) -> Result<(), StepError> {
        let network = NetworkConfig::default();
        let address = ToolServerAddress {
            bind_address: network.bind_address,
            callback_host: network.callback_host,
        };
        tools.start_at(address).now_or_never().unwrap()
    }

    #[test]
    fn its_address_is_known_while_it_runs() {
        let server = Rc::new(Server::default());
        let listens = server.clone();
        let tools = AgentToolServer::with_start(
            Box::new(move |network, _| {
                assert_eq!(network, NetworkConfig::default());
                Box::pin(std::future::ready(Ok(listens.clone() as Rc<dyn Listening>)))
            }),
            Arc::default(),
        );
        assert!(
            !tools.is_running()
                && tools.relay_server().is_none()
                && tools.connection("p").is_none()
        );
        start(&tools).unwrap();
        assert!(tools.is_running());
        let relay = tools.relay_server().unwrap();
        assert_eq!(
            (relay.base_url.as_str(), relay.token.as_str()),
            ("http://127.0.0.1:4000/mcp", "token")
        );
        let connection = tools.connection("p").unwrap();
        assert_eq!(connection.url, "http://127.0.0.1:4000/mcp/p");
        assert_eq!(connection.token, Secret("token".to_owned()));
        tools.close();
        tools.close();
        assert_eq!(server.closed.get(), 1);
        assert!(
            !tools.is_running()
                && tools.relay_server().is_none()
                && tools.connection("p").is_none()
        );
    }

    /// An agent that worked on knows only the old address and its token.
    #[test]
    fn it_starts_again_in_the_place_of_an_earlier_one() {
        let asked = Rc::<RefCell<Vec<Option<EarlierServer>>>>::default();
        let hears = asked.clone();
        let tools = AgentToolServer::with_start(
            Box::new(move |_, earlier| {
                hears.borrow_mut().push(earlier);
                let server = Rc::new(Server::default()) as Rc<dyn Listening>;
                Box::pin(std::future::ready(Ok(server)))
            }),
            Arc::default(),
        );
        let network = NetworkConfig::default();
        let address = ToolServerAddress {
            bind_address: network.bind_address,
            callback_host: network.callback_host,
        };
        let earlier = EarlierServer::read("http://127.0.0.1:4000/mcp", "token").unwrap();
        let started = tools.start_again(earlier.clone(), address).now_or_never();
        started.unwrap().unwrap();
        assert!(tools.is_running());
        assert_eq!(*asked.borrow(), [Some(earlier)]);
    }

    #[test]
    fn a_start_that_failed_leaves_its_reason() {
        let failure = Arc::new(McpServerStartFailure::default());
        let tools = AgentToolServer::with_start(
            Box::new(|network, _| {
                let failed = StartError::UnknownAddress(network.bind_address);
                Box::pin(std::future::ready(Err(failed)))
            }),
            failure.clone(),
        );
        let error = start(&tools).unwrap_err();
        assert!(!tools.is_running());
        assert_eq!(failure.get(), None);
        tools.note_start_failure(&error);
        assert_eq!(
            failure.get().as_deref(),
            Some("getaddrinfo ENOTFOUND 127.0.0.1")
        );
    }

    #[test]
    fn the_program_starts_the_server_it_has() {
        let tools = AgentToolServer::with_start(
            Box::new(|_, _| {
                let server = Rc::new(Server::default()) as Rc<dyn Listening>;
                Box::pin(std::future::ready(Ok(server)))
            }),
            Arc::default(),
        );
        let network = NetworkConfig::default();
        let address = ToolServerAddress {
            bind_address: network.bind_address,
            callback_host: network.callback_host,
        };
        let program = crate::program::tests::a_program();
        tools
            .start(&program, address)
            .now_or_never()
            .unwrap()
            .unwrap();
        assert!(tools.is_running());
    }
}
