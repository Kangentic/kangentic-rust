//! `src/main/remote/remote-host-service.ts`: connects a host, and asks its program for things.
//!
//! A connect is shared by everyone who wants it. A request made while the host connects waits for it.

use std::collections::{HashMap, HashSet};
use std::future::ready;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::SharedAnswer;
use kangentic_remote_link::Later;
use kangentic_remote_link::link::host_installer::{
    HostAsset, HostInstallErrorCode, InstalledHost, install_host,
};
use kangentic_remote_link::link::host_request_unanswered::{
    HostRequestLinkState, HostRequestWait, note_host_request_wait,
};
use kangentic_remote_link::link::host_unreachable::{
    HOST_NOT_CONNECTED_SENTENCE, HOST_UNREACHABLE_ERROR_NAME, HostUnreachableError,
};
use kangentic_remote_link::link::remote_link::RemoteLinkState;
use kangentic_remote_link::link::ssh_run::{SshTarget, create_ssh_runner};
use kangentic_remote_link::process::{ProgramEnv, ProgramStarter};
use kangentic_remote_link::protocol::messages::{
    HelperMethod, HelperSessionRecord, HelperSnapshot, HostCommandRequest, HostCommandResult,
    HostFileSearch, HostFileWrite, HostInfo, HostProgramInfo, HostWriteResult, JsonPatchRequest,
    JsonPatchResult, ListeningPortsResult, OLDEST_HOST_PROGRAM_VERSION, PathPresence, PathsParams,
    PruneVersionsParams, PruneVersionsResult, ReadFileParams, ReadFileResult, RemoteHostConnection,
    RemoteHostRequest, RemoteSessionRoute, RemoveEmptyDirectoriesResult, RemoveFilesParams,
    RemoveFilesResult, RetireIfIdleParams, RetireIfIdleResult, SessionParams, WatchFilesParams,
    WatchHooksParams, WatchedFile, WatchingResult, WriteFileRawParams, WriteFilesParams,
};
use kangentic_shared_domain::js::trim;
use kangentic_shared_domain::release::compare_versions;
use kangentic_shared_types::{Number, SpawnRemote, SshHost};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::error::{HostError, Result};
use crate::files::host_assets::HostProgramRead;
use crate::files::host_transfer::command;
use crate::ssh::ssh_client::assert_safe_destination;
use crate::{Clock, begin, lock, share};

const HANG_UP_SCRIPT: &str = r#"kill -HUP "$@" 2>/dev/null; exit 0"#;
const HANG_UP_TIMEOUT_MS: f64 = 10_000.0;
const LEFT_RUNNING_WAIT: Duration = Duration::from_secs(10);
const LEFT_RUNNING_POLL: Duration = Duration::from_millis(250);
/// What the host gets beyond a command's own time limit to answer.
const COMMAND_ANSWER_GRACE_MS: f64 = 10_000.0;
/// How long a request waits for a host that is connecting.
pub const HOST_READY_WAIT: Duration = Duration::from_secs(30);

pub const HOST_PROGRAM_TOO_OLD_ERROR_NAME: &str = "HostProgramTooOldError";

/// The arguments of every `ssh` to the host, without the command.
pub fn ssh_args_for(destination: &str, key_path: Option<&str>) -> Result<Vec<String>> {
    assert_safe_destination(destination)?;
    let mut args = vec![
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=15",
        "-o",
        "ServerAliveInterval=15",
        "-o",
        "ServerAliveCountMax=3",
        "-o",
        "ForwardAgent=no",
    ];
    if let Some(key_path) = key_path.filter(|path| !path.is_empty()) {
        args.extend(["-i", key_path, "-o", "IdentitiesOnly=yes"]);
    }
    args.push(destination);
    Ok(args.into_iter().map(str::to_owned).collect())
}

/// `SshHostRepository.getById`. A read that failed is no answer, so never `None`.
pub type HostLookup = Arc<dyn Fn(&str) -> Result<Option<SshHost>> + Send + Sync>;
/// `HostRouter.remoteHost`: a request to the links, and what came back if it has an answer.
pub type SendToLinks = Arc<dyn Fn(RemoteHostRequest) -> Later<Result<Option<Value>>> + Send + Sync>;
/// Puts the host's program on a host, over an `ssh` with these arguments.
pub type InstallProgram =
    Arc<dyn Fn(SshTarget, Vec<HostAsset>) -> Later<Result<InstalledHost>> + Send + Sync>;
