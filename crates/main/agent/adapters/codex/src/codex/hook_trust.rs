//! `hook-trust.ts`: Codex's own word that it trusts our hooks.
//!
//! A hook Codex does not trust opens a dialog before the session starts. So the hash it wants is never worked out
//! here. Its app-server lists the hooks it was given with their hashes, and a session gets hooks only when that
//! list has each of them as it was passed. The hooks are the same for every session, so one read covers all.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::join_all;
use indexmap::IndexMap;
use kangentic_agent_common::SharedAnswer;
use kangentic_agent_common::agent::cli::cli_print::{CliRuns, CliStart, stop_cli};
use kangentic_agent_common::agent::cli::cli_target::{CliTarget, SshCliPlace, cli_path_for_target};
use kangentic_agent_common::agent::host_files::HostCommandRequest;
use kangentic_agent_common::process::{ChildEvent, ExitStatus, NodeError};
use kangentic_agent_common::utility_process::off_main_cli::OffMainChild;
use kangentic_agent_launch::bounded::bounded_wait;
use kangentic_agent_launch::launch::shim_family_key;
use kangentic_remote_link::protocol::messages::host_command_reply_of;
use kangentic_shared_domain::js;
use kangentic_shared_types::{Number, SpawnHookTrust};
use serde_json::{Value, json};

use super::app_server_rpc::{
    AppServer, AppServerError, initialize_request, initialized_notification, line_of, request,
};
use super::hook_manager::{
    CodexHookDefinition, CodexHookRunner, CodexHookSet, CodexHookTrustEntry,
    codex_hook_definitions, codex_hook_state_override,
};
use crate::Machine;
use crate::json::{Record, list, text};
use crate::shared::{filled, js_regex, locked, share};

/// Longest a read may take, here and on a host.
const TRUST_READ_TIMEOUT: Duration = Duration::from_secs(20);
const HOST_TRUST_READ_TIMEOUT_MS: u64 = 20_000;
const HOST_VERSION_TIMEOUT_MS: u64 = 15_000;
const HOST_SCRATCH_TIMEOUT_MS: u64 = 10_000;
/// How long a read that failed is kept.
const FAILED_READ_RETRY_MS: i64 = 5 * 60_000;
/// Longest the scratch folder waits for a stopped app-server to leave it.
const SCRATCH_RELEASE_WAIT: Duration = Duration::from_secs(10);

const HOOKS_LIST_REQUEST_ID: u32 = 2;
/// The user's shell on a host finds it.
const HOST_CODEX_PROGRAM: &str = "codex";

/// Makes the scratch folders on a host, and prints where.
const MAKE_SCRATCH_SCRIPT: &str = r#"case "${TMPDIR:-/tmp}" in [!/]*|*[!A-Za-z0-9/._-]*) base=/tmp ;; *) base=${TMPDIR:-/tmp} ;; esac
scratch=$(mktemp -d "$base/kangentic-codex-hooks-XXXXXX") || exit 1
mkdir "$scratch/home" "$scratch/folder" || { rm -rf "$scratch"; exit 1; }
printf %s "$scratch""#;

