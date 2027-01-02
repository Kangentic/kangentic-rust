//! A server in the app of a recording, and the way an agent reaches it.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use jiff::tz::TimeZone;
use kangentic_activity_tracking::{BackgroundShellServiceOutcome, ServiceMark};
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::platform::Platform;
use kangentic_agent_core::server::{
    AgentServer, AgentServerParts, BrowserParts, CapturePlaces, LiveApp, ServerSessions,
};
use kangentic_agent_mcp_http::ToolError;
use kangentic_agent_mcp_http::request::caller_task::CallerSessions;
use kangentic_agent_mcp_http::request::register_project::Registrations;
use kangentic_agent_mcp_http::tools::agent_sessions::{AgentSessions, SessionChange};
use kangentic_agent_mcp_http::tools::answer_searches::AnswerSearches;
use kangentic_agent_mcp_http::tools::background_shell_tools::BackgroundShellSessions;
use kangentic_agent_mcp_http::tools::browser_capture_file::Captures;
use kangentic_agent_mcp_http::tools::diagnostics_tools::Diagnostics;
use kangentic_agent_mcp_http::tools::project_tools::ProjectChanges;
use kangentic_agent_mcp_http::tools::session_send::{MessagePaste, SendOutcome};
use kangentic_agent_mcp_http::tools::shell_pane_tools::ShellPanes;
use kangentic_agent_mcp_http::tools::steering_tools::{
    DesignAgent, HeldMessages, PasteDesign, ResumeOutcome, ResumeRequest, TaskResumes,
};
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::{FlagWriter, UsageAnalytics, UsageEvents};
use kangentic_analytics::outside::SystemFiles;
use kangentic_artifacts::artifacts::design_agent::send::DesignSend;
use kangentic_automations::held_messages::{HoldOutcome, HoldTaskMessage};
use kangentic_browser_cdp::ShotFiles;
use kangentic_browser_sessions::drive::engine::browser_engine;
use kangentic_browser_sessions::drive::throttle::Throttles;
use kangentic_browser_sessions::pane::pane_detach::PaneDetacher;
use kangentic_browser_sessions::registry::RegisterSurface;
use kangentic_browser_sessions::registry::guests::GuestKind;
use kangentic_config::disk::LocalDisk;
use kangentic_mcp_server::NetworkConfig;
use kangentic_remote_hosts::files::host_transfer::ProjectHosts;
use kangentic_shared_types::{
    ActivityState, ActivityStatsSnapshotRecentTransition, BrowserPaneVisibility, ProjectRemote,
    ShellPaneOwner,
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::broadcast;

use crate::desk::Desk;
use crate::fakes::FakePage;
use crate::memory::MemoryFiles;
use crate::search::empty_search;
use crate::unused_app::Unused;
use crate::world::{Log, OWN, World, lock};

/// 2026-08-04T12:00:00.000Z, when the recording was made.
struct Noon;

impl Clock for Noon {
    fn now_ms(&self) -> i64 {
        1_785_844_800_000
    }
}

/// The running app of a scene.
struct Running {
    sessions: Value,
    has_design_agent: bool,
    log: Log,
    changes: broadcast::Sender<SessionChange>,
}

impl Running {
    fn fact(&self, session_id: &str, name: &str) -> Option<String> {
        self.sessions[session_id][name].as_str().map(str::to_owned)
    }
}

impl CallerSessions for Running {
    fn task_of(&self, session_id: &str) -> Option<String> {
        self.fact(session_id, "task")
    }
    fn command_terminal_slot(&self, session_id: &str) -> Option<String> {
        self.fact(session_id, "slot")
    }
    fn design_agent_for(&self, session_id: &str) -> Option<String> {
        self.fact(session_id, "designs")
    }
    fn command_terminal_name(&self, _: &str, _: &str) -> Option<String> {
        None
    }
}

impl AgentSessions for Running {
    fn is_writable(&self, session_id: &str) -> bool {
        self.sessions.get(session_id).is_some()
    }
    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        serde_json::from_value(self.sessions[session_id]["state"].clone()).unwrap()
    }
    fn automated_keys_blocker(&self, _: &str) -> Option<String> {
        None
    }
    fn live_session_of_task(&self, _: &str) -> Option<String> {
        None
    }
    fn project_of(&self, session_id: &str) -> Option<String> {
        self.fact(session_id, "project")
    }
    fn recent_transitions(&self, _: &str) -> Vec<ActivityStatsSnapshotRecentTransition> {
        Vec::new()
    }
    fn changes(&self) -> broadcast::Receiver<SessionChange> {
        self.changes.subscribe()
    }
}

