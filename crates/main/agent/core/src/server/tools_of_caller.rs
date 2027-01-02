//! Which tools each caller gets. A caller is the last part of the address it calls:
//!
//! - An answer chat of the Knowledge Graph searches, and nothing else.
//! - The agent that plans a workflow reads the board and changes its own plan.
//! - Everybody else gets all tools, as far as the settings and the running app allow.
//!
//! The tools are put together anew for each request, so that they match the settings and the projects of the moment.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kangentic_agent_commands::MOVE_MESSAGE_MAX_CHARS;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_agent_mcp_http::reports::ToolCaller;
use kangentic_agent_mcp_http::request::caller_task::{
    CallerSessions, caller_browser_owner, resolve_caller_task_id, resolve_mcp_caller,
};
use kangentic_agent_mcp_http::request::caller_url::{is_answer_caller, workflow_id_of_caller};
use kangentic_agent_mcp_http::request::handler_helpers::TaskCounter;
use kangentic_agent_mcp_http::request::tool_call_logging::{
    ToolArgumentNotices, log_mcp_tool_arguments,
};
use kangentic_agent_mcp_http::server_instructions::{
    BrowserInstructions, ServerInstructionsOptions, build_server_instructions,
};
use kangentic_agent_mcp_http::tools::artifact_tools::{self, ArtifactTools};
use kangentic_agent_mcp_http::tools::browser_capture_file::{
    CaptureCaller, CaptureParts, Captures,
};
use kangentic_agent_mcp_http::tools::browser_tools::{
    self, BrowserToolParts, BrowserTools, PageHistory,
};
use kangentic_agent_mcp_http::tools::diagnostics_tools::{self, Diagnostics};
use kangentic_agent_mcp_http::tools::project_tools::{self, ProjectChanges};
use kangentic_agent_mcp_http::tools::search_tools::{self, SearchTools};
use kangentic_agent_mcp_http::tools::session_send::{SendLimits, SessionSends};
use kangentic_agent_mcp_http::tools::spawn_override_validation::AgentInventory;
use kangentic_agent_mcp_http::tools::steering_tools::{self, SteeringTools};
use kangentic_agent_mcp_http::tools::task_tools::{self, TaskTools};
use kangentic_agent_mcp_http::tools::{
    automation_tools, background_shell_tools, board_tools, group_tools, profile_tools,
    prompt_tools, session_tools, shell_pane_tools, turn_wait_tools, usage_tools, workflow_tools,
};
use kangentic_agent_mcp_http::{RequestResolver, ToolError, ToolReports, Toolbox};
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::ChokepointDetails;
use kangentic_analytics::analytics::usage::{AnalyticsFeature, UsageAnalytics};
use kangentic_artifacts::artifacts::design_roles::{DesignCaller, DesignRole, design_role_of};
use kangentic_artifacts::page::browser::AgentBrowser;
use kangentic_browser_cdp::{DriveTier, ShotFiles};
use kangentic_browser_sessions::drive::engine::BrowserEngine;
use kangentic_browser_sessions::drive::pane_driver::PaneDriver;
use kangentic_browser_sessions::drive::throttle::Throttles;
use kangentic_browser_sessions::drive::viewport::Viewports;
use kangentic_browser_sessions::pane::pane_detach::PaneDetacher;
use kangentic_browser_sessions::pane::pane_opener::{PaneCaller, PaneOpener};
use kangentic_browser_sessions::registry::PaneRegistry;
use kangentic_error_reporting::handled_error_copy::ErrorCode;
use kangentic_mcp_server::{Caller, ToolHost, Tools};
use kangentic_remote_hosts::files::host_transfer::ProjectHosts;
use kangentic_shared_domain::browser::ResolvedBrowserAutomationConfig;
use serde_json::Value;
use tokio::runtime::Handle;

use super::live_app::{ActsForItsTask, LiveApp};

const ANSWER_INSTRUCTIONS: &str = "Kangentic search over this project's tasks and past agent conversations. \
    Call kangentic_search when the question needs work the prompt does not already cover.";

