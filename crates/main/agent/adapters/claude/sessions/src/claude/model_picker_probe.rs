//! `model-picker-probe.ts`: the models Claude offers, and what the app knows of them.
//!
//! Claude is asked through [`super::model_list_handshake`]. When that fails, the app opens a Claude in a terminal nobody
//! sees, types `/model` and reads the picker. That run draws on the classic renderer, because a run on the other one that
//! ends early counts against it on this computer. No key is typed while a question is on the screen: Enter would answer
//! it. A list is kept for hours and across restarts, and a failure is tried again after some minutes.

use std::collections::{BTreeMap, HashSet};
use std::fmt::{self, Display};
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Shared};
use indexmap::IndexMap;
use kangentic_agent_claude::Machine;
use kangentic_agent_claude::claude::launch::safe_mode::{
    ClaudeCliVersions, SAFE_MODE_FLAG, SAFE_MODE_SINCE,
};
use kangentic_agent_claude::claude::model_display_name::{claude_alias_word, is_claude_model_id};
use kangentic_agent_common::agent::cli::cli_print::CliRuns;
use kangentic_agent_common::agent::cli::cli_target::{CliTarget, CliTargets, RunVariables};
use kangentic_agent_common::agent::cli::npm_shim_target::is_windows_batch_shim;
use kangentic_agent_common::process::NodeError;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_pty::{
    OffMainPty, OffMainPtyOptions, OffMainPtySpawner, PtyArguments, PtyEvent,
};
use kangentic_agent_launch::launch::shim_sibling;
use kangentic_error_reporting::breadcrumbs::redact_paths;
use kangentic_pty_lifecycle::virtual_screen::VirtualScreen;
use kangentic_shared_domain::agent::{compare_model_version, parse_model_family, parse_model_id};
use kangentic_shared_domain::js;
use kangentic_shared_types::{ModelAliasOption, Number};
use serde_json::{Value, json};
use tokio::time::Instant;

use super::command_builder::CLASSIC_RENDERER;
use super::model_list_handshake::{ClaudeModelList, ModelListError, read_claude_model_list};
use super::trust_manager::ClaudeTrust;
use crate::{blocking, held, node_message, pattern};

const PROBE_COLS: u16 = 200;
const PROBE_ROWS: u16 = 50;
const SUCCESS_TTL_MS: i64 = 12 * 60 * 60 * 1000;
const FAILURE_TTL_MS: i64 = 10 * 60 * 1000;
const ARROW_DOWN: &str = "\u{1b}[B";
/// So a picker that starts again at its top cannot go on for ever.
const MAX_SCROLL_PRESSES: usize = 40;
const PICKER_TITLE: &str = "Select model";

/// Where the last list is kept, in the folder of the app's settings.
pub const LAST_SCAN_FILE_NAME: &str = "model-picker-last-scan.json";
/// The terminal's name. With another one Claude on Windows draws its marks in other characters.
const PROBE_TERM: &str = "xterm-256color";

const LOG_TAG: &str = "[model-picker-probe]";
const SCREEN_TAIL_LINE_COUNT: usize = 6;
const SCREEN_TAIL_LINE_CHARS: usize = 160;

pattern!(PICKER_ROW, r"^\s*(?:[❯↑↓]\s*)?(\d+)\.\s+(.+)$", "u");
pattern!(ROWS_BELOW, r"^\s*(?:↓\s*\d+\.|…\s*\+\d+\s+models?\b)", "mu");

/// How long the steps take.
#[derive(Debug, Clone, Copy)]
pub struct ProbeTimings {
    pub poll_interval: Duration,
    /// Before typing, and between `/model` and Enter, so Claude keeps up.
    pub type_delay: Duration,
    pub settle_interval: Duration,
    /// The most the reading of the picker takes.
    pub overall_timeout: Duration,
    /// How long Claude has to end after `/exit`.
    pub exit_grace: Duration,
    pub scroll_settle: Duration,
    pub handshake_timeout: Duration,
    pub handshake_exit_grace: Duration,
    /// How long somebody waits for the first list. After that the search goes on alone.
    pub cold_discovery_wait: Duration,
}

impl Default for ProbeTimings {
    fn default() -> Self {
        let ms = Duration::from_millis;
        Self {
            poll_interval: ms(100),
            type_delay: ms(400),
            settle_interval: ms(250),
            overall_timeout: ms(15_000),
            exit_grace: ms(1500),
            scroll_settle: ms(80),
            handshake_timeout: ms(15_000),
            handshake_exit_grace: ms(5000),
            cold_discovery_wait: ms(8000),
        }
    }
}

