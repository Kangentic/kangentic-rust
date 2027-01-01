//! The agents of `fixtures/record/agents.ts`: their files are in memory, and their lines are entries already.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::agent_detector::{AgentInfo, DetectOptions};
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_core::adapter::{
    AgentAdapter, AgentFacts, Asked, Conversation, Feature, ParsedSubagentUsage, ParsedTranscript,
    ParsedTranscriptWindow, PromptDelivery, QueuedUserMessage, RemoteExecution, RunTranscript,
    SpawnCommandOptions, SubagentSpawnLink, SubagentTranscriptSignature, SubagentUsageTurn,
    WindowRequest,
};
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_agent_launch::conversation::{
    CallWindow, TranscriptPage, TranscriptPageRead, TranscriptPageReadRequest,
};
use kangentic_agent_launch::hooks::FileChangeTool;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_retrieval_worker::agents::{Places, WorkerAgents};
use kangentic_retrieval_worker::archive::{ArchiveFiles, SourceStat};
use kangentic_shared_types::{
    AgentCapabilities, AgentExecutionServer, AgentRemoteExecutionInfo, Number, PermissionMode,
    RemoteServerStatus, ResolvedExecutionTarget, TranscriptPageUnavailableReason,
    TranscriptToolCounts, TranscriptUsage,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// What a file holds, and when that was written.
type FileAt = (Vec<u8>, f64);

/// Files by their path, with the time a step gives them.
#[derive(Clone, Default)]
pub struct Files(Arc<Mutex<HashMap<String, FileAt>>>);

impl Files {
    pub fn bytes(&self, path: &str) -> io::Result<Vec<u8>> {
        let files = self.0.lock().unwrap();
        let (bytes, _) = files.get(path).ok_or(io::ErrorKind::NotFound)?;
        Ok(bytes.clone())
    }

    fn put(&self, path: &str, bytes: Vec<u8>, modified_ms: f64) {
        self.0
            .lock()
            .unwrap()
            .insert(path.to_owned(), (bytes, modified_ms));
    }

    /// `world.steps` of the recordings. False for a step that is none of files.
    pub fn step(&self, step: &[Value]) -> bool {
        let text = |index: usize| step.get(index).and_then(Value::as_str);
        let modified_ms = || step[3].as_f64().unwrap();
        match (text(0), text(1)) {
            (Some("file"), Some(path)) => match text(2) {
                Some(contents) => self.put(path, contents.into(), modified_ms()),
                None => drop(self.0.lock().unwrap().remove(path)),
            },
            (Some("append"), Some(path)) => {
                let contents = [self.bytes(path).unwrap(), text(2).unwrap().into()].concat();
                self.put(path, contents, modified_ms());
            }
            _ => return false,
        }
        true
    }
}

impl ArchiveFiles for Files {
    fn stat(&self, path: &str) -> io::Result<SourceStat> {
        let files = self.0.lock().unwrap();
        let (bytes, modified_ms) = files.get(path).ok_or(io::ErrorKind::NotFound)?;
        Ok(SourceStat {
            size: bytes.len() as u64,
            modified_ms: *modified_ms,
        })
    }

    fn read_at(&self, path: &str, position: u64, length: usize) -> io::Result<Vec<u8>> {
        let start = usize::try_from(position).unwrap();
        let bytes = self.bytes(path)?;
        Ok(bytes.into_iter().skip(start).take(length).collect())
    }
}

fn line_end(bytes: &[u8], from: usize) -> Option<usize> {
    let found = bytes.get(from..)?.iter().position(|byte| *byte == b'\n')?;
    Some(from + found)
}

/// `windowOf` of the recordings.
fn window_of(
    bytes: &[u8],
    conversation_id: &str,
    window: WindowRequest,
) -> Result<ParsedTranscriptWindow, Caught> {
    let (total, mut seen) = (bytes.len(), window.attributed_message_ids);
    let start = usize::try_from(window.start_byte).unwrap();
    let stop = total.min(start + usize::try_from(window.max_bytes).unwrap());
    let mut end = bytes[..stop].iter().rposition(|byte| *byte == b'\n');
    if end.is_none_or(|end| end <= start) && stop < total {
        end = line_end(bytes, stop);
    }
    let mut entries = Vec::new();
    let mut position = if start == 0 { 0 } else { start + 1 };
    while let Some(next) = end
        .filter(|end| position < *end)
        .and_then(|_| line_end(bytes, position))
    {
        let text = String::from_utf8_lossy(&bytes[position..next]);
        if text == "THROW" {
            return Err(Caught::named("Error", "bad window"));
        }
        if !text.is_empty() {
            let mut entry: Value = serde_json::from_str(&text).unwrap();
            let members = entry.as_object_mut().unwrap();
            if let Some(Value::String(message)) = members.shift_remove("message")
                && !seen.insert(message)
            {
                members.shift_remove("usage");
            }
            members.insert(
                "origin".to_owned(),
                json!({ "conversationId": conversation_id, "position": position }),
            );
            entries.push(serde_json::from_value(entry).unwrap());
        }
        position = next + 1;
    }
    let is_at_end = stop == total && !conversation_id.starts_with("stuck");
    let next = end.filter(|_| !is_at_end).unwrap_or(total);
    Ok(ParsedTranscriptWindow {
        entries,
        next_byte_offset: next as u64,
        total_bytes: total as u64,
        attributed_message_ids: seen,
        ..ParsedTranscriptWindow::default()
    })
}

fn whole(bytes: &[u8]) -> WindowRequest {
    WindowRequest {
        start_byte: 0,
        max_bytes: bytes.len() as u64,
        attributed_message_ids: HashSet::<String>::new().into_iter().collect(),
    }
}

fn kind_of(place: Option<&CliPlace>) -> Option<&'static str> {
    place.map(|place| if place.is_wsl() { "wsl" } else { "ssh" })
}

