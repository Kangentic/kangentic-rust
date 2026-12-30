//! An agent's adapter as a launch that came to nothing asks it.

use std::sync::{Arc, Mutex};

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::agent_detector::{AgentInfo, DetectOptions};
use kangentic_agent_common::agent::agent_probe_store::AgentProbeStore;
use kangentic_agent_common::agent::cli_target::CliPlace;
use kangentic_agent_common::agent::wsl_distro::WslDistros;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_core::adapter::{
    AgentAdapter, AgentFacts, Asked, Conversation, Feature, PromptDelivery, RemoteExecution,
    SpawnCommandOptions,
};
use kangentic_agent_core::agent_list::{AgentList, AgentListParts, BootSettle};
use kangentic_agent_core::project_context::AppAgents;
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_content::error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_shared_types::{
    AgentCapabilities, AgentExecutionServer, AgentExecutionServerAuth, AgentPermissionEntry,
    AgentRemoteExecutionInfo, PermissionMode, RemoteServerStatus, ResolvedExecutionTarget,
};
use serde_json::json;

use crate::sessions::parts::StartedAgents;
use crate::system::agents::{AgentCatalog, AppAgentCatalog};

/// The app has not finished starting.
struct Starting;

impl BootSettle for Starting {
    fn is_settled(&self) -> bool {
        false
    }

    fn when_settled(&self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(std::future::pending())
    }
}

#[test]
fn only_an_agent_with_servers_of_its_own_is_asked_about_one() {
    let mut registry = AgentRegistry::default();
    registry.register(talker("talker", &[]));
    registry.register(talker("mute", &[]));
    let registry = Arc::new(registry);
    let distros = WslDistros::new(Arc::new(|_, _| unreachable!()), Arc::new(SystemClock));
    let list = AgentList::new(AgentListParts {
        registry: registry.clone(),
        store: Arc::new(AgentProbeStore::new(
            Arc::new(SystemFiles),
            Platform::current(),
        )),
        distros: Arc::new(distros),
        clock: Arc::new(SystemClock),
        boot: Arc::new(Starting),
    });
    let catalog = AppAgentCatalog { list, registry };
    let server = |address: &str| AgentExecutionServer {
        url: Some(address.to_owned()),
        auth: AgentExecutionServerAuth::None,
    };

    assert!(catalog.runs_on_servers("talker"));
    assert!(!catalog.runs_on_servers("mute"));
    assert!(!catalog.runs_on_servers("nobody"));
    assert!(catalog.probe_server("mute", server("mute")).is_none());
    assert!(catalog.probe_server("talker", server("asked")).is_some());
    assert_eq!(*PROBED.lock().unwrap(), [Some("asked".to_owned())]);
}

/// An agent that answers each question with what it was asked. No program is started.
struct Talker(AgentFacts);

fn talker(name: &'static str, features: &'static [Feature]) -> Arc<Talker> {
    Arc::new(Talker(AgentFacts {
        name,
        display_name: name,
        session_type: if name == "talker" {
            "talker-session"
        } else {
            "mute-session"
        },
        process_names: &[],
        resume_prompt_delivery: PromptDelivery::CommandLine,
        fresh_prompt_delivery: None,
        permissions: vec![AgentPermissionEntry {
            mode: PermissionMode::Default.into(),
            label: "Default".to_owned(),
        }],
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
        features,
    }))
}

/// What `talker` alone has: a server of its own. It notes the address it is asked about and never answers.
struct Servers;

static PROBED: Mutex<Vec<Option<String>>> = Mutex::new(Vec::new());

impl RemoteExecution for Servers {
    fn info(&self) -> AgentRemoteExecutionInfo {
        unreachable!()
    }

    fn probe_server(&self, server: AgentExecutionServer) -> Asked<RemoteServerStatus> {
        PROBED.lock().unwrap().push(server.url);
        Box::pin(std::future::pending())
    }

