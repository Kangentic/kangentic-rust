//! An agent of the recordings of a project's start. The tests of `session-startup` use it too.

use std::rc::Rc;
use std::sync::{Arc, Mutex};

use futures_util::future::LocalBoxFuture;
use kangentic_accounts::report::caught_of;
use kangentic_agent_common::agent::cli::agent_detector::AgentInfo;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::accounts::AnyError;
use kangentic_agent_launch::launch::{
    CreateSessionRequest, FreshAgentSessionId, FreshLaunch, FreshSessionAgent,
    RemoteFileDeclaration, SessionIdRead, resolve_fresh_agent_session_id,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_config::outside::Later;
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_shared_types::{
    AgentLaunchOptionInfo, ExitSequenceStep, ResolvedExecutionTarget, SessionUsage,
};
use kangentic_transition_engine::agent::{
    Agent, Asked, ConversationProof, GoneConversation, ResumePromptDelivery, StatusFile,
};
use kangentic_transition_engine::transition_engine::{
    FreshConversation, LaunchAgent, SpawnCommandOptions,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::fake_disk::FakeDisk;
use crate::script::Outside;

pub const MIRROR: &str = "/config/mirror";

pub fn read<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

pub fn plain<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap()
}

pub fn caught(error: &AnyError) -> Caught {
    caught_of(&**error)
}

/// With its keys in order.
pub fn sorted(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(sorted).collect(),
        Value::Object(members) => {
            let mut members: Vec<_> = members.into_iter().collect();
            members.sort_by(|(left, _), (right, _)| left.cmp(right));
            let members = members
                .into_iter()
                .map(|(name, value)| (name, sorted(value)));
            Value::Object(members.collect())
        }
        value => value,
    }
}

/// What the rest of the app is and answers.
pub struct World {
    pub outside: Arc<Outside>,
    pub facts: Mutex<Value>,
    pub disk: Arc<FakeDisk>,
}

/// What an agent of the recorder is.
pub struct AgentCore {
    world: Arc<World>,
    spec: Value,
}

impl AgentCore {
    fn text(&self, name: &str) -> &str {
        self.spec[name].as_str().unwrap()
    }

    pub fn name(&self) -> &str {
        self.text("name")
    }

    fn has(&self, name: &str) -> bool {
        self.spec[name].as_bool().unwrap_or(false)
    }

    /// A call that answers at once. The agent's name comes before what it was asked.
    fn now(&self, call: &str, asked: &[Value]) -> Result<(), Caught> {
        let told = [json!(call), json!(self.name())]
            .into_iter()
            .chain(asked.iter().cloned());
        self.world
            .outside
            .now(told.collect())
            .map_err(|error| caught(&error))
    }

    fn later<Answer: Send + 'static>(
        &self,
        call: &str,
        asked: &[Value],
        answer: impl FnOnce() -> Answer + Send + 'static,
    ) -> Later<Result<Answer, AnyError>> {
        let told = [json!(call), json!(self.name())]
            .into_iter()
            .chain(asked.iter().cloned());
        self.world.outside.later(told.collect(), answer)
    }
}

impl FreshSessionAgent for AgentCore {
    type Failure = AnyError;

    fn supports_caller_session_id(&self) -> bool {
        false
    }

    fn can_create_session_id(&self) -> bool {
        self.has("createsId")
    }

    fn create_session_id(&self, request: CreateSessionRequest) -> SessionIdRead<AnyError> {
        let (server, launch) =
            request
                .server
                .map_or((Value::Null, Value::Null), |(server, launch)| {
                    let mut shown = json!({ "permissionMode": launch.permission_mode });
                    if let Some(non_interactive) = launch.non_interactive {
                        shown["nonInteractive"] = json!(non_interactive);
                    }
                    if let Some(prompt) = launch.prompt {
                        shown["prompt"] = json!(prompt);
                    }
                    (json!(server.url), sorted(shown))
                });
        let asked = [
            json!(request.cli_path),
            json!(request.working_directory),
            json!(
                request
                    .place
                    .map(|place| if place.is_ssh() { "ssh" } else { "wsl" })
            ),
            server,
            launch,
        ];
        let id = format!("new-{}-talk", self.name());
        self.later("createId", &asked, move || {
            read(json!({ "agentSessionId": id, "outcome": "ok" }))
        })
    }

    fn abandon_fresh_session(&self, session_id: &str, server: &ResolvedExecutionTarget) {
        self.now("abandon", &[json!(session_id), json!(server.url)])
            .unwrap();
    }
}

struct Status;

impl StatusFile for Status {
    fn parse_session_start(&self, _: &str) -> Option<kangentic_shared_types::SessionStartReport> {
        None
    }