/// Why a read gave no answer.
#[derive(Debug, thiserror::Error)]
pub enum HookTrustError {
    #[error(transparent)]
    AppServer(#[from] AppServerError),
    #[error("This host has no connection to run a command through.")]
    NoConnection,
    #[error("could not make a scratch folder on the host")]
    NoScratchFolder,
    #[error(transparent)]
    Host(#[from] NodeError),
    /// The host did not run it, and says why.
    #[error("{0}")]
    NotRun(String),
    #[error("app-server did not answer hooks/list")]
    NoAnswer,
    #[error("app-server timed out during hooks/list")]
    TimedOut,
    #[error("app-server did not exit successfully ({})", .0.map_or_else(|| "no status".to_owned(), |code| code.to_string()))]
    Exited(Option<i64>),
}

fn hooks_list_request(folder: &str) -> Value {
    request(
        HOOKS_LIST_REQUEST_ID,
        "hooks/list",
        json!({ "cwds": [folder] }),
    )
}

/// The result in an answer to `hooks/list`. An `error` of any kind is a failure, `null` included.
fn result_of(mut message: Record) -> Result<Value, AppServerError> {
    if message.contains_key("error") {
        return Err(AppServerError::RequestFailed("hooks/list"));
    }
    Ok(message.remove("result").unwrap_or_default())
}

/// `app-server` with each hook as an argument.
fn app_server_args(definitions: &[CodexHookDefinition]) -> Vec<String> {
    let overrides = definitions
        .iter()
        .flat_map(|definition| ["-c".to_owned(), definition.config_override.clone()]);
    std::iter::once("app-server".to_owned())
        .chain(overrides)
        .collect()
}

/// `trustEntriesOf(result, definitions)`: the hash of each hook, or `None` unless Codex lists every one once, with
/// the command and the timeout it was given.
#[must_use]
pub fn trust_entries_of(
    result: &Value,
    definitions: &[CodexHookDefinition],
) -> Option<Vec<CodexHookTrustEntry>> {
    let [listing] = result
        .as_object()
        .and_then(|result| list(result, "data"))?
        .as_slice()
    else {
        return None;
    };
    let listing = listing.as_object()?;
    let hooks = list(listing, "hooks")?;
    let has_some = |key: &str| list(listing, key).is_some_and(|items| !items.is_empty());
    if has_some("errors") || has_some("warnings") {
        return None;
    }
    let mut unmatched: Vec<&CodexHookDefinition> = definitions.iter().collect();
    let mut entries = Vec::new();
    let of_session = hooks
        .iter()
        .filter_map(Value::as_object)
        .filter(|hook| text(hook, "source") == Some("sessionFlags"));
    for hook in of_session {
        let (key, hash) = (text(hook, "key")?, text(hook, "currentHash")?);
        let timeout = hook.get("timeoutSec").and_then(Value::as_f64);
        let matched = unmatched.iter().position(|definition| {
            text(hook, "command") == Some(&definition.command)
                && timeout == Some(f64::from(definition.timeout_seconds))
        })?;
        unmatched.remove(matched);
        entries.push(CodexHookTrustEntry {
            key: key.to_owned(),
            hash: hash.to_owned(),
        });
    }
    unmatched.is_empty().then_some(entries)
}

/// `hooksListResultOf(output)`
fn hooks_list_result_of(output: &str) -> Result<Value, HookTrustError> {
    let mut lines = output.split('\n');
    let answer = lines.find_map(|line| {
        host_command_reply_of(line, Number::new(f64::from(HOOKS_LIST_REQUEST_ID)))
    });
    Ok(result_of(answer.ok_or(HookTrustError::NoAnswer)?)?)
}

fn host_command(file: &str, args: &[&str], timeout_ms: u64) -> HostCommandRequest {
    HostCommandRequest {
        file: file.to_owned(),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        cwd: None,
        env: None,
        stdin: None,
        stdin_close_after_reply_id: None,
        timeout_ms,
    }
}

/// `readHostCodexVersion(place)`: `None` when the host has no Codex that runs.
///
/// # Errors
/// When the host does not answer.
pub async fn read_host_codex_version(place: &SshCliPlace) -> Result<Option<String>, NodeError> {
    let Some(files) = &place.files else {
        return Ok(None);
    };
    let version = host_command(HOST_CODEX_PROGRAM, &["--version"], HOST_VERSION_TIMEOUT_MS);
    let result = files.run_command(version).await?;
    if filled(result.error.as_deref()).is_some() || result.timed_out || result.code != Some(0) {
        return Ok(None);
    }
    Ok(filled(Some(js::trim(&result.stdout))).map(str::to_owned))
}

type Entries = Option<Vec<CodexHookTrustEntry>>;

/// Runs the reads.
#[derive(Clone)]
struct TrustReader {
    machine: Machine,
    runs: Arc<CliRuns>,
}

/// The Codex a read asks.
#[derive(Clone)]
enum Asked {
    Here {
        path: String,
        target: Option<CliTarget>,
    },
    OnHost(SshCliPlace),
}

impl TrustReader {
    async fn read(
        &self,
        asked: &Asked,
        definitions: &[CodexHookDefinition],
    ) -> Result<Entries, HookTrustError> {
        match asked {
            Asked::Here { path, target } => {
                Ok(self.read_here(path, target.as_ref(), definitions).await?)
            }
            Asked::OnHost(place) => self.read_on_host(place, definitions).await,
        }
    }

    /// `readCodexHookTrust(codexPath, definitions, spawn, target)`. A scratch home and folder, so it touches
    /// neither the user's Codex nor a project.
    async fn read_here(
        &self,
        codex_path: &str,
        target: Option<&CliTarget>,
        definitions: &[CodexHookDefinition],
    ) -> Result<Entries, AppServerError> {
        let make_scratch = |machine: &Machine| {
            let prefix = machine
                .platform
                .join(&[&machine.temp, "kangentic-codex-hooks-"]);
            machine.disk.create_temp_directory(&prefix)
        };
        let scratch = self.machine.blocking(make_scratch).await?;
        let mut run = None;
        let answer = self
            .ask_here(&scratch, codex_path, target, definitions, &mut run)
            .await;
        if let Some(run) = &run {
            stop_cli(&run.stopper);
        }
        tokio::spawn(remove_scratch_after_exit(
            self.machine.clone(),
            run,
            scratch,
        ));
        match &answer {
            Ok(Some(_)) => {}
            Ok(None) => tracing::warn!(
                "[codex] hook trust read did not list Kangentic's hooks as passed; sessions run without hooks"
            ),
            Err(error) => {
                tracing::warn!(
                    "[codex] hook trust read failed, sessions run without hooks: {error}"
                );
            }
        }
        answer
    }

    async fn ask_here(
        &self,
        scratch: &str,
        codex_path: &str,
        target: Option<&CliTarget>,
        definitions: &[CodexHookDefinition],
        run: &mut Option<OffMainChild>,
    ) -> Result<Entries, AppServerError> {
        let platform = self.machine.platform;
        let home = platform.join(&[scratch, "home"]);
        let folder = platform.join(&[scratch, "folder"]);
        let made = [home.clone(), folder.clone()];
        let make = move |machine: &Machine| {
            made.iter()
                .try_for_each(|folder| machine.disk.create_directories(folder))
        };
        self.machine.blocking(make).await?;
        let as_codex_sees = |path: &str| match target {
            Some(target) => cli_path_for_target(path, Some(target.place()), platform),
            None => path.to_owned(),
        };
        let started = self.runs.spawn_cli(&CliStart {
            cli_path: codex_path.to_owned(),
            args: app_server_args(definitions),
            cwd: folder.clone(),
            env: [("CODEX_HOME".to_owned(), Some(as_codex_sees(&home)))]
                .into_iter()
                .collect(),
            cli_target: target.cloned(),
        })?;
        let mut server = AppServer::initialize(run.insert(started), TRUST_READ_TIMEOUT).await?;
        let list_hooks = hooks_list_request(&as_codex_sees(&folder));
        let answer = server.ask(HOOKS_LIST_REQUEST_ID, &list_hooks).await?;
        Ok(trust_entries_of(&result_of(answer)?, definitions))
    }

    /// `readCodexHookTrustOnHost(place, definitions)`
    async fn read_on_host(
        &self,
        place: &SshCliPlace,
        definitions: &[CodexHookDefinition],
    ) -> Result<Entries, HookTrustError> {
        let files = place.files.as_ref().ok_or(HookTrustError::NoConnection)?;
        let make = host_command("sh", &["-c", MAKE_SCRATCH_SCRIPT], HOST_SCRATCH_TIMEOUT_MS);
        let made = files.run_command(make).await?;
        let scratch = js::trim(&made.stdout);
        let is_scratch =
            js_regex!(r#"^\/[^\s'"]*kangentic-codex-hooks-[A-Za-z0-9]+$"#).is_match(scratch);
        if filled(made.error.as_deref()).is_some() || made.code != Some(0) || !is_scratch {
            return Err(HookTrustError::NoScratchFolder);
        }
        let answer = self.ask_on_host(place, scratch, definitions).await;
        match &answer {
            Ok(Some(_)) => {}
            Ok(None) => tracing::warn!(
                "[codex] hook trust read on the host did not list Kangentic's hooks as passed; sessions run without hooks"
            ),
            Err(error) => tracing::warn!(
                "[codex] hook trust read on the host failed, sessions run without hooks: {error}"
            ),
        }
        let remove = host_command("rm", &["-rf", "--", scratch], HOST_SCRATCH_TIMEOUT_MS);
        // A folder that stays is cleared with the host's temporary folder.
        let _ = files.run_command(remove).await;
        answer
    }

    async fn ask_on_host(
        &self,
        place: &SshCliPlace,
        scratch: &str,
        definitions: &[CodexHookDefinition],
    ) -> Result<Entries, HookTrustError> {
        let files = place.files.as_ref().ok_or(HookTrustError::NoConnection)?;
        let messages = [
            initialize_request(),
            initialized_notification(),
            hooks_list_request(&format!("{scratch}/folder")),
        ];
        let home = ("CODEX_HOME".to_owned(), format!("{scratch}/home"));
        let result = files
            .run_command(HostCommandRequest {
                file: HOST_CODEX_PROGRAM.to_owned(),
                args: app_server_args(definitions),
                cwd: None,
                env: Some(IndexMap::from([home])),
                stdin: Some(messages.iter().map(line_of).collect()),
                // Codex may end at the end of its input, before it answered.
                stdin_close_after_reply_id: Some(HOOKS_LIST_REQUEST_ID.into()),
                timeout_ms: HOST_TRUST_READ_TIMEOUT_MS,
            })
            .await?;
        if let Some(error) = filled(result.error.as_deref()) {
            return Err(HookTrustError::NotRun(error.to_owned()));
        }
        let listed = hooks_list_result_of(&result.stdout)?;
        let entries = trust_entries_of(&listed, definitions);
        if entries.is_none() {
            if result.timed_out {
                return Err(HookTrustError::TimedOut);
            }
            if result.code != Some(0) {
                return Err(HookTrustError::Exited(result.code));
            }
        }
        Ok(entries)
    }

    /// `readWithFallback(read, runner)`: the extended hooks, or the base ones when Codex does not confirm those.
    async fn read_with_fallback(
        &self,
        asked: &Asked,
        runner: CodexHookRunner,
    ) -> Result<Option<Confirmed>, HookTrustError> {
        let platform = self.machine.platform;
        let extended = codex_hook_definitions(platform, runner, CodexHookSet::Extended);
        let extended = self.read(asked, &extended).await;
        if let Ok(Some(entries)) = extended {
            return Ok(Some(Confirmed {
                entries,
                hook_set: CodexHookSet::Extended,
                extended_read_failed: false,
            }));
        }
        let base = codex_hook_definitions(platform, runner, CodexHookSet::Base);
        let entries = self.read(asked, &base).await?;
        Ok(entries.map(|entries| Confirmed {
            entries,
            hook_set: CodexHookSet::Base,
            extended_read_failed: extended.is_err(),
        }))
    }
}

/// `removeScratchAfterExit(child, scratch)`: Windows does not remove a folder that a program runs in. One that
/// cannot go stays in the temporary folder.
async fn remove_scratch_after_exit(machine: Machine, run: Option<OffMainChild>, scratch: String) {
    if let Some(mut run) = run
        && run.child.handle.exit_status() == ExitStatus::default()
    {
        let exit = async {
            while let Some(event) = run.child.events.recv().await {
                if matches!(event, ChildEvent::Exit(_)) {
                    break;
                }
            }
        };
        bounded_wait(exit, SCRATCH_RELEASE_WAIT).await;
    }
    // A folder that stays is in the temporary folder.
    let _ = machine
        .blocking(move |machine| machine.disk.remove_tree(&scratch))
        .await;
}

/// The hooks Codex confirmed.
struct Confirmed {
    entries: Vec<CodexHookTrustEntry>,
    hook_set: CodexHookSet,
    /// The base set stands in for a read of the extended one that failed, not for an answer.
    extended_read_failed: bool,
}

/// A Codex in a distro, for a read that runs there.
#[derive(Debug, Clone)]
pub struct CodexTrustReadTarget {
    pub target: CliTarget,
    /// What detection read. The file itself is behind the share.
    pub version: String,
}

/// What is known of one Codex's trust in the hooks, all from one moment. A read can end at any time, so a session
/// is started from one of these.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookTrustReading {
    /// `trustStateFor(codexPath)`
    pub trust: SpawnHookTrust,
    /// `stateOverrideFor(codexPath)`: the `-c` value that trusts the hooks, unless they are not confirmed or the
    /// program changed since.
    pub state_override: Option<String>,
    /// `hookSetFor(codexPath)`: the hooks the value covers, which are those a session may have.
    pub hook_set: CodexHookSet,
}

#[derive(Default)]
struct TrustState {
    /// `None` while the read runs, and `Some(None)` when Codex did not confirm the hooks.
    state_override: Option<Option<String>>,
    hook_set: CodexHookSet,
    failed_at: Option<i64>,
    /// When the read of the extended set failed, while the base set stands in for it.
    extended_failed_at: Option<i64>,
}

/// A read, and the program it was for.
struct TrustRead {
    detected_path: String,
    stamp: String,
    /// The stamp is a version, not the size and time of the file.
    is_stamped_by_version: bool,
    state: Mutex<TrustState>,
}

struct KeptRead {
    read: Arc<TrustRead>,
    pending: SharedAnswer<()>,
}

/// `CodexHookTrustCheck`: one read for each Codex, and for each host. The files npm makes for one program share
/// theirs.
///
/// An update by npm does not change the file a session starts, so such a Codex is read again only when the app
/// starts again, as in the original.
#[derive(Clone)]
pub struct CodexHookTrustCheck {
    reader: TrustReader,
    reads: Arc<Mutex<HashMap<String, KeptRead>>>,
}

impl fmt::Debug for CodexHookTrustCheck {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CodexHookTrustCheck")
            .finish_non_exhaustive()
    }
}

/// No path starts like this.
fn host_read_key(host_id: &str) -> String {
    format!("ssh:{host_id}")
}

impl CodexHookTrustCheck {
    #[must_use]
    pub fn new(machine: Machine, runs: Arc<CliRuns>) -> Self {
        let reader = TrustReader { machine, runs };
        Self {
            reader,
            reads: Arc::default(),
        }
    }