/// `inputBoxPromptLine(frame)`: the line a person types in, or `None` when none is on the screen. The options of a
/// question stand further in, so none of them passes for it.
#[must_use]
pub fn input_box_prompt_line(frame: &str) -> Option<&str> {
    pattern!(RULE, r"^[╭─]─{9,}", "u");
    pattern!(PROMPT, r"^(?:│ ?)?❯", "u");
    let lines: Vec<&str> = frame.split('\n').collect();
    let mut pairs = lines.windows(2).rev();
    pairs.find_map(|pair| (PROMPT.is_match(pair[1]) && RULE.is_match(pair[0])).then_some(pair[1]))
}

/// `isSelectDialogShowing(frame)`: whether a question has the keyboard.
#[must_use]
pub fn is_select_dialog_showing(frame: &str) -> bool {
    frame.contains('❯') && input_box_prompt_line(frame).is_none()
}

/// `probeScreenTail(screenText)`: the last lines of the screen for the log, without what tells who the user is.
#[must_use]
pub fn probe_screen_tail(screen_text: &str) -> Vec<String> {
    pattern!(
        EMAIL,
        r#"[^\s@<>"'()[\]]+@[^\s@<>"'()[\]]+\.[A-Za-z]{2,}"#,
        "u"
    );
    pattern!(WELCOME_NAME, r"(\bWelcome back)\s+[^!│]+", "u");
    pattern!(API_KEY, r"\bsk-\S+", "u");
    pattern!(API_KEY_VALUE, r"(\b[A-Z][A-Z0-9_]*_API_KEY:\s*)\S+", "u");
    let lines = screen_text.split('\n');
    let filled: Vec<&str> = lines.filter(|line| !js::trim(line).is_empty()).collect();
    let tail = &filled[filled.len().saturating_sub(SCREEN_TAIL_LINE_COUNT)..];
    let shown = tail.iter().map(|line| {
        let line = redact_paths(js::trim_end(line));
        let line = EMAIL.replace_all(&line, "<email>");
        let line = WELCOME_NAME.replace_all_with(&line, |found| format!("{} <name>", &found[1]));
        let line = API_KEY.replace_all(&line, "<api-key>");
        let line = API_KEY_VALUE.replace_all_with(&line, |found| format!("{}<api-key>", &found[1]));
        js::first_units(&line, SCREEN_TAIL_LINE_CHARS).to_owned()
    });
    shown.collect()
}

fn write_log(headline: &str, screen_text: Option<&str>) {
    let mut lines = vec![format!("{LOG_TAG} {headline}")];
    if let Some(screen_text) = screen_text {
        let tail = probe_screen_tail(screen_text);
        let title = if tail.is_empty() {
            "screen was blank"
        } else {
            "screen tail:"
        };
        lines.push(title.to_owned());
        lines.extend(tail.into_iter().map(|line| format!("  | {line}")));
    }
    tracing::warn!("{}", lines.join("\n"));
}

/// An error for the log. A path in it may name the user.
fn describe_error(error: &impl Display) -> String {
    describe_named("Error", error)
}

fn describe_named(name: &str, error: &impl Display) -> String {
    let text = redact_paths(&format!("{name}: {error}"));
    js::first_units(&text, SCREEN_TAIL_LINE_CHARS).to_owned()
}

fn picker_rows<'a>(lines: &[&'a str]) -> impl Iterator<Item = (&'a str, &'a str, &'a str)> {
    let title = lines.iter().position(|line| line.contains(PICKER_TITLE));
    let rows = title.map_or(Vec::new(), |title| lines[title + 1..].to_vec());
    rows.into_iter().filter_map(|line| {
        let row = PICKER_ROW.captures(line)?;
        Some((line, row.get(1)?.as_str(), row.get(2)?.as_str()))
    })
}

/// `mergePickerFrames(frames)`: the rows of a picker that was scrolled, each once, in the order of their numbers.
#[must_use]
pub fn merge_picker_frames(frames: &[String]) -> String {
    let mut rows: BTreeMap<(usize, &str), &str> = BTreeMap::new();
    for frame in frames {
        let lines: Vec<&str> = frame.split('\n').collect();
        for (line, number, _) in picker_rows(&lines) {
            // A longer number is a larger one, once the zeros before it are gone.
            let number = number.trim_start_matches('0');
            rows.entry((number.len(), number)).or_insert(line);
        }
    }
    if rows.is_empty() {
        return frames.first().cloned().unwrap_or_default();
    }
    let lines: Vec<&str> = [PICKER_TITLE]
        .into_iter()
        .chain(rows.into_values())
        .collect();
    lines.join("\n")
}

