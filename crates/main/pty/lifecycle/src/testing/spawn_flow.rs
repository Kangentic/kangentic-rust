//! A start of a session among fakes that log every call as the recordings write it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::{BoxFuture, LocalBoxFuture};
use kangentic_activity_tracking::{CarriedTelemetry, SessionParser};
use kangentic_agent_common::agent::cli::cli_target::ReadEnvironment;
use kangentic_agent_common::process::{
    Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_launch::hooks::HookNode;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_types::{
    RemoteResumeSeed, SessionEvent, SessionUsage, SessionUsageModel, SessionUsagePatch,
    SpawnFolderTrust, SpawnHookTrust, SpawnPluginMajor, StoredCliTarget,
};
use serde_json::{Value, json};

use super::failures::{Answers, FakeOutside, failure_reports};
use super::host::{FakeHost, FakeSessions};
use super::log::StoryLog;
use super::main_thread::FakeMain;
use super::reports::session_manager_reporter;
use super::rows::FakeRows;
use crate::Platform;
use crate::agent_parser::AgentParser;
use crate::lifecycle::adapter_lifecycle::{CommandHolds, SessionContext};
use crate::lifecycle::session_id_manager::SessionIdStart;
use crate::lifecycle::session_parts::SessionParts;
use crate::lifecycle::session_spawn_flow::{RejoinSpawn, SpawnError, SpawnFlow};
use crate::readers::ReadFrom;
use crate::readers::session_history_reader::{
    HistoryLookup, HistoryParser, SessionHistoryAttach, SessionHistoryHook,
};
use crate::readers::status_file_reader::{StatusFileAttach, StatusFileHook};
use crate::remote_sessions::{
    LiveRefusalInput, LiveRefusals, RemoteRegistration, RemoteSessions, SiblingHostRemoval,
};
use crate::session_row::SessionRow;
use crate::spawn::spawn_failure_handler::SpawnRequest;
use crate::spawn::start_error::{LiveRefusal, LiveRefusalOutcome, StartError};
use crate::spawn::start_gate::StartGate;

/// Hooks that are only passed on. Nothing reads a file here.
struct Unread;

impl StatusFileHook for Unread {
    fn parse_status(&self, _raw: &str) -> Result<Option<SessionUsage>, Caught> {
        unreachable!("nothing reads a status here")
    }

    fn parse_event(&self, _line: &str) -> Result<Option<SessionEvent>, Caught> {
        unreachable!("nothing reads an event here")
    }
}

impl SessionHistoryHook for Unread {
    fn locate(
        &self,
        _lookup: HistoryLookup,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Caught>> {
        unreachable!("nothing looks for a history here")
    }

    fn parser(&self, _reports_background_commands: bool) -> HistoryParser {
        unreachable!("nothing reads a history here")
    }

    fn is_full_rewrite(&self) -> bool {
        false
    }
}

/// `agentOf('plain')` of the recordings: an adapter that offers nothing.
pub struct PlainAgent;

impl AgentParser for PlainAgent {}

/// `agentOf('full')` of the recordings.
pub struct FullAgent {
    pub log: StoryLog,
    pub contexts: RefCell<Vec<SessionContext>>,
}

impl AgentParser for FullAgent {
    fn name(&self) -> Option<String> {
        Some("claude".to_owned())
    }

    fn session_parser(&self) -> Option<Rc<dyn SessionParser>> {
        None
    }

    fn status_file(&self) -> Option<Rc<dyn StatusFileHook>> {
        Some(Rc::new(Unread))
    }

    fn session_history(&self) -> Option<Rc<dyn SessionHistoryHook>> {
        Some(Rc::new(Unread))
    }

    fn console_close_is_graceful(&self, _platform: Platform) -> bool {
        true
    }

    fn pause_loses_conversation(&self) -> bool {
        true
    }

    fn reports_background_commands(&self) -> bool {
        true
    }

    fn reports_agent_start(&self) -> bool {
        true
    }

    fn hooks_run_node(&self) -> bool {
        true
    }

    fn take_spawn_hook_trust(&self, _session_id: &str) -> Option<SpawnHookTrust> {
        serde_json::from_value(json!("confirmed")).unwrap()
    }

    fn take_spawn_folder_trust(&self, _session_id: &str) -> Option<SpawnFolderTrust> {
        serde_json::from_value(json!("written")).unwrap()
    }

    fn take_spawn_plugin_major(&self, _session_id: &str) -> Option<SpawnPluginMajor> {
        serde_json::from_value(json!("2")).unwrap()
    }

    fn configured_model_from_command(&self, command: &str) -> Option<SessionUsageModel> {
        command
            .contains("--model")
            .then(|| model("model-1", "Model 1"))
    }

    fn attach_session(&self, context: SessionContext) -> Option<Box<dyn FnOnce()>> {
        let (log, id) = (self.log.clone(), context.session_id.clone());
        log.push(json!(["agent.attachSession", id, context.taking_back]));
        self.contexts.borrow_mut().push(context);
        Some(Box::new(move || log.push(json!(["agent.dispose", id]))))
    }

    fn remove_hooks(&self, directory: &str, session_id: &str) -> Result<(), Caught> {
        self.log
            .push(json!(["agent.removeHooks", directory, session_id]));
        Ok(())
    }

    fn remote_session_files(&self) -> Vec<String> {
        vec!["notes.json".to_owned()]
    }

    fn remote_resume_seed(
        &self,
        agent_session_id: &str,
        _cli_target: &StoredCliTarget,
        session_directory: &str,
    ) -> Option<RemoteResumeSeed> {
        Some(RemoteResumeSeed {
            source: format!("/seeds/{agent_session_id}"),
            target: session_directory.to_owned(),
        })
    }
}

pub fn model(id: &str, display_name: &str) -> SessionUsageModel {
    SessionUsageModel {
        id: id.to_owned(),
        display_name: display_name.to_owned(),
        effort: None,
        reported_by_agent: None,
    }
}

pub struct FakeParts {
    log: StoryLog,
    pub branch: RefCell<Option<String>>,
    pub has_pull_request: Cell<bool>,
    /// What the search for the agent's id was told of an earlier start. The recordings do not have it.
    pub id_start: Cell<Option<f64>>,
}

impl FakeParts {
    fn note(&self, name: &str, session_id: &str) {
        self.log.push(json!([name, session_id]));
    }
}

impl SessionParts for FakeParts {
    fn init_telemetry(
        &self,
        session_id: &str,
        agent: Option<&dyn AgentParser>,
        is_turn_active: bool,
    ) {
        self.log.push(json!([
            "telemetry.initSession",
            session_id,
            agent.is_some(),
            is_turn_active
        ]));
    }

    fn take_over_telemetry(
        &self,
        session_id: &str,
        agent: Option<&dyn AgentParser>,
        carried: CarriedTelemetry,
    ) {
        let entry = json!(["telemetry taken over", session_id, agent.is_some(), carried]);
        self.log.push(entry);
    }

    fn remove_telemetry(&self, session_id: &str) {
        self.note("telemetry.removeSession", session_id);
    }

    fn set_usage(&self, session_id: &str, usage: SessionUsagePatch) {
        self.log
            .push(json!(["telemetry.setSessionUsage", session_id, usage]));
    }

    fn emit_session_end(&self, session_id: &str) {
        self.note("telemetry.emitSessionEnd", session_id);
    }

    fn take_pushed_branch(&self, session_id: &str) -> Option<String> {
        self.note("telemetry.takePendingPushedBranch", session_id);
        self.branch.borrow().clone()
    }

    fn has_pending_pull_request_command(&self, session_id: &str) -> bool {
        self.note("telemetry.hasPendingPRCommand", session_id);
        self.has_pull_request.get()
    }

    fn clear_pending_pull_request_command(&self, session_id: &str) {
        self.note("telemetry.clearPendingPRCommand", session_id);
    }

    fn init_ids(&self, start: SessionIdStart<'_>) {
        self.id_start.set(start.started_at_ms);
        self.log.push(json!([
            "ids.init",
            start.session_id,
            start.agent_parser.is_some(),
            start.cwd,
            start.agent_name,
            start.has_known_agent_session_id,
            start.cli_target
        ]));
    }

    fn remove_ids(&self, session_id: &str) {
        self.note("ids.removeSession", session_id);
    }

    fn clear_id_diagnostic(&self, session_id: &str) {
        self.note("ids.clearDiagnostic", session_id);
    }

    fn note_exited(&self, session_id: &str) {
        self.note("ids.noteExited", session_id);
    }

    fn register_files(&self, session_id: &str, status_output_path: Option<&str>) {
        self.log
            .push(json!(["files.register", session_id, status_output_path]));
    }

    fn detach_files(&self, session_id: &str) {
        self.note("files.detachPreservingFiles", session_id);
    }

    fn detach_files_at_exit(&self, session_id: &str) {
        self.note("files.detachOnPtyExit", session_id);
    }

    fn remove_files(&self, session_id: &str) {
        self.note("files.removeSession", session_id);
    }

    fn attach_status(&self, options: StatusFileAttach<'_>) {
        self.log.push(json!([
            "status.attach",
            options.session_id,
            options.status_output_path,
            options.events_output_path,
            options.events_from == ReadFrom::End,
            options.hook.is_some(),
            options.wsl_hook_session_directory
        ]));
    }

    fn flush_events(&self, session_id: &str) {
        self.note("status.flushPendingEvents", session_id);
    }

    fn attach_history(&self, options: SessionHistoryAttach) {
        self.log.push(json!([
            "history.attach",
            options.session_id,
            options.agent_session_id,
            options.cwd,
            options.agent_name,
            options.start == ReadFrom::End,
            options.cli_target,
            options.reports_background_commands
        ]));
    }

    fn forget_first_output(&self, session_id: &str) {
        self.note("firstOutput.removeSession", session_id);
    }

    fn trace_into(&self, session_id: &str, folder: &str) {
        self.log
            .push(json!(["unrecorded", "trace into", session_id, folder]));
    }

    fn end_trace(&self, session_id: &str) {
        self.log
            .push(json!(["unrecorded", "trace ended", session_id]));
    }
}

/// The connections to SSH hosts.
pub struct FakeRemote {
    log: StoryLog,
    /// Why the next registration fails.
    pub failure: RefCell<Option<StartError>>,
    /// Runs while a session is registered.
    pub during_register: RefCell<Option<Box<dyn FnOnce()>>>,
    pub last: RefCell<Option<RemoteRegistration>>,
}

impl RemoteSessions for FakeRemote {
    fn register(
        &self,
        registration: RemoteRegistration,
    ) -> LocalBoxFuture<'static, Result<(), StartError>> {
        let launcher = registration
            .launcher
            .as_ref()
            .map(|launcher| match &launcher.contents {
                Some(contents) => json!({ "filePath": launcher.file_path, "contents": contents }),
                None => json!({ "filePath": launcher.file_path }),
            });
        self.log.push(json!(["relay.register", {
            "hostId": registration.host_id,
            "sessionId": registration.session_id,
            "localSessionDirectory": registration.local_session_directory,
            "statusOutputPath": registration.status_output_path,
            "extraFiles": registration.extra_files,
            "agentSessionId": registration.agent_session_id,
            "resumeSeed": registration.resume_seed,
            "home": registration.place.home,
            "reattach": registration.reattach,
            "launcher": launcher,
        }]));
        *self.last.borrow_mut() = Some(registration);
        if let Some(during) = self.during_register.take() {
            during();
        }
        let failure = self.failure.take();
        Box::pin(async { failure.map_or(Ok(()), Err) })
    }

    fn release(&self, session_id: &str) {
        self.log.push(json!(["relay.release", session_id]));
    }
}

/// What settles a refusal beside a live terminal of the same task.
pub struct FakeRefusals {
    log: StoryLog,
    /// `None` for an app without a settler.
    pub settled: RefCell<Option<LiveRefusal>>,
    /// Runs while a refusal is settled.
    pub during_settle: RefCell<Option<Box<dyn FnOnce()>>>,
}

impl LiveRefusals for FakeRefusals {
    fn settle(&self, input: LiveRefusalInput) -> LocalBoxFuture<'static, LiveRefusal> {
        let settled = self.settled.borrow().clone();
        if settled.is_some() {
            self.log.push(json!(["refusal.settle", {
                "hostId": input.host_id,
                "taskId": input.task_id,
                "projectId": input.project_id,
                "sessionId": input.session_id,
            }]));
        }
        if let Some(during) = self.during_settle.take() {
            during();
        }
        let unsettled = LiveRefusal {
            outcome: LiveRefusalOutcome::NotSettled,
            ran_for_ms: 0,
            old_kill: None,
            live_session_ids: None,
        };
        Box::pin(async { settled.unwrap_or(unsettled) })
    }

    fn sibling_host_removal(
        &self,
        sibling_id: &str,
        held_here: &[String],
        live_session_ids: Option<&[String]>,
    ) -> SiblingHostRemoval {
        let is_in = |ids: &[String]| ids.iter().any(|id| id == sibling_id);
        if is_in(held_here) {
            SiblingHostRemoval::AtExit
        } else if live_session_ids.is_none_or(is_in) {
            SiblingHostRemoval::Keep
        } else {
            SiblingHostRemoval::Now
        }
    }
}