impl BackgroundShellSessions for Running {
    fn mark_background_shells_as_services(
        &self,
        session_id: &str,
        shell_ids: &[String],
    ) -> Option<Vec<BackgroundShellServiceOutcome>> {
        self.log
            .push(json!({ "session": session_id, "shells": shell_ids }));
        let marked = |shell_id: &String| BackgroundShellServiceOutcome {
            shell_id: shell_id.clone(),
            outcome: ServiceMark::Marked,
        };
        Some(shell_ids.iter().map(marked).collect())
    }
    fn reports_background_commands(&self, session_id: &str) -> bool {
        self.sessions[session_id]["reports"] == true
    }
}

impl ShellPanes for Running {
    fn find_live_shell_pane(&self, project_id: &str, owner: &ShellPaneOwner) -> Option<String> {
        let owner = match owner {
            ShellPaneOwner::Task { task_id } => json!({ "kind": "task", "taskId": task_id }),
            ShellPaneOwner::CommandTerminal { slot } => {
                json!({ "kind": "command-terminal", "slot": slot })
            }
        };
        self.log.push(json!({ "find": project_id, "owner": owner }));
        None
    }
    fn raw_scrollback(&self, _: &str, _: usize) -> BoxFuture<'static, Result<String, ToolError>> {
        panic!("no shell is open")
    }
}

impl ServerSessions for Running {
    fn command_cwd(&self, session_id: &str) -> Option<String> {
        self.fact(session_id, "cwd")
    }
}

impl MessagePaste for Running {
    fn submit(
        &self,
        session_id: &str,
        text: &str,
        _: Option<Duration>,
        entered: Box<dyn FnOnce() + Send>,
    ) -> BoxFuture<'static, Result<(), ToolError>> {
        self.log.push(json!({ "paste": session_id, "text": text }));
        entered();
        async { Ok(()) }.boxed()
    }
}

impl HeldMessages for Running {
    fn hold(
        &self,
        _: HoldTaskMessage,
        _: &dyn Fn() -> Option<String>,
    ) -> Result<HoldOutcome, ToolError> {
        panic!("no test holds a message")
    }
}

impl TaskResumes for Running {
    fn resume(&self, _: ResumeRequest) -> BoxFuture<'static, Result<ResumeOutcome, ToolError>> {
        panic!("no test resumes a task")
    }
}

impl DesignAgent for Running {
    fn is_set(&self, project_id: &str) -> Result<bool, ToolError> {
        Ok(project_id == OWN && self.has_design_agent)
    }
    fn refusal(&self, _: &str, _: &str) -> Result<Option<String>, ToolError> {
        panic!("no test reaches a Design agent")
    }
    fn is_up(&self, _: &str) -> bool {
        false
    }
    fn live_session(&self, _: &str) -> Option<String> {
        None
    }
    fn arriving(&self, _: &str, _: &str) -> bool {
        false
    }
    fn deliver(
        &self,
        _: DesignSend,
        _: PasteDesign,
    ) -> BoxFuture<'static, Result<SendOutcome, ToolError>> {
        panic!("no test reaches a Design agent")
    }
}

/// The features that were counted.
#[derive(Clone, Default)]
pub struct Counted(Arc<Mutex<Vec<Value>>>);