/// The model of a row: the id it names, or else the one its name and version make.
fn row_model_id(row: &str) -> Option<String> {
    pattern!(EXPLICIT_ID, r"\((claude-[a-z0-9][a-z0-9.:-]*)\)", "u");
    pattern!(VERSIONED_NAME, r"\b([A-Z][A-Za-z]*) (\d+(?:\.\d+)?)\b", "u");
    if let Some(id) = EXPLICIT_ID.group(row, 1) {
        return Some(id.to_owned());
    }
    let named = VERSIONED_NAME.captures(row)?;
    let (name, version) = (named.get(1)?.as_str(), named.get(2)?.as_str());
    Some(format!(
        "claude-{}-{}",
        name.to_lowercase(),
        version.replace('.', "-")
    ))
}

/// The newest model of a family so far.
struct FamilyRow {
    base_id: String,
    version: Vec<Number>,
}

/// The word a row's family goes by, when its label is just the family and a version.
fn row_family(row: &str, model_id: &str) -> Option<(String, FamilyRow)> {
    pattern!(COLUMN_GAP, r"\s{2,}", "u");
    pattern!(CHECK_MARK, r"\s*✔\s*$", "u");
    pattern!(ONE_MILLION, r" \(1M context\)$", "u");
    pattern!(FAMILY_LABEL, r"^([A-Z][a-z]+)(?: \d+(?:\.\d+)*)?$", "u");
    let label = COLUMN_GAP.split(row).first().copied().unwrap_or_default();
    let label = ONE_MILLION.replace(&CHECK_MARK.replace(label, ""), "");
    let word = FAMILY_LABEL.group(js::trim(&label), 1)?.to_lowercase();
    let base_id = parse_model_id(model_id).base_id;
    let parsed = parse_model_family(&base_id);
    let is_named = parsed.family == format!("claude-{word}") && !parsed.version.is_empty();
    let version = parsed.version;
    is_named.then_some((word, FamilyRow { base_id, version }))
}

/// `parseModelPickerScreen(screenText)`: the models of a picker. A family's word is an alias for its newest model there.
#[must_use]
pub fn parse_model_picker_screen(screen_text: &str) -> ClaudeModelList {
    let lines: Vec<&str> = screen_text.split('\n').collect();
    let mut models: Vec<String> = Vec::new();
    let mut newest: IndexMap<String, FamilyRow> = IndexMap::new();
    for (_, _, row) in picker_rows(&lines) {
        let Some(model_id) = row_model_id(row) else {
            continue;
        };
        if let Some((word, family)) = row_family(row, &model_id) {
            let known = newest.get(&word);
            if known
                .is_none_or(|known| compare_model_version(&family.version, &known.version).is_gt())
            {
                newest.insert(word, family);
            }
        }
        if !models.contains(&model_id) {
            models.push(model_id);
        }
    }
    let aliases = newest.into_iter().map(|(id, newest)| ModelAliasOption {
        id,
        resolves_to: Some(newest.base_id),
    });
    ClaudeModelList {
        models,
        aliases: aliases.collect(),
        display_names: None,
    }
}

/// What a search found, and whether it read all there is.
struct ProbeOutcome {
    list: ClaudeModelList,
    complete: bool,
}

/// What is known of the models of one CLI. A failure keeps the list from before it.
#[derive(Clone)]
struct KnownModels {
    cli_path: String,
    fetched_at_ms: i64,
    list: Option<ClaudeModelList>,
    failed_at_ms: Option<i64>,
}

impl KnownModels {
    /// Whether it is too early to search again.
    fn holds_at(&self, now_ms: i64) -> bool {
        let (since_ms, holds_for_ms) = match (&self.list, self.failed_at_ms) {
            (Some(_), None) => (self.fetched_at_ms, SUCCESS_TTL_MS),
            (_, failed_at_ms) => (failed_at_ms.unwrap_or(self.fetched_at_ms), FAILURE_TTL_MS),
        };
        now_ms.saturating_sub(since_ms) < holds_for_ms
    }

