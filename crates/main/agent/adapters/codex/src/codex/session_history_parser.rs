//! `session-history-parser.ts`: finding the rollout of a session, and what its new lines say about the session.
//!
//! A rollout is `<codexHome>/sessions/<YYYY>/<MM>/<DD>/rollout-<time>-<session id>.jsonl`. The start of a turn, its
//! tool calls and its end come from the hooks. This reads what no hook reports.

use std::collections::HashSet;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use indexmap::IndexMap;
use jiff::Timestamp;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, cli_path_for_target, place_from_stored,
};
use kangentic_agent_common::files::EntryKind;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::disk::{Disk, path_store_evidence};
use kangentic_agent_launch::launch::next_first_message_scan_delay_ms;
use kangentic_shared_domain::activity_engine::NO_ACTIVITY_HOLD_FLAG;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AgentTool, EventType, Number, RateLimitWindow, SessionEvent, SessionIdStoreEvidence,
    SessionUsageModel, SessionUsagePatch, SessionUsagePatchContextWindow, StoredCliTarget,
};
use serde_json::Value;

use super::rate_limits::parse_codex_rate_limits;
use super::transcript_parser::{rollout_file_pattern, sessions_dir};
use crate::Machine;
use crate::json::{Record, filled_text, number, object, parse_record, text};
use crate::launch::HistoryParse;
use crate::shared::{js_regex, lines_of, locked, names_in_order};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// How long before the start a rollout may have been written. The time of a slow disk is not exact.
const MODIFIED_SLACK_MS: i64 = 30_000;
/// How long before the start a rollout may say it was made.
const CREATED_SLACK_MS: i64 = 1_000;
/// How long after its launch Codex may say its session was made.
const CREATED_WINDOW_MS: i64 = 30_000;

/// `FolderScanCandidate`: a conversation a scan would take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderScanCandidate {
    pub agent_session_id: String,
    /// In milliseconds since 1970.
    pub started_at_ms: i64,
}

/// A question the scan asks the app.
pub type Ask<Answer> = Arc<dyn Fn() -> Answer + Send + Sync>;

/// A question the scan asks the app about one conversation.
pub type AskAbout = Arc<dyn Fn(&FolderScanCandidate) -> bool + Send + Sync>;

/// What `captureSessionIdFromFilesystem` is asked with.
#[derive(Clone)]
pub struct CaptureOptions {
    pub spawned_at_ms: i64,
    pub cwd: String,
    /// The distro or host the CLI runs in, when that is not this computer.
    pub cli_target: Option<StoredCliTarget>,
    /// `SESSION_ID_CAPTURE_CEILING_MS`: how long after the start the scan goes on.
    pub capture_ceiling_ms: i64,
    pub max_attempts: Option<u32>,
    /// Whether an id would still be used.
    pub should_continue: Option<Ask<bool>>,
    /// The ids other sessions have.
    pub claimed_session_ids: Option<Ask<HashSet<String>>>,
    /// When the shell ran the typed line. `None` while it has not.
    pub typed_line_ran_at_ms: Option<Ask<Option<i64>>>,
    /// Whether a conversation may be the one of another session. The answer can change.
    pub may_be_another_sessions: Option<AskAbout>,
}

impl CaptureOptions {
    #[must_use]
    pub fn new(spawned_at_ms: i64, cwd: impl Into<String>, capture_ceiling_ms: i64) -> Self {
        Self {
            spawned_at_ms,
            cwd: cwd.into(),
            cli_target: None,
            capture_ceiling_ms,
            max_attempts: None,
            should_continue: None,
            claimed_session_ids: None,
            typed_line_ran_at_ms: None,
            may_be_another_sessions: None,
        }
    }
}

impl std::fmt::Debug for CaptureOptions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CaptureOptions")
            .field("spawned_at_ms", &self.spawned_at_ms)
            .field("cwd", &self.cwd)
            .finish_non_exhaustive()
    }
}

