//! `zombie-reaper.ts`: finds the processes that hold a worktree's files open, and ends the ones nobody is the
//! parent of any more.
//!
//! The original looks for `node_modules/electron/` in a command line, which is how its own development builds
//! run. It is kept, although a build of this port does not run that way.

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::sync::{Arc, LazyLock, Mutex, PoisonError, RwLock};
use std::time::Duration;

use futures_util::future::{BoxFuture, join_all};
use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::process::{ChildEvent, Signal, SignalTarget};
use kangentic_agent_common::shared::process_liveness::is_process_alive;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{
    ExecError, ExecFailureKind, ExecOptions, exec_run_failure_of,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::LeftoverStopOutcome;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::Cause;
use crate::git::Git;
use crate::process::git_client::leading_number;
use kangentic_shared_types::text_enum;

const DEFAULT_SCAN_TIMEOUT: Duration = Duration::from_millis(1500);
const DEFAULT_WORKTREE_SCAN_TIMEOUT: Duration = Duration::from_millis(5000);
const SCAN_CACHE_TTL_MS: i64 = 5_000;
const COMMAND_OUTPUT_MAX_BUFFER: usize = 64 * 1024 * 1024;
const TASKKILL_TIMEOUT: Duration = Duration::from_millis(2000);
/// How long a process has between being asked to end and being ended.
const TERMINATE_GRACE: Duration = Duration::from_millis(250);
/// How many parents are followed.
const MAX_ANCESTORS: usize = 32;

text_enum! {
    /// Why a process was picked.
    pub enum ReapReason {
        WorktreeOrphan = "worktree-orphan",
        MainCheckoutOrphan = "main-checkout-orphan",
        WorktreePathOrphan = "worktree-path-orphan",
    }
}

/// `ReapedProcess`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReapedProcess {
    pub pid: u32,
    pub command_line: String,
    pub reason: ReapReason,
    /// When it was started, which only a scan on Windows reads.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at_ms: Option<i64>,
}

impl ReapedProcess {
    fn picked(row: &ProcessRow, reason: ReapReason) -> Self {
        Self {
            pid: row.pid,
            command_line: row.command_line.clone(),
            reason,
            started_at_ms: row.started_at_ms,
        }
    }

    /// `candidateLabel(candidate)`
    fn label(&self) -> String {
        let command_line = js::first_units(&self.command_line, 200);
        format!("pid={} reason={} cmd={command_line}", self.pid, self.reason)
    }
}

/// `ProcessRow`: one process of a scan.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessRow {
    pub pid: u32,
    pub ppid: u32,
    pub command_line: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub executable_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at_ms: Option<i64>,
}

/// `WorktreeHolder`: a process that names a worktree, whoever started it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeHolder {
    pub pid: u32,
    /// The name of its program. Empty when its command line cannot be read.
    pub image: String,
    pub command_line: String,
    /// Whether this app started it.
    pub from_kangentic: bool,
}

/// The process an [`IdentityTreeStop`] ends. Windows gives a pid to another process soon after, and the time
/// tells them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopTarget {
    pub pid: u32,
    pub started_at_ms: i64,
}

/// `IdentityTreeStop`: ends one process and everything it started.
pub type IdentityTreeStop =
    Arc<dyn Fn(StopTarget) -> BoxFuture<'static, Result<LeftoverStopOutcome, Cause>> + Send + Sync>;

/// Why the processes could not be read.
#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    /// The program took too long.
    #[error("{command} timed out after {}ms", timeout.as_millis())]
    TimedOut {
        command: &'static str,
        timeout: Duration,
        source: ExecError,
    },
    /// The program failed.
    #[error("{command} exited with code {exit_code}: {stderr}")]
    Exited {
        command: &'static str,
        exit_code: i64,
        stderr: String,
        source: ExecError,
    },
    /// It did not run.
    #[error(transparent)]
    Run(ExecError),
}

type Rows = Arc<Vec<ProcessRow>>;

struct CachedScan {
    rows: Rows,
    captured_at: i64,
}

#[derive(Default)]
struct ScanCaches {
    filtered: Option<CachedScan>,
    all: Option<CachedScan>,
    /// Goes up when a process was ended, so a scan from before that is not kept.
    generation: u64,
}