// The first agent that had to read another project went looking on the disk. It saw the tool's name and not its
// description, which a client with many tools leaves out.
const PLANNING_INSTRUCTIONS: &str = "You are planning one workflow. The workflow tools here act on it, so leave out \
    `workflow`. You can read the code and the board, and change only this workflow's plan.\n\n\
    READING ANOTHER PROJECT: to read a registered project other than this workflow's own \
    (kangentic_list_projects names them), call kangentic_request_project_access with its name and do what \
    its reply says: it tells you whether and when that checkout becomes readable. Do not search the disk \
    for another project's folder.";

/// `ProjectContextFactory`: the projects of one request, which has this project in its address. `None` when there is
/// no such project, or the user turned the server off.
pub type ProjectsOfRequest =
    Arc<dyn Fn(&str) -> Result<Option<Arc<RequestResolver>>, ToolError> + Send + Sync>;

/// `SteeringContextReader`: `None` while the app starts, when no agent runs yet.
pub type LiveAppReader = Arc<dyn Fn() -> Option<LiveApp> + Send + Sync>;

/// `AutomationConfigReader`
pub type BrowserConfigReader = Arc<dyn Fn() -> ResolvedBrowserAutomationConfig + Send + Sync>;

/// `registerDevtoolsMcpTools`: adds the tools that inspect the app itself. Its screenshots go to the caller's
/// captures. Only a build for development has it.
pub type DevtoolsRegister =
    Arc<dyn Fn(&mut Toolbox, &Arc<RequestResolver>, &Captures) + Send + Sync>;

/// The app's browser. All callers share it.
#[derive(Clone)]
pub struct BrowserParts {
    pub registry: Arc<PaneRegistry>,
    pub driver: Arc<PaneDriver>,
    pub viewports: Arc<Viewports>,
    pub throttles: Arc<Throttles>,
    pub opener: Arc<PaneOpener>,
    pub detacher: Arc<PaneDetacher>,
    pub history: Arc<dyn PageHistory>,
    pub engine: fn() -> BrowserEngine,
    /// What agents may do in it, read at each request and each call.
    pub config: BrowserConfigReader,
}

/// Where captures are written.
#[derive(Clone)]
pub struct CapturePlaces {
    pub shots: Arc<dyn ShotFiles>,
    pub files: Arc<dyn Files>,
    pub hosts: ProjectHosts,
    /// `os.tmpdir()`
    pub temp_folder: String,
}

/// What the tools work with. The app has one of each for as long as it runs.
#[derive(Clone)]
pub struct AgentServerParts {
    pub projects: ProjectsOfRequest,
    pub live_app: LiveAppReader,
    pub reports: Arc<ToolReports>,
    pub usage: Arc<UsageAnalytics>,
    pub clock: Arc<dyn Clock>,
    pub agents: Arc<dyn AgentInventory>,
    pub project_changes: ProjectChanges,
    /// The caller in it is not used. Each answer chat gets its own.
    pub search: SearchTools,
    pub diagnostics: Arc<Diagnostics>,
    pub browser: BrowserParts,
    pub captures: CapturePlaces,
    pub devtools: Option<DevtoolsRegister>,
}

/// Gives each request its tools. There is one for each start of the server.
pub(super) struct ToolsOfCaller {
    parts: AgentServerParts,
    counter: Arc<TaskCounter>,
    /// Made at the first request that finds the app running. How often an agent may send counts from there, over all
    /// requests.
    sends: Mutex<Option<Arc<SessionSends>>>,
    runtime: Handle,
}

/// What a request finds of the running app.
struct Running {
    app: LiveApp,
    sends: Arc<SessionSends>,
    design_role: DesignRole,
}

impl ToolsOfCaller {
    pub(super) fn new(parts: AgentServerParts, runtime: Handle) -> Self {
        Self {
            parts,
            counter: Arc::default(),
            sends: Mutex::default(),
            runtime,
        }
    }

    fn sends_slot(&self) -> MutexGuard<'_, Option<Arc<SessionSends>>> {
        self.sends.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn sends(&self) -> Option<Arc<SessionSends>> {
        self.sends_slot().clone()
    }

    pub(super) fn dispose_sends(&self) {
        let sends = self.sends_slot().take();
        if let Some(sends) = sends {
            sends.dispose();
        }
    }