/// `CodexSessionHistoryParser.captureSessionIdFromFilesystem(options)`: the id of the session this start made.
///
/// Codex writes its rollout at the first message, which can come minutes later. So this looks again and again,
/// until nobody wants the answer or the time is up. A rollout says when its Codex was launched. A session that was
/// launched earlier or much later in the same folder is another one.
pub async fn capture_codex_session_id(
    machine: &Machine,
    options: &CaptureOptions,
) -> Option<String> {
    let place = options.cli_target.as_ref().and_then(place_from_stored);
    // The rollouts of a host are not on this computer.
    if matches!(place, Some(CliPlace::Ssh(_))) {
        return None;
    }
    let cwd = comparable_cwd(
        machine,
        &cli_path_for_target(&options.cwd, place.as_ref(), machine.platform),
    );
    let mut scan = RolloutScan::default();
    let mut attempt = 0;
    while options.max_attempts.is_none_or(|most| attempt < most) {
        let ran_at_ms = options
            .typed_line_ran_at_ms
            .as_ref()
            .and_then(|ran_at| ran_at());
        let launched_at_ms = options
            .spawned_at_ms
            .max(ran_at_ms.unwrap_or(options.spawned_at_ms));
        let window = MatchWindow {
            cwd: cwd.clone(),
            spawned_at_ms: options.spawned_at_ms,
            created_until_ms: launched_at_ms + CREATED_WINDOW_MS,
        };
        let (place, options_of_pass) = (place.clone(), options.clone());
        let found;
        (scan, found) = machine
            .blocking(move |machine| {
                // The day can change between two passes.
                let folders = codex_recent_sessions_dirs(machine, place.as_ref());
                let found = scan.find(machine, &folders, &window, &options_of_pass);
                (scan, found)
            })
            .await;
        if found.is_some() {
            return found;
        }
        attempt += 1;
        if options.max_attempts.is_some_and(|most| attempt >= most) {
            return None;
        }
        let delay_ms = next_first_message_scan_delay_ms(
            options.spawned_at_ms,
            machine.clock.now_ms(),
            options.capture_ceiling_ms,
        )?;
        tokio::time::sleep(Duration::from_millis(delay_ms.unsigned_abs())).await;
        if options
            .should_continue
            .as_ref()
            .is_some_and(|should_continue| !should_continue())
        {
            return None;
        }
    }
    None
}

/// `SessionIdStoreEvidenceOptions`
#[derive(Debug, Clone, Default)]
pub struct StoreEvidenceOptions {
    pub cwd: String,
    pub cli_target: Option<StoredCliTarget>,
    /// With it, only a rollout made since then counts.
    pub spawned_at_ms: Option<i64>,
    /// The ids other sessions have.
    pub claimed_session_ids: HashSet<String>,
}

/// `CodexSessionHistoryParser.storeEvidence(options)`: whether Codex wrote a rollout for this session. Reads the
/// disk.
///
/// A sibling whose id nobody has yet still counts as this session's.
#[must_use]
pub fn codex_store_evidence(
    machine: &Machine,
    options: &StoreEvidenceOptions,
) -> SessionIdStoreEvidence {
    let place = options.cli_target.as_ref().and_then(place_from_stored);
    if matches!(place, Some(CliPlace::Ssh(_))) {
        return SessionIdStoreEvidence::Unknown;
    }
    let folders = codex_recent_sessions_dirs(machine, place.as_ref());
    let answers = folders
        .each_ref()
        .map(|folder| path_store_evidence(&*machine.disk, folder, EntryKind::Directory));
    let has_present = answers.contains(&SessionIdStoreEvidence::Present);
    let is_present = has_present
        && options.spawned_at_ms.is_none_or(|spawned_at_ms| {
            let cwd = cli_path_for_target(&options.cwd, place.as_ref(), machine.platform);
            let cwd = comparable_cwd(machine, &cwd);
            has_rollout_created_since(
                machine,
                &folders,
                &cwd,
                spawned_at_ms,
                &options.claimed_session_ids,
            )
        });
    if is_present {
        SessionIdStoreEvidence::Present
    } else if answers.contains(&SessionIdStoreEvidence::Unknown) {
        // It may be in the folder that could not be read.
        SessionIdStoreEvidence::Unknown
    } else {
        SessionIdStoreEvidence::Absent
    }
}