    /// The file of the last list. `None` when anything in it is not what the app writes there.
    fn parse(text: &str, now_ms: i64) -> Option<Self> {
        let model_id = |value: &Value| {
            value
                .as_str()
                .filter(|id| is_claude_model_id(id))
                .map(str::to_owned)
        };
        let record: Value = serde_json::from_str(text).ok()?;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "no clock comes near the largest number"
        )]
        let fetched_at_ms = record.get("fetchedAtMs")?.as_f64()?.ceil() as i64;
        let scan = record.get("scan")?;
        let models: Option<Vec<_>> = scan
            .get("models")?
            .as_array()?
            .iter()
            .map(model_id)
            .collect();
        let aliases = scan.get("aliases")?.as_array()?.iter().map(|alias| {
            let id = alias
                .get("id")?
                .as_str()
                .filter(|id| claude_alias_word(id).is_some())?;
            let resolves_to = match alias.get("resolvesTo") {
                Some(target) => Some(model_id(target)?),
                None => None,
            };
            let id = id.to_owned();
            Some(ModelAliasOption { id, resolves_to })
        });
        let aliases: Option<Vec<_>> = aliases.collect();
        let display_names = match scan.get("displayNames") {
            Some(names) => {
                let names = names.as_object()?.iter();
                let names = names.map(|(id, name)| Some((id.clone(), name.as_str()?.to_owned())));
                Some(names.collect::<Option<IndexMap<_, _>>>()?)
            }
            None => None,
        };
        let list = ClaudeModelList {
            models: models.filter(|models| !models.is_empty())?,
            aliases: aliases?,
            display_names,
        };
        (fetched_at_ms <= now_ms).then_some(Self {
            cli_path: record.get("cliPath")?.as_str()?.to_owned(),
            fetched_at_ms,
            list: Some(list),
            failed_at_ms: None,
        })
    }
}

/// `isSameCli(scannedPath, cliPath)`: also another file npm put beside the `.cmd` that was asked.
fn is_same_cli(scanned_path: &str, cli_path: &str) -> bool {
    scanned_path == cli_path
        || is_windows_batch_shim(scanned_path)
            && [".ps1", ""]
                .iter()
                .any(|ending| cli_path == shim_sibling(scanned_path, ending))
}

type Search = Shared<BoxFuture<'static, Option<ClaudeModelList>>>;

/// Called when a list came after somebody had stopped waiting for it.
pub type LateListListener = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct State {
    known: Option<KnownModels>,
    running: Option<(String, Search)>,
    late_listener: Option<LateListListener>,
    has_read_file: bool,
}

/// What the search works with.
#[derive(Clone)]
pub struct ProbeParts {
    pub off_main: Arc<OffMain>,
    /// Opens a terminal here, when the process that hosts them is gone.
    pub open_pty_here: OffMainPtySpawner,
    pub targets: Arc<CliTargets>,
    pub runs: Arc<CliRuns>,
    pub versions: Arc<ClaudeCliVersions>,
    pub trust: ClaudeTrust,
    /// [`LAST_SCAN_FILE_NAME`] in the folder of the app's settings, or `None` to keep no list across restarts.
    pub last_scan_path: Option<String>,
    pub timings: ProbeTimings,
}

/// The models of the Claude on this computer. The app has one.
pub struct ClaudeModels {
    machine: Machine,
    parts: ProbeParts,
    state: Mutex<State>,
}

impl fmt::Debug for ClaudeModels {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClaudeModels")
            .finish_non_exhaustive()
    }
}

impl ClaudeModels {
    #[must_use]
    pub fn new(machine: Machine, parts: ProbeParts) -> Self {
        Self {
            machine,
            parts,
            state: Mutex::default(),
        }
    }

    /// `setLateModelScanListener(listener)`
    pub fn set_late_listener(&self, listener: LateListListener) {
        held(&self.state).late_listener = Some(listener);
    }

    /// Takes over the list of an earlier run of the app, once, when there is none yet. It reads a file.
    fn seed_from_last_scan(&self, cli_path: Option<&str>) {
        let Some(path) = &self.parts.last_scan_path else {
            return;
        };
        let mut state = held(&self.state);
        if state.has_read_file || state.known.is_some() {
            return;
        }
        state.has_read_file = true;
        let text = self.machine.disk.read_text(path).ok();
        let known = text.and_then(|text| KnownModels::parse(&text, self.machine.clock.now_ms()));
        state.known =
            known.filter(|known| cli_path.is_none_or(|path| is_same_cli(&known.cli_path, path)));
    }

    async fn seed(self: &Arc<Self>, cli_path: &str) {
        let (models, cli_path) = (Arc::clone(self), cli_path.to_owned());
        blocking(move || models.seed_from_last_scan(Some(&cli_path))).await;
    }