    /// `resolveSteering`
    fn running(&self, caller: &Caller) -> Result<Option<Running>, ToolError> {
        let Some(app) = (self.parts.live_app)() else {
            return Ok(None);
        };
        let session = caller.session_id.as_deref();
        let designs_for = session.and_then(|session| app.sessions.design_agent_for(session));
        let sessions: &dyn CallerSessions = &*app.sessions;
        let design_role = design_role_of(DesignCaller {
            is_design_agent: designs_for.is_some_and(|task| !task.is_empty()),
            design_agent_set: app.design_agent.is_set(&caller.project_id)?,
            has_own_task: resolve_caller_task_id(session, Some(sessions)).is_some(),
        });
        let mut slot = self.sends_slot();
        let sends = slot.get_or_insert_with(|| {
            SessionSends::new(
                Arc::clone(&app.sessions) as _,
                Arc::clone(&app.paste),
                Arc::clone(&self.parts.clock),
                self.runtime.clone(),
                SendLimits::default(),
            )
        });
        let sends = Arc::clone(sends);
        drop(slot);
        Ok(Some(Running {
            app,
            sends,
            design_role,
        }))
    }

    fn task_tools(
        &self,
        notices: &Arc<ToolArgumentNotices>,
        task_id: Option<String>,
        session_id: Option<String>,
    ) -> TaskTools {
        TaskTools {
            counter: Arc::clone(&self.counter),
            agents: Arc::clone(&self.parts.agents),
            notices: Some(Arc::clone(notices)),
            task_id,
            session_id,
            move_message_max_length: MOVE_MESSAGE_MAX_CHARS,
        }
    }

    fn search_of(&self, caller_session_id: Option<String>) -> SearchTools {
        SearchTools {
            caller_session_id,
            ..self.parts.search.clone()
        }
    }

    /// `buildAnswerMcpServer`. Many a CLI cannot be told to use one tool of a server only, so the server has no other.
    fn for_answer_chat(&self, resolver: &Arc<RequestResolver>, session: Option<&str>) -> Toolbox {
        let reports = Arc::clone(&self.parts.reports);
        let mut tools = Toolbox::new(ANSWER_INSTRUCTIONS, reports, ToolCaller::AnswerAgent);
        // The Knowledge Graph shows which searches an answer came from.
        search_tools::register(
            &mut tools,
            resolver,
            &self.search_of(session.map(str::to_owned)),
        );
        tools
    }

    /// `buildWorkflowAgentMcpServer`
    fn for_workflow_agent(
        &self,
        resolver: &Arc<RequestResolver>,
        workflow_id: &str,
        notices: &Arc<ToolArgumentNotices>,
    ) -> Result<Toolbox, ToolError> {
        let instructions = build_server_instructions(
            &resolver.list_projects()?,
            ServerInstructionsOptions {
                browser: None,
                design_role: DesignRole::Unset,
                can_start_workflows: false,
            },
        );
        let instructions = format!("{instructions}\n\n{PLANNING_INSTRUCTIONS}");
        let reports = Arc::clone(&self.parts.reports);
        let mut tools = Toolbox::for_workflow_agent(instructions, reports, workflow_id);
        let tools_to_add = &mut tools;
        task_tools::register(
            tools_to_add,
            resolver,
            &self.task_tools(notices, None, None),
        );
        profile_tools::register(tools_to_add, resolver);
        automation_tools::register(tools_to_add, resolver, None);
        workflow_tools::register(tools_to_add, resolver, None, None);
        session_tools::register(tools_to_add, resolver, None);
        project_tools::register(tools_to_add, resolver, &self.parts.project_changes, None);
        self.add_reads(tools_to_add, resolver);
        Ok(tools)
    }

    /// The families every caller but an answer chat has, one after the other.
    fn add_reads(&self, tools: &mut Toolbox, resolver: &Arc<RequestResolver>) {
        search_tools::register(tools, resolver, &self.search_of(None));
        usage_tools::register(tools, resolver);
        diagnostics_tools::register(tools, resolver, &self.parts.diagnostics);
    }