#[derive(Clone, Copy)]
enum Scan {
    /// `scanProcesses`: only Electron and Node on Windows.
    Filtered,
    /// `scanAllProcesses`
    All,
}

impl ScanCaches {
    const fn slot(&mut self, scan: Scan) -> &mut Option<CachedScan> {
        match scan {
            Scan::Filtered => &mut self.filtered,
            Scan::All => &mut self.all,
        }
    }
}

/// Reads the processes of this computer and ends some. The app has one.
///
/// The original can be given a reporter for a walk up its own parents that throws. The walk here cannot fail,
/// so there is nothing to report.
pub struct ZombieReaper {
    off_main: Arc<OffMain>,
    clock: Arc<dyn Clock>,
    platform: Platform,
    own_pid: u32,
    identity_tree_stop: RwLock<Option<IdentityTreeStop>>,
    caches: Mutex<ScanCaches>,
}

impl ZombieReaper {
    /// One that runs its programs where `git` does. `own_pid` is this app's own process.
    #[must_use]
    pub fn new(git: &Git, own_pid: u32) -> Self {
        let parts = git.parts();
        Self {
            off_main: Arc::clone(&parts.off_main),
            clock: Arc::clone(&parts.clock),
            platform: parts.platform,
            own_pid,
            identity_tree_stop: RwLock::new(None),
            caches: Mutex::default(),
        }
    }

    /// `setIdentityTreeStop(next)`. Only Windows uses it. The app hands in its terminal host's.
    /// Without one a process is ended by its pid alone, which another program may have by then.
    pub fn set_identity_tree_stop(&self, next: Option<IdentityTreeStop>) {
        *self
            .identity_tree_stop
            .write()
            .unwrap_or_else(PoisonError::into_inner) = next;
    }

    /// `scanProcesses(scanTimeoutMs)`
    pub async fn scan_processes(&self, timeout: Duration) -> Result<Vec<ProcessRow>, ScanError> {
        const FILTERED: &str = concat!(
            r#"Get-CimInstance Win32_Process -Filter "Name='electron.exe' OR Name='node.exe'" "#,
            "| Select-Object ProcessId,ParentProcessId,CommandLine,CreationDate ",
            "| ConvertTo-Json -Compress",
        );
        self.scan_rows(FILTERED, timeout).await
    }

    /// `scanAllProcesses(scanTimeoutMs)`
    pub async fn scan_all_processes(
        &self,
        timeout: Duration,
    ) -> Result<Vec<ProcessRow>, ScanError> {
        const ALL: &str = concat!(
            "Get-CimInstance Win32_Process ",
            "| Select-Object ProcessId,ParentProcessId,CommandLine,ExecutablePath,CreationDate ",
            "| ConvertTo-Json -Compress",
        );
        self.scan_rows(ALL, timeout).await
    }

    async fn scan_rows(
        &self,
        script: &str,
        timeout: Duration,
    ) -> Result<Vec<ProcessRow>, ScanError> {
        if self.platform == Platform::Windows {
            let stdout = self.run_powershell(script, timeout).await?;
            return Ok(parse_process_rows_from_json(&stdout));
        }
        let stdout = self
            .run("ps", &["-ax", "-o", "pid=,ppid=,command="], timeout)
            .await?;
        Ok(parse_process_rows_from_ps(&stdout))
    }

    /// `scanLivePids(scanTimeoutMs)`: every process there is. Empty when they could not be read.
    pub async fn scan_live_pids(&self, timeout: Duration) -> HashSet<u32> {
        const PIDS: &str = concat!(
            "Get-CimInstance Win32_Process ",
            "| Select-Object ProcessId ",
            "| ConvertTo-Json -Compress",
        );
        if self.platform == Platform::Windows {
            let stdout = self.run_powershell(PIDS, timeout).await;
            return stdout.map_or_else(
                |_| HashSet::new(),
                |stdout| parse_live_pids_from_json(&stdout),
            );
        }
        let stdout = self.run("ps", &["-ax", "-o", "pid="], timeout).await;
        stdout.map_or_else(
            |_| HashSet::new(),
            |stdout| parse_live_pids_from_ps(&stdout),
        )
    }