    /// `peekModelPickerAliasIds(cliPath)`: the aliases known without a search. It may read a file.
    #[must_use]
    pub fn peek_alias_ids(&self, cli_path: Option<&str>) -> HashSet<String> {
        self.seed_from_last_scan(cli_path);
        let state = held(&self.state);
        let known = state.known.as_ref();
        let known =
            known.filter(|known| cli_path.is_none_or(|path| is_same_cli(&known.cli_path, path)));
        let aliases = known
            .and_then(|known| known.list.as_ref())
            .map(|list| list.aliases.iter());
        aliases
            .into_iter()
            .flatten()
            .map(|alias| alias.id.clone())
            .collect()
    }

    /// `getCachedModelPickerModels(cliPath)`: the list there is, while a new one is searched for when it is old.
    pub async fn cached_models(self: &Arc<Self>, cli_path: &str) -> Option<ClaudeModelList> {
        self.seed(cli_path).await;
        self.cached_or_running(cli_path).0
    }

    /// The list there is, and the search that runs.
    fn cached_or_running(
        self: &Arc<Self>,
        cli_path: &str,
    ) -> (Option<ClaudeModelList>, Option<Search>) {
        // A failure that still holds starts none, and yet one can run that the user asked for.
        let _ = self.start(cli_path, false);
        let state = held(&self.state);
        let known = state
            .known
            .as_ref()
            .filter(|known| known.cli_path == cli_path);
        let running = state.running.as_ref().filter(|(path, _)| path == cli_path);
        (
            known.and_then(|known| known.list.clone()),
            running.map(|(_, search)| search.clone()),
        )
    }

    /// `awaitModelPickerModels(cliPath)`: the same, but the first list is waited for.
    pub async fn await_models(self: &Arc<Self>, cli_path: &str) -> Option<ClaudeModelList> {
        self.seed(cli_path).await;
        let (list, running) = self.cached_or_running(cli_path);
        let Some(running) = running.filter(|_| list.is_none()) else {
            return list;
        };
        let wait = self.parts.timings.cold_discovery_wait;
        if let Ok(list) = tokio::time::timeout(wait, running.clone()).await {
            return list;
        }
        let models = Arc::clone(self);
        tokio::spawn(async move {
            if running.await.is_some() {
                let listener = held(&models.state).late_listener.clone();
                if let Some(listener) = listener {
                    listener();
                }
            }
        });
        None
    }

    /// `probeModelPickerModels(cliPath, forceRefresh)`: searches, unless the last answer is new enough.
    pub async fn probe(
        self: &Arc<Self>,
        cli_path: &str,
        force_refresh: bool,
    ) -> Option<ClaudeModelList> {
        self.seed(cli_path).await;
        match self.start(cli_path, force_refresh) {
            Ok(list) => list,
            Err(running) => running.await,
        }
    }

    /// The answer that still holds, or else the search for it. One for this CLI that runs already is that search. It
    /// goes on when nobody waits for it.
    fn start(
        self: &Arc<Self>,
        cli_path: &str,
        force_refresh: bool,
    ) -> Result<Option<ClaudeModelList>, Search> {
        let mut state = held(&self.state);
        let known = state
            .known
            .as_ref()
            .filter(|known| known.cli_path == cli_path);
        if let Some(known) = known.filter(|_| !force_refresh)
            && known.holds_at(self.machine.clock.now_ms())
        {
            return Ok(known.list.clone());
        }
        if let Some((path, search)) = &state.running
            && path == cli_path
        {
            return Err(search.clone());
        }
        let (models, path) = (Arc::clone(self), cli_path.to_owned());
        let search = tokio::spawn(async move {
            // A search that breaks off is one that failed. Without this it would count as running for good.
            let outcome = AssertUnwindSafe(models.discover(&path))
                .catch_unwind()
                .await;
            models.keep(&path, outcome.unwrap_or_default())
        });
        let search = search.map(Result::unwrap_or_default).boxed().shared();
        state.running = Some((cli_path.to_owned(), search.clone()));
        Err(search)
    }