    fn known_targets(&self) -> Vec<(String, ResolvedExecutionTarget)> {
        unreachable!()
    }

    fn adopt_targets(&self, _: Vec<(String, ResolvedExecutionTarget)>) {
        unreachable!()
    }
}

impl AgentAdapter for Talker {
    fn facts(&self) -> &AgentFacts {
        &self.0
    }

    fn remote_execution(&self) -> Option<&dyn RemoteExecution> {
        (self.0.name == "talker").then_some(&Servers as &dyn RemoteExecution)
    }

    fn detect(&self, _: Option<&str>, _: DetectOptions) -> Asked<Arc<AgentInfo>> {
        unreachable!()
    }

    fn invalidate_detection_cache(&self) {}

    fn discover_capabilities(&self, _: &str, _: bool) -> Asked<AgentCapabilities> {
        unreachable!()
    }

    fn ensure_trust(&self, _: &str, _: Option<&CliPlace>) -> Asked<()> {
        unreachable!()
    }

    fn build_command(&self, _: &SpawnCommandOptions) -> Result<String, Caught> {
        unreachable!()
    }

    fn detect_first_output(&self, _: &str) -> bool {
        unreachable!()
    }

    fn describe_startup_failure(&self, output: &str) -> Option<String> {
        Some(format!("described {output}"))
    }

    fn identify_user_setup_failure(&self, output: &str) -> Option<UserSetupMatch> {
        let found = json!({ "failure": "login_required", "line": format!("line of {output}") });
        Some(serde_json::from_value(found).unwrap())
    }

    fn locate_session_history_file(&self, asked: Conversation) -> Asked<Option<String>> {
        let answer = format!("history {} {}", asked.agent_session_id, asked.cwd);
        Box::pin(async move { Ok(Some(answer)) })
    }

    fn locate_resume_history_file(&self, asked: Conversation) -> Option<Asked<Option<String>>> {
        let answer = format!("resume {} {}", asked.agent_session_id, asked.cwd);
        Some(Box::pin(async move { Ok(Some(answer)) }))
    }

    fn running_home_may_hold_conversation(
        &self,
        agent_session_id: &str,
        _: Option<&CliPlace>,
    ) -> Option<Asked<bool>> {
        let holds = agent_session_id == "abc";
        Some(Box::pin(async move { Ok(holds) }))
    }
}

fn conversation() -> Conversation {
    Conversation {
        agent_session_id: "abc".to_owned(),
        cwd: "/work".to_owned(),
        place: None,
        reported_path: None,
    }
}

#[tokio::test]
async fn an_agent_is_found_by_either_name_and_its_own_answers_come_back() {
    let mut registry = AgentRegistry::default();
    registry.register(talker("talker", &[Feature::DescribesStartupFailure]));
    registry.register(talker("mute", &[]));
    let agents = AppAgents(Arc::new(registry));

    assert!(agents.get("nobody").is_none());
    assert!(agents.get_by_session_type("talker").is_none());
    let mute = agents.get_by_session_type("mute-session").unwrap();
    assert!(!mute.describes_startup_failure());

    let agent = agents.get("talker").unwrap();
    assert!(agent.describes_startup_failure());
    assert_eq!(
        agent.describe_startup_failure("out").as_deref(),
        Some("described out")
    );
    assert_eq!(agent.user_setup_line("out").as_deref(), Some("line of out"));
    let history = agent.locate_history(conversation()).await.unwrap();
    assert_eq!(history.as_deref(), Some("history abc /work"));
    let resume = agent.locate_resume_history(conversation()).unwrap();
    assert_eq!(resume.await.unwrap().as_deref(), Some("resume abc /work"));
    let holds = agent.running_home_may_hold("abc", None).unwrap();
    assert!(holds.await.unwrap());
    let holds = agent.running_home_may_hold("xyz", None).unwrap();
    assert!(!holds.await.unwrap());
}
