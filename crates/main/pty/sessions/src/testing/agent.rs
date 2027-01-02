//! An agent that finds in its output what the recording says it does.

use std::cell::RefCell;
use std::collections::{BTreeSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{ActivitySource, SessionParser, Timers};
use kangentic_agent_common::files::Files;
use kangentic_agent_launch::conversation::session_start_of_line;
use kangentic_agent_launch::hooks::HookNodeState;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_error_reporting::user_configuration_error::{UserSetupFailure, UserSetupMatch};
use kangentic_pty_lifecycle::Platform;
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_pty_lifecycle::lifecycle::session_id_manager::SessionIdStrategy;
use kangentic_pty_lifecycle::readers::session_history_reader::{
    HistoryLookup, HistoryParser, HistoryRead, SessionHistoryHook,
};
use kangentic_pty_lifecycle::readers::status_file_reader::StatusFileHook;
use kangentic_pty_lifecycle::spawn::typed_launch::TypedLaunchRoute;
use kangentic_shared_types::{
    AgentStartupScreen, Number, SessionEvent, SessionIdHookLoadEvidence, SessionIdLoginEvidence,
    SessionIdStoreEvidence, SessionStartReport, SessionUsage, SessionUsagePatch,
    StartupScreenFacts, StoredCliTarget,
};
use regex::Regex;
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use super::disk::MemoryDisk;
use super::outside::after;
use super::{FakeMain, StoryLog};
use crate::agent::{
    BackgroundMove, Conversation, HookLoadQuery, LoginQuery, LongPaste, Look, ReadScreen,
    SessionAgent, StoreQuery,
};

/// Answers that every clone of an agent takes from.
type SharedAnswers = Rc<RefCell<VecDeque<bool>>>;

/// `Agent` of the recordings.
#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FakeAgent {
    setup: Option<RecordedSetup>,
    missing: Option<String>,
    screen: Option<AgentStartupScreen>,
    waits: bool,
    records_turns: bool,
    name: Option<String>,
    activity: Option<String>,
    reports_start: bool,
    graceful: bool,
    hooks_run_node: bool,
    releases: bool,
    pause_loses: bool,
    usage: Option<SessionUsagePatch>,
    end_keys: String,
    holding: Option<String>,
    approves: Option<String>,
    queues: bool,
    long_paste: Option<(usize, String)>,
    shell_file: Option<String>,
    ended: Vec<String>,
    /// An agent without them has no such question in the recordings.
    rejected: Option<Vec<String>>,
    reads: bool,
    /// The clone of each start takes the next answer.
    #[serde(deserialize_with = "shared")]
    moves: Option<SharedAnswers>,
    history: Option<String>,
    history_is_part: bool,
    gives_id: Option<String>,
    id_pattern: Option<String>,
    id_at_first_prompt: bool,
    store: Option<SessionIdStoreEvidence>,
    login: Option<SessionIdLoginEvidence>,
    hook_load: Option<SessionIdHookLoadEvidence>,
    /// Where a story of the manager notes what the agent is asked.
    #[serde(skip)]
    log: Option<StoryLog>,
    /// Where its own files are.
    #[serde(skip)]
    disk: Arc<MemoryDisk>,
    #[serde(skip)]
    timers: Option<Rc<Timers>>,
}

impl FakeAgent {
    pub fn in_story(mut self, main: &FakeMain, disk: &Arc<MemoryDisk>) -> Self {
        self.log = Some(main.log.clone());
        self.timers = Some(main.timers.clone());
        self.disk = disk.clone();
        self
    }

    fn note(&self, entry: serde_json::Value) {
        if let Some(log) = &self.log {
            log.note(entry);
        }
    }
}

fn shared<'de, D: Deserializer<'de>>(value: D) -> Result<Option<SharedAnswers>, D::Error> {
    let answers = Option::<VecDeque<bool>>::deserialize(value)?;
    Ok(answers.map(|answers| Rc::new(RefCell::new(answers))))
}

/// How long the agent looks for its history file.
const LOOK_ON_DISK_MS: u64 = 5;

/// How the agent's activity and its hooks are read.
struct FakeParser(Option<ActivitySource>, FakeAgent);

