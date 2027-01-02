//! An agent that writes down what it is asked. Each question has to reach it with every part in its own place, and its
//! answer has to come back. A part that is lost or swapped resumes another conversation.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kangentic_activity_tracking::SessionParser;
use kangentic_agent_bridge::AppAgent;
use kangentic_agent_bridge::runtime::AgentRuntime;
use kangentic_agent_common::agent::cli::agent_detector::{AgentInfo, DetectOptions};
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, SshCliPlace, place_identity, place_of_record,
};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_core::adapter::{
    AgentAdapter, AgentFacts, Asked, BackgroundSession, Conversation, ConversationProof, Feature,
    GoneConversation, GoneConversationOnHost, PromptDelivery, SessionAttachRequest,
    SessionAttachment, SettingsChangeSpec, SpawnCommandOptions,
};
use kangentic_agent_launch::launch::CreateSessionRequest;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_error_reporting::user_configuration_error::{UserSetupFailure, UserSetupMatch};
use kangentic_ipc_handlers::command_terminals::TerminalAgent as _;
use kangentic_ipc_task_lifecycle::app::{BackgroundStop, ServiceAgent as _};
use kangentic_pty_lifecycle::agent_parser::AgentParser as _;
use kangentic_pty_lifecycle::lifecycle::adapter_lifecycle::SessionContext;
use kangentic_pty_lifecycle::readers::status_file_reader::StatusFileHook;
use kangentic_pty_sessions::agent as sessions;
use kangentic_pty_sessions::agent::SessionAgent as _;
use kangentic_shared_types::{
    AgentCapabilities, AgentStartupScreen, ConversationGoneRefusal, Number, PermissionMode,
    ResolvedExecutionTarget, ResumeTranscriptFacts, ResumeTranscriptFactsFolder,
    ResumeTranscriptFactsMessages, SessionEvent, SessionIdCreation, SessionIdCreationOutcome,
    SessionIdHookLoadEvidence, SessionIdHookLoadPhase, SessionIdLoginEvidence,
    SessionIdStoreEvidence, SessionStartReport, SessionUsage, SessionUsagePatch, SpawnHookTrust,
    StartupScreenFacts, StoredCliTarget,
};
use kangentic_transition_engine::agent as engine;
use kangentic_transition_engine::agent::{Agent as _, ResumePromptDelivery};
use kangentic_transition_engine::transition_engine::{FreshConversation, LaunchAgent as _};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio::task::LocalSet;

/// The questions in their order.
#[derive(Clone, Default)]
struct Heard(Arc<Mutex<Vec<Value>>>);

impl Heard {
    fn all(&self) -> MutexGuard<'_, Vec<Value>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn note(&self, question: Value) {
        self.all().push(question);
    }

    /// The questions since the last call.
    fn taken(&self) -> Vec<Value> {
        std::mem::take(&mut *self.all())
    }

    async fn wait_for_one(&self) {
        let one = async {
            while self.all().is_empty() {
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(Duration::from_secs(10), one)
            .await
            .unwrap();
    }
}

fn said<T: Send + 'static>(answer: T) -> Option<Asked<T>> {
    Some(Box::pin(std::future::ready(Ok(answer))))
}

fn at(place: Option<&CliPlace>) -> Value {
    json!(place.map(place_identity))
}

fn of(conversation: &Conversation) -> Value {
    json!([
        conversation.agent_session_id,
        conversation.cwd,
        at(conversation.place.as_ref()),
        conversation.reported_path,
    ])
}

/// An agent that has every member it is asked for here.
struct Whole {
    facts: AgentFacts,
    heard: Heard,
    /// The new conversation is made when this is told.
    made: Mutex<Option<oneshot::Receiver<()>>>,
}

fn facts(features: &'static [Feature], resume_prompt_delivery: PromptDelivery) -> AgentFacts {
    AgentFacts {
        name: "whole",
        display_name: "Whole",
        session_type: "whole_agent",
        process_names: &[],
        resume_prompt_delivery,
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
        can_verify_slash_submission: Some(false),
        can_escalate_on_verification_failure: None,
        requires_agent_session_id_for_verification: None,
        pasted_image_native_extensions: &[],
        pasted_image_reference_template: None,
        answer_capabilities: None,
        reports_turn_end: false,
        features,
    }
}

impl AgentAdapter for Whole {
    fn facts(&self) -> &AgentFacts {
        &self.facts
    }

