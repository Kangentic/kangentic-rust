//! Agents whose conversations are files in memory, in Claude's format. Each lacks something else. The same ones are in
//! `fixtures/recordings/transcripts.ts`.

use std::collections::BTreeMap;
use std::io::{self, ErrorKind};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use kangentic_agent_claude::claude::transcript::transcript_parser::{
    ClaudeTranscripts, ParseLimits,
};
use kangentic_agent_claude::{HomeDisk, Machine};
use kangentic_agent_claude_sessions::claude::queued_user_messages::read_claude_queued_user_messages;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::{AgentInfo, DetectOptions};
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::{EntryKind, FileIdentity, FileStat, Files};
use kangentic_agent_core::adapter::{
    AgentAdapter, AgentFacts, Asked, Conversation, Feature, ParsedTranscript,
    ParsedTranscriptWindow, QueuedUserMessage, SpawnCommandOptions, WindowRequest,
};
use kangentic_agent_launch::conversation::{TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_agent_launch::disk::{Disk, OpenFile};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_domain::file_call::with_text;
use kangentic_shared_types::{AgentCapabilities, Number, TranscriptPageUnavailableReason};
use serde_json::{Value, json};

use super::super::stand_in::{held, plain_facts};

/// The time the recorder gives every file.
const FILES_CHANGED_NS: i128 = 1_767_225_600_000_000_000;

/// Files in memory, the conversations among them. What it refuses has the words of the real disk.
#[derive(Default)]
pub struct Conversations {
    files: Mutex<BTreeMap<String, Vec<u8>>>,
    /// How long after the recorder's time every file was changed.
    pub changed_ns: AtomicI64,
    /// Set for a disk that refuses every new file.
    pub refuses_files: AtomicBool,
}

/// A recording names every file with `/`, a Windows one too.
fn key(path: &str) -> String {
    path.replace('\\', "/")
}

struct Opened(Vec<u8>);

impl OpenFile for Opened {
    fn size(&self) -> io::Result<u64> {
        Ok(self.0.len() as u64)
    }

    fn read_at(&self, position: u64, length: usize) -> io::Result<Vec<u8>> {
        let start = usize::try_from(position)
            .unwrap_or(usize::MAX)
            .min(self.0.len());
        let end = start.saturating_add(length).min(self.0.len());
        Ok(self.0[start..end].to_vec())
    }
}

impl Conversations {
    pub fn path(id: &str) -> String {
        format!("/s/{id}.jsonl")
    }

    pub fn put(&self, id: &str, text: &str) {
        held(&self.files).insert(Self::path(id), text.into());
    }

    pub fn put_at(&self, path: &str, text: &str) {
        held(&self.files).insert(path.to_owned(), text.into());
    }

    pub fn add(&self, id: &str, text: &str) {
        held(&self.files)
            .entry(Self::path(id))
            .or_default()
            .extend_from_slice(text.as_bytes());
    }

    /// Every file with its text.
    pub fn texts(&self) -> BTreeMap<String, String> {
        let files = held(&self.files);
        let text = |bytes: &Vec<u8>| String::from_utf8_lossy(bytes).into_owned();
        files
            .iter()
            .map(|(path, bytes)| (path.clone(), text(bytes)))
            .collect()
    }

    fn cut(&self, path: &str, left: usize) {
        if let Some(bytes) = held(&self.files).get_mut(path) {
            bytes.truncate(left);
        }
    }

    pub fn remove(&self, id: &str) {
        held(&self.files).remove(&Self::path(id));
    }
}

macro_rules! never {
    ($($name:ident($($argument:ty),*) -> $answer:ty;)+) => {
        $(fn $name(&self, $(_: $argument),*) -> $answer {
            unreachable!("a conversation is only read")
        })+
    };
}

impl Files for Conversations {
    fn stat(&self, path: &str) -> io::Result<FileStat> {
        let files = held(&self.files);
        let bytes = files.get(&key(path)).ok_or(ErrorKind::NotFound)?;
        Ok(FileStat {
            kind: EntryKind::File,
            size: bytes.len() as u64,
            modified_ns: FILES_CHANGED_NS + i128::from(self.changed_ns.load(Ordering::SeqCst)),
            inode: 1,
            owner: None,
            mode: None,
        })
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        let bytes = held(&self.files).get(&key(path)).cloned();
        bytes.ok_or_else(|| ErrorKind::NotFound.into())
    }

    fn write(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        if self.refuses_files.load(Ordering::SeqCst) {
            let text = format!("EPERM: operation not permitted, open '{path}'");
            return Err(with_text(ErrorKind::PermissionDenied.into(), text));
        }
        held(&self.files).insert(key(path), contents.to_vec());
        Ok(())
    }

    fn create_directories(&self, path: &str) -> io::Result<()> {
        if held(&self.files).contains_key(&key(path)) {
            let text = format!("EEXIST: file already exists, mkdir '{path}'");
            return Err(with_text(ErrorKind::AlreadyExists.into(), text));
        }
        Ok(())
    }

    fn remove_tree(&self, path: &str) -> io::Result<()> {
        let inside = format!("{}/", key(path));
        held(&self.files).retain(|file, _| !file.starts_with(&inside));
        Ok(())
    }

    /// Only a folder with a file in it is there.
    fn create_temp_directory(&self, prefix: &str) -> io::Result<String> {
        let name = key(prefix);
        let parent = &name[..=name.rfind('/').unwrap_or_default()];
        let is_there = held(&self.files)
            .keys()
            .any(|file| file.starts_with(parent));
        if is_there {
            Ok(format!("{prefix}000001"))
        } else {
            let text = format!("ENOENT: no such file or directory, mkdtemp '{prefix}XXXXXX'");
            Err(with_text(ErrorKind::NotFound.into(), text))
        }
    }

    never! {
        link_stat(&str) -> io::Result<FileStat>;
        real_path(&str) -> io::Result<String>;
        identity(&str) -> io::Result<FileIdentity>;
        is_executable(&str) -> bool;
        read_start(&str, usize) -> io::Result<Vec<u8>>;
        names_in(&str) -> io::Result<Vec<String>>;
        copy(&str, &str) -> io::Result<()>;
        rename(&str, &str) -> io::Result<()>;
        remove_file(&str) -> io::Result<()>;
        remove_directory(&str) -> io::Result<()>;
        create_private_directory(&str) -> io::Result<()>;
        make_private(&str) -> io::Result<()>;
    }
}

impl Disk for Conversations {
    fn open(&self, path: &str) -> io::Result<Box<dyn OpenFile>> {
        Ok(Box::new(Opened(self.read(path)?)))
    }

    never! {
        entries_in(&str) -> io::Result<Vec<(String, EntryKind)>>;
        append(&str, &[u8]) -> io::Result<()>;
    }
}

impl HomeDisk for Conversations {
    never! {
        copy_new(&str, &str) -> io::Result<()>;
        copy_times(&str, &str) -> io::Result<()>;
    }
}

/// What the agents share: the files, the clock, and what they were asked.
pub struct World {
    pub files: Arc<Conversations>,
    pub now_ms: AtomicI64,
    /// How long each question to an agent takes.
    pub tick_ms: AtomicI64,
    /// The most one page has.
    pub page_bytes: AtomicU64,
    /// How much a file has left when the next window of it is read.
    pub shrink_to: Mutex<Option<usize>>,
    /// Set for a file whose looks at single places give nothing.
    pub fails_probes: AtomicBool,
    /// Set for a file whose pages cannot be read.
    pub fails_pages: AtomicBool,
    /// Set for an agent "shaky" that fails.
    pub fails: AtomicBool,
    /// How often an agent was asked for a whole conversation.
    pub parses: AtomicU64,
    pub asked: Mutex<Vec<Value>>,
}

impl Clock for World {
    fn now_ms(&self) -> i64 {
        self.now_ms.load(Ordering::SeqCst)
    }
}

impl World {
    pub fn new(now_ms: i64) -> Arc<Self> {
        Arc::new(Self {
            files: Arc::default(),
            now_ms: now_ms.into(),
            tick_ms: 0.into(),
            page_bytes: 900.into(),
            shrink_to: Mutex::default(),
            fails_probes: false.into(),
            fails_pages: false.into(),
            fails: false.into(),
            parses: 0.into(),
            asked: Mutex::default(),
        })
    }

    fn ask(&self, name: &str, conversation: &Conversation, rest: &[Value]) {
        let mut asked = vec![json!(name), json!(conversation.agent_session_id)];
        asked.extend_from_slice(rest);
        if let Some(place) = &conversation.place {
            asked.push(json!(if place.is_wsl() { "wsl" } else { "ssh" }));
        }
        if let Some(path) = &conversation.reported_path {
            asked.push(json!(path));
        }
        held(&self.asked).push(Value::Array(asked));
        self.now_ms
            .fetch_add(self.tick_ms.load(Ordering::SeqCst), Ordering::SeqCst);
    }
}

fn path_of(conversation: &Conversation) -> String {
    let reported = conversation.reported_path.clone();
    reported.unwrap_or_else(|| Conversations::path(&conversation.agent_session_id))
}

pub struct ScriptedAgent {
    facts: AgentFacts,
    world: Arc<World>,
    transcripts: Arc<ClaudeTranscripts>,
}

const WHOLE: &[Feature] = &[
    Feature::ParsesTranscript,
    Feature::ParsesTranscriptWindow,
    Feature::ReadsQueuedUserMessages,
    Feature::ReadsTranscriptPage,
];

/// The agents, with a parser that reads `window_bytes` at once.
pub fn agents(world: &Arc<World>, window_bytes: Option<u64>) -> Vec<Arc<ScriptedAgent>> {
    let mut limits = ParseLimits::default();
    if let Some(window_bytes) = window_bytes {
        limits.window_bytes = window_bytes;
    }
    let machine = Machine {
        disk: world.files.clone(),
        clock: world.clone(),
        platform: Platform::Linux,
        zone: jiff::tz::TimeZone::UTC,
        home: "/home/dev".to_owned(),
        temp_directory: "/tmp".to_owned(),
        environment: Arc::new(Default::default),
    };
    let transcripts = Arc::new(ClaudeTranscripts::with_limits(machine, limits));
    let agent = |name, display_name, session_type, features| {
        let facts = AgentFacts {
            display_name,
            session_type,
            features,
            transcript_has_timestamps: name != "untimed",
            ..plain_facts(name)
        };
        Arc::new(ScriptedAgent {
            facts,
            world: Arc::clone(world),
            transcripts: Arc::clone(&transcripts),
        })
    };
    let (parses, broken) = (
        &[Feature::ParsesTranscript],
        &[Feature::ParsesTranscript, Feature::ReadsTranscriptPage],
    );
    let unqueued = &[
        Feature::ParsesTranscript,
        Feature::ParsesTranscriptWindow,
        Feature::ReadsTranscriptPage,
    ];
    vec![
        agent("late", "The late", "late_agent", WHOLE),
        agent("unqueued", "The unqueued", "unqueued_agent", unqueued),
        agent("silent", "The silent", "silent_agent", WHOLE),
        agent("whole", "The whole", "whole_agent", WHOLE),
        agent("untimed", "The untimed", "untimed_agent", WHOLE),
        agent("plain", "The plain", "plain_agent", parses),
        agent("mute", "The mute", "mute_agent", &[]),
        agent("placed", "The placed", "placed_agent", parses),
        agent("broken", "The broken", "broken_agent", broken),
        agent("unplaced", "The unplaced", "unplaced_agent", broken),
        agent("shaky", "The shaky", "shaky_agent", parses),
    ]
}

impl ScriptedAgent {
    /// What the agent answers, asked for when the answer is waited for, as the original's functions are called then.
    fn answer<Answer: Send + 'static>(
        &self,
        feature: Feature,
        work: impl FnOnce(&World, &ClaudeTranscripts) -> Answer + Send + 'static,
    ) -> Option<Asked<Answer>> {
        if !self.has(feature) {
            return None;
        }
        let (world, transcripts) = (Arc::clone(&self.world), Arc::clone(&self.transcripts));
        let name = self.facts.name;
        Some(Box::pin(async move {
            let answer = work(&world, &transcripts);
            if name == "broken" || (name == "shaky" && world.fails.load(Ordering::SeqCst)) {
                return Err(Caught::named("Error", "no such format"));
            }
            Ok(answer)
        }))
    }
}