    /// `buildConfiguredMcpServer`: all tools.
    fn for_agent(
        &self,
        resolver: &Arc<RequestResolver>,
        request: &Caller,
        notices: &Arc<ToolArgumentNotices>,
    ) -> Result<Toolbox, ToolError> {
        let running = self.running(request)?;
        let session = request.session_id.as_deref();
        let sessions = running.as_ref().map(|running| {
            Arc::new(ActsForItsTask(Arc::clone(&running.app.sessions))) as Arc<dyn CallerSessions>
        });
        let caller = resolve_mcp_caller(session, sessions.as_deref());
        let task = caller.task_id.as_deref();
        resolver.set_caller_task(task);
        let owner = caller_browser_owner(&request.project_id, &caller);
        let design_role = running
            .as_ref()
            .map_or(DesignRole::Unset, |running| running.design_role);
        let browser = &self.parts.browser;
        // Tools that would all refuse are not worth the room they take in an agent's context.
        let panes = (browser.config)().enabled.then(|| browser.registry.list());
        let instructions = build_server_instructions(
            &resolver.list_projects()?,
            ServerInstructionsOptions {
                browser: panes.as_deref().map(|panes| BrowserInstructions {
                    owner: owner.as_deref(),
                    panes,
                }),
                design_role,
                can_start_workflows: true,
            },
        );
        let captures = self.captures_of(resolver, request, running.as_ref());

        let reports = Arc::clone(&self.parts.reports);
        let mut toolbox = Toolbox::new(instructions, reports, ToolCaller::from(&caller));
        let tools = &mut toolbox;
        let own_task = self.task_tools(notices, caller.task_id.clone(), request.session_id.clone());
        task_tools::register(tools, resolver, &own_task);
        profile_tools::register(tools, resolver);
        prompt_tools::register(tools, resolver);
        automation_tools::register(tools, resolver, task);
        workflow_tools::register(tools, resolver, task, session);
        session_tools::register(tools, resolver, task);
        let changes = &self.parts.project_changes;
        project_tools::register(tools, resolver, changes, session);
        board_tools::register(tools, resolver, &changes.boards, session);
        group_tools::register(tools, resolver, &changes.registrations, session);
        self.add_reads(tools, resolver);
        let artifacts = ArtifactTools {
            browser: self.own_browser(request, owner.clone()),
            captures: Some(captures.clone()),
            caller_task_id: caller.task_id.clone(),
            caller_session_id: request.session_id.clone(),
            design_role,
        };
        artifact_tools::register(tools, resolver, &artifacts);
        if panes.is_some() {
            let driving = self.browser_tools(request, owner, sessions, captures.clone());
            browser_tools::register(tools, &driving);
        }
        if let Some(Running { app, sends, .. }) = running {
            let steering = SteeringTools {
                sends,
                sessions: Arc::clone(&app.sessions) as _,
                held: app.held,
                resumes: Some(app.resumes),
                design_agent: Some(app.design_agent),
                design_role,
                caller_session_id: request.session_id.clone(),
            };
            steering_tools::register(tools, resolver, &steering);
            turn_wait_tools::register(tools, resolver, &steering, &self.parts.clock);
            // An agent marks its own shells only, and one whose shells nobody hears of has none to mark.
            if session.is_some_and(|session| app.sessions.reports_background_commands(session)) {
                background_shell_tools::register(tools, Arc::clone(&app.sessions) as _, session);
            }
            shell_pane_tools::register(tools, app.sessions, &request.project_id, &caller);
        }
        if let Some(register) = &self.parts.devtools {
            register(tools, resolver, &captures);
        }
        Ok(toolbox)
    }

    /// Where the caller's captures go. Its folders are looked up at each capture.
    fn captures_of(
        &self,
        resolver: &Arc<RequestResolver>,
        request: &Caller,
        running: Option<&Running>,
    ) -> Captures {
        let (resolver, request) = (Arc::clone(resolver), request.clone());
        let sessions = running.map(|running| Arc::clone(&running.app.sessions));
        let caller = move || {
            let project = resolver.default_project().context.agent_paths();
            let session = request.session_id.as_deref();
            Ok(CaptureCaller {
                project_id: request.project_id.clone(),
                project_path: Some(project.shell_folder),
                session_id: request.session_id.clone(),
                session_cwd: session
                    .zip(sessions.as_ref())
                    .and_then(|(id, sessions)| sessions.command_cwd(id)),
            })
        };
        let places = &self.parts.captures;
        Captures::new(CaptureParts {
            caller: Arc::new(caller),
            shots: Arc::clone(&places.shots),
            files: Arc::clone(&places.files),
            clock: Arc::clone(&self.parts.clock),
            hosts: places.hosts.clone(),
            temp_folder: places.temp_folder.clone(),
        })
    }