/// What stands for a text of the agent: the JSON of what it says.
fn read_as<T: serde::de::DeserializeOwned>(text: &str) -> T {
    serde_json::from_str(text).unwrap()
}

impl StatusFileHook for FakeAgent {
    fn parse_status(&self, raw: &str) -> Result<Option<SessionUsage>, Caught> {
        Ok((!raw.is_empty()).then(|| read_as(raw)))
    }

    fn parse_event(&self, line: &str) -> Result<Option<SessionEvent>, Caught> {
        let mut event: serde_json::Map<String, Value> = read_as(line);
        event.shift_remove("hookContext");
        Ok(Some(serde_json::from_value(Value::Object(event)).unwrap()))
    }
}

impl SessionHistoryHook for FakeAgent {
    fn locate(
        &self,
        lookup: HistoryLookup,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Caught>> {
        self.note(json!(["agent", "locates", {
            "agentSessionId": lookup.agent_session_id, "cwd": lookup.cwd, "cliTarget": lookup.cli_target,
        }]));
        let there = self
            .history
            .clone()
            .filter(|file| self.disk.stat(file).is_ok());
        after(self.timers.as_ref().unwrap(), LOOK_ON_DISK_MS, Ok(there))
    }

    fn parser(&self, reports_background_commands: bool) -> HistoryParser {
        self.note(
            json!(["agent", "reads history", { "reportsBackgroundCommands": reports_background_commands }]),
        );
        let this = self.clone();
        Box::new(move |content, read| {
            let mode = match read {
                HistoryRead::Full => "full",
                HistoryRead::Append => "append",
            };
            this.note(json!(["agent", "history", mode]));
            serde_json::from_str(content).map_err(|_| Caught::named("SyntaxError", "no JSON"))
        })
    }

    fn is_full_rewrite(&self) -> bool {
        false
    }
}

impl SessionParser for FakeParser {
    fn session_id_from_hook(&self, hook_context: &str) -> Option<String> {
        let id = &read_as::<Value>(hook_context)["agentSessionId"];
        id.as_str()
            .filter(|_| self.1.reads_hook())
            .map(str::to_owned)
    }

    fn follows_session_start_moves(&self) -> bool {
        false
    }

    fn reads_session_start_hooks(&self) -> bool {
        self.1.reads && self.1.moves.is_some()
    }

    fn session_start_of_line(&self, line: &str) -> Option<SessionStartReport> {
        session_start_of_line(line, |context| Some(read_as(context)))
    }

    fn confirms_background_moves(&self) -> bool {
        self.reads_session_start_hooks()
    }

    fn activity_source(&self) -> Option<ActivitySource> {
        self.0
    }

    fn idle_prompt_ends_open_turn(&self) -> bool {
        false
    }
}

impl SessionIdStrategy for FakeAgent {
    fn reads_hook(&self) -> bool {
        self.gives_id.as_deref() == Some("hook")
    }

    fn reads_output(&self) -> bool {
        self.gives_id.as_deref() == Some("output")
    }

    fn find_in_output(&self, text: &str) -> Option<String> {
        let id = self.id_pattern.as_deref().unwrap_or(r"\S+");
        let pattern = Regex::new(&format!("session id: ({id})")).unwrap();
        let found = pattern.captures(text)?;
        Some(found[1].to_owned())
    }

    fn conversation_starts_at_first_prompt(&self) -> bool {
        self.id_at_first_prompt
    }
}

#[derive(Debug, Clone, Deserialize)]
struct RecordedSetup {
    failure: String,
    line: String,
}

impl AgentParser for FakeAgent {
    fn name(&self) -> Option<String> {
        Some(self.name.clone().unwrap_or_else(|| "claude".to_owned()))
    }

    fn session_parser(&self) -> Option<Rc<dyn SessionParser>> {
        let source = self.activity.as_deref().map(|activity| match activity {
            "hooks" => ActivitySource::Hooks,
            "pty" => ActivitySource::Pty,
            _ => ActivitySource::HooksAndPty,
        });
        Some(Rc::new(FakeParser(source, self.clone())))
    }

    fn status_file(&self) -> Option<Rc<dyn StatusFileHook>> {
        self.reads.then(|| Rc::new(self.clone()) as _)
    }