    fn detect(&self, _: Option<&str>, _: DetectOptions) -> Asked<Arc<AgentInfo>> {
        unreachable!("no test here looks for a CLI")
    }

    fn invalidate_detection_cache(&self) {}

    fn discover_capabilities(&self, _: &str, _: bool) -> Asked<AgentCapabilities> {
        unreachable!("no test here asks for models")
    }

    fn ensure_trust(&self, _: &str, _: Option<&CliPlace>) -> Asked<()> {
        unreachable!("no test here starts an agent")
    }

    fn build_command(&self, _: &SpawnCommandOptions) -> Result<String, Caught> {
        unreachable!("no test here starts an agent")
    }

    fn detect_first_output(&self, _: &str) -> bool {
        unreachable!("the terminal host asks this")
    }

    fn create_session_id(&self, request: CreateSessionRequest) -> Option<Asked<SessionIdCreation>> {
        self.heard.note(json!([
            "create",
            request.cli_path,
            request.working_directory,
            at(request.place.as_ref()),
            request.server.as_ref().map(|(server, _)| &server.url),
            request.server.as_ref().map(|(_, launch)| json!([
                launch.prompt,
                launch.permission_mode,
                launch.non_interactive,
            ])),
        ]));
        let made = self
            .made
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()?;
        Some(Box::pin(async move {
            let _ = made.await;
            Ok(SessionIdCreation::Ok {
                agent_session_id: "made".to_owned(),
            })
        }))
    }

    fn abandon_fresh_session(&self, session_id: &str, server: &ResolvedExecutionTarget) {
        self.heard.note(json!(["abandon", session_id, server.url]));
    }

    fn identify_user_setup_failure(&self, final_output: &str) -> Option<UserSetupMatch> {
        Some(UserSetupMatch {
            failure: UserSetupFailure::LoginRequired,
            line: format!("{final_output}!"),
        })
    }

    fn names_missing_conversation(&self, final_output: &str, agent_session_id: &str) -> bool {
        (final_output, agent_session_id) == ("output", "id")
    }

    fn names_startup_screen(&self, final_output: &str) -> Option<AgentStartupScreen> {
        (final_output == "output").then_some(AgentStartupScreen::HooksReview)
    }

    fn startup_screen_waits_on_user(
        &self,
        screen: AgentStartupScreen,
        facts: &StartupScreenFacts,
    ) -> Option<bool> {
        Some(
            screen == AgentStartupScreen::HooksReview
                && facts.hook_trust == Some(SpawnHookTrust::Stale),
        )
    }

    fn may_approve_plan_tool(&self, tool_name: &str) -> bool {
        tool_name == "plan"
    }

    fn attach_session(&self, request: SessionAttachRequest) -> Option<SessionAttachment> {
        self.heard
            .note(json!(["attach", request.session_id, request.taking_back]));
        let tells = SessionUsagePatch {
            tool_call_count: Some(Number::new(7.0)),
            ..SessionUsagePatch::default()
        };
        // Any thread may tell of usage.
        let apply_usage = Arc::clone(&request.apply_usage);
        let last = tells.clone();
        std::thread::spawn(move || apply_usage(tells));
        let apply_usage = request.apply_usage;
        Some(Box::new(NotesItsEnd {
            heard: self.heard.clone(),
            tells_once_more: Box::new(move || apply_usage(last.clone())),
        }))
    }

    fn injection_sequence(&self, change: &SettingsChangeSpec) -> Option<Vec<String>> {
        change.model.clone().map(|model| vec![model])
    }

    fn locate_session_history_file(&self, _: Conversation) -> Asked<Option<String>> {
        unreachable!("no test here asks this")
    }

    fn locate_resume_history_file(
        &self,
        conversation: Conversation,
    ) -> Option<Asked<Option<String>>> {
        self.heard.note(json!(["resume file", of(&conversation)]));
        said(Some("/history/id.jsonl".to_owned()))
    }

    fn stop_background_session(&self, session: BackgroundSession) -> Option<Asked<bool>> {
        self.heard.note(json!([
            "stop",
            session.agent_session_id,
            session.cli_path,
            session.env
        ]));
        match &*session.agent_session_id {
            "refused" => said(false),
            "failed" => Some(Box::pin(std::future::ready(Err(failure())))),
            _ => said(true),
        }
    }