    /// `recordProbeResult(cliPath, outcome)`: a whole list replaces the one before. Half a list and a failure do not.
    fn keep(&self, cli_path: &str, outcome: Option<ProbeOutcome>) -> Option<ClaudeModelList> {
        let now_ms = self.machine.clock.now_ms();
        let is_complete = outcome.as_ref().is_some_and(|outcome| outcome.complete);
        let mut state = held(&self.state);
        state.running = None;
        let earlier = state.known.as_mut();
        let earlier = earlier.filter(|known| known.cli_path == cli_path && known.list.is_some());
        if let Some(earlier) = earlier.filter(|_| !is_complete) {
            earlier.failed_at_ms = Some(now_ms);
            return earlier.list.clone();
        }
        let list = outcome.map(|outcome| outcome.list);
        state.known = Some(KnownModels {
            cli_path: cli_path.to_owned(),
            fetched_at_ms: now_ms,
            list: list.clone(),
            failed_at_ms: (list.is_some() && !is_complete).then_some(now_ms),
        });
        drop(state);
        if let (Some(list), Some(path), true) = (&list, &self.parts.last_scan_path, is_complete) {
            let record = json!({ "cliPath": cli_path, "fetchedAtMs": now_ms, "scan": list });
            let (disk, path) = (Arc::clone(&self.machine.disk), path.clone());
            // Without the file the next start of the app searches again.
            let write = move || disk.write(&path, js::stringify(&record).as_bytes());
            tokio::task::spawn_blocking(write);
        }
        list
    }

    fn scratch_directory(&self) -> String {
        let parts = [
            self.machine.temp_directory.as_str(),
            "kangentic-model-probe",
        ];
        self.machine.platform.join(&parts)
    }

    /// Makes the folder Claude starts in, and says where that Claude is.
    async fn prepare(&self, cli_path: &str) -> Result<(Option<CliTarget>, String), String> {
        let target = self
            .parts
            .targets
            .resolve_cli_target(Some(cli_path), true)
            .await;
        let target = target.map_err(|error| describe_error(&error))?;
        let folder = self.scratch_directory();
        let (disk, path) = (Arc::clone(&self.machine.disk), folder.clone());
        let made = blocking(move || disk.create_directories(&path)).await;
        made.map_err(|error| {
            let text = node_message(error, &format!("mkdir '{folder}'"));
            let code = text.split(':').next().unwrap_or_default();
            describe_named(&format!("Error({code})"), &text)
        })?;
        Ok((target, folder))
    }

    /// `discoverModelScan(cliPath)`: asks Claude, and reads the picker when it does not answer.
    async fn discover(&self, cli_path: &str) -> Option<ProbeOutcome> {
        if !self.parts.versions.takes_safe_mode(cli_path) {
            let headline =
                format!("not run: {SAFE_MODE_FLAG} needs Claude Code {SAFE_MODE_SINCE} or later");
            write_log(&headline, None);
            return None;
        }
        let started_at = Instant::now();
        let ProbeTimings {
            handshake_timeout,
            handshake_exit_grace,
            ..
        } = self.parts.timings;
        let asked = async {
            let (target, folder) = self.prepare(cli_path).await?;
            let list = read_claude_model_list(
                &self.parts.runs,
                cli_path,
                target.as_ref(),
                &folder,
                handshake_timeout,
                handshake_exit_grace,
            );
            list.await.map_err(|error| match &error {
                ModelListError::Failed(NodeError {
                    code: Some(code), ..
                }) => describe_named(&format!("Error({code})"), &error),
                _ => describe_error(&error),
            })
        };
        match asked.await {
            Ok(list) => Some(ProbeOutcome {
                list,
                complete: true,
            }),
            Err(why) => {
                let ms = started_at.elapsed().as_millis();
                let headline =
                    format!("handshake failed after {ms} ms ({why}), reading the /model picker");
                write_log(&headline, None);
                self.read_picker(cli_path).await
            }
        }
    }

    /// `runModelPickerProbe(cliPath)`: opens a Claude, and reads its picker.
    async fn read_picker(&self, cli_path: &str) -> Option<ProbeOutcome> {
        let started_at = Instant::now();
        let failed = |stage: &str, why: &str| {
            log_stop(stage, started_at, why, None);
            None
        };
        let prepared = async {
            let (target, folder) = self.prepare(cli_path).await?;
            let place = target.as_ref().map(CliTarget::place);
            let trusted = self.parts.trust.ensure_worktree_trust(&folder, place).await;
            trusted.map_err(|error| describe_error(&error))?;
            Ok::<_, String>((target, folder))
        };
        let (target, folder) = match prepared.await {
            Ok(prepared) => prepared,
            Err(why) => return failed("scratch-setup", &why),
        };
        let terminal = match self.open_claude(cli_path, target.as_ref(), folder).await {
            Ok(terminal) => terminal,
            Err(why) => return failed("spawn", &why),
        };
        let timings = self.parts.timings;
        let mut run = PickerRun {
            terminal,
            screen: VirtualScreen::new(PROBE_COLS.into(), PROBE_ROWS.into()),
            exit_code: None,
            is_closed: false,
            has_submitted: false,
            started_at,
            deadline: Instant::now() + timings.overall_timeout,
            timings,
        };
        let outcome = run.read().await;
        let outcome = match outcome {
            Ok(outcome) => Some(outcome),
            Err(stop) => {
                log_stop(stop.stage, started_at, &stop.why, Some(&run.screen.text()));
                None
            }
        };
        run.close();
        outcome
    }