    fn confirms_background_move<'a>(
        &'a self,
        _: kangentic_transition_engine::agent::BackgroundMove<'a>,
    ) -> Option<kangentic_transition_engine::agent::Asked<'a, bool>> {
        None
    }

    fn parse_status(&self, status: &str) -> Option<SessionUsage> {
        status
            .starts_with('{')
            .then(|| serde_json::from_str(status).unwrap())
    }
}

struct Parser(Arc<AgentCore>);

impl AgentParser for Parser {
    fn name(&self) -> Option<String> {
        Some(self.0.name().to_owned())
    }

    fn remove_hooks(&self, directory: &str, session_id: &str) -> Result<(), Caught> {
        self.0
            .now("release", &[json!(directory), json!(session_id)])
    }
}

pub struct FakeAgent {
    pub core: Arc<AgentCore>,
    launch_options: Vec<AgentLaunchOptionInfo>,
    remote_files: Option<RemoteFileDeclaration>,
}

impl FakeAgent {
    pub fn new(world: &Arc<World>, spec: Value) -> Rc<Self> {
        let launch_options = match &spec["launchOptions"] {
            Value::Null => Vec::new(),
            options => read(options.clone()),
        };
        // The declaration of an adapter is a constant, so what a case declares stays until the test ends.
        let remote_files = spec["hostFile"].as_str().map(|file| RemoteFileDeclaration {
            home: Box::leak(Box::new([&*file.to_owned().leak()])),
            project: &[],
            private: &[],
        });
        let world = Arc::clone(world);
        Rc::new(Self {
            core: Arc::new(AgentCore { world, spec }),
            launch_options,
            remote_files,
        })
    }

    fn exit_steps(&self) -> Option<Vec<ExitSequenceStep>> {
        let steps = &self.core.spec["exitSequence"];
        (!steps.is_null()).then(|| read(steps.clone()))
    }
}

/// An agent that is only asked for its name, and whether it stops sessions in the background.
pub fn agent_that_stops(name: &str, stops: bool) -> Rc<dyn LaunchAgent> {
    let world = Arc::new(World {
        outside: Arc::default(),
        facts: std::sync::Mutex::default(),
        disk: Arc::default(),
    });
    FakeAgent::new(
        &world,
        json!({ "name": name, "stopsBackgroundSessions": stops }),
    )
}

impl Agent for FakeAgent {
    fn stated_permission_mode_wins_on_resume(&self) -> bool {
        false
    }

    fn resume_keeps_session_model(&self) -> bool {
        false
    }

    fn can_verify_slash_submission(&self) -> bool {
        true
    }

    fn can_escalate_on_verification_failure(&self) -> bool {
        true
    }

    fn resolve_resumable_session_id<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Option<&'a kangentic_agent_common::agent::cli::cli_target::CliPlace>,
    ) -> Option<kangentic_transition_engine::agent::Asked<'a, String>> {
        None
    }

    fn locate_resume_history_file<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Option<&'a kangentic_agent_common::agent::cli::cli_target::CliPlace>,
    ) -> Option<kangentic_transition_engine::agent::Asked<'a, Option<String>>> {
        None
    }

    fn on_project_relocated<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> Option<kangentic_transition_engine::agent::Asked<'a, ()>> {
        None
    }

    fn stops_background_sessions(&self) -> bool {
        self.core.has("stopsBackgroundSessions")
    }

    fn resume_prompt_delivery(&self) -> ResumePromptDelivery {
        read(self.core.spec["resumePromptDelivery"].clone())
    }

    fn types_fresh_prompt(&self) -> bool {
        self.core.spec["freshPromptDelivery"] == "typed"
    }

    fn status_file(&self) -> Option<&dyn StatusFile> {
        self.core
            .has("readsStatus")
            .then_some(&Status as &dyn StatusFile)
    }

    fn locate_session_history_file<'a>(
        &'a self,
        agent_session_id: &'a str,
        cwd: &'a str,
        _place: Option<&'a CliPlace>,
        _reported_path: Option<&'a str>,
    ) -> Asked<'a, Option<String>> {
        let found = format!("/home/dev/{agent_session_id}.jsonl");
        let asked = [json!(agent_session_id), json!(cwd)];
        let located = self.core.later("locate", &asked, move || Some(found));
        Box::pin(async move { located.await.map_err(|error| caught(&error)) })
    }

    fn prove_conversation_gone<'a>(
        &'a self,
        conversation: GoneConversation<'a>,
    ) -> Option<Asked<'a, ConversationProof>> {
        let says = self.core.spec["gone"].clone();
        if says.is_null() {
            return None;
        }
        let asked = [
            json!(conversation.agent_session_id),
            json!(conversation.reported_paths),
        ];
        let proven = self
            .core
            .later("gone", &asked, move || match says.as_bool() {
                Some(true) => ConversationProof::Gone,
                Some(false) => ConversationProof::NotProven(None),
                None => ConversationProof::NotProven(Some(read(json!("root_unreadable")))),
            });
        Some(Box::pin(async move {
            proven.await.map_err(|error| caught(&error))
        }))
    }
}