    fn key(&self, codex_path: &str) -> String {
        shim_family_key(codex_path, self.reader.machine.platform)
    }

    /// `binaryStampOf(filePath)`: another one means another program.
    fn stamp_of(&self, path: &str) -> Option<String> {
        let stat = self.reader.machine.disk.stat(path).ok()?;
        Some(format!("{}|{}", stat.size, stat.modified_ns))
    }

    /// `start(codexPath, wsl)`: reads, unless the same program was read. Reads the disk, and has to be called
    /// inside a tokio runtime.
    pub fn start(&self, codex_path: &str, wsl: Option<CodexTrustReadTarget>) {
        let stamp = match &wsl {
            Some(wsl) => Some(format!("version:{}", wsl.version)),
            None => self.stamp_of(codex_path),
        };
        let Some(stamp) = stamp else { return };
        let runner = match &wsl {
            Some(_) => CodexHookRunner::Wsl,
            None => CodexHookRunner::Program,
        };
        let read = TrustRead {
            detected_path: codex_path.to_owned(),
            stamp,
            is_stamped_by_version: wsl.is_some(),
            state: Mutex::default(),
        };
        let asked = Asked::Here {
            path: codex_path.to_owned(),
            target: wsl.map(|wsl| wsl.target),
        };
        self.begin(self.key(codex_path), read, asked, runner);
    }