    /// `scanProcessesCached(scanTimeoutMs)`
    pub async fn scan_processes_cached(&self, timeout: Duration) -> Result<Rows, ScanError> {
        self.scan_cached(Scan::Filtered, timeout).await
    }

    /// `scanAllProcessesCached(scanTimeoutMs)`
    pub async fn scan_all_processes_cached(&self, timeout: Duration) -> Result<Rows, ScanError> {
        self.scan_cached(Scan::All, timeout).await
    }

    async fn scan_cached(&self, scan: Scan, timeout: Duration) -> Result<Rows, ScanError> {
        let generation = {
            let mut caches = self.caches();
            if let Some(cached) = caches.slot(scan)
                && self.clock.now_ms() - cached.captured_at < SCAN_CACHE_TTL_MS
            {
                return Ok(Arc::clone(&cached.rows));
            }
            caches.generation
        };
        let rows = Arc::new(match scan {
            Scan::Filtered => self.scan_processes(timeout).await?,
            Scan::All => self.scan_all_processes(timeout).await?,
        });
        let mut caches = self.caches();
        if !rows.is_empty() && generation == caches.generation {
            *caches.slot(scan) = Some(CachedScan {
                rows: Arc::clone(&rows),
                captured_at: self.clock.now_ms(),
            });
        }
        Ok(rows)
    }

    fn caches(&self) -> std::sync::MutexGuard<'_, ScanCaches> {
        self.caches.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `describeWorktreeHolders(worktreePath, scanTimeoutMs)`: who still holds the worktree. Empty when the
    /// processes could not be read.
    pub async fn describe_worktree_holders(
        &self,
        worktree_path: &str,
        scan_timeout: Option<Duration>,
    ) -> Vec<WorktreeHolder> {
        let timeout = scan_timeout.unwrap_or(DEFAULT_WORKTREE_SCAN_TIMEOUT);
        let rows = match self.scan_all_processes_cached(timeout).await {
            Ok(rows) => rows,
            Err(error) => {
                tracing::warn!("[REAPER] holder scan failed: {error}");
                return Vec::new();
            }
        };
        let skip_pids = build_self_skip_set(&rows, self.own_pid);
        find_worktree_path_holders(
            &rows,
            worktree_path,
            &skip_pids,
            self.own_pid,
            self.platform,
        )
    }

    /// `reapWorktreeElectronZombies(options)`: ends what earlier runs of this project's development builds
    /// left behind. Gives the ones it ended.
    pub async fn reap_worktree_electron_zombies(
        &self,
        project_path: &str,
        scan_timeout: Option<Duration>,
    ) -> Vec<ReapedProcess> {
        let timeout = scan_timeout.unwrap_or(DEFAULT_SCAN_TIMEOUT);
        let (rows, live_pids) =
            tokio::join!(self.scan_processes(timeout), self.scan_live_pids(timeout));
        let rows = match rows {
            Ok(rows) => rows,
            Err(error) => {
                tracing::warn!("[REAPER] scan failed: {error}");
                return Vec::new();
            }
        };
        if rows.is_empty() {
            tracing::info!("[REAPER] no processes returned by scan");
            return Vec::new();
        }
        // With nothing known to be alive, every process would look like one with no parent.
        if live_pids.is_empty() {
            tracing::warn!("[REAPER] complete liveness scan returned 0 pids; aborting sweep");
            return Vec::new();
        }
        let skip_pids = build_self_skip_set(&rows, self.own_pid);
        let candidates = find_zombies(&rows, project_path, &skip_pids, &live_pids, self.platform);
        if candidates.is_empty() {
            tracing::info!("[REAPER] no zombies found");
            return Vec::new();
        }
        self.end_candidates(candidates).await
    }

    /// `reapProcessesForWorktree(options)`: ends the processes under one worktree that have no parent any
    /// more. Gives the ones it ended.
    pub async fn reap_processes_for_worktree(
        &self,
        worktree_path: &str,
        scan_timeout: Option<Duration>,
    ) -> Vec<ReapedProcess> {
        let timeout = scan_timeout.unwrap_or(DEFAULT_WORKTREE_SCAN_TIMEOUT);
        let rows = match self.scan_all_processes_cached(timeout).await {
            Ok(rows) => rows,
            Err(error) => {
                tracing::warn!("[REAPER] worktree scan failed: {error}");
                return Vec::new();
            }
        };
        let skip_pids = build_self_skip_set(&rows, self.own_pid);
        let candidates =
            find_worktree_path_processes(&rows, worktree_path, &skip_pids, self.platform);
        if candidates.is_empty() {
            return Vec::new();
        }
        self.end_candidates(candidates).await
    }