    fn resolve_resumable_session_id(&self, conversation: Conversation) -> Option<Asked<String>> {
        self.heard.note(json!(["resumable", of(&conversation)]));
        said("before".to_owned())
    }

    fn prove_conversation_gone(&self, gone: GoneConversation) -> Option<Asked<ConversationProof>> {
        self.heard.note(json!([
            "gone",
            gone.agent_session_id,
            gone.reported_paths,
            gone.cwd,
            at(gone.place.as_ref())
        ]));
        match &*gone.agent_session_id {
            "gone" => said(ConversationProof::Gone),
            "elsewhere" => said(ConversationProof::NotProven(Some(
                ConversationGoneRefusal::OtherHome,
            ))),
            "failed" => Some(Box::pin(std::future::ready(Err(failure())))),
            _ => said(ConversationProof::NotProven(None)),
        }
    }

    fn prove_conversation_gone_on_host(&self, gone: GoneConversationOnHost) -> Option<Asked<bool>> {
        let (id, paths, host) = (
            gone.agent_session_id,
            gone.reported_host_paths,
            gone.place.host_id,
        );
        let is_gone = id == "gone";
        self.heard.note(json!(["gone on host", id, paths, host]));
        said(is_gone)
    }

    fn describe_resume_transcript(
        &self,
        transcript_path: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> Option<Asked<ResumeTranscriptFacts>> {
        self.heard
            .note(json!(["describe", transcript_path, cwd, at(place)]));
        said(ResumeTranscriptFacts {
            folder: ResumeTranscriptFactsFolder::Other,
            messages: ResumeTranscriptFactsMessages::Yes,
        })
    }

    fn on_project_relocated(&self, old_path: &str, new_path: &str) -> Option<Asked<()>> {
        self.heard.note(json!(["relocated", old_path, new_path]));
        said(())
    }
}

fn failure() -> Caught {
    Caught::named("Error", "the disk is gone")
}

struct NotesItsEnd {
    heard: Heard,
    tells_once_more: Box<dyn Fn() + Send + Sync>,
}

impl Drop for NotesItsEnd {
    fn drop(&mut self) {
        self.heard.note(json!("detached"));
        (self.tells_once_more)();
    }
}

struct Reads(Heard);

impl StatusFileHook for Reads {
    fn parse_status(&self, _: &str) -> Result<Option<SessionUsage>, Caught> {
        Ok(None)
    }

    fn parse_event(&self, _: &str) -> Result<Option<SessionEvent>, Caught> {
        Ok(None)
    }
}

fn conversation_told(conversation: sessions::Conversation<'_>) -> Value {
    json!([
        conversation.agent_session_id,
        conversation.cwd,
        conversation.cli_target.is_some(),
        conversation.transcript_path,
    ])
}

impl AgentRuntime for Reads {
    fn session_parser(&self) -> Rc<dyn SessionParser> {
        unreachable!("the telemetry asks this")
    }

    fn status_file(&self) -> Option<Rc<dyn StatusFileHook>> {
        Some(Rc::new(Self(self.0.clone())))
    }

    fn session_start_parser(&self) -> Option<fn(&str) -> Option<SessionStartReport>> {
        Some(|context| {
            Some(SessionStartReport {
                agent_session_id: context.to_owned(),
                moves_conversation: true,
                in_background_session: false,
                transcript_path: None,
            })
        })
    }

    fn confirm_background_move(
        &self,
        moved: sessions::BackgroundMove,
    ) -> Option<futures_util::future::LocalBoxFuture<'static, bool>> {
        self.0.note(json!([
            "moved",
            moved.cwd,
            moved.from_agent_session_id,
            moved.to_agent_session_id,
            moved.cli_target.is_some(),
            moved.transcript_path,
        ]));
        let is_moved = moved.to_agent_session_id == "new";
        Some(Box::pin(std::future::ready(is_moved)))
    }

    fn records_every_turn(&self, cli_version: Option<&str>) -> bool {
        cli_version == Some("2.0.0")
    }

    fn stream_suppresses_output_guess(&self) -> bool {
        false
    }

    fn history_suppresses_output_guess(&self) -> bool {
        false
    }

    fn session_id_store(
        &self,
    ) -> Option<sessions::Look<sessions::StoreQuery, SessionIdStoreEvidence>> {
        let answer = SessionIdStoreEvidence::Present;
        Some(Rc::new(move |_| Box::pin(std::future::ready(answer))))
    }