fn question(name: &str, conversation: &Conversation) -> Value {
    let Conversation {
        agent_session_id,
        place,
        reported_path,
        ..
    } = conversation;
    json!([
        name,
        agent_session_id,
        kind_of(place.as_ref()),
        reported_path
    ])
}

fn path_of(conversation: &Conversation) -> String {
    let reported = conversation
        .reported_path
        .clone()
        .filter(|path| !path.is_empty());
    reported.unwrap_or_else(|| format!("/t/{}.jsonl", conversation.agent_session_id))
}

type Heard = Rc<dyn Fn(&str)>;

thread_local! {
    /// Told the name of each question, so that a test can do something at that moment.
    static HEARD: RefCell<Option<Heard>> = const { RefCell::new(None) };
}

pub fn on_asked(heard: impl Fn(&str) + 'static) {
    HEARD.set(Some(Rc::new(heard)));
}

pub fn happened(what: &str) {
    let heard = HEARD.with_borrow(Clone::clone);
    if let Some(heard) = heard {
        heard(what);
    }
}

/// What the agents share.
#[derive(Clone, Default)]
pub struct World {
    pub files: Files,
    asked: Arc<Mutex<Vec<Value>>>,
}

impl World {
    pub fn ask(&self, question: Value) {
        let name = question[0].as_str().unwrap().to_owned();
        self.asked.lock().unwrap().push(question);
        happened(&name);
    }

    /// What was asked since the last call.
    pub fn take_asked(&self) -> Vec<Value> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }

    pub fn agents(&self) -> WorkerAgents {
        let mut registry = AgentRegistry::default();
        for facts in agent_facts() {
            registry.register(Arc::new(ScriptedAgent {
                facts,
                world: self.clone(),
                servers: AtomicUsize::new(0),
            }));
        }
        WorkerAgents {
            registry: Arc::new(registry),
            places: Arc::new(self.clone()),
        }
    }
}

impl Places for World {
    fn may_read<'a>(
        &'a self,
        place: Option<&'a CliPlace>,
    ) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
        Box::pin(async move {
            self.ask(json!(["place", kind_of(place)]));
            !matches!(place, Some(CliPlace::Wsl(place)) if place.distro == "Stopped")
        })
    }
}

/// The facts of an agent that declares nothing it can leave out.
fn plain_facts(
    name: &'static str,
    display_name: &'static str,
    session_type: &'static str,
) -> AgentFacts {
    AgentFacts {
        name,
        display_name,
        session_type,
        process_names: &[],
        resume_prompt_delivery: PromptDelivery::CommandLine,
        fresh_prompt_delivery: None,
        permissions: Vec::new(),
        default_permission: PermissionMode::Default,
        remote_cli_name: None,
        remote_files: None,
        kangentic_mcp: None,
        design_model: None,
        design_effort: None,
        exit_sequence: Vec::new(),
        prompt_end_keys: None,
        hung_turn: None,
        background_commands: None,
        transcript_has_timestamps: true,
        subagent_spawn_tools: &[],
        file_change_tools: Vec::new(),
        can_verify_slash_submission: None,
        can_escalate_on_verification_failure: None,
        requires_agent_session_id_for_verification: None,
        pasted_image_native_extensions: &[],
        pasted_image_reference_template: None,
        answer_capabilities: None,
        reports_turn_end: false,
        features: &[],
    }
}