struct NoProcesses;

impl Processes for NoProcesses {
    fn spawn(&self, command: &str, _args: &[String], _options: &SpawnOptions) -> Child {
        unreachable!("a test started {command}")
    }

    fn signal(&self, _target: SignalTarget, _signal: Option<Signal>) -> Result<(), SignalError> {
        unreachable!("a test signalled a process")
    }
}

/// `process.env` of the recordings.
fn environment() -> Environment {
    [
        ("HOME", "/home/dev"),
        ("KANGENTIC_SHELL_ENV", "off"),
        ("NO_COLOR", "1"),
        ("PATH", "/usr/bin"),
        ("USERPROFILE", "/home/dev"),
        ("WSLENV", "OUTER/u"),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value.to_owned()))
    .collect()
}

/// How a search for `node` ends.
type Search = fn() -> BoxFuture<'static, Vec<String>>;

/// The flow and all it works with.
pub struct FlowStory {
    pub log: StoryLog,
    pub main: FakeMain,
    pub rows: Rc<FakeRows>,
    pub host: Rc<FakeHost>,
    pub sessions: Rc<FakeSessions>,
    pub parts: Rc<FakeParts>,
    pub remote: Rc<FakeRemote>,
    pub refusals: Rc<FakeRefusals>,
    pub outside: Arc<FakeOutside>,
    pub flow: Rc<SpawnFlow>,
}