impl LaunchAgent for FakeAgent {
    fn name(&self) -> &str {
        self.core.name()
    }

    fn display_name(&self) -> &str {
        self.core.text("displayName")
    }

    fn session_type(&self) -> &str {
        self.core.text("sessionType")
    }

    fn parser(&self) -> Rc<dyn AgentParser> {
        Rc::new(Parser(Arc::clone(&self.core)))
    }

    fn supports_plan_auto_approval(&self) -> bool {
        self.core.has("approvesPlans")
    }

    fn restores_permission_mode_on_resume(&self) -> bool {
        self.core.has("restoresMode")
    }

    fn supports_caller_session_id(&self) -> bool {
        false
    }

    fn tells_if_first_prompt_may_be_typed(&self) -> bool {
        self.core.has("typesFirstPrompt")
    }

    fn first_prompt_may_be_typed(&self, options: &SpawnCommandOptions) -> bool {
        self.core.has("typesFirstPrompt") && options.prompt.is_none()
    }

    fn launch_options(&self) -> &[AgentLaunchOptionInfo] {
        &self.launch_options
    }

    fn exit_sequence(&self) -> Vec<ExitSequenceStep> {
        self.exit_steps()
            .unwrap_or_else(|| vec![ExitSequenceStep::Keys("\u{3}".to_owned())])
    }

    fn remote_cli_name(&self) -> Option<&str> {
        self.core.spec["remoteCliName"].as_str()
    }

    fn remote_files(&self) -> Option<&RemoteFileDeclaration> {
        self.remote_files.as_ref()
    }

    fn detect<'a>(&'a self, _cli_path_override: Option<&'a str>) -> Asked<'a, AgentInfo> {
        unreachable!("the hosts look for the program")
    }

    fn ensure_trust<'a>(&'a self, cwd: &'a str, _target: Option<&'a CliTarget>) -> Asked<'a, ()> {
        let trusted = self.core.later("trust", &[json!(cwd)], || ());
        Box::pin(async move { trusted.await.map_err(|error| caught(&error)) })
    }

    fn fresh_session_id<'a>(
        &'a self,
        conversation: FreshConversation<'a>,
    ) -> LocalBoxFuture<'a, FreshAgentSessionId> {
        Box::pin(async move {
            let launch = FreshLaunch {
                permission_mode: conversation.permission_mode.known().unwrap(),
                non_interactive: conversation.non_interactive,
                prompt: conversation.prompt.map(str::to_owned),
            };
            resolve_fresh_agent_session_id(
                &self.core,
                &launch,
                conversation.cli_path,
                conversation.working_directory,
                conversation.place,
                conversation.server,
                conversation.signal.cancelled(),
            )
            .await
        })
    }

    fn abandon_fresh_session(&self, agent_session_id: &str, server: &ResolvedExecutionTarget) {
        FreshSessionAgent::abandon_fresh_session(&*self.core, agent_session_id, server);
    }

    fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught> {
        let mut shown = plain(options);
        let members = shown.as_object_mut().unwrap();
        // The original leaves it out for a session on the board.
        assert_eq!(members.shift_remove("nonInteractive"), Some(json!(false)));
        if let Some(target) = members
            .get_mut("cliTarget")
            .filter(|target| !target.is_null())
        {
            *target = target["kind"].clone();
        }
        self.core.now("command", &[sorted(shown)])?;
        if let (Some(file), Some(_)) = (self.core.spec["hostFile"].as_str(), &options.cli_target) {
            let disk = &self.core.world.disk;
            disk.put(&format!("{MIRROR}/{file}"), "{\"trusted\":true}");
        }
        let verb = if options.resume {
            "--resume"
        } else {
            "--start"
        };
        let id = options.session_id.as_deref().unwrap_or("-");
        Ok(format!("{} {verb} {id}", options.agent_path))
    }

    fn build_env(&self, options: &SpawnCommandOptions) -> Result<Option<Environment>, Caught> {
        self.core.now("env", &[json!(options.pty_session_id)])?;
        let env = &self.core.spec["env"];
        Ok((!env.is_null()).then(|| read(env.clone())))
    }
}