/// What a host asks for at sign-in, for `ssh` arguments that were refused. `None` when it cannot be told.
pub type CaptureKeyPrompt = Arc<dyn Fn(Vec<String>) -> Later<Option<String>> + Send + Sync>;

/// Looks for the archives of the host's program that this app carries.
pub type ReadHostProgram = Arc<dyn Fn() -> HostProgramRead + Send + Sync>;
pub type LiveSessions = Arc<dyn Fn(&str) -> Vec<RemoteSessionRoute> + Send + Sync>;

/// How many bytes a raw write put in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteFileRawResult {
    pub written: u64,
}

/// What a program says to `watchFiles`. One from before a member was added leaves it out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WatchFilesAnswer {
    pub watching: bool,
    /// Each file's size as the host answers, by key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sizes: Option<IndexMap<String, u64>>,
    /// The program looks for the files of a search.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub searching: Option<bool>,
    /// The program sends a file again from its start once a drop has lost part of the stream.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restarts: Option<bool>,
}

pub struct RemoteHostServiceDeps {
    pub ssh_path: String,
    pub hosts: HostLookup,
    pub send: SendToLinks,
    pub program: ReadHostProgram,
    pub install_id: String,
    /// This computer's name, for a host that another installation holds.
    pub label: String,
    pub install: InstallProgram,
    /// The sessions this app runs on a host.
    pub live_sessions: LiveSessions,
    pub capture_key_prompt: Option<CaptureKeyPrompt>,
    pub clock: Clock,
}

/// The real [`InstallProgram`].
#[must_use]
pub fn ssh_install(env: ProgramEnv, programs: Arc<dyn ProgramStarter>) -> InstallProgram {
    Arc::new(move |target, assets| {
        let run = create_ssh_runner(target, env.clone(), programs.clone());
        Box::pin(async move { Ok(install_host(&run, &assets).await?) })
    })
}

/// Whether the app has a program for the host's kind of CPU, and its archive was not there.
fn is_archive_missing(error: &HostError) -> bool {
    error.install.is_some_and(|install| {
        install.code == HostInstallErrorCode::UnsupportedArch && install.host_arch.is_some()
    })
}