/// `CodexSessionHistoryParser.locate(options)`: the rollout of a session that runs now. Looks for five seconds,
/// because it may not be written yet.
pub async fn locate_codex_rollout(
    machine: &Machine,
    agent_session_id: &str,
    cli_target: Option<&StoredCliTarget>,
) -> Option<String> {
    let place = cli_target.and_then(place_from_stored);
    if matches!(place, Some(CliPlace::Ssh(_))) {
        return None;
    }
    let pattern = Arc::new(JsRegex::new(&rollout_file_pattern(agent_session_id), ""));
    for _ in 0..10 {
        let (place, pattern) = (place.clone(), Arc::clone(&pattern));
        let found =
            machine.blocking(move |machine| find_recent_rollout(machine, place.as_ref(), &pattern));
        if let Some(found) = found.await {
            return Some(found);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    None
}

/// The first match in the folders a session that runs now can be in. Reads the disk.
pub(super) fn find_recent_rollout(
    machine: &Machine,
    place: Option<&CliPlace>,
    pattern: &JsRegex,
) -> Option<String> {
    codex_recent_sessions_dirs(machine, place)
        .iter()
        .find_map(|folder| find_matching_file(machine, folder, pattern))
}

/// `findMatchingFile(directory, pattern)`
fn find_matching_file(machine: &Machine, folder: &str, pattern: &JsRegex) -> Option<String> {
    let names = names_in_order(&*machine.disk, machine.platform, folder).ok()?;
    let name = names.iter().find(|name| pattern.is_match(name))?;
    Some(machine.platform.join(&[folder, name]))
}

/// `codexRecentSessionsDirs(place)`: the folders of today, yesterday and tomorrow in UTC. Codex names a folder by
/// the local date of where it runs, which is never further off.
#[must_use]
pub fn codex_recent_sessions_dirs(machine: &Machine, place: Option<&CliPlace>) -> [String; 3] {
    let now_ms = machine.clock.now_ms();
    [0, -DAY_MS, DAY_MS].map(|offset_ms| {
        let time = Timestamp::from_millisecond(now_ms + offset_ms).unwrap_or_default();
        let date = js::to_iso_string(time);
        let sessions = sessions_dir(machine, place);
        machine
            .platform
            .join(&[&sessions, &date[..4], &date[5..7], &date[8..10]])
    })
}

/// A folder as it is compared. Codex on Windows writes `/` too.
fn comparable_cwd(machine: &Machine, cwd: &str) -> String {
    let cwd = cwd.replace('\\', "/");
    if machine.platform.is_windows() {
        cwd.to_lowercase()
    } else {
        cwd
    }
}

/// The session id in the name of a rollout.
fn session_id_of_name(name: &str) -> Option<&str> {
    js_regex!(r"^rollout-.*-([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})\.jsonl$")
        .group(name, 1)
}

fn is_modified_since(modified_ns: i128, time_ms: i64) -> bool {
    modified_ns >= i128::from(time_ms) * 1_000_000
}

/// What a rollout has to say to be the one of a start.
struct MatchWindow {
    cwd: String,
    spawned_at_ms: i64,
    created_until_ms: i64,
}

/// What a scan remembers between two passes. It looks at each file once.
#[derive(Default)]
struct RolloutScan {
    /// Files that can never be the one.
    ruled_out: HashSet<String>,
    /// Those that may be, by path. The answer can still change: the time of the launch becomes known, and other
    /// sessions get their ids.
    held: IndexMap<String, FolderScanCandidate>,
}

impl RolloutScan {
    /// `findSpawnRollout`
    fn find(
        &mut self,
        machine: &Machine,
        folders: &[String],
        window: &MatchWindow,
        options: &CaptureOptions,
    ) -> Option<String> {
        let claimed = options
            .claimed_session_ids
            .as_ref()
            .map(|claimed| claimed());
        let is_claimed = |id: &str| claimed.as_ref().is_some_and(|claimed| claimed.contains(id));
        let is_own = |candidate: &FolderScanCandidate| {
            candidate.started_at_ms <= window.created_until_ms
                && !options
                    .may_be_another_sessions
                    .as_ref()
                    .is_some_and(|may_be_another_sessions| may_be_another_sessions(candidate))
        };
        for candidate in self.held.values() {
            if !is_claimed(&candidate.agent_session_id) && is_own(candidate) {
                return Some(candidate.agent_session_id.clone());
            }
        }
        for folder in folders {
            let names =
                names_in_order(&*machine.disk, machine.platform, folder).unwrap_or_default();
            for name in &names {
                let Some(id) = session_id_of_name(name).filter(|id| !is_claimed(id)) else {
                    continue;
                };
                let path = machine.platform.join(&[folder, name]);
                if self.ruled_out.contains(&path) || self.held.contains_key(&path) {
                    continue;
                }
                let Ok(stat) = machine.disk.stat(&path) else {
                    continue;
                };
                if !is_modified_since(stat.modified_ns, window.spawned_at_ms - MODIFIED_SLACK_MS) {
                    self.ruled_out.insert(path);
                    continue;
                }
                let meta = match read_session_meta(machine, &path) {
                    SessionMetaRead::Pending => continue,
                    SessionMetaRead::Meta(meta) => Some(meta),
                    SessionMetaRead::NotSession => None,
                };
                let meta = meta.filter(|meta| {
                    meta.is_made_since(machine, id, &window.cwd, window.spawned_at_ms)
                });
                let Some(meta) = meta else {
                    self.ruled_out.insert(path);
                    continue;
                };
                let candidate = FolderScanCandidate {
                    agent_session_id: meta.id,
                    started_at_ms: meta.created_at_ms,
                };
                let found = is_own(&candidate).then(|| candidate.agent_session_id.clone());
                self.held.insert(path, candidate);
                if found.is_some() {
                    return found;
                }
            }
        }
        None
    }
}

/// `hasRolloutCreatedSince`. A session typed into late writes its rollout late, so there is no upper bound.
fn has_rollout_created_since(
    machine: &Machine,
    folders: &[String],
    cwd: &str,
    spawned_at_ms: i64,
    claimed_session_ids: &HashSet<String>,
) -> bool {
    folders.iter().any(|folder| {
        let names = names_in_order(&*machine.disk, machine.platform, folder).unwrap_or_default();
        names.iter().any(|name| {
            let Some(id) = session_id_of_name(name).filter(|id| !claimed_session_ids.contains(*id)) else {
                return false;
            };
            let path = machine.platform.join(&[folder, name]);
            let is_recent = machine
                .disk
                .stat(&path)
                .is_ok_and(|stat| is_modified_since(stat.modified_ns, spawned_at_ms - MODIFIED_SLACK_MS));
            is_recent
                && matches!(
                    read_session_meta(machine, &path),
                    SessionMetaRead::Meta(meta) if meta.is_made_since(machine, id, cwd, spawned_at_ms)
                )
        })
    })
}

/// The `session_meta` a rollout starts with.
struct SessionMeta {
    id: String,
    cwd: String,
    /// When its Codex was launched. It is written once.
    created_at_ms: i64,
    /// A sub-agent has a rollout of its own, in the same folder as its parent's.
    is_subagent: bool,
}

impl SessionMeta {
    /// Whether it is the session `id` in the folder, made since the start.
    fn is_made_since(&self, machine: &Machine, id: &str, cwd: &str, spawned_at_ms: i64) -> bool {
        self.id == id
            && !self.is_subagent
            && comparable_cwd(machine, &self.cwd) == cwd
            && self.created_at_ms >= spawned_at_ms - CREATED_SLACK_MS
    }

    fn parse(machine: &Machine, line: &str) -> Option<Self> {
        let record = parse_record(line)?;
        if text(&record, "type") != Some("session_meta") {
            return None;
        }
        let payload = object(&record, "payload")?;
        let is_subagent = text(payload, "parent_thread_id").is_some()
            || object(payload, "source").is_some_and(|source| source.contains_key("subagent"));
        Some(Self {
            id: text(payload, "id")?.to_owned(),
            cwd: text(payload, "cwd")?.to_owned(),
            created_at_ms: js::parse_date(text(payload, "timestamp")?, &machine.zone)?,
            is_subagent,
        })
    }
}

enum SessionMetaRead {
    Meta(SessionMeta),
    /// Its first line is not whole yet, or it could not be read. A later read can say more.
    Pending,
    /// No later read changes this.
    NotSession,
}

const SESSION_META_LINE_CAP_BYTES: usize = 4 * 1024 * 1024;

fn read_session_meta(machine: &Machine, path: &str) -> SessionMetaRead {
    let Ok(line) = read_first_line(&*machine.disk, path, SESSION_META_LINE_CAP_BYTES) else {
        return SessionMetaRead::Pending;
    };
    let (line, is_whole) = match line {
        FirstLine::Whole(line) => (line, true),
        FirstLine::Unfinished(line) => (line, false),
        FirstLine::OverCap => return SessionMetaRead::NotSession,
    };
    match SessionMeta::parse(machine, &line) {
        Some(meta) => SessionMetaRead::Meta(meta),
        None if is_whole => SessionMetaRead::NotSession,
        None => SessionMetaRead::Pending,
    }
}

pub(super) enum FirstLine {
    Whole(String),
    /// The file ends before the line does.
    Unfinished(String),
    /// It is longer than it may be.
    OverCap,
}

/// The first line of a file, read in parts. It can hold the whole instructions of a project, and the file behind
/// it grows with the session.
pub(super) fn read_first_line(
    disk: &dyn Disk,
    path: &str,
    cap_bytes: usize,
) -> io::Result<FirstLine> {
    const CHUNK_BYTES: usize = 64 * 1024;
    let file = disk.open(path)?;
    let mut line: Vec<u8> = Vec::new();
    while line.len() < cap_bytes {
        let chunk = file.read_at(line.len() as u64, CHUNK_BYTES)?;
        if chunk.is_empty() {
            return Ok(FirstLine::Unfinished(text_of(&line)));
        }
        if let Some(end) = chunk.iter().position(|byte| *byte == b'\n') {
            line.extend_from_slice(&chunk[..end]);
            return Ok(FirstLine::Whole(text_of(&line)));
        }
        line.extend(chunk);
    }
    Ok(FirstLine::OverCap)
}

fn text_of(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// What one tool call was, until its output comes.
#[derive(Debug)]
struct CallMemo {
    name: String,
    /// Its command says that it must not keep the session active.
    has_no_hold: bool,
    /// The process a `write_stdin` asked about.
    exec_session_id: Option<String>,
}

/// `CodexSessionHistoryParser.parse(content, mode)`, with the calls it remembers from one read to the next. The app
/// holds one, because Codex's call ids are its own across all sessions.
#[derive(Debug, Default)]
pub struct CodexHistoryReader {
    calls: Mutex<IndexMap<String, CallMemo>>,
}

const CALL_MEMO_LIMIT: usize = 512;

/// What the new lines said last about each part of the usage.
#[derive(Default)]
struct CapturedUsage {
    model: Option<String>,
    effort: Option<String>,
    window_size: Option<f64>,
    input_tokens: Option<f64>,
    output_tokens: Option<f64>,
    cached_tokens: Option<f64>,
    rate_limits: Option<Vec<RateLimitWindow>>,
}

impl CapturedUsage {
    fn take_tokens(&mut self, usage: &Record) {
        self.input_tokens = number(usage, "input_tokens").or(self.input_tokens);
        self.output_tokens = number(usage, "output_tokens").or(self.output_tokens);
        self.cached_tokens = number(usage, "cached_input_tokens").or(self.cached_tokens);
    }

    fn take_window_size(&mut self, holder: &Record) {
        let size = number(holder, "model_context_window").filter(|size| *size > 0.0);
        self.window_size = size.or(self.window_size);
    }

    /// `buildUsage`: only what the lines said. A zero for the rest would replace what is known.
    ///
    /// The original's answer is `None` when the lines had cached tokens alone, or an effort without a model.
    fn into_patch(self) -> Option<SessionUsagePatch> {
        let has_usage = self.model.is_some()
            || self.input_tokens.is_some()
            || self.output_tokens.is_some()
            || self.window_size.is_some()
            || self.rate_limits.is_some();
        if !has_usage {
            return None;
        }
        let input_tokens = self.input_tokens.map(Number::new);
        let context_window = SessionUsagePatchContextWindow {
            used_percentage: self
                .input_tokens
                .zip(self.window_size)
                .map(|(input, size)| Number::new(input / size * 100.0)),
            used_tokens: input_tokens,
            cache_tokens: self.cached_tokens.map(Number::new),
            total_input_tokens: input_tokens,
            total_output_tokens: self.output_tokens.map(Number::new),
            context_window_size: self.window_size.map(Number::new),
        };
        let effort = self.effort;
        Some(SessionUsagePatch {
            context_window: (context_window != SessionUsagePatchContextWindow::default())
                .then_some(context_window),
            rate_limits: self.rate_limits,
            model: self.model.map(|model| SessionUsageModel {
                display_name: model.clone(),
                id: model,
                effort,
                reported_by_agent: Some(true),
            }),
            ..SessionUsagePatch::default()
        })
    }
}

impl CodexHistoryReader {
    /// What the lines that were added to a rollout say.
    #[must_use]
    pub fn parse(&self, machine: &Machine, content: &str) -> HistoryParse {
        let mut usage = CapturedUsage::default();
        let mut events = Vec::new();
        for record in lines_of(content)
            .filter(|line| !line.is_empty())
            .filter_map(parse_record)
        {
            let payload = object(&record, "payload");
            // Newer builds put these into an `event_msg`. Its payload then says which one it is.
            let outer = text(&record, "type");
            let inner = payload
                .filter(|_| outer == Some("event_msg"))
                .and_then(|payload| text(payload, "type"));
            let Some(kind) = inner.or(outer) else {
                continue;
            };
            let time = || {
                let time =
                    text(&record, "timestamp").and_then(|text| js::parse_date(text, &machine.zone));
                Number::new(time.unwrap_or_else(|| machine.clock.now_ms()) as f64)
            };
            if kind == "turn_aborted" {
                events.push(event(time(), EventType::Interrupted));
                continue;
            }
            let Some(payload) = payload else {
                continue;
            };
            match kind {
                "turn_context" => {
                    let filled = |key| filled_text(payload, key).map(str::to_owned);
                    usage.model = filled("model").or(usage.model);
                    usage.effort = filled("effort").or(usage.effort);
                }
                "token_usage_record" => {
                    let thread = text(payload, "thread_id").zip(text(payload, "session_id"));
                    // One of another thread is of a turn inside this one.
                    let is_own =
                        thread.is_none_or(|(thread_id, session_id)| thread_id == session_id);
                    if let Some(response) = object(payload, "usage").filter(|_| is_own) {
                        usage.take_tokens(response);
                    }
                }
                "task_started" => usage.take_window_size(payload),
                "token_count" => {
                    let windows = parse_codex_rate_limits(payload.get("rate_limits"), time());
                    usage.rate_limits = windows.or(usage.rate_limits);
                    if let Some(info) = object(payload, "info") {
                        // The last turn is what fills the context. The total only ever grows.
                        if let Some(last_turn) = object(info, "last_token_usage") {
                            usage.take_tokens(last_turn);
                        }
                        usage.take_window_size(info);
                    }
                }
                "task_complete" => {
                    // No hook runs after a turn whose request failed.
                    if let Some(failure) = object(payload, "error") {
                        let message = text(failure, "message").unwrap_or("error");
                        events.push(SessionEvent {
                            detail: Some(js::first_units(message, 200).to_owned()),
                            ..event(time(), EventType::TurnFailed)
                        });
                    }
                }
                "response_item" => match text(payload, "type") {
                    Some("function_call") => self.remember_call(payload),
                    Some("function_call_output") => {
                        events.extend(self.background_event(payload, time()))
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        HistoryParse {
            usage: usage.into_patch(),
            events,
            // The hooks say whether the session is active.
            activity: None,
        }
    }

    /// `rememberCodexCall`
    fn remember_call(&self, payload: &Record) {
        let Some(call_id) = filled_text(payload, "call_id") else {
            return;
        };
        let arguments = text(payload, "arguments")
            .and_then(parse_record)
            .unwrap_or_default();
        let memo = CallMemo {
            name: text(payload, "name").unwrap_or_default().to_owned(),
            has_no_hold: text(&arguments, "cmd")
                .is_some_and(|command| command.contains(NO_ACTIVITY_HOLD_FLAG)),
            exec_session_id: match arguments.get("session_id") {
                Some(Value::String(id)) => Some(id.clone()),
                Some(Value::Number(id)) => id.as_f64().map(|id| Number::new(id).to_string()),
                _ => None,
            },
        };
        let mut calls = locked(&self.calls);
        calls.insert(call_id.to_owned(), memo);
        while calls.len() > CALL_MEMO_LIMIT {
            calls.shift_remove_index(0);
        }
    }

    /// `backgroundEventOfOutput`: a command that still runs when its call answers is a background command. Codex
    /// runs no hook after such a call.
    fn background_event(&self, payload: &Record, time: Number) -> Option<SessionEvent> {
        let call_id = filled_text(payload, "call_id");
        let memo = call_id.and_then(|call_id| locked(&self.calls).shift_remove(call_id));
        if memo
            .as_ref()
            .is_some_and(|memo| !matches!(memo.name.as_str(), "exec_command" | "write_stdin"))
        {
            return None;
        }
        let status = exec_status_of(text(payload, "output").unwrap_or_default());
        let polled = memo
            .as_ref()
            .filter(|memo| memo.name == "write_stdin")
            .and_then(|memo| memo.exec_session_id.as_ref())
            .filter(|id| !id.is_empty());
        if let Some(polled) = polled
            && js_regex!(r"^Process exited with code -?\d+\r?$", "m").is_match(status)
        {
            return Some(SessionEvent {
                tool: Some(AgentTool::Bash.as_str().to_owned()),
                detail: Some(polled.clone()),
                ..event(time, EventType::BackgroundShellEnd)
            });
        }
        let running =
            js_regex!(r"^Process running with session ID (\d+)\r?$", "m").group(status, 1)?;
        Some(SessionEvent {
            tool: Some(AgentTool::Bash.as_str().to_owned()),
            tool_id: call_id.map(str::to_owned),
            detail: Some(running.to_owned()),
            no_activity_hold: memo.is_some_and(|memo| memo.has_no_hold).then_some(true),
            ..event(time, EventType::BackgroundShellStart)
        })
    }
}

/// `execStatusOf`: what Codex says about a command, before the command's own output.
fn exec_status_of(output: &str) -> &str {
    let output_line = js_regex!(r"^Output:\r?$", "m").captures(output);
    let end = output_line
        .and_then(|found| found.get(0))
        .map_or(0, |line| line.start());
    &output[..end]
}

fn event(ts: Number, kind: EventType) -> SessionEvent {
    SessionEvent {
        ts,
        r#type: kind.into(),
        tool: None,
        detail: None,
        tool_id: None,
        subagent_id: None,
        plan_mode: None,
        no_activity_hold: None,
        expires_after_ms: None,
        urls: None,
        urls_title: None,
        urls_missing: None,
        launches_subagent: None,
        detail_is_command: None,
        shell_output_path: None,
        wait_kind: None,
        cost_usd: None,
        input_tokens: None,
        output_tokens: None,
    }
}