    fn session_history(&self) -> Option<Rc<dyn SessionHistoryHook>> {
        self.history.as_ref().map(|_| Rc::new(self.clone()) as _)
    }

    fn session_id(&self) -> Option<&dyn SessionIdStrategy> {
        Some(self)
    }

    fn console_close_is_graceful(&self, _platform: Platform) -> bool {
        self.graceful
    }

    fn hooks_run_node(&self) -> bool {
        self.hooks_run_node
    }

    fn remove_hooks(&self, directory: &str, session_id: &str) -> Result<(), Caught> {
        if self.releases {
            self.note(json!(["agent", "removeHooks", directory, session_id]));
        }
        Ok(())
    }

    fn pause_loses_conversation(&self) -> bool {
        self.pause_loses
    }

    fn reports_background_commands(&self) -> bool {
        self.shell_file.is_some()
    }

    fn reports_agent_start(&self) -> bool {
        self.reports_start
    }
}

impl SessionAgent for FakeAgent {
    fn identify_user_setup_failure(&self, _: &str) -> Option<UserSetupMatch> {
        let setup = self.setup.as_ref()?;
        let failures = [
            UserSetupFailure::LoginRequired,
            UserSetupFailure::BadConfiguration,
        ];
        Some(UserSetupMatch {
            failure: failures
                .into_iter()
                .find(|failure| failure.as_str() == setup.failure)
                .unwrap(),
            line: setup.line.clone(),
        })
    }

    fn names_missing_conversation(&self, _: &str, agent_session_id: &str) -> bool {
        self.missing.as_deref() == Some(agent_session_id)
    }

    fn names_startup_screen(&self, _: &str) -> Option<AgentStartupScreen> {
        self.screen
    }

    fn startup_screen_waits_on_user(&self, _: AgentStartupScreen, _: &StartupScreenFacts) -> bool {
        self.waits
    }

    fn records_every_turn(&self, _: Option<&str>) -> bool {
        self.records_turns
    }

    fn session_id_store(&self) -> Option<Look<StoreQuery, SessionIdStoreEvidence>> {
        let (evidence, this) = (self.store?, self.clone());
        Some(Rc::new(move |query| {
            let claimed: BTreeSet<_> = query.claimed_session_ids.iter().collect();
            this.note(json!(["agent", "store", {
                "cwd": query.cwd, "cliTarget": query.cli_target, "spawnedAt": query.spawned_at.map(Number::new),
                "claimedSessionIds": claimed,
            }]));
            Box::pin(std::future::ready(evidence))
        }))
    }

    fn session_id_login(&self) -> Option<Look<LoginQuery, SessionIdLoginEvidence>> {
        let (evidence, this) = (self.login?, self.clone());
        Some(Rc::new(move |query| {
            this.note(json!(["agent", "login", {
                "cliPath": query.cli_path, "cliTarget": query.cli_target, "accountHome": query.account_home,
            }]));
            Box::pin(std::future::ready(evidence))
        }))
    }

    fn session_id_hook_load(&self) -> Option<Look<HookLoadQuery, SessionIdHookLoadEvidence>> {
        let (evidence, this) = (self.hook_load?, self.clone());
        Some(Rc::new(move |query| {
            this.note(json!(["agent", "hookLoad", {
                "cwd": query.cwd, "eventsOutputPath": query.events_output_path, "cliTarget": query.cli_target,
                "spawnedAt": query.spawned_at.map(Number::new), "phase": query.phase,
            }]));
            Box::pin(std::future::ready(evidence))
        }))
    }

    fn history_suppresses_output_guess(&self) -> bool {
        !self.history_is_part
    }

    fn confirm_background_move(
        &self,
        moved: BackgroundMove,
    ) -> Option<LocalBoxFuture<'static, bool>> {
        let answers = self.moves.as_ref().filter(|_| self.reads)?;
        self.note(json!(["agent", "moved", {
            "cwd": moved.cwd,
            "fromAgentSessionId": moved.from_agent_session_id,
            "toAgentSessionId": moved.to_agent_session_id,
            "cliTarget": moved.cli_target,
            "transcriptPath": moved.transcript_path,
        }]));
        let mut answers = answers.borrow_mut();
        let answer = if answers.len() > 1 {
            answers.pop_front()
        } else {
            answers.front().copied()
        };
        Some(std::future::ready(answer.unwrap()).boxed_local())
    }