impl Counted {
    pub fn take(&self) -> Vec<Value> {
        std::mem::take(&mut lock(&self.0))
    }
}

impl UsageEvents for Counted {
    fn track_event(&self, name: &str, props: Option<UmamiProps>) {
        lock(&self.0).push(json!([name, props]));
    }
    fn client_id(&self) -> Option<String> {
        None
    }
}

struct NoFlags;

impl FlagWriter for NoFlags {
    fn write(&self, _: PathBuf, _: String) {}
}

/// A running server, with what a test looks at beside its answers.
pub struct Served {
    pub server: AgentServer,
    pub log: Log,
    /// Whoever listens to it hears what the agents do.
    pub changes: broadcast::Sender<SessionChange>,
    pub counted: Counted,
    pub answers: Arc<AnswerSearches>,
    /// Where the last request that got tools for development would save its captures.
    pub captures: Arc<Mutex<Option<Captures>>>,
    _folder: TempDir,
    _desk: Desk,
}

/// What a server answers.
pub struct Answer {
    pub status: u16,
    pub body: String,
}

impl Served {
    /// Starts the server of a scene. The app hands out one project.
    pub async fn start(scene: &Value) -> Self {
        let world = World::new(scene.get("world").cloned().unwrap_or_else(|| json!({})));
        let desk = Desk::new();
        desk.computer.stands_still.store(true, Ordering::Relaxed);
        for (index, owner) in scene["panes"].as_array().into_iter().flatten().enumerate() {
            let owner = owner.as_str().unwrap();
            let url = format!("http://localhost:3000/{owner}");
            let page = Arc::new(FakePage::at(&url));
            let guest = desk.guests.add(GuestKind::Pane, "", page);
            desk.registry.register(RegisterSurface {
                owner_session_id: None,
                task_id: owner.to_owned(),
                project_id: Some(OWN.to_owned()),
                guest: guest.id,
                url: Some(url),
                handle: Some(format!("pane_{index}")),
                kind: None,
                visibility: Some(BrowserPaneVisibility::Showing),
            });
        }
        let folder = TempDir::new().unwrap();
        let search = empty_search(&folder);
        let answers = Arc::clone(&search.answers);
        let (counted, captures) = (Counted::default(), Arc::new(Mutex::new(None)));
        let changes = broadcast::channel(4).0;
        let parts = parts_of(scene, &world, &desk, search, &counted, &captures, &changes);
        let server = AgentServer::start(parts, &NetworkConfig::default()).await;
        Self {
            server: server.unwrap(),
            log: world.log.clone(),
            changes,
            counted,
            answers,
            captures,
            _folder: folder,
            _desk: desk,
        }
    }

    /// Posts a message to an address of the server.
    pub async fn post(&self, address: &str, body: &str) -> Answer {
        self.post_to(&format!("/mcp/{address}"), body).await
    }

    /// Posts to a target as it stands in the first line of a request.
    pub async fn post_to(&self, target: &str, body: &str) -> Answer {
        let server = self.server.address();
        let host = server.base_url.strip_prefix("http://").unwrap();
        let (host, _) = host.split_once('/').unwrap();
        let head = format!(
            "POST {target} HTTP/1.1\r\nHost: {host}\r\nX-Kangentic-Token: {}\r\nConnection: close\r\n\
             Accept: application/json, text/event-stream\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\n\r\n",
            server.token,
            body.len()
        );
        let mut connection = TcpStream::connect(host).await.unwrap();
        connection
            .write_all((head + body).as_bytes())
            .await
            .unwrap();
        let mut answer = String::new();
        connection.read_to_string(&mut answer).await.unwrap();
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        Answer {
            status: head.split(' ').nth(1).unwrap().parse().unwrap(),
            body: body.to_owned(),
        }
    }
}