    async fn end_candidates(&self, candidates: Vec<ReapedProcess>) -> Vec<ReapedProcess> {
        let stop_by_identity = self
            .identity_tree_stop
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .filter(|_| self.platform == Platform::Windows);
        let ended = match stop_by_identity {
            Some(stop) => stop_candidates_by_identity(candidates, &stop).await,
            None => {
                for candidate in &candidates {
                    self.kill_process(candidate.pid).await;
                    tracing::info!("[REAPER] killed {}", candidate.label());
                }
                candidates
            }
        };
        if !ended.is_empty() {
            let mut caches = self.caches();
            *caches = ScanCaches {
                generation: caches.generation + 1,
                ..ScanCaches::default()
            };
        }
        ended
    }

    /// `killProcess(pid)`. It never fails: a process that is still there is only written to the log on
    /// Windows, and counts as ended all the same.
    pub async fn kill_process(&self, pid: u32) {
        let processes = self.off_main.processes();
        if self.platform == Platform::Windows {
            let mut run = processes.end_tree(pid);
            let ended = async {
                while let Some(event) = run.events.recv().await {
                    match event {
                        ChildEvent::Exit(status) if status.code == Some(0) => return Ok(()),
                        ChildEvent::Exit(status) => {
                            let code = status.code.unwrap_or(-1);
                            return Err(format!("taskkill exited with code {code}"));
                        }
                        ChildEvent::Failed(error) => return Err(error.message),
                        _ => {}
                    }
                }
                Err("taskkill gave no exit code".to_owned())
            };
            let too_late = || {
                format!(
                    "taskkill timed out after {}ms",
                    TASKKILL_TIMEOUT.as_millis()
                )
            };
            let ended = tokio::time::timeout(TASKKILL_TIMEOUT, ended).await;
            let ended = ended.unwrap_or_else(|_| Err(too_late()));
            if let Err(error) = ended
                && is_process_alive(&**processes, pid)
            {
                tracing::warn!("[REAPER] taskkill failed for pid={pid}: {error}");
            }
            return;
        }
        // It fails for one that has ended, which is what this wants.
        let _ = processes.signal(SignalTarget::Process(pid), Some(Signal::Terminate));
        tokio::time::sleep(TERMINATE_GRACE).await;
        // Most have ended during the wait.
        let _ = processes.signal(SignalTarget::Process(pid), Some(Signal::Kill));
    }

    async fn run_powershell(&self, script: &str, timeout: Duration) -> Result<String, ScanError> {
        let args = ["-NoProfile", "-NonInteractive", "-Command", script];
        self.run("powershell", &args, timeout).await
    }

    /// `runCommandWithTimeout(command, args, options)`
    async fn run(
        &self,
        command: &'static str,
        args: &[&str],
        timeout: Duration,
    ) -> Result<String, ScanError> {
        let args: Vec<String> = args.iter().map(|argument| (*argument).to_owned()).collect();
        let options = ExecOptions {
            timeout: Some(timeout),
            windows_hide: true,
            max_buffer: Some(COMMAND_OUTPUT_MAX_BUFFER),
            ..ExecOptions::default()
        };
        let source = match self.off_main.exec_file_async(command, &args, options).await {
            Ok(output) => return Ok(output.stdout),
            Err(error) => error,
        };
        let failure = exec_run_failure_of(&source);
        let stderr = match &source {
            ExecError::Failed(failure) => js::trim(&failure.stderr).to_owned(),
            _ => String::new(),
        };
        Err(match (failure.kind, failure.exit_code) {
            (ExecFailureKind::Timeout, _) => ScanError::TimedOut {
                command,
                timeout,
                source,
            },
            (ExecFailureKind::ExitCode, Some(exit_code)) => ScanError::Exited {
                command,
                exit_code,
                stderr,
                source,
            },
            _ => ScanError::Run(source),
        })
    }
}