    fn background_shell_output_file(
        &self,
        cwd: &str,
        shell_id: &str,
        cli_target: Option<&StoredCliTarget>,
        reported_path: Option<&str>,
    ) -> Option<PathBuf> {
        let file = self.shell_file.as_ref()?;
        self.note(json!(["agent", "outputFile", {
            "cwd": cwd, "shellId": shell_id, "cliTarget": cli_target, "reportedPath": reported_path,
        }]));
        Some(file.into())
    }

    fn terminated_shells(
        &self,
        conversation: Conversation<'_>,
        shell_ids: &[String],
    ) -> Vec<String> {
        if self.shell_file.is_some() {
            self.note(json!(["agent", "endedShells", {
                "cwd": conversation.cwd,
                "agentSessionId": conversation.agent_session_id,
                "cliTarget": conversation.cli_target,
                "transcriptPath": conversation.transcript_path,
                "shellIds": shell_ids,
            }]));
        }
        self.ended.clone()
    }

    fn reports_shell_ends(&self) -> bool {
        self.shell_file.is_some()
    }

    fn rejected_prompt_tools(
        &self,
        conversation: Conversation<'_>,
        tool_ids: &[&str],
        since_ms: Number,
    ) -> Vec<String> {
        let Some(rejected) = &self.rejected else {
            return Vec::new();
        };
        self.note(json!(["agent", "rejected", {
            "cwd": conversation.cwd,
            "agentSessionId": conversation.agent_session_id,
            "cliTarget": conversation.cli_target,
            "transcriptPath": conversation.transcript_path,
            "toolIds": tool_ids,
            "sinceMs": since_ms,
        }]));
        rejected.clone()
    }

    fn paste_queues_mid_turn(&self) -> bool {
        self.queues
    }

    fn long_paste_shown_as(&self) -> Option<LongPaste> {
        let (over_characters, pattern) = self.long_paste.as_ref()?;
        Some(LongPaste {
            over_characters: *over_characters,
            pattern: Regex::new(pattern).unwrap(),
        })
    }

    fn usage_reader(&self) -> Option<ReadScreen<SessionUsagePatch>> {
        let usage = self.usage.clone()?;
        Some(Rc::new(move |_| Some(usage.clone())))
    }

    fn prompt_end_keys(&self) -> String {
        self.end_keys.clone()
    }

    fn screen_blocker(&self) -> Option<ReadScreen<String>> {
        let holding = self.holding.clone()?;
        Some(Rc::new(move |frame| {
            frame
                .contains(&holding)
                .then(|| "a dialog is open".to_owned())
        }))
    }

    fn may_approve_plan_tool(&self, tool: &str) -> bool {
        self.approves.as_deref() == Some(tool)
    }
}

/// The agent of a recorded row.
pub fn recorded<'de, D: Deserializer<'de>>(
    value: D,
) -> Result<Option<Rc<dyn SessionAgent>>, D::Error> {
    let agent = Option::<FakeAgent>::deserialize(value)?;
    Ok(agent.map(|agent| Rc::new(agent) as Rc<dyn SessionAgent>))
}

pub fn recorded_route<'de, D: Deserializer<'de>>(
    value: D,
) -> Result<Option<TypedLaunchRoute>, D::Error> {
    let word = Option::<String>::deserialize(value)?;
    let routes = [
        TypedLaunchRoute::Typed,
        TypedLaunchRoute::Launcher,
        TypedLaunchRoute::ShimDirect,
    ];
    Ok(word.map(|word| {
        routes
            .into_iter()
            .find(|route| route.as_str() == word)
            .unwrap()
    }))
}

pub fn recorded_node<'de, D: Deserializer<'de>>(
    value: D,
) -> Result<Option<HookNodeState>, D::Error> {
    let word = Option::<String>::deserialize(value)?;
    let states = [
        HookNodeState::Yes,
        HookNodeState::LoginShell,
        HookNodeState::No,
        HookNodeState::Unknown,
    ];
    Ok(word.map(|word| {
        states
            .into_iter()
            .find(|state| json!(state) == json!(word))
            .unwrap()
    }))
}