    fn session_id_login(
        &self,
    ) -> Option<sessions::Look<sessions::LoginQuery, SessionIdLoginEvidence>> {
        let answer = SessionIdLoginEvidence::SignedOut;
        Some(Rc::new(move |_| Box::pin(std::future::ready(answer))))
    }

    fn session_id_hook_load(
        &self,
    ) -> Option<sessions::Look<sessions::HookLoadQuery, SessionIdHookLoadEvidence>> {
        let answer = SessionIdHookLoadEvidence::Replaced;
        Some(Rc::new(move |_| Box::pin(std::future::ready(answer))))
    }

    fn background_shell_output_file(
        &self,
        cwd: &str,
        shell_id: &str,
        cli_target: Option<&StoredCliTarget>,
        reported_path: Option<&str>,
    ) -> Option<PathBuf> {
        self.0.note(json!([
            "shell",
            cwd,
            shell_id,
            cli_target.is_some(),
            reported_path
        ]));
        Some(PathBuf::from("shell.output"))
    }

    fn terminated_shells(
        &self,
        conversation: sessions::Conversation<'_>,
        shell_ids: &[String],
    ) -> Vec<String> {
        self.0
            .note(json!(["ended", conversation_told(conversation)]));
        shell_ids[1..].to_vec()
    }

    fn reports_shell_ends(&self) -> bool {
        true
    }

    fn rejected_prompt_tools(
        &self,
        conversation: sessions::Conversation<'_>,
        tool_ids: &[&str],
        since_ms: Number,
    ) -> Vec<String> {
        self.0.note(json!([
            "refused",
            conversation_told(conversation),
            since_ms.get()
        ]));
        vec![tool_ids[0].to_owned()]
    }
}

/// An agent with none of what it may leave out.
struct Bare;

impl AgentRuntime for Bare {
    fn session_parser(&self) -> Rc<dyn SessionParser> {
        unreachable!("the telemetry asks this")
    }
}

const ALL: &[Feature] = &[Feature::StopsBackgroundSession, Feature::CreatesSessionId];

struct Bench {
    agent: AppAgent,
    heard: Heard,
    make: Option<oneshot::Sender<()>>,
}

impl Bench {
    fn with(facts: AgentFacts, makes_conversations: bool) -> Self {
        let heard = Heard::default();
        let (make, made) = oneshot::channel();
        let adapter = Whole {
            facts,
            heard: heard.clone(),
            made: Mutex::new(makes_conversations.then_some(made)),
        };
        Self {
            agent: AppAgent::new(Arc::new(adapter), Rc::new(Reads(heard.clone()))),
            heard,
            make: Some(make),
        }
    }

    fn new() -> Self {
        Self::with(facts(ALL, PromptDelivery::Typed), true)
    }
}