    /// `startOnHost(place, version)`: reads the Codex on a host, once for each version.
    pub fn start_on_host(&self, place: &SshCliPlace, version: &str) {
        let read = TrustRead {
            detected_path: HOST_CODEX_PROGRAM.to_owned(),
            stamp: format!("version:{version}"),
            is_stamped_by_version: true,
            state: Mutex::default(),
        };
        let asked = Asked::OnHost(place.clone());
        self.begin(
            host_read_key(&place.host_id),
            read,
            asked,
            CodexHookRunner::Wsl,
        );
    }

    fn begin(&self, key: String, read: TrustRead, asked: Asked, runner: CodexHookRunner) {
        let mut reads = locked(&self.reads);
        if let Some(KeptRead { read: known, .. }) = reads.get(&key)
            && known.detected_path == read.detected_path
            && known.stamp == read.stamp
        {
            let now = self.reader.machine.clock.now_ms();
            let is_due = |failed_at: Option<i64>| {
                failed_at.is_some_and(|at| now - at >= FAILED_READ_RETRY_MS)
            };
            let mut state = locked(&known.state);
            if !is_due(state.failed_at) {
                if is_due(state.extended_failed_at) {
                    state.extended_failed_at = None;
                    tokio::spawn(retry_extended(
                        self.reader.clone(),
                        Arc::clone(known),
                        asked,
                        runner,
                    ));
                }
                return;
            }
        }
        let read = Arc::new(read);
        let pending = share(settle_read(
            self.reader.clone(),
            Arc::clone(&read),
            asked,
            runner,
        ));
        reads.insert(key, KeptRead { read, pending });
    }