impl AgentAdapter for ScriptedAgent {
    fn facts(&self) -> &AgentFacts {
        &self.facts
    }

    fn locate_session_history_file(&self, conversation: Conversation) -> Asked<Option<String>> {
        let world = Arc::clone(&self.world);
        let is_late = self.facts.name == "late";
        Box::pin(async move {
            world.ask("locate", &conversation, &[]);
            Ok(Some(path_of(&conversation)).filter(|path| is_late || world.files.exists(path)))
        })
    }

    fn parse_transcript(&self, conversation: Conversation) -> Option<Asked<ParsedTranscript>> {
        let total_position = (self.facts.name == "placed").then_some(Number::new(77.0));
        let has_no_file = self.facts.name == "unplaced";
        self.answer(Feature::ParsesTranscript, move |world, transcripts| {
            world.ask("parse", &conversation, &[]);
            world.parses.fetch_add(1, Ordering::SeqCst);
            let path = path_of(&conversation);
            ParsedTranscript {
                entries: match world.files.exists(&path) {
                    true => transcripts.parse(&path),
                    false => Arc::default(),
                },
                source_path: Some(path).filter(|_| !has_no_file),
                total_position,
            }
        })
    }

    fn parse_transcript_window(
        &self,
        conversation: Conversation,
        mut window: WindowRequest,
    ) -> Option<Asked<ParsedTranscriptWindow>> {
        self.answer(
            Feature::ParsesTranscriptWindow,
            move |world, transcripts| {
                let (start, bytes) = (window.start_byte, window.max_bytes);
                world.ask("window", &conversation, &[json!(start), json!(bytes)]);
                let path = path_of(&conversation);
                if let Some(left) = held(&world.shrink_to).take() {
                    world.files.cut(&path, left);
                }
                let parsed = transcripts.parse_window(
                    &path,
                    start,
                    bytes,
                    &mut window.attributed_message_ids,
                );
                ParsedTranscriptWindow {
                    entries: parsed.entries,
                    source_path: Some(path),
                    next_byte_offset: parsed.next_byte_offset,
                    total_bytes: parsed.total_bytes,
                    first_byte_offset: parsed.first_byte_offset,
                    end_byte: parsed.end_byte,
                    attributed_message_ids: window.attributed_message_ids,
                }
            },
        )
    }