pub type Outcome = Result<Rc<dyn SessionRow>, SpawnError>;

impl FlowStory {
    /// With no `node` on the PATH, and the app's answer already known.
    pub fn new(main: FakeMain, platform: Platform, shell_label: &str, has_relay: bool) -> Self {
        let story = Self::searching(main, platform, shell_label, has_relay, || {
            Box::pin(async { Vec::new() })
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(story.flow.hook_node.wait(std::time::Duration::from_secs(5)));
        story
    }

    pub fn searching(
        main: FakeMain,
        platform: Platform,
        shell_label: &str,
        has_relay: bool,
        search: Search,
    ) -> Self {
        let log = StoryLog::default();
        let (reports, outside) = failure_reports(&log, Answers::in_shell(shell_label), platform);
        let rows = Rc::new(FakeRows::new(&log));
        let host = Rc::new(FakeHost::new(&log));
        let sessions = Rc::new(FakeSessions::new(&log));
        let parts = Rc::new(FakeParts {
            log: log.clone(),
            branch: RefCell::default(),
            has_pull_request: Cell::default(),
            id_start: Cell::default(),
        });
        let remote = Rc::new(FakeRemote {
            log: log.clone(),
            failure: RefCell::default(),
            during_register: RefCell::default(),
            last: RefCell::default(),
        });
        let refusals = Rc::new(FakeRefusals {
            log: log.clone(),
            settled: RefCell::default(),
            during_settle: RefCell::default(),
        });
        let of_app: ReadEnvironment = Arc::new(environment);
        let hook_node = Arc::new(HookNode::new(
            Arc::new(OffMain::new(Arc::new(NoProcesses), platform, None)),
            main.disk.clone(),
            Arc::new(move |_| search()),
            of_app,
            platform,
        ));
        let reporter = session_manager_reporter(&log);
        let relay = has_relay.then(|| remote.clone() as Rc<dyn RemoteSessions>);
        let flow = SpawnFlow {
            main: main.main(),
            rows: rows.clone(),
            host: host.clone(),
            sessions: sessions.clone(),
            parts: parts.clone(),
            reports,
            holds: Rc::new(CommandHolds {
                plan_approvals: Arc::default(),
                reporter: reporter.clone(),
                settle_host_files: Box::new(|_| {}),
            }),
            reporter,
            remote: relay,
            refusals: refusals.clone(),
            hook_node,
            home: "/home/dev".to_owned(),
            gate: None,
        };
        Self {
            log,
            main,
            rows,
            host,
            sessions,
            parts,
            remote,
            refusals,
            outside,
            flow: Rc::new(flow),
        }
    }

    /// With somebody who is asked before each start.
    pub fn with_gate(self, gate: Rc<dyn StartGate>) -> Self {
        let mut flow = Rc::into_inner(self.flow).expect("nobody else has the flow yet");
        flow.gate = Some(gate);
        Self {
            flow: Rc::new(flow),
            ..self
        }
    }

    /// Starts a session, and lets it go as far as it can while no time passes.
    pub fn start(&self, request: SpawnRequest, rejoin: Option<RejoinSpawn>) -> Outcome {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let _entered = runtime.enter();
        let outcome = Rc::<RefCell<Option<Outcome>>>::default();
        let (flow, answer) = (self.flow.clone(), outcome.clone());
        self.flow.main.spawn(async move {
            let started = flow.perform_spawn(request, rejoin).await;
            *answer.borrow_mut() = Some(started);
        });
        self.main.settle();
        outcome.take().expect("the start has ended")
    }

    /// The calls so far that a recording can hold.
    pub fn recorded_calls(&self) -> Vec<Value> {
        let is_recorded = |entry: &Value| match entry {
            Value::Array(call) => call[0] != "unrecorded" && call[0] != "count",
            entry => !entry
                .as_str()
                .is_some_and(|line| line.starts_with("report ")),
        };
        self.log.take().into_iter().filter(is_recorded).collect()
    }

    /// The calls so far with one of these names.
    pub fn calls_of(&self, names: &[&str]) -> Vec<Value> {
        let is_named = |entry: &Value| names.iter().any(|name| entry[0] == *name);
        self.log.take().into_iter().filter(is_named).collect()
    }
}