    /// `settle(timeoutMs)`: waits for every read that runs.
    pub async fn settle(&self, timeout: Duration) {
        let pending: Vec<_> = locked(&self.reads)
            .values()
            .filter(|kept| locked(&kept.read.state).state_override.is_none())
            .map(|kept| kept.pending.clone())
            .collect();
        if !pending.is_empty() {
            bounded_wait(join_all(pending), timeout).await;
        }
    }

    fn reading_under(&self, key: &str) -> HookTrustReading {
        let read = locked(&self.reads)
            .get(key)
            .map(|kept| Arc::clone(&kept.read));
        let Some(read) = read else {
            return HookTrustReading {
                trust: SpawnHookTrust::Unread,
                state_override: None,
                hook_set: CodexHookSet::default(),
            };
        };
        let (state_override, hook_set, has_failed) = {
            let state = locked(&read.state);
            (
                state.state_override.clone(),
                state.hook_set,
                state.failed_at.is_some(),
            )
        };
        let trust = match &state_override {
            None => SpawnHookTrust::Unread,
            Some(None) if has_failed => SpawnHookTrust::ReadFailed,
            Some(None) => SpawnHookTrust::NotConfirmed,
            Some(Some(_)) if read.is_stamped_by_version => SpawnHookTrust::Confirmed,
            Some(Some(_)) if self.stamp_of(&read.detected_path).as_ref() == Some(&read.stamp) => {
                SpawnHookTrust::Confirmed
            }
            Some(Some(_)) => SpawnHookTrust::Stale,
        };
        HookTrustReading {
            state_override: state_override
                .flatten()
                .filter(|_| trust == SpawnHookTrust::Confirmed),
            trust,
            hook_set,
        }
    }