fn host() -> CliPlace {
    place_of_record(Some(r#"{"kind":"ssh","hostId":"h"}"#)).unwrap()
}

fn on_host() -> SshCliPlace {
    match host() {
        CliPlace::Ssh(place) => place,
        CliPlace::Wsl(_) => unreachable!("the record names a host"),
    }
}

#[tokio::test]
async fn a_resume_asks_of_its_own_conversation() {
    let Bench { agent, heard, .. } = Bench::new();
    let place = host();
    let resumable = agent.resolve_resumable_session_id("id", "/work", Some(&place));
    assert_eq!(resumable.unwrap().await.unwrap(), "before");
    let file = agent.locate_resume_history_file("id", "/work", None);
    let file = file.unwrap().await.unwrap();
    assert_eq!(file.as_deref(), Some("/history/id.jsonl"));
    let facts = agent.describe_resume_transcript("/history/id.jsonl", "/work", Some(&place));
    let facts = facts.unwrap().await.unwrap();
    assert_eq!(facts.folder, ResumeTranscriptFactsFolder::Other);
    assert_eq!(facts.messages, ResumeTranscriptFactsMessages::Yes);
    let moved = agent.on_project_relocated("/old", "/new");
    moved.unwrap().await.unwrap();
    assert_eq!(
        heard.taken(),
        [
            json!(["resumable", ["id", "/work", "ssh:h", null]]),
            json!(["resume file", ["id", "/work", null, null]]),
            json!(["describe", "/history/id.jsonl", "/work", "ssh:h"]),
            json!(["relocated", "/old", "/new"]),
        ]
    );
}

/// A conversation that counts as gone starts anew, so nothing but the agent's own proof may say so.
#[tokio::test]
async fn a_conversation_is_gone_only_when_its_agent_proves_it() {
    let Bench { agent, heard, .. } = Bench::new();
    let (place, paths) = (host(), ["/a.jsonl".to_owned(), "/b.jsonl".to_owned()]);
    let mut answers = Vec::new();
    for id in ["gone", "elsewhere", "unknown", "failed"] {
        let asked = agent.prove_conversation_gone(engine::GoneConversation {
            agent_session_id: id,
            reported_paths: &paths,
            cwd: "/work",
            place: Some(&place),
        });
        answers.push(asked.unwrap().await.map_err(|error| error.to_string()));
    }
    let refused = ConversationGoneRefusal::OtherHome;
    assert_eq!(
        answers,
        [
            Ok(engine::ConversationProof::Gone),
            Ok(engine::ConversationProof::NotProven(Some(refused))),
            Ok(engine::ConversationProof::NotProven(None)),
            Err("the disk is gone".to_owned()),
        ]
    );
    let first = json!(["gone", "gone", ["/a.jsonl", "/b.jsonl"], "/work", "ssh:h"]);
    assert_eq!(heard.taken()[0], first);

    let place = on_host();
    for (id, is_gone) in [("gone", true), ("there", false)] {
        let asked = agent.prove_conversation_gone_on_host(id, &paths, &place);
        assert_eq!(asked.unwrap().await.unwrap(), is_gone);
        let question = json!(["gone on host", id, ["/a.jsonl", "/b.jsonl"], "h"]);
        assert_eq!(heard.taken(), [question]);
    }
}

#[tokio::test]
async fn a_background_session_is_stopped_with_its_own_cli_and_login() {
    let Bench { agent, heard, .. } = Bench::new();
    assert!(agent.stops_background_sessions());
    let stopper = agent.background_stopper().unwrap();
    let account = Environment::from_iter([("HOME_OF".to_owned(), "/accounts/two".to_owned())]);
    let stop = |id: &str, env| BackgroundStop {
        agent_session_id: id.to_owned(),
        cli_path: "/opt/whole".to_owned(),
        env,
    };
    assert!(stopper(stop("held", Some(account))).await.unwrap());
    assert!(!stopper(stop("refused", None)).await.unwrap());
    let failed = stopper(stop("failed", None)).await.unwrap_err();
    assert_eq!(failed.to_string(), "the disk is gone");
    let asked = heard.taken();
    assert_eq!(
        asked[..2],
        [
            json!(["stop", "held", "/opt/whole", { "HOME_OF": "/accounts/two" }]),
            json!(["stop", "refused", "/opt/whole", null]),
        ]
    );

    let without = Bench::with(facts(&[], PromptDelivery::Typed), false).agent;
    assert!(without.background_stopper().is_none() && !without.stops_background_sessions());
}

#[test]
fn an_agent_says_how_it_goes_on_and_what_it_can_confirm() {
    for (delivery, told) in [
        (PromptDelivery::Typed, ResumePromptDelivery::Typed),
        (PromptDelivery::NoResume, ResumePromptDelivery::NoResume),
        (
            PromptDelivery::CommandLine,
            ResumePromptDelivery::CommandLine,
        ),
    ] {
        let agent = Bench::with(facts(ALL, delivery), false).agent;
        assert_eq!(agent.resume_prompt_delivery(), told);
        let is_lost = agent.session_side().pause_loses_conversation();
        assert_eq!(is_lost, delivery == PromptDelivery::NoResume);
        assert!(agent.creates_session_id());
        // What the agent says, and `true` where it says nothing.
        assert!(!agent.can_verify_slash_submission());
        assert!(agent.can_escalate_on_verification_failure());
        let change = SettingsChangeSpec {
            model: Some("a-model".to_owned()),
            ..SettingsChangeSpec::default()
        };
        assert_eq!(agent.injection_sequence(&change), ["a-model"]);
        assert!(
            agent
                .injection_sequence(&SettingsChangeSpec::default())
                .is_empty()
        );
    }
    let silent = AgentFacts {
        can_verify_slash_submission: None,
        ..facts(&[], PromptDelivery::Typed)
    };
    let silent = Bench::with(silent, false).agent;
    assert!(silent.can_verify_slash_submission() && !silent.creates_session_id());
}

#[tokio::test]
async fn what_the_hooks_wrote_is_read_by_the_agent_itself() {
    let Bench { agent, heard, .. } = Bench::new();
    let files = agent.status_file().unwrap();
    assert!(files.reads_session_starts());
    let report = files.parse_session_start("hook").unwrap();
    assert_eq!(report.agent_session_id, "hook");
    for (to, is_moved) in [("new", true), ("copy", false)] {
        let asked = files.confirms_background_move(engine::BackgroundMove {
            cwd: "/work",
            from_agent_session_id: "old",
            to_agent_session_id: to,
            cli_target: None,
        });
        assert_eq!(asked.unwrap().await.unwrap(), is_moved);
        let question = json!(["moved", "/work", "old", to, false, null]);
        assert_eq!(heard.taken(), [question]);
    }

    let adapter = Whole {
        facts: facts(&[], PromptDelivery::Typed),
        heard,
        made: Mutex::default(),
    };
    let bare = AppAgent::new(Arc::new(adapter), Rc::new(Bare));
    assert!(bare.status_file().is_none());
    assert!(bare.session_side().session_history().is_none());
    assert!(Bare.session_start_parser().is_none());
}

/// Nobody else can drop a conversation that a server made after the start was called off.
#[tokio::test]
async fn a_conversation_made_for_nobody_is_dropped() {
    let mut bench = Bench::new();
    let server: ResolvedExecutionTarget = serde_json::from_value(json!({
        "url": "http://127.0.0.1:4096", "auth": { "type": "none" }, "workingDirectory": "/srv"
    }))
    .unwrap();
    let (mode, signal, place) = (PermissionMode::Plan.into(), Default::default(), host());
    let start = FreshConversation {
        cli_path: "/opt/whole",
        working_directory: "/work",
        permission_mode: &mode,
        non_interactive: Some(true),
        prompt: Some("Go"),
        place: Some(&place),
        server: Some(&server),
        signal: &signal,
    };
    let (fresh, ()) = tokio::join!(bench.agent.fresh_session_id(start), async {
        bench.heard.wait_for_one().await;
        signal.cancel();
    });
    assert_eq!(fresh.session_id_creation, SessionIdCreationOutcome::Aborted);
    assert_eq!(fresh.agent_session_id, None);
    let url = "http://127.0.0.1:4096";
    let launch = json!(["Go", "plan", true]);
    let asked = json!(["create", "/opt/whole", "/work", "ssh:h", url, launch]);
    assert_eq!(bench.heard.taken(), [asked]);

    bench.make.take().unwrap().send(()).unwrap();
    bench.heard.wait_for_one().await;
    assert_eq!(bench.heard.taken(), [json!(["abandon", "made", url])]);

    bench.agent.abandon_fresh_session("late", &server);
    assert_eq!(bench.heard.taken(), [json!(["abandon", "late", url])]);
}

#[tokio::test]
async fn a_new_conversation_has_the_id_its_agent_made() {
    let (mode, signal) = (PermissionMode::Default.into(), Default::default());
    let start = || FreshConversation {
        cli_path: "/opt/whole",
        working_directory: "/work",
        permission_mode: &mode,
        non_interactive: None,
        prompt: None,
        place: None,
        server: None,
        signal: &signal,
    };
    let mut bench = Bench::new();
    bench.make.take().unwrap().send(()).unwrap();
    let fresh = bench.agent.fresh_session_id(start()).await;
    assert_eq!(fresh.agent_session_id.as_deref(), Some("made"));
    assert_eq!(fresh.session_id_creation, SessionIdCreationOutcome::Ok);

    // It says that it makes one, and has no way to.
    let bench = Bench::with(facts(ALL, PromptDelivery::Typed), false);
    let fresh = bench.agent.fresh_session_id(start()).await;
    assert_eq!(fresh.agent_session_id, None);
    assert_eq!(fresh.session_id_creation, SessionIdCreationOutcome::Failed);
}

#[tokio::test]
async fn a_running_terminal_hears_its_own_agent() {
    let Bench { agent, heard, .. } = Bench::new();
    let session = agent.session_side();
    let found = session.identify_user_setup_failure("output").unwrap();
    assert_eq!(found.failure, UserSetupFailure::LoginRequired);
    assert_eq!(found.line, "output!");
    assert!(session.names_missing_conversation("output", "id"));
    assert!(!session.names_missing_conversation("id", "output"));
    let screen = session.names_startup_screen("output").unwrap();
    assert_eq!(screen, AgentStartupScreen::HooksReview);
    let trust = |hook_trust| StartupScreenFacts { hook_trust };
    let stale = trust(Some(SpawnHookTrust::Stale));
    assert!(session.startup_screen_waits_on_user(screen, &stale));
    assert!(!session.startup_screen_waits_on_user(screen, &trust(None)));
    assert!(session.may_approve_plan_tool("plan") && !session.may_approve_plan_tool("bash"));
    assert!(session.records_every_turn(Some("2.0.0")) && !session.records_every_turn(None));
    assert!(!session.stream_suppresses_output_guess());
    assert!(!session.history_suppresses_output_guess());

    let store = session.session_id_store().unwrap()(sessions::StoreQuery {
        cwd: "/work".to_owned(),
        cli_target: None,
        spawned_at: None,
        claimed_session_ids: Default::default(),
    });
    assert_eq!(store.await, SessionIdStoreEvidence::Present);
    let login = session.session_id_login().unwrap()(sessions::LoginQuery {
        cli_path: None,
        cli_target: None,
        account_home: None,
    });
    assert_eq!(login.await, SessionIdLoginEvidence::SignedOut);
    let hooks = session.session_id_hook_load().unwrap()(sessions::HookLoadQuery {
        cwd: "/work".to_owned(),
        events_output_path: None,
        cli_target: None,
        spawned_at: None,
        phase: SessionIdHookLoadPhase::Window,
    });
    assert_eq!(hooks.await, SessionIdHookLoadEvidence::Replaced);

    let target: StoredCliTarget = serde_json::from_value(json!({
        "kind": "ssh", "hostId": "h", "home": "/home/dev", "shellName": "sh", "localHome": "",
        "roots": [],
    }))
    .unwrap();
    let conversation = sessions::Conversation {
        cwd: "/work",
        agent_session_id: "id",
        cli_target: Some(&target),
        transcript_path: Some("/a.jsonl"),
    };
    let file = session.background_shell_output_file("/work", "shell-1", Some(&target), Some("/o"));
    assert_eq!(file, Some(PathBuf::from("shell.output")));
    let shells = ["shell-1".to_owned(), "shell-2".to_owned()];
    assert_eq!(
        session.terminated_shells(conversation, &shells),
        ["shell-2"]
    );
    assert!(session.reports_shell_ends());
    let since = Number::new(5.0);
    assert_eq!(
        session.rejected_prompt_tools(conversation, &["tool-1", "tool-2"], since),
        ["tool-1"]
    );
    let moved = session.confirm_background_move(sessions::BackgroundMove {
        cwd: "/work".to_owned(),
        from_agent_session_id: "old".to_owned(),
        to_agent_session_id: "new".to_owned(),
        cli_target: Some(target.clone()),
        transcript_path: Some("/a.jsonl".to_owned()),
    });
    assert!(moved.unwrap().await);
    let whole = json!(["id", "/work", true, "/a.jsonl"]);
    assert_eq!(
        heard.taken(),
        [
            json!(["shell", "/work", "shell-1", true, "/o"]),
            json!(["ended", whole]),
            json!(["refused", whole, 5.0]),
            json!(["moved", "/work", "old", "new", true, "/a.jsonl"]),
        ]
    );
}

#[tokio::test]
async fn usage_told_from_any_thread_reaches_the_session_until_it_ends() {
    let Bench { agent, heard, .. } = Bench::new();
    let sums = Heard::default();
    let applied = sums.clone();
    let told = async {
        let attached = agent.session_side().attach_session(SessionContext {
            session_id: "pty-1".to_owned(),
            apply_usage: Rc::new(move |usage| applied.note(json!(usage))),
            taking_back: true,
        });
        assert_eq!(heard.taken(), [json!(["attach", "pty-1", true])]);
        sums.wait_for_one().await;
        let usage = sums.taken().remove(0);
        assert_eq!(usage["toolCallCount"].as_f64(), Some(7.0));
        assert!(heard.taken().is_empty());
        attached.unwrap()();
        assert_eq!(heard.taken(), [json!("detached")]);
        // What it told while it was let go of belongs to no session.
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        assert!(sums.taken().is_empty());
    };
    LocalSet::new().run_until(told).await;
}