fn parts_of(
    scene: &Value,
    world: &World,
    desk: &Desk,
    search: kangentic_agent_mcp_http::tools::search_tools::SearchTools,
    counted: &Counted,
    captures: &Arc<Mutex<Option<Captures>>>,
    changes: &broadcast::Sender<SessionChange>,
) -> AgentServerParts {
    let live = scene.get("sessions").map(|sessions| {
        let running = Arc::new(Running {
            sessions: sessions.clone(),
            has_design_agent: scene["design"] == true,
            log: world.log.clone(),
            changes: changes.clone(),
        });
        LiveApp {
            sessions: Arc::clone(&running) as _,
            paste: Arc::clone(&running) as _,
            held: Arc::clone(&running) as _,
            resumes: Arc::clone(&running) as _,
            design_agent: running,
        }
    });
    let resolver = Arc::clone(&world.resolver);
    let fails = scene["projectsFail"] == true;
    let files = Arc::new(MemoryFiles::new(&BTreeMap::new()));
    let config = serde_json::from_value(json!({
        "enabled": scene["noBrowser"] != true, "allowInteraction": true, "allowNavigation": true,
        "allowEval": true, "restrictNavigationToLocalhost": false,
    }));
    let config = config.unwrap();
    let is_remote = scene["remote"] == true;
    // Only a test that asks for them has the tools for development.
    let devtools = (scene["devtools"] == true).then(|| {
        let captures = Arc::clone(captures);
        let register: kangentic_agent_core::server::DevtoolsRegister =
            Arc::new(move |_, _, of_caller| *lock(&captures) = Some(of_caller.clone()));
        register
    });
    AgentServerParts {
        projects: Arc::new(move |project_id| {
            if fails {
                return Err(ToolError::new("no such table: projects"));
            }
            Ok((project_id == OWN).then(|| Arc::clone(&resolver)))
        }),
        live_app: Arc::new(move || live.clone()),
        reports: Arc::clone(&world.reports),
        // Never told its file, so it touches no disk.
        usage: Arc::new(UsageAnalytics::new(
            Arc::new(counted.clone()),
            Arc::new(kangentic_analytics::outside::SystemClock),
            Arc::new(SystemFiles),
            Box::new(NoFlags),
        )),
        clock: Arc::new(Noon),
        agents: Arc::new(world.app.clone()),
        project_changes: ProjectChanges {
            registrations: Arc::new(Registrations::new(
                Arc::new(Unused),
                Arc::clone(&files) as Arc<dyn Files>,
                Arc::new(LocalDisk),
                Platform::Linux,
            )),
            deletes: Arc::new(Unused),
            boards: Arc::new(Unused),
        },
        search,
        diagnostics: Arc::new(Diagnostics {
            files: Arc::clone(&files) as Arc<dyn Files>,
            clock: Arc::new(Noon),
            app: Arc::new(Unused),
            config_folder: "/config".to_owned(),
            platform: Platform::Linux,
            time_zone: TimeZone::UTC,
        }),
        browser: BrowserParts {
            registry: Arc::clone(&desk.registry),
            driver: Arc::clone(&desk.driver),
            viewports: Arc::clone(&desk.sizes),
            throttles: Arc::new(Throttles::new(
                Arc::clone(&desk.guests),
                Arc::clone(&desk.throttles),
            )),
            opener: Arc::clone(&desk.opener),
            detacher: Arc::new(PaneDetacher::new(
                Arc::clone(&desk.opener),
                Arc::clone(&desk.sizes),
            )),
            history: Arc::new(Unused),
            engine: || browser_engine(None, None),
            config: Arc::new(move || config),
        },
        captures: CapturePlaces {
            shots: Arc::clone(&files) as Arc<dyn ShotFiles>,
            files,
            hosts: ProjectHosts {
                platform: Platform::Linux,
                remote_of_project: Arc::new(move |_| {
                    let remote = || ProjectRemote {
                        host_id: "host-1".to_owned(),
                        path: "/home/dev/proj".to_owned(),
                    };
                    Ok(is_remote.then(remote))
                }),
                access: Arc::new(|_| None),
            },
            temp_folder: "/tmp".to_owned(),
        },
        devtools,
    }
}