    /// What was read for the Codex at `codex_path`. Reads the disk.
    #[must_use]
    pub fn reading_for(&self, codex_path: &str) -> HookTrustReading {
        self.reading_under(&self.key(codex_path))
    }

    /// `trustStateForHost(hostId)`, `stateOverrideForHost(hostId)` and `hookSetForHost(hostId)`
    #[must_use]
    pub fn reading_for_host(&self, host_id: &str) -> HookTrustReading {
        self.reading_under(&host_read_key(host_id))
    }
}

async fn settle_read(
    reader: TrustReader,
    read: Arc<TrustRead>,
    asked: Asked,
    runner: CodexHookRunner,
) {
    let answer = reader.read_with_fallback(&asked, runner).await;
    let now = reader.machine.clock.now_ms();
    let mut state = locked(&read.state);
    let state_override = match answer {
        Ok(Some(confirmed)) => {
            state.hook_set = confirmed.hook_set;
            if confirmed.extended_read_failed {
                state.extended_failed_at = Some(now);
            }
            codex_hook_state_override(&confirmed.entries)
        }
        Ok(None) => None,
        Err(_) => {
            state.failed_at = Some(now);
            None
        }
    };
    if state_override.is_some() {
        let hooks = state.hook_set.as_str();
        tracing::info!("[codex] hook trust read from Codex; sessions run with the {hooks} hooks");
    } else {
        tracing::info!("[codex] hook trust not confirmed; sessions run without hooks");
    }
    state.state_override = Some(state_override);
}

/// `retryExtended(...)`: the base set stays until Codex confirms the extended one.
async fn retry_extended(
    reader: TrustReader,
    read: Arc<TrustRead>,
    asked: Asked,
    runner: CodexHookRunner,
) {
    let extended = codex_hook_definitions(reader.machine.platform, runner, CodexHookSet::Extended);
    let answer = reader.read(&asked, &extended).await;
    let now = reader.machine.clock.now_ms();
    let mut state = locked(&read.state);
    match answer {
        Ok(entries) => {
            if let Some(confirmed) = entries.and_then(|entries| codex_hook_state_override(&entries))
            {
                state.state_override = Some(Some(confirmed));
                state.hook_set = CodexHookSet::Extended;
                tracing::info!(
                    "[codex] hook trust read from Codex on a retry; sessions run with the extended hooks"
                );
            }
        }
        Err(_) => state.extended_failed_at = Some(now),
    }
}