/// `stopCandidatesByIdentity(candidates, stop)`: asks for every stop before it waits for one.
async fn stop_candidates_by_identity(
    candidates: Vec<ReapedProcess>,
    stop: &IdentityTreeStop,
) -> Vec<ReapedProcess> {
    let stops = candidates.into_iter().map(|candidate| async move {
        let label = candidate.label();
        let Some(started_at_ms) = candidate.started_at_ms else {
            tracing::warn!(
                "[REAPER] skipped {label}: its scan row has no creation time to check the pid against"
            );
            return None;
        };
        let pid = candidate.pid;
        match stop(StopTarget { pid, started_at_ms }).await {
            Ok(LeftoverStopOutcome::Stopped) => tracing::info!("[REAPER] killed {label}"),
            Ok(LeftoverStopOutcome::Ended) => tracing::info!("[REAPER] already gone {label}"),
            Ok(LeftoverStopOutcome::Failed) => {
                tracing::warn!("[REAPER] could not stop {label}");
                return None;
            }
            Err(error) => {
                tracing::warn!("[REAPER] kill failed for pid={pid}: {}", &*error as &dyn Error);
                return None;
            }
        }
        Some(candidate)
    });
    join_all(stops).await.into_iter().flatten().collect()
}

/// `parseCimCreationDate(value)`: `/Date(ms)/` of Windows PowerShell, or the ISO text of PowerShell 7.
#[must_use]
pub fn parse_cim_creation_date(value: &Value) -> Option<i64> {
    let value = value.as_str()?;
    let legacy = value
        .strip_prefix("/Date(")
        .and_then(|rest| rest.strip_suffix(")/"));
    match legacy {
        Some(time) if js::is_digits(time.strip_prefix('-').unwrap_or(time)) => time.parse().ok(),
        _ => js::parse_date(value, &TimeZone::system()),
    }
}

/// `parseLivePidsFromPs(stdout)`
#[must_use]
pub fn parse_live_pids_from_ps(stdout: &str) -> HashSet<u32> {
    let lines = stdout.split('\n');
    lines
        .filter_map(|line| leading_number(js::trim(line)))
        .collect()
}

/// `parseLivePidsFromJson(stdout)`
#[must_use]
pub fn parse_live_pids_from_json(stdout: &str) -> HashSet<u32> {
    let parsed = serde_json::from_str(stdout).unwrap_or_default();
    let pid_of = |item: &Value| pid_in(item).or_else(|| pid_in(item.get("ProcessId")?));
    items_of(&parsed).iter().filter_map(pid_of).collect()
}

/// `PowerShell` writes a list of one as the one.
fn items_of(parsed: &Value) -> &[Value] {
    match parsed {
        Value::Array(items) => items,
        item => std::slice::from_ref(item),
    }
}

fn pid_in(value: &Value) -> Option<u32> {
    value.as_u64()?.try_into().ok()
}

/// `parseProcessRowsFromJson(stdout)`
#[must_use]
pub fn parse_process_rows_from_json(stdout: &str) -> Vec<ProcessRow> {
    let row_of = |row: &Value| {
        let text = |key: &str| row.get(key).and_then(Value::as_str).map(str::to_owned);
        Some(ProcessRow {
            pid: pid_in(row.get("ProcessId")?)?,
            ppid: row.get("ParentProcessId").and_then(pid_in).unwrap_or(0),
            command_line: text("CommandLine").unwrap_or_default(),
            executable_path: text("ExecutablePath"),
            started_at_ms: row.get("CreationDate").and_then(parse_cim_creation_date),
        })
    };
    items_of(&parse_scan_json(stdout))
        .iter()
        .filter_map(row_of)
        .collect()
}

/// `parseScanJson(stdout)`: Windows PowerShell writes a control character as it is, which is not JSON.
/// `null` when it is not JSON even without them.
fn parse_scan_json(stdout: &str) -> Value {
    serde_json::from_str(stdout)
        .or_else(|_| {
            let mut escaped = String::with_capacity(stdout.len());
            for character in js::trim(stdout).chars() {
                if character < ' ' {
                    escaped.push_str(&format!("\\u{:04x}", u32::from(character)));
                } else {
                    escaped.push(character);
                }
            }
            serde_json::from_str(&escaped)
        })
        .unwrap_or_default()
}