fn agent_facts() -> [AgentFacts; 3] {
    [
        AgentFacts {
            subagent_spawn_tools: &["Task", "Agent"],
            features: &[
                Feature::ParsesTranscript,
                Feature::ParsesTranscriptWindow,
                Feature::StatsSubagentTranscripts,
                Feature::ParsesSubagentUsage,
                Feature::ReadsQueuedUserMessages,
                Feature::TranscriptUsage,
                Feature::TranscriptToolCounts,
                Feature::TranscriptToolResultTokens,
                Feature::TranscriptToolResultsWritten,
            ],
            file_change_tools: vec![FileChangeTool {
                tool: "Edit".to_owned(),
                path_field: "file_path".to_owned(),
            }],
            ..plain_facts("claude", "Claude Code", "claude_agent")
        },
        AgentFacts {
            features: &[Feature::ParsesTranscript, Feature::ReadsTranscriptPage],
            ..plain_facts("whole", "The whole", "whole_agent")
        },
        plain_facts("aider", "Aider", "aider"),
    ]
}

struct ScriptedAgent {
    facts: AgentFacts,
    world: World,
    servers: AtomicUsize,
}

/// It says so when it knows servers, and when it knows none any more.
impl RemoteExecution for ScriptedAgent {
    fn adopt_targets(&self, targets: Vec<(String, ResolvedExecutionTarget)>) {
        if self.servers.swap(targets.len(), Ordering::Relaxed) + targets.len() > 0 {
            self.world.ask(json!(["servers", targets]));
        }
    }

    fn info(&self) -> AgentRemoteExecutionInfo {
        unreachable!("no setting is shown")
    }

    fn probe_server(&self, _server: AgentExecutionServer) -> Asked<RemoteServerStatus> {
        unreachable!("no server is asked")
    }

    fn known_targets(&self) -> Vec<(String, ResolvedExecutionTarget)> {
        unreachable!("the app knows them")
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Subagents {
    complete: bool,
    turns: Vec<Value>,
    #[serde(default)]
    spawn_links: Vec<Value>,
}

fn member<T: DeserializeOwned>(object: &Value, name: &str) -> T {
    serde_json::from_value(object[name].clone()).unwrap()
}

fn subagents_of(contents: &[u8]) -> Result<ParsedSubagentUsage, Caught> {
    if contents == b"THROW" {
        return Err(Caught::named("Error", "bad subagents"));
    }
    let read: Subagents = serde_json::from_slice(contents).unwrap();
    let turn = |turn: &Value| SubagentUsageTurn {
        turn_uuid: member(turn, "turnUuid"),
        subagent_id: member(turn, "subagentId"),
        agent_type: member(turn, "agentType"),
        spawn_depth: member(turn, "spawnDepth"),
        parent_tool_use_id: member(turn, "parentToolUseId"),
        ts: member(turn, "ts"),
        model: member(turn, "model"),
        usage: member(turn, "usage"),
    };
    let link = |link: &Value| SubagentSpawnLink {
        tool_use_id: member(link, "toolUseId"),
        turn_uuid: member(link, "turnUuid"),
    };
    Ok(ParsedSubagentUsage {
        directory_present: true,
        complete: read.complete,
        source_path: String::new(),
        turns: read.turns.iter().map(turn).collect(),
        spawn_links: read.spawn_links.iter().map(link).collect(),
    })
}

impl ScriptedAgent {
    fn ask(&self, name: &str, conversation: &Conversation) {
        self.world.ask(question(name, conversation));
    }

    /// What one run used. Only the conversation `used` says so.
    fn of_run<T: Send + 'static>(
        &self,
        feature: Feature,
        name: &str,
        run: &RunTranscript,
        window: CallWindow,
        tool_use_id: Option<&str>,
        answer: T,
    ) -> Option<Asked<Option<T>>> {
        if !self.has(feature) {
            return None;
        }
        self.world.ask(json!([
            name,
            run.transcript_path,
            run.agent_session_id,
            run.cwd,
            kind_of(run.place.as_ref()),
            window.since_ms.map(Number::new),
            window.until_ms.map(Number::new),
            tool_use_id,
        ]));
        let answered = match run.agent_session_id.as_deref() {
            Some("broken") => Err(Caught::named("Error", "no home")),
            Some("used") => Ok(Some(answer)),
            _ => Ok(None),
        };
        Some(Box::pin(std::future::ready(answered)))
    }

    fn subagent_file(&self, conversation: &Conversation) -> (String, Option<Vec<u8>>) {
        let path = format!("{}.subagents", path_of(conversation));
        let contents = self.world.files.bytes(&path).ok();
        (path, contents)
    }
}

impl AgentAdapter for ScriptedAgent {
    fn facts(&self) -> &AgentFacts {
        &self.facts
    }