    async fn open_claude(
        &self,
        cli_path: &str,
        target: Option<&CliTarget>,
        folder: String,
    ) -> Result<OffMainPty, String> {
        let own = [(CLASSIC_RENDERER, "1"), ("TERM", PROBE_TERM)];
        let mut environment = (self.machine.environment)();
        for (name, value) in own {
            environment.insert(name.to_owned(), value.to_owned());
        }
        let safe_mode = SAFE_MODE_FLAG.to_owned();
        let (file, arguments) = match target {
            Some(target) => {
                let own = own.map(|(name, value)| (name.to_owned(), Some(value.to_owned())));
                let variables = RunVariables::from_iter(own);
                let targets = &self.parts.targets;
                let invocation =
                    targets.cli_invocation_for_target(target, &[safe_mode], &variables);
                let invocation = invocation.map_err(|error| describe_error(&error))?;
                environment.extend(invocation.env);
                (invocation.file, invocation.args)
            }
            None if self.machine.platform.is_windows() => (
                "cmd.exe".to_owned(),
                vec!["/c".to_owned(), cli_path.to_owned(), safe_mode],
            ),
            None => (cli_path.to_owned(), vec![safe_mode]),
        };
        let options = OffMainPtyOptions {
            name: PROBE_TERM.to_owned(),
            cols: PROBE_COLS,
            rows: PROBE_ROWS,
            cwd: folder,
            env: environment,
        };
        let arguments = PtyArguments::List(arguments);
        let open_here = &self.parts.open_pty_here;
        let opened = self
            .parts
            .off_main
            .spawn_off_main_pty(&file, &arguments, &options, open_here);
        opened.await.map_err(|error| describe_error(&error))
    }
}

fn log_stop(stage: &str, started_at: Instant, why: &str, screen_text: Option<&str>) {
    let ms = started_at.elapsed().as_millis();
    write_log(
        &format!("failed at {stage} after {ms} ms ({why})"),
        screen_text,
    );
}

/// Where the reading of the picker stopped, and why.
struct Stop {
    stage: &'static str,
    why: String,
}

impl Stop {
    fn new(stage: &'static str, why: impl Into<String>) -> Self {
        Self {
            stage,
            why: why.into(),
        }
    }
}

/// How a wait for something on the screen ended without it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Missed {
    TrustDialog,
    SelectDialog,
    Exited,
    TimedOut,
}

/// A Claude in a terminal nobody sees.
struct PickerRun {
    terminal: OffMainPty,
    screen: VirtualScreen,
    exit_code: Option<i64>,
    /// Nothing more comes from the terminal.
    is_closed: bool,
    /// `/model` was sent, and no question took its place. Only then Claude is in a state to be told `/exit`.
    has_submitted: bool,
    started_at: Instant,
    deadline: Instant,
    timings: ProbeTimings,
}

impl PickerRun {
    fn take(&mut self, event: Option<PtyEvent>) {
        match event {
            Some(PtyEvent::Data(data)) => self.screen.write(&data),
            Some(PtyEvent::Exit { exit_code, .. }) => self.exit_code = Some(exit_code),
            None => self.is_closed = true,
        }
    }

    /// Lets time pass, while the screen goes on.
    async fn delay(&mut self, duration: Duration) {
        let end = tokio::time::sleep(duration);
        tokio::pin!(end);
        loop {
            // The time comes first, or a terminal that never pauses would hold it back.
            let event = tokio::select! {
                biased;
                () = &mut end => break,
                event = self.terminal.events.recv(), if !self.is_closed => event,
            };
            self.take(event);
        }
        for _ in 0..self.terminal.events.len() {
            if let Ok(event) = self.terminal.events.try_recv() {
                self.take(Some(event));
            }
        }
    }

    fn write(&self, keys: &str) {
        self.terminal.handle.write(keys);
    }

    async fn wait_for(
        &mut self,
        guards_dialogs: bool,
        is_ready: impl Fn(&str) -> bool,
    ) -> Result<(), Missed> {
        while Instant::now() < self.deadline {
            let frame = self.screen.text();
            if frame.contains("trust this folder") {
                return Err(Missed::TrustDialog);
            }
            if guards_dialogs && is_select_dialog_showing(&frame) {
                return Err(Missed::SelectDialog);
            }
            if is_ready(&frame) {
                return Ok(());
            }
            if self.exit_code.is_some() {
                return Err(Missed::Exited);
            }
            self.delay(self.timings.poll_interval).await;
        }
        Err(Missed::TimedOut)
    }

