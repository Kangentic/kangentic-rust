//! An agent that offers nothing besides what every one has. The app must take each part it lacks for missing, and never
//! for a yes.

use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::{AgentInfo, DetectOptions};
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, SshCliPlace};
use kangentic_agent_core::adapter::{
    AgentAdapter, AgentFacts, AnswerSessionInput, Asked, BackgroundSession, Conversation,
    GoneConversationOnHost, SpawnCommandOptions,
};
use kangentic_agent_launch::launch::{CreateSessionRequest, FreshLaunch};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_types::{
    AgentCapabilities, AgentStartupScreen, PermissionMode, StartupScreenFacts,
    SubmissionContextType,
};

use super::registry::methods;
use super::stand_in::plain_facts;

struct Least(AgentFacts);

impl AgentAdapter for Least {
    fn facts(&self) -> &AgentFacts {
        &self.0
    }

    fn detect(&self, _path: Option<&str>, _options: DetectOptions) -> Asked<Arc<AgentInfo>> {
        unreachable!("nobody looks for it")
    }

    fn invalidate_detection_cache(&self) {}

    fn discover_capabilities(&self, _path: &str, _refresh: bool) -> Asked<AgentCapabilities> {
        unreachable!("nobody asks what it can do")
    }

    fn ensure_trust(&self, _directory: &str, _place: Option<&CliPlace>) -> Asked<()> {
        unreachable!("nobody starts it")
    }

    fn build_command(&self, _options: &SpawnCommandOptions) -> Result<String, Caught> {
        unreachable!("nobody starts it")
    }

    fn detect_first_output(&self, _data: &str) -> bool {
        unreachable!("it has no terminal")
    }

    fn locate_session_history_file(&self, _conversation: Conversation) -> Asked<Option<String>> {
        unreachable!("it has no conversation")
    }
}

fn least() -> Least {
    let mut facts = plain_facts("least");
    facts.features = &[];
    Least(facts)
}

// runs-here: every method of this agent answers with nothing.
#[test]
fn an_agent_that_declares_nothing_has_no_method_for_it() {
    for (feature, is_there) in methods(&least()) {
        assert!(!is_there, "{}", feature.member());
    }
}

#[test]
fn an_agent_starts_as_every_agent_does() {
    let agent = least();
    let options = SpawnCommandOptions::new("/cli", "t1", "/p", PermissionMode::Default);
    assert!(agent.launch_options().is_empty());
    assert!(agent.live_telemetry_unsupported().is_none());
    // A prompt is typed, a session is resumed with its model, and a conversation is told by its id only when an agent
    // says that it does so.
    assert!(!agent.first_prompt_may_be_typed(&options));
    assert_eq!(agent.renderer_choice_source(&options), None);
    assert!(!agent.resume_keeps_session_model());
    let launch = FreshLaunch {
        permission_mode: PermissionMode::Default,
        non_interactive: None,
        prompt: None,
    };
    assert!(!agent.reports_launch_session_id(&launch));
    let request = CreateSessionRequest {
        cli_path: "/cli".to_owned(),
        working_directory: "/p".to_owned(),
        place: None,
        server: None,
    };
    assert!(agent.create_session_id(request).is_none());
    assert_eq!(agent.kangentic_mcp_blocked_reason("/p", None), None);
    assert!(agent.build_env(&options).expect("no error").is_none());
    assert!(agent.take_spawn_hook_trust("s1").is_none());
    assert!(agent.take_spawn_folder_trust("s1").is_none());
    assert!(agent.take_spawn_plugin_major("s1").is_none());
}

#[test]
fn an_agent_that_reads_no_screen_finds_nothing_on_one() {
    let agent = least();
    let screen = "error: not logged in";
    assert!(
        agent
            .configured_model_from_command("cli --model a")
            .is_none()
    );
    assert_eq!(agent.model_display_name("a"), None);
    assert_eq!(agent.describe_startup_failure(screen), None);
    assert!(agent.identify_user_setup_failure(screen).is_none());
    assert!(!agent.names_missing_conversation(screen, "c-1"));
    assert!(agent.names_startup_screen(screen).is_none());
    let facts = StartupScreenFacts { hook_trust: None };
    let waits = agent.startup_screen_waits_on_user(AgentStartupScreen::TrustPrompt, &facts);
    assert_eq!(waits, None);
    assert_eq!(agent.prompt_holding_keys(screen), None);
    assert!(agent.usage_from_output(screen).is_none());
    assert!(!agent.may_approve_plan_tool("ExitPlanMode"));
    assert!(
        agent
            .submission_verifier(SubmissionContextType::Paste)
            .is_none()
    );
    // A terminal of such an agent is typed into before it is closed.
    assert!(!agent.console_close_is_graceful(Platform::Windows));
}

#[test]
fn an_agent_that_keeps_no_records_proves_nothing_gone() {
    let agent = least();
    let place = SshCliPlace {
        host_id: "h1".to_owned(),
        home: "/home/dev".to_owned(),
        shell_name: "bash".to_owned(),
        local_home: String::new(),
        roots: Vec::new(),
        linux_cli_path: None,
        files: None,
    };
    let gone = agent.prove_conversation_gone_on_host(GoneConversationOnHost {
        agent_session_id: "c-1".to_owned(),
        reported_host_paths: Vec::new(),
        place,
    });
    assert!(gone.is_none());
    let stopped = agent.stop_background_session(BackgroundSession {
        agent_session_id: "c-1".to_owned(),
        cli_path: "/cli".to_owned(),
        env: None,
    });
    assert!(stopped.is_none());
    let conversation = Conversation::new("c-1", "/p");
    assert!(agent.stat_subagent_transcripts(&conversation).is_none());
    let session = agent.open_answer_session(AnswerSessionInput {
        cli_path: "/cli".to_owned(),
        cwd: "/p".to_owned(),
        run_directory: "/p".to_owned(),
        model: None,
        effort: None,
        retrieval: None,
        account_env: indexmap::IndexMap::new(),
    });
    assert!(session.is_none());
}