/// An error's lines as one.
fn message_of(error: &HostError) -> String {
    let lines = error.message().split('\n').map(trim);
    lines
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn too_old(host_name: &str, method: HelperMethod, host_version: Option<&str>) -> HostError {
    let (method, since) = (method.as_str(), method.since());
    let message = match host_version {
        None => format!(
            "{host_name} has not said which version of Kangentic's host program it runs yet ({method} needs {since}). Try again in a few seconds."
        ),
        Some(version) => format!(
            "{host_name} runs Kangentic's host program {version}, which cannot do this ({method} needs {since})."
        ),
    };
    HostError::refusal_named(HOST_PROGRAM_TOO_OLD_ERROR_NAME, message)
}

#[derive(Clone, Copy)]
struct HostLinkView {
    state: RemoteLinkState,
    last_connected_at: Option<u64>,
    last_left_connected_at: Option<u64>,
}

type Connecting = SharedAnswer<Result<()>>;

#[derive(Default)]
struct State {
    info: HashMap<String, HostInfo>,
    connected: IndexSet<String>,
    connecting: HashMap<String, Connecting>,
    dropped_while_connecting: HashSet<String>,
    queued_reconnects: HashMap<String, Connecting>,
    last_connect_failure: HashMap<String, String>,
    /// The version each host said it runs. A development build has none.
    program: HashMap<String, Option<String>>,
    link: HashMap<String, HostLinkView>,
}

impl State {
    fn pending_connect(&self, host_id: &str) -> Option<Connecting> {
        let queued = self.queued_reconnects.get(host_id);
        queued.or_else(|| self.connecting.get(host_id)).cloned()
    }

    fn newer_connect(&self, host_id: &str, settled: &Connecting) -> Option<Connecting> {
        self.pending_connect(host_id)
            .filter(|next| !next.ptr_eq(settled))
    }
}

/// Which terminals [`RemoteHostService::end_sessions_left_running`] ends, and how long it waits.
#[derive(Clone)]
pub struct EndSessions {
    pub timeout: Duration,
    pub poll: Duration,
    pub keep: HashSet<String>,
    /// Only these, when given.
    pub only: Option<HashSet<String>>,
    /// The sessions this app has a terminal for and has let go of, which are ended too. Asked after each look at the
    /// host, so that one taken into use meanwhile is spared.
    pub let_go: Option<Arc<dyn Fn() -> HashSet<String> + Send + Sync>>,
}

impl Default for EndSessions {
    fn default() -> Self {
        Self {
            timeout: LEFT_RUNNING_WAIT,
            poll: LEFT_RUNNING_POLL,
            keep: HashSet::new(),
            only: None,
            let_go: None,
        }
    }
}

struct Service {
    deps: RemoteHostServiceDeps,
    state: Mutex<State>,
    /// Held while the links are asked to add or remove a host, so that a disconnect during a connect asks last.
    /// The state is locked after it, never before.
    sending: Mutex<()>,
}

#[derive(Clone)]
pub struct RemoteHostService(Arc<Service>);

impl RemoteHostService {
    #[must_use]
    pub fn new(deps: RemoteHostServiceDeps) -> Self {
        Self(Arc::new(Service {
            deps,
            state: Mutex::default(),
            sending: Mutex::default(),
        }))
    }

    pub fn note_link_state(&self, host_id: &str, state: RemoteLinkState) {
        let now = (self.0.deps.clock)();
        let mut held = lock(&self.0.state);
        let previous = held.link.get(host_id).copied();
        if previous.is_some_and(|previous| previous.state == state) {
            return;
        }
        let is_connected = state == RemoteLinkState::Connected;
        let has_left = !is_connected
            && previous.is_some_and(|previous| previous.state == RemoteLinkState::Connected);
        let view = HostLinkView {
            state,
            last_connected_at: is_connected
                .then_some(now)
                .or_else(|| previous?.last_connected_at),
            last_left_connected_at: has_left
                .then_some(now)
                .or_else(|| previous?.last_left_connected_at),
        };
        held.link.insert(host_id.to_owned(), view);
    }

    fn link_state_since(&self, host_id: &str, sent_at: u64) -> HostRequestLinkState {
        let held = lock(&self.0.state);
        let Some(link) = held.link.get(host_id) else {
            return HostRequestLinkState::Unknown;
        };
        if link.state != RemoteLinkState::Connected {
            return HostRequestLinkState::Down;
        }
        let has_changed = link.last_left_connected_at.is_some_and(|at| at >= sent_at)
            || link.last_connected_at.is_some_and(|at| at > sent_at);
        if has_changed {
            HostRequestLinkState::Dropped
        } else {
            HostRequestLinkState::Connected
        }
    }

    /// Whether the host's program has the method. One that has not said its version counts as the oldest.
    #[must_use]
    pub fn supports(&self, host_id: &str, method: HelperMethod) -> bool {
        if compare_versions(method.since(), OLDEST_HOST_PROGRAM_VERSION).is_le() {
            return true;
        }
        match lock(&self.0.state).program.get(host_id) {
            Some(None) => true,
            Some(Some(version)) => compare_versions(version, method.since()).is_ge(),
            None => false,
        }
    }

    /// `None` until the host said it, and `Some(None)` for a program that cannot tell.
    #[must_use]
    pub fn program_version(&self, host_id: &str) -> Option<Option<String>> {
        lock(&self.0.state).program.get(host_id).cloned()
    }

    pub fn forget_program(&self, host_id: &str) {
        lock(&self.0.state).program.remove(host_id);
    }

    #[must_use]
    pub fn is_connected(&self, host_id: &str) -> bool {
        lock(&self.0.state).connected.contains(host_id)
    }

    #[must_use]
    pub fn link_state(&self, host_id: &str) -> Option<RemoteLinkState> {
        lock(&self.0.state).link.get(host_id).map(|link| link.state)
    }

    /// Installs the program where it is missing and starts the link. It goes on when nobody waits for it, and
    /// one that is under way is shared. After a disconnect in the middle of one, the next waits its turn.
    pub fn connect(&self, host_id: &str) -> SharedAnswer<Result<()>> {
        self.connect_from(lock(&self.0.state), host_id)
    }

    fn connect_from(&self, mut held: MutexGuard<'_, State>, host_id: &str) -> Connecting {
        if let Some(answer) = self.connect_under_way(&mut held, host_id) {
            return answer;
        }
        let (begun, installing) = oneshot::channel::<Later<Result<()>>>();
        let (service, id) = (self.clone(), host_id.to_owned());
        let connecting = share(async move {
            let outcome = match installing.await {
                Ok(installing) => installing.await,
                // Only a panic below keeps the install from being sent.
                Err(_) => Err(HostError::new("The connect did not begin.")),
            };
            let mut held = lock(&service.0.state);
            held.connecting.remove(&id);
            let was_dropped = held.dropped_while_connecting.remove(&id);
            match &outcome {
                Ok(()) => {
                    held.last_connect_failure.remove(&id);
                }
                Err(error) if !was_dropped => {
                    held.last_connect_failure.insert(id, message_of(error));
                }
                // It was let go on the way, so it has no failure to show. The caller gets the
                // error.
                Err(_) => {}
            }
            outcome
        });
        held.connecting
            .insert(host_id.to_owned(), connecting.clone());
        // The connect is known before its install begins, which starts at once and takes the lock itself.
        drop(held);
        let _ = begun.send(Box::pin(begin(self.clone().install(host_id.to_owned()))));
        connecting
    }

    fn connect_under_way(&self, held: &mut State, host_id: &str) -> Option<Connecting> {
        let running = held.connecting.get(host_id)?.clone();
        if !held.dropped_while_connecting.contains(host_id) {
            return Some(running);
        }
        if let Some(queued) = held.queued_reconnects.get(host_id) {
            return Some(queued.clone());
        }
        let (service, id) = (self.clone(), host_id.to_owned());
        let reconnect = share(async move {
            // Its failure is told to the one who asked for it.
            let _ = running.await;
            let connecting = {
                let mut held = lock(&service.0.state);
                held.queued_reconnects.remove(&id);
                service.connect_from(held, &id)
            };
            connecting.await
        });
        held.queued_reconnects
            .insert(host_id.to_owned(), reconnect.clone());
        Some(reconnect)
    }

    fn was_dropped(&self, host_id: &str) -> bool {
        lock(&self.0.state)
            .dropped_while_connecting
            .contains(host_id)
    }

    async fn install(self, host_id: String) -> Result<()> {
        let deps = &self.0.deps;
        let host = (deps.hosts)(&host_id)?
            .filter(|host| host.removed_at.as_deref().unwrap_or_default().is_empty())
            .ok_or_else(|| HostError::refusal("That host is not set up in Kangentic."))?;
        let args = ssh_args_for(&host.destination, host.key_path.as_deref())?;
        let HostProgramRead { assets, problem } = (deps.program)();
        if assets.is_empty() {
            return Err(HostError::program_missing(problem));
        }
        let target = SshTarget {
            ssh_path: deps.ssh_path.clone(),
            args: args.clone(),
        };
        let installed = match (deps.install)(target, assets).await {
            Ok(installed) => installed,
            // With nothing wrong in the look, it is a host the app has no program for.
            Err(error) if problem.is_some() && is_archive_missing(&error) => {
                return Err(HostError::program_missing(problem));
            }
            Err(error) => return Err(self.with_key_prompt(&host, &args, error).await),
        };
        if self.was_dropped(&host_id) {
            return Ok(());
        }
        let connection = RemoteHostConnection {
            ssh_path: deps.ssh_path.clone(),
            args,
            remote_command: installed.relay_command,
            install_id: deps.install_id.clone(),
            label: deps.label.clone(),
        };
        let sessions = Some((deps.live_sessions)(&host_id)).filter(|sessions| !sessions.is_empty());
        let request = RemoteHostRequest::AddHost {
            host_id: host_id.clone(),
            connection,
            sessions,
        };
        let added = {
            let _in_order = lock(&self.0.sending);
            if self.was_dropped(&host_id) {
                return Ok(());
            }
            begin((deps.send)(request))
        };
        added.await?;
        let mut held = lock(&self.0.state);
        if !held.dropped_while_connecting.contains(&host_id) {
            held.connected.insert(host_id);
        }
        Ok(())
    }

    /// Adds what the host asks for to a refused sign-in, so the user sees why their key did not do.
    async fn with_key_prompt(
        &self,
        host: &SshHost,
        args: &[String],
        mut error: HostError,
    ) -> HostError {
        let has_key = host
            .key_path
            .as_deref()
            .is_some_and(|path| !path.is_empty());
        let Some(capture) = self.0.deps.capture_key_prompt.as_ref().filter(|_| !has_key) else {
            return error;
        };
        if !error
            .message()
            .to_ascii_lowercase()
            .contains("permission denied")
        {
            return error;
        }
        let prompt = capture(args.to_vec()).await.unwrap_or_default();
        if !error.message().contains(&prompt) {
            error.error.message = format!("{}\n{prompt}", error.message());
        }
        error
    }

    /// In the order they connected.
    #[must_use]
    pub fn connected_hosts(&self) -> Vec<String> {
        lock(&self.0.state).connected.iter().cloned().collect()
    }

    /// The host counts as gone before this returns. The answer comes once its link is.
    pub fn disconnect(&self, host_id: &str) -> Later<Result<()>> {
        let _in_order = lock(&self.0.sending);
        {
            let mut held = lock(&self.0.state);
            if held.connecting.contains_key(host_id) {
                held.dropped_while_connecting.insert(host_id.to_owned());
            }
            held.connected.shift_remove(host_id);
            held.info.remove(host_id);
            held.last_connect_failure.remove(host_id);
            held.program.remove(host_id);
            held.link.remove(host_id);
        }
        let host_id = host_id.to_owned();
        let removed = (self.0.deps.send)(RemoteHostRequest::RemoveHost { host_id });
        Box::pin(begin(async move { removed.await.map(drop) }))
    }

    pub async fn host_info(&self, host_id: &str) -> Result<HostInfo> {
        if let Some(known) = lock(&self.0.state).info.get(host_id) {
            return Ok(known.clone());
        }
        let info: HostInfo = self
            .helper(host_id, HelperMethod::HostInfo, &json!({}))
            .await?;
        lock(&self.0.state)
            .info
            .insert(host_id.to_owned(), info.clone());
        Ok(info)
    }

    /// What a spawn has to say of where it runs.
    pub async fn resolve_remote(&self, host_id: &str, host_path: &str) -> Result<SpawnRemote> {
        let info = self.host_info(host_id).await?;
        Ok(SpawnRemote {
            host_id: host_id.to_owned(),
            cwd: host_path.to_owned(),
            shell_name: info.shell_name,
        })
    }

    pub fn write_files(
        &self,
        host_id: &str,
        files: Vec<HostFileWrite>,
        directories: Option<Vec<String>>,
    ) -> Later<Result<HostWriteResult>> {
        let params = WriteFilesParams { files, directories };
        self.helper(host_id, HelperMethod::WriteFiles, &params)
    }

    pub fn write_file_raw(
        &self,
        host_id: &str,
        path: &str,
        content: &str,
        mode: Option<u32>,
    ) -> Later<Result<WriteFileRawResult>> {
        let path = path.to_owned();
        let params = WriteFileRawParams { path, mode };
        let raw = Some(content.as_bytes().to_vec());
        self.ask(host_id, HelperMethod::WriteFileRaw, &params, raw, None)
    }

    pub fn json_patch(
        &self,
        host_id: &str,
        request: &JsonPatchRequest,
    ) -> Later<Result<JsonPatchResult>> {
        self.helper(host_id, HelperMethod::JsonPatch, request)
    }

    pub fn watch_hooks(
        &self,
        host_id: &str,
        session_id: &str,
        directory: &str,
        status_file: Option<&str>,
    ) -> Later<Result<WatchingResult>> {
        let params = WatchHooksParams {
            session_id: session_id.to_owned(),
            directory: directory.to_owned(),
            status_file: status_file
                .filter(|file| !file.is_empty())
                .map(str::to_owned),
        };
        self.helper(host_id, HelperMethod::WatchHooks, &params)
    }

    pub fn unwatch_hooks(&self, host_id: &str, session_id: &str) -> Later<Result<WatchingResult>> {
        let session_id = session_id.to_owned();
        self.helper(
            host_id,
            HelperMethod::UnwatchHooks,
            &SessionParams { session_id },
        )
    }

    pub fn watch_files(
        &self,
        host_id: &str,
        session_id: &str,
        files: Vec<WatchedFile>,
        searches: Vec<HostFileSearch>,
    ) -> Later<Result<WatchFilesAnswer>> {
        let params = WatchFilesParams {
            session_id: session_id.to_owned(),
            files,
            searches: (!searches.is_empty()).then_some(searches),
        };
        self.helper(host_id, HelperMethod::WatchFiles, &params)
    }

    pub fn unwatch_files(&self, host_id: &str, session_id: &str) -> Later<Result<WatchingResult>> {
        let session_id = session_id.to_owned();
        self.helper(
            host_id,
            HelperMethod::UnwatchFiles,
            &SessionParams { session_id },
        )
    }

    /// With `expect`, only a file that still holds that text.
    pub fn remove_files(
        &self,
        host_id: &str,
        paths: Vec<String>,
        expect: Option<IndexMap<String, String>>,
    ) -> Later<Result<RemoveFilesResult>> {
        let params = RemoveFilesParams { paths, expect };
        self.helper(host_id, HelperMethod::RemoveFiles, &params)
    }

    pub fn remove_empty_directories(
        &self,
        host_id: &str,
        paths: Vec<String>,
    ) -> Later<Result<RemoveEmptyDirectoriesResult>> {
        self.helper(
            host_id,
            HelperMethod::RemoveEmptyDirectories,
            &PathsParams { paths },
        )
    }

    pub fn run_command(
        &self,
        host_id: &str,
        request: HostCommandRequest,
    ) -> Later<Result<HostCommandResult>> {
        let timeout_ms = (request.timeout_ms.get() + COMMAND_ANSWER_GRACE_MS) as u64;
        self.ask(
            host_id,
            HelperMethod::RunCommand,
            &request,
            None,
            Some(timeout_ms),
        )
    }

    pub fn listening_ports(&self, host_id: &str) -> Later<Result<Vec<u16>>> {
        let ports =
            self.helper::<ListeningPortsResult>(host_id, HelperMethod::ListeningPorts, &json!({}));
        Box::pin(async move { Ok(ports.await?.ports) })
    }

    pub fn read_file(
        &self,
        host_id: &str,
        path: &str,
        max_bytes: Option<f64>,
    ) -> Later<Result<ReadFileResult>> {
        let params = ReadFileParams {
            path: path.to_owned(),
            max_bytes: max_bytes.map(Number::new),
        };
        self.helper(host_id, HelperMethod::ReadFile, &params)
    }

    pub fn path_presence(
        &self,
        host_id: &str,
        paths: Vec<String>,
    ) -> Later<Result<Vec<PathPresence>>> {
        self.helper(host_id, HelperMethod::PathPresence, &PathsParams { paths })
    }

    pub fn snapshot(&self, host_id: &str) -> Later<Result<HelperSnapshot>> {
        self.helper(host_id, HelperMethod::Snapshot, &json!({}))
    }

    /// Asks the program about itself, and remembers its version for [`RemoteHostService::supports`].
    pub async fn program_info(&self, host_id: &str) -> Result<HostProgramInfo> {
        let info: HostProgramInfo = self
            .helper(host_id, HelperMethod::ProgramInfo, &json!({}))
            .await?;
        let version = info.version.clone();
        lock(&self.0.state)
            .program
            .insert(host_id.to_owned(), version);
        Ok(info)
    }

    pub fn retire_if_idle(
        &self,
        host_id: &str,
        daemon_pid: i64,
    ) -> Later<Result<RetireIfIdleResult>> {
        self.helper(
            host_id,
            HelperMethod::RetireIfIdle,
            &RetireIfIdleParams { daemon_pid },
        )
    }

    /// Hangs up the projects' terminals on the host that this app does not hold or has let go of, waits until they are gone,
    /// and says how many there were.
    pub async fn end_sessions_left_running(
        &self,
        host_id: &str,
        project_ids: &HashSet<String>,
        options: &EndSessions,
    ) -> Result<usize> {
        let held_here: HashSet<String> = (self.0.deps.live_sessions)(host_id)
            .into_iter()
            .map(|route| route.session_id)
            .collect();
        let is_left = |record: &HelperSessionRecord, let_go: &HashSet<String>| {
            let id = &record.session_id;
            record.alive
                && project_ids.contains(&record.project_id)
                && (!held_here.contains(id) || let_go.contains(id))
                && !options.keep.contains(id)
                && options.only.as_ref().is_none_or(|only| only.contains(id))
        };
        let left_running = async || -> Result<Vec<HelperSessionRecord>> {
            let mut sessions = self.snapshot(host_id).await?.sessions;
            let let_go = options.let_go.as_ref().map(|let_go| let_go());
            let let_go = let_go.unwrap_or_default();
            sessions.retain(|record| is_left(record, &let_go));
            Ok(sessions)
        };
        let sessions = left_running().await?;
        if sessions.is_empty() {
            return Ok(0);
        }
        // Pid 1 and what `kill` reads as a group or as everything must never reach it.
        if let Some(unsafe_record) = sessions
            .iter()
            .find(|record| !(2..=MAX_SAFE_INTEGER).contains(&record.pid))
        {
            return Err(HostError::new(format!(
                "The host reported pid {} for a running terminal, which cannot be ended.",
                unsafe_record.pid
            )));
        }
        let pids: Vec<String> = sessions
            .iter()
            .map(|record| record.pid.to_string())
            .collect();
        let mut args = vec!["-c", HANG_UP_SCRIPT, "kangentic-end"];
        args.extend(pids.iter().map(String::as_str));
        self.run_command(host_id, command("sh", &args, HANG_UP_TIMEOUT_MS))
            .await?;
        let clock = &self.0.deps.clock;
        let deadline =
            clock().saturating_add(u64::try_from(options.timeout.as_millis()).unwrap_or(u64::MAX));
        loop {
            let remaining = left_running().await?.len();
            if remaining == 0 {
                return Ok(sessions.len());
            }
            if clock() >= deadline {
                return Err(HostError::refusal(format!(
                    "{remaining} of this host's terminals are still running."
                )));
            }
            tokio::time::sleep(options.poll).await;
        }
    }

    pub fn prune_versions(
        &self,
        host_id: &str,
        keep: Vec<String>,
        older_than_days: f64,
    ) -> Later<Result<PruneVersionsResult>> {
        let older_than_days = Number::new(older_than_days);
        let params = PruneVersionsParams {
            keep,
            older_than_days,
        };
        self.helper(host_id, HelperMethod::PruneVersions, &params)
    }

    fn helper<Answer: DeserializeOwned + Send + 'static>(
        &self,
        host_id: &str,
        method: HelperMethod,
        params: &impl Serialize,
    ) -> Later<Result<Answer>> {
        self.ask(host_id, method, params, None, None)
    }

    fn ask<Answer: DeserializeOwned + Send + 'static>(
        &self,
        host_id: &str,
        method: HelperMethod,
        params: &impl Serialize,
        raw: Option<Vec<u8>>,
        timeout_ms: Option<u64>,
    ) -> Later<Result<Answer>> {
        let params = match serde_json::to_value(params) {
            Ok(params) => params,
            Err(error) => return Box::pin(ready(Err(HostError::new(error.to_string())))),
        };
        let request = RemoteHostRequest::Helper {
            host_id: host_id.to_owned(),
            method: method.as_str().to_owned(),
            params,
            raw,
            timeout_ms,
        };
        let (service, host_id) = (self.clone(), host_id.to_owned());
        Box::pin(async move {
            let answer = service.send_helper(&host_id, method, request).await?;
            // The original takes any answer as it is.
            serde_json::from_value(answer.unwrap_or_default()).map_err(|error| {
                HostError::new(format!(
                    "The host's answer to {} makes no sense: {error}",
                    method.as_str()
                ))
            })
        })
    }

    async fn send_helper(
        &self,
        host_id: &str,
        method: HelperMethod,
        request: RemoteHostRequest,
    ) -> Result<Option<Value>> {
        if !self.supports(host_id, method) {
            let version = self.program_version(host_id).flatten();
            return Err(too_old(
                &self.host_name(host_id)?,
                method,
                version.as_deref(),
            ));
        }
        self.when_ready(host_id).await?;
        let clock = &self.0.deps.clock;
        let sent_at = clock();
        (self.0.deps.send)(request).await.map_err(|mut error| {
            if error.name() == HOST_UNREACHABLE_ERROR_NAME {
                return self.not_connected_error(host_id, Some(error));
            }
            let wait = HostRequestWait {
                method: method.as_str().to_owned(),
                waited_ms: clock().saturating_sub(sent_at) as f64,
                link_state: Some(self.link_state_since(host_id, sent_at)),
                host_gap: None,
                host_took_request: None,
            };
            note_host_request_wait(&mut error.error, wait);
            error
        })
    }

    async fn when_ready(&self, host_id: &str) -> Result<()> {
        let Some(mut pending) = lock(&self.0.state).pending_connect(host_id) else {
            return Ok(());
        };
        let timed_out = tokio::time::sleep(HOST_READY_WAIT);
        tokio::pin!(timed_out);
        loop {
            let outcome = tokio::select! {
                biased;
                outcome = pending.clone() => Some(outcome),
                () = &mut timed_out => None,
            };
            let (is_connected, newer) = {
                let held = lock(&self.0.state);
                (
                    held.connected.contains(host_id),
                    held.newer_connect(host_id, &pending),
                )
            };
            pending = match (outcome, newer) {
                // A newer connect gets its turn before a failed one counts.
                (Some(Err(_)), Some(newer)) => newer,
                _ if is_connected => return Ok(()),
                (Some(Err(error)), None) => {
                    return Err(self.not_connected_error(host_id, Some(error)));
                }
                (None, _) => {
                    let message = format!("{} is still connecting.", self.host_name(host_id)?);
                    return Err(HostUnreachableError::new(host_id, message, None).into());
                }
                (Some(Ok(())), Some(newer)) => newer,
                (Some(Ok(())), None) => return Err(self.not_connected_error(host_id, None)),
            };
        }
    }

    fn not_connected_error(&self, host_id: &str, cause: Option<HostError>) -> HostError {
        let cause = cause.map(|cause| *cause.error);
        match self.not_connected_sentence(host_id) {
            Ok(sentence) => HostUnreachableError::new(host_id, sentence, cause).into(),
            Err(error) => error,
        }
    }

    fn known_name(&self, host_id: &str) -> Result<Option<String>> {
        let host = (self.0.deps.hosts)(host_id)?;
        Ok(host.map(|host| host.name).filter(|name| !name.is_empty()))
    }

    fn host_name(&self, host_id: &str) -> Result<String> {
        let name = self.known_name(host_id)?;
        Ok(name.unwrap_or_else(|| "This host".to_owned()))
    }

    fn not_connected_sentence(&self, host_id: &str) -> Result<String> {
        let reason = lock(&self.0.state)
            .last_connect_failure
            .get(host_id)
            .cloned();
        if let Some(reason) = reason.filter(|reason| !reason.is_empty()) {
            return Ok(format!(
                "{} is not connected: {reason}",
                self.host_name(host_id)?
            ));
        }
        Ok(self.known_name(host_id)?.map_or_else(
            || HOST_NOT_CONNECTED_SENTENCE.to_owned(),
            |name| format!("{name} is not connected."),
        ))
    }
}

const MAX_SAFE_INTEGER: i64 = 9_007_199_254_740_991;

#[cfg(test)]
mod tests;