    fn stop_of(&self, missed: Missed, stage: &'static str, at_dialog: &str) -> Stop {
        match missed {
            Missed::TrustDialog => Stop::new("trust-dialog", at_dialog),
            Missed::SelectDialog => Stop::new("select-dialog", at_dialog),
            Missed::Exited => {
                let code = self.exit_code.unwrap_or_default();
                Stop::new(stage, format!("cli exited with code {code}"))
            }
            Missed::TimedOut => Stop::new(stage, "timed out"),
        }
    }

    /// The screen once it stays the same, or `None` when it never does.
    async fn stable_frame(&mut self, interval: Duration) -> Option<String> {
        let mut previous = String::new();
        while Instant::now() < self.deadline {
            let current = self.screen.text();
            if current == previous {
                return Some(current);
            }
            previous = current;
            self.delay(interval).await;
        }
        None
    }

    async fn read(&mut self) -> Result<ProbeOutcome, Stop> {
        pattern!(MODEL_COMMAND_ECHO, r"^(?:│ ?)?❯\s*\/model\b", "u");
        let has_prompt = |frame: &str| input_box_prompt_line(frame).is_some();
        let prompt = self.wait_for(true, has_prompt).await;
        prompt.map_err(|missed| self.stop_of(missed, "no-prompt", "no keys sent"))?;
        self.delay(self.timings.type_delay).await;
        self.write("/model");
        self.delay(self.timings.type_delay).await;

        let is_typed = |frame: &str| {
            input_box_prompt_line(frame).is_some_and(|line| MODEL_COMMAND_ECHO.is_match(line))
        };
        let typed = self.wait_for(true, is_typed).await;
        typed.map_err(|missed| self.stop_of(missed, "input-not-echoed", "before Enter"))?;
        self.has_submitted = true;
        self.write("\r");

        let picker = self
            .wait_for(false, |frame| frame.contains(PICKER_TITLE))
            .await;
        if let Err(missed) = picker {
            if missed == Missed::TrustDialog || is_select_dialog_showing(&self.screen.text()) {
                self.has_submitted = false;
            }
            return Err(self.stop_of(missed, "picker-not-rendered", "after Enter"));
        }
        let frame = self.stable_frame(self.timings.settle_interval).await;
        let mut latest = frame.ok_or_else(|| Stop::new("frame-not-settled", "timed out"))?;
        let mut frames = vec![latest.clone()];
        let (mut presses, mut has_timed_out) = (0, false);
        while presses < MAX_SCROLL_PRESSES && ROWS_BELOW.is_match(&latest) {
            self.write(ARROW_DOWN);
            self.delay(self.timings.scroll_settle).await;
            let Some(frame) = self.stable_frame(self.timings.scroll_settle).await else {
                has_timed_out = true;
                break;
            };
            frames.push(frame.clone());
            latest = frame;
            presses += 1;
        }
        let list = parse_model_picker_screen(&merge_picker_frames(&frames));
        if list.models.is_empty() {
            return Err(Stop::new(
                "no-rows",
                format!("{} frames read", frames.len()),
            ));
        }
        let complete = !ROWS_BELOW.is_match(&latest);
        if !complete {
            let reason = if has_timed_out {
                "timed out".to_owned()
            } else {
                format!("{presses} presses")
            };
            let ms = self.started_at.elapsed().as_millis();
            let headline = format!(
                "returned a partial scan at scroll-incomplete after {ms} ms ({reason}, {} models)",
                list.models.len()
            );
            write_log(&headline, Some(&latest));
        }
        Ok(ProbeOutcome { list, complete })
    }

    /// Ends the Claude. One that got `/model` closes its picker and leaves by itself, so its hooks and files are whole.
    fn close(mut self) {
        if self.has_submitted {
            self.write("\u{1b}");
        }
        if !self.has_submitted || self.exit_code.is_some() {
            self.terminal.handle.kill();
            return;
        }
        tokio::spawn(async move {
            self.delay(self.timings.type_delay).await;
            self.write("/exit\r");
            let grace = self.timings.exit_grace;
            let exited = async {
                while self.exit_code.is_none() {
                    match self.terminal.events.recv().await {
                        None => std::future::pending().await,
                        event => self.take(event),
                    }
                }
            };
            if tokio::time::timeout(grace, exited).await.is_err() {
                self.terminal.handle.kill();
            }
        });
    }
}