    fn remote_execution(&self) -> Option<&dyn RemoteExecution> {
        (self.facts.name == "whole").then_some(self)
    }

    fn locate_session_history_file(&self, conversation: Conversation) -> Asked<Option<String>> {
        let Conversation {
            agent_session_id: id,
            cwd,
            place,
            reported_path,
        } = &conversation;
        self.world.ask(json!([
            "locate",
            id,
            cwd,
            kind_of(place.as_ref()),
            reported_path
        ]));
        let is_there = id == "vanished" || self.world.files.bytes(&path_of(&conversation)).is_ok();
        let located = match id.as_str() {
            "broken" => Err(Caught::named("Error", "no home")),
            "blank" => Ok(Some(String::new())),
            "moved" => Ok(Some("/t/moved-from.jsonl".to_owned())),
            _ => Ok(Some(path_of(&conversation)).filter(|_| is_there || reported_path.is_some())),
        };
        Box::pin(std::future::ready(located))
    }

    fn parse_transcript(&self, conversation: Conversation) -> Option<Asked<ParsedTranscript>> {
        if !self.has(Feature::ParsesTranscript) {
            return None;
        }
        // What asks may have the answer already, and then never waits for this one.
        let world = self.world.clone();
        Some(Box::pin(async move {
            world.ask(question("parse", &conversation));
            let path = path_of(&conversation);
            let Ok(bytes) = world.files.bytes(&path) else {
                return Ok(ParsedTranscript::default());
            };
            let window = window_of(&bytes, &conversation.agent_session_id, whole(&bytes))?;
            Ok(ParsedTranscript {
                entries: Arc::new(window.entries),
                source_path: Some(path),
                ..ParsedTranscript::default()
            })
        }))
    }

    fn parse_transcript_window(
        &self,
        conversation: Conversation,
        window: WindowRequest,
    ) -> Option<Asked<ParsedTranscriptWindow>> {
        if !self.has(Feature::ParsesTranscriptWindow) {
            return None;
        }
        let id = &conversation.agent_session_id;
        let seen = &window.attributed_message_ids;
        self.world.ask(json!([
            "window",
            id,
            window.start_byte,
            window.max_bytes,
            seen
        ]));
        let path = path_of(&conversation);
        let parsed = match self.world.files.bytes(&path) {
            Ok(bytes) => window_of(&bytes, id, window).map(|parsed| ParsedTranscriptWindow {
                source_path: Some(path),
                ..parsed
            }),
            Err(_) => Ok(ParsedTranscriptWindow::default()),
        };
        Some(Box::pin(std::future::ready(parsed)))
    }

    fn read_queued_user_messages(
        &self,
        conversation: Conversation,
        start_byte: u64,
    ) -> Option<Asked<Option<Vec<QueuedUserMessage>>>> {
        if !self.has(Feature::ReadsQueuedUserMessages) {
            return None;
        }
        self.world.ask(json!([
            "queued",
            conversation.agent_session_id,
            start_byte,
            kind_of(conversation.place.as_ref()),
            conversation.reported_path
        ]));
        let path = format!("{}.queued", path_of(&conversation));
        let held = self
            .world
            .files
            .bytes(&path)
            .unwrap_or_else(|_| b"[]".to_vec());
        let messages: Vec<Value> = serde_json::from_slice(&held).unwrap();
        let message = |message: &Value| QueuedUserMessage {
            text: member(message, "text"),
            ts: member(message, "ts"),
        };
        let messages = messages.iter().map(message).collect();
        Some(Box::pin(std::future::ready(Ok(Some(messages)))))
    }