/// The rows of `ps -ax -o pid=,ppid=,command=`.
fn parse_process_rows_from_ps(stdout: &str) -> Vec<ProcessRow> {
    static ROW: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^(\d+)\s+(\d+)\s+(.+)$", ""));
    let row_of = |line| {
        let columns = ROW.captures(js::trim(line))?;
        Some(ProcessRow {
            pid: columns[1].parse().ok()?,
            ppid: columns[2].parse().ok()?,
            command_line: columns[3].to_owned(),
            ..ProcessRow::default()
        })
    };
    stdout.split('\n').filter_map(row_of).collect()
}

/// `normalizePath(value)`
#[must_use]
pub fn normalize_path(value: &str, platform: Platform) -> String {
    let slashed = value.replace('\\', "/");
    if platform == Platform::Windows {
        slashed.to_lowercase()
    } else {
        slashed
    }
}

/// `hasLiveParent(row, livePids)`. The system's own processes, up to 4, are nobody's parent here.
#[must_use]
pub fn has_live_parent(row: &ProcessRow, live_pids: &HashSet<u32>) -> bool {
    row.ppid > 4 && live_pids.contains(&row.ppid)
}

/// `buildSelfSkipSet(rows, ownPid)`: this app and everything that started it.
#[must_use]
pub fn build_self_skip_set(rows: &[ProcessRow], own_pid: u32) -> HashSet<u32> {
    let by_pid = index_rows_by_pid(rows);
    let mut skip = HashSet::from([own_pid]);
    let mut cursor = by_pid.get(&own_pid);
    for _ in 0..MAX_ANCESTORS {
        let Some(row) = cursor else { break };
        if row.ppid <= 1 || !skip.insert(row.ppid) {
            break;
        }
        cursor = by_pid.get(&row.ppid);
    }
    skip
}

/// `findZombies(rows, projectPath, skipPids, livePids)`
#[must_use]
pub fn find_zombies(
    rows: &[ProcessRow],
    project_path: &str,
    skip_pids: &HashSet<u32>,
    live_pids: &HashSet<u32>,
    platform: Platform,
) -> Vec<ReapedProcess> {
    let root = normalize_path(project_path, platform);
    let worktree_needle = format!("{root}/.kangentic/worktrees/");
    let main_checkout_needle = format!("{root}/node_modules/electron/");
    let reason_for = |row: &ProcessRow| {
        let haystack = normalize_path(&row.command_line, platform);
        if haystack.contains(&worktree_needle) && haystack.contains("/node_modules/electron/") {
            Some(ReapReason::WorktreeOrphan)
        } else if haystack.contains(&main_checkout_needle) {
            Some(ReapReason::MainCheckoutOrphan)
        } else {
            None
        }
    };
    rows.iter()
        .filter(|row| !skip_pids.contains(&row.pid) && !has_live_parent(row, live_pids))
        .filter_map(|row| Some(ReapedProcess::picked(row, reason_for(row)?)))
        .collect()
}

/// `worktreeNeedleFor(worktreePath)`
fn worktree_needle_for(worktree_path: &str, platform: Platform) -> String {
    let mut needle = normalize_path(worktree_path, platform);
    if !needle.ends_with('/') {
        needle.push('/');
    }
    needle
}

fn row_references_worktree(row: &ProcessRow, needle_with_slash: &str, platform: Platform) -> bool {
    let command_line = normalize_path(&row.command_line, platform);
    let is_program_below =
        |path: &String| normalize_path(path, platform).starts_with(needle_with_slash);
    (!command_line.is_empty() && command_line_references_path(&command_line, needle_with_slash))
        || row.executable_path.as_ref().is_some_and(is_program_below)
}