    /// The browser an artifact is drawn from: the one the caller's browser tools drive.
    fn own_browser(&self, request: &Caller, owner: Option<String>) -> artifact_tools::OwnBrowser {
        let (browser, request) = (self.parts.browser.clone(), request.clone());
        Arc::new(move || {
            Arc::new(AgentBrowser {
                driver: Arc::clone(&browser.driver),
                opener: Arc::clone(&browser.opener),
                caller: PaneCaller {
                    project_id: request.project_id.clone(),
                    session_id: request.session_id.clone(),
                    task_id: owner.clone(),
                    capability: DriveTier::Observe,
                    config: (browser.config)(),
                },
            })
        })
    }

    fn browser_tools(
        &self,
        request: &Caller,
        caller_owner: Option<String>,
        sessions: Option<Arc<dyn CallerSessions>>,
        captures: Captures,
    ) -> BrowserTools {
        let browser = self.parts.browser.clone();
        BrowserTools::new(BrowserToolParts {
            registry: browser.registry,
            driver: browser.driver,
            viewports: browser.viewports,
            throttles: browser.throttles,
            opener: browser.opener,
            detacher: browser.detacher,
            history: browser.history,
            engine: browser.engine,
            config: browser.config,
            sessions,
            captures,
            clock: Arc::clone(&self.parts.clock),
            platform: self.parts.captures.hosts.platform,
            project_id: request.project_id.clone(),
            caller_session_id: request.session_id.clone(),
            caller_owner,
        })
    }

    fn tools_of(&self, caller: &Caller) -> Result<Option<Tools>, ToolError> {
        let Some(resolver) = (self.parts.projects)(&caller.project_id)? else {
            return Ok(None);
        };
        let session = caller.session_id.as_deref();
        let notices = Arc::new(ToolArgumentNotices::new());
        let toolbox = if is_answer_caller(session) {
            self.for_answer_chat(&resolver, session)
        } else if let Some(workflow_id) = workflow_id_of_caller(session) {
            self.for_workflow_agent(&resolver, workflow_id, &notices)?
        } else {
            self.for_agent(&resolver, caller, &notices)?
        };
        let tools = toolbox
            .finish()
            .map_err(|duplicate| ToolError::new(&duplicate.to_string()))?;
        let usage = Arc::clone(&self.parts.usage);
        Ok(Some(tools.on_message(move |message| {
            log_mcp_tool_arguments(message, Some(&notices));
            if says_hello(message) {
                usage.track_feature_used(AnalyticsFeature::McpServer);
            }
        })))
    }
}

/// Whether a client connects. Each does so once in a session.
fn says_hello(message: &Value) -> bool {
    let is_hello = |message: &Value| message["method"] == "initialize";
    match message {
        Value::Array(messages) => messages.iter().any(is_hello),
        message => is_hello(message),
    }
}

impl ToolsOfCaller {
    fn request_failed(&self, error: &Caught) {
        let tags = [("stage".to_owned(), "request".to_owned())];
        let details = ChokepointDetails {
            tags: tags.into_iter().collect(),
            ..ChokepointDetails::default()
        };
        self.parts.reports.requests.report(error, details);
    }
}

impl ToolHost for ToolsOfCaller {
    fn address_unreadable(&self) {
        let mut facts = Facts::default();
        facts.error.name = Some("TypeError".to_owned());
        facts.error.message = "Invalid URL".to_owned();
        facts.error.code = Some(ErrorCode::Text("ERR_INVALID_URL".to_owned()));
        self.request_failed(&Caught::new(facts, None));
    }

    fn tools(&self, caller: &Caller) -> Option<Tools> {
        match self.tools_of(caller) {
            Ok(tools) => tools,
            Err(error) => {
                tracing::error!("[mcp-http] Request handler crashed: {error}");
                self.request_failed(error.caught());
                // The server answers 500 when its host unwinds. It has no other way to hear of a failure, and `None`
                // is a project that is not there. This one runs no panic hook, so nothing is taken for a crash.
                std::panic::resume_unwind(Box::new(error))
            }
        }
    }
}