    fn read_transcript_page(
        &self,
        conversation: Conversation,
        request: TranscriptPageReadRequest,
    ) -> Option<Asked<TranscriptPageRead>> {
        if !self.has(Feature::ReadsTranscriptPage) {
            return None;
        }
        let id = &conversation.agent_session_id;
        self.world.ask(json!([
            "page",
            id,
            request.direction,
            request.cursor,
            request.position,
            request.until_position,
            request.max_bytes,
            request.source_token,
            request.probe,
            kind_of(conversation.place.as_ref()),
            conversation.reported_path
        ]));
        let read = match self.world.files.bytes(&path_of(&conversation)) {
            Err(_) => Ok(TranscriptPageRead::Unavailable(
                TranscriptPageUnavailableReason::FileMissing,
            )),
            Ok(_) if request.source_token.is_some_and(|token| token != "whole:1") => {
                Ok(TranscriptPageRead::Reset)
            }
            Ok(bytes) => window_of(&bytes, id, whole(&bytes)).map(|window| {
                TranscriptPageRead::Page(TranscriptPage {
                    source_token: "whole:1".to_owned(),
                    start_cursor: "start".to_owned(),
                    end_cursor: "end".to_owned(),
                    start_position: 0,
                    end_position: window.total_bytes,
                    total_position: window.total_bytes,
                    reached_start: true,
                    reached_end: true,
                    entries: window.entries,
                })
            }),
        };
        Some(Box::pin(std::future::ready(read)))
    }

    fn transcript_usage(&self, run: RunTranscript) -> Option<Asked<Option<TranscriptUsage>>> {
        let usage = json!({ "inputTokens": 3, "outputTokens": 4 });
        let usage = serde_json::from_value(usage).unwrap();
        let window = CallWindow::default();
        self.of_run(Feature::TranscriptUsage, "usage", &run, window, None, usage)
    }

    fn transcript_tool_counts(
        &self,
        run: RunTranscript,
        window: CallWindow,
    ) -> Option<Asked<Option<TranscriptToolCounts>>> {
        let counts = json!({ "toolCallCount": 1, "toolBreakdown": [] });
        let counts = serde_json::from_value(counts).unwrap();
        self.of_run(
            Feature::TranscriptToolCounts,
            "counts",
            &run,
            window,
            None,
            counts,
        )
    }

    fn transcript_tool_result_tokens(
        &self,
        run: RunTranscript,
        window: CallWindow,
    ) -> Option<Asked<Option<IndexMap<String, Number>>>> {
        let tokens = IndexMap::from([("Read".to_owned(), Number::new(12.5))]);
        self.of_run(
            Feature::TranscriptToolResultTokens,
            "tokens",
            &run,
            window,
            None,
            tokens,
        )
    }

    fn transcript_tool_results_written(
        &self,
        run: RunTranscript,
        tool_use_id: &str,
    ) -> Option<Asked<Option<bool>>> {
        self.of_run(
            Feature::TranscriptToolResultsWritten,
            "written",
            &run,
            CallWindow::default(),
            Some(tool_use_id),
            true,
        )
    }

    fn stat_subagent_transcripts(
        &self,
        conversation: &Conversation,
    ) -> Option<SubagentTranscriptSignature> {
        self.ask("stats", conversation);
        let (path, _) = self.subagent_file(conversation);
        let stat = ArchiveFiles::stat(&self.world.files, &path).ok()?;
        #[expect(clippy::cast_precision_loss, reason = "the files of a test are small")]
        let total_size = Number::new(stat.size as f64);
        Some(SubagentTranscriptSignature {
            file_count: Number::new(1.0),
            total_size,
            max_mtime_ms: Number::new(stat.modified_ms),
        })
    }

    fn parse_subagent_usage(
        &self,
        conversation: Conversation,
    ) -> Option<Asked<ParsedSubagentUsage>> {
        self.ask("subagents", &conversation);
        let (_, contents) = self.subagent_file(&conversation);
        let parsed = contents.map_or_else(
            || {
                Ok(ParsedSubagentUsage {
                    directory_present: false,
                    complete: true,
                    source_path: String::new(),
                    turns: Vec::new(),
                    spawn_links: Vec::new(),
                })
            },
            |contents| subagents_of(&contents),
        );
        Some(Box::pin(std::future::ready(parsed)))
    }

    fn detect(
        &self,
        _override_path: Option<&str>,
        _options: DetectOptions,
    ) -> Asked<Arc<AgentInfo>> {
        unreachable!("no CLI is looked for")
    }

    fn invalidate_detection_cache(&self) {}

    fn discover_capabilities(
        &self,
        _cli_path: &str,
        _force_refresh: bool,
    ) -> Asked<AgentCapabilities> {
        unreachable!("no CLI is asked")
    }

    fn ensure_trust(&self, _working_directory: &str, _place: Option<&CliPlace>) -> Asked<()> {
        unreachable!("no agent is started")
    }

    fn build_command(&self, _options: &SpawnCommandOptions) -> Result<String, Caught> {
        unreachable!("no agent is started")
    }

    fn detect_first_output(&self, _data: &str) -> bool {
        unreachable!("no terminal is read")
    }
}