    fn read_queued_user_messages(
        &self,
        conversation: Conversation,
        start_byte: u64,
    ) -> Option<Asked<Option<Vec<QueuedUserMessage>>>> {
        let is_silent = self.facts.name == "silent";
        self.answer(Feature::ReadsQueuedUserMessages, move |world, _| {
            world.ask("queued", &conversation, &[json!(start_byte)]);
            if is_silent {
                return None;
            }
            let path = path_of(&conversation);
            let zone = jiff::tz::TimeZone::UTC;
            let queued =
                read_claude_queued_user_messages(&*world.files, Some(&path), start_byte, &zone)?;
            let messages = queued.into_iter().map(|queued| QueuedUserMessage {
                text: queued.text,
                ts: queued.ts,
            });
            Some(messages.collect())
        })
    }

    fn read_transcript_page(
        &self,
        conversation: Conversation,
        mut request: TranscriptPageReadRequest,
    ) -> Option<Asked<TranscriptPageRead>> {
        // The recording's agent that fails says less.
        let says_all = self.facts.name != "broken";
        self.answer(Feature::ReadsTranscriptPage, move |world, transcripts| {
            let place = match (&request.cursor, request.position) {
                (Some(cursor), _) => json!(cursor),
                (None, position) => json!(position),
            };
            let asked = [
                json!(request.direction),
                place,
                json!(request.max_bytes),
                json!(request.until_position),
                json!(request.probe),
            ];
            world.ask("page", &conversation, if says_all { &asked } else { &[] });
            request.max_bytes = request
                .max_bytes
                .min(world.page_bytes.load(Ordering::SeqCst));
            let fails = if request.probe {
                &world.fails_probes
            } else {
                &world.fails_pages
            };
            if fails.load(Ordering::SeqCst) {
                return TranscriptPageRead::Unavailable(
                    TranscriptPageUnavailableReason::ReadFailed,
                );
            }
            transcripts.read_page(&path_of(&conversation), &request)
        })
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