/// `findWorktreePathProcesses(rows, worktreePath, skipPids)`: the ones that name the worktree and have no
/// parent any more.
#[must_use]
pub fn find_worktree_path_processes(
    rows: &[ProcessRow],
    worktree_path: &str,
    skip_pids: &HashSet<u32>,
    platform: Platform,
) -> Vec<ReapedProcess> {
    let needle = worktree_needle_for(worktree_path, platform);
    let live_pids = rows.iter().map(|row| row.pid).collect();
    rows.iter()
        .filter(|row| !skip_pids.contains(&row.pid) && !has_live_parent(row, &live_pids))
        .filter(|row| row_references_worktree(row, &needle, platform))
        .map(|row| ReapedProcess::picked(row, ReapReason::WorktreePathOrphan))
        .collect()
}

/// `commandLineReferencesPath(haystack, needleWithSlash)`: whether it names the folder or something below it,
/// and not one whose name only starts the same. Kept: every command line names the folder `/`.
#[must_use]
pub fn command_line_references_path(haystack: &str, needle_with_slash: &str) -> bool {
    let root = needle_with_slash
        .strip_suffix('/')
        .unwrap_or(needle_with_slash);
    if root.is_empty() || haystack.contains(needle_with_slash) {
        return true;
    }
    // Not `match_indices`, which passes over a match that starts inside another.
    haystack.char_indices().any(|(at, _)| {
        let after = haystack[at..]
            .strip_prefix(root)
            .map(|after| after.chars().next());
        matches!(after, Some(None | Some(' ' | '\t' | '"' | '\'')))
    })
}

/// `descendsFrom(rows, pid, ancestorPid)`
#[must_use]
pub fn descends_from(rows: &[ProcessRow], pid: u32, ancestor_pid: u32) -> bool {
    descends_from_indexed(&index_rows_by_pid(rows), pid, ancestor_pid)
}

fn index_rows_by_pid(rows: &[ProcessRow]) -> HashMap<u32, &ProcessRow> {
    rows.iter().map(|row| (row.pid, row)).collect()
}

fn descends_from_indexed(by_pid: &HashMap<u32, &ProcessRow>, pid: u32, ancestor_pid: u32) -> bool {
    let mut cursor = by_pid.get(&pid);
    for _ in 0..MAX_ANCESTORS {
        let Some(row) = cursor else { return false };
        if row.ppid == 0 || row.ppid == row.pid {
            return false;
        }
        let parent = by_pid.get(&row.ppid);
        // A parent that is younger than its child is another process with the pid of the real one.
        let parent_started = parent.and_then(|parent| parent.started_at_ms);
        if row
            .started_at_ms
            .zip(parent_started)
            .is_some_and(|(own, parents)| own < parents)
        {
            return false;
        }
        if row.ppid == ancestor_pid {
            return true;
        }
        cursor = parent;
    }
    false
}

/// `processImageName(commandLine)`
#[must_use]
pub fn process_image_name(command_line: &str) -> &str {
    let command_line = js::trim(command_line);
    let executable = match command_line.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next(),
        None => command_line.split(js::is_space).next(),
    };
    let executable = executable.unwrap_or_default();
    executable.rsplit(['/', '\\']).next().unwrap_or_default()
}

/// `describeHolder(holder)`
#[must_use]
pub fn describe_holder(holder: &WorktreeHolder) -> String {
    if holder.image.is_empty() {
        format!("pid {}", holder.pid)
    } else {
        format!("{} (pid {})", holder.image, holder.pid)
    }
}

/// `findWorktreePathHolders(rows, worktreePath, skipPids)`: everything that names the worktree, with a parent
/// or without.
#[must_use]
pub fn find_worktree_path_holders(
    rows: &[ProcessRow],
    worktree_path: &str,
    skip_pids: &HashSet<u32>,
    own_pid: u32,
    platform: Platform,
) -> Vec<WorktreeHolder> {
    let needle = worktree_needle_for(worktree_path, platform);
    let by_pid = index_rows_by_pid(rows);
    rows.iter()
        .filter(|row| {
            !skip_pids.contains(&row.pid) && row_references_worktree(row, &needle, platform)
        })
        .map(|row| WorktreeHolder {
            pid: row.pid,
            image: process_image_name(&row.command_line).to_owned(),
            command_line: row.command_line.clone(),
            from_kangentic: descends_from_indexed(&by_pid, row.pid, own_pid),
        })
        .collect()
}

#[cfg(test)]
#[path = "../zombie_reaper_tests.rs"]
mod tests;
