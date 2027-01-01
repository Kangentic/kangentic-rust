//! An agent whose CLI is what a test says it is. No program is started.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kangentic_agent_common::agent::cli::agent_detector::{AgentInfo, DetectOptions};
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_core::adapter::{
    AgentAdapter, AgentFacts, Asked, CapabilitiesListener, Conversation, Feature, PromptDelivery,
    SpawnCommandOptions,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_types::{AgentCapabilities, AgentPermissionEntry, PermissionMode};

pub fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn permission(mode: PermissionMode, label: &str) -> AgentPermissionEntry {
    AgentPermissionEntry {
        mode: mode.into(),
        label: label.to_owned(),
    }
}

/// The facts of an agent that declares nothing it can leave out.
pub fn plain_facts(name: &'static str) -> AgentFacts {
    AgentFacts {
        name,
        display_name: name,
        session_type: name,
        process_names: &[],
        resume_prompt_delivery: PromptDelivery::CommandLine,
        fresh_prompt_delivery: None,
        permissions: vec![permission(PermissionMode::Default, "Default")],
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
        features: &[Feature::DiscoversCapabilities, Feature::ProbesAuth],
    }
}

/// What the CLI on this computer answers.
#[derive(Clone)]
pub struct Cli {
    pub version: &'static str,
    /// An error is a sign-in check that failed.
    pub signed_in: Result<Option<bool>, Caught>,
    /// An error is a discovery that failed.
    pub capabilities: Result<AgentCapabilities, Caught>,
}

pub fn models(models: &[&str]) -> AgentCapabilities {
    AgentCapabilities {
        models: Some(models.iter().map(|model| (*model).to_owned()).collect()),
        ..AgentCapabilities::default()
    }
}

impl Default for Cli {
    fn default() -> Self {
        Self {
            version: "1.0.0",
            signed_in: Ok(Some(true)),
            capabilities: Ok(models(&["fast-1"])),
        }
    }
}

/// How many discoveries run, and how many ran at once.
#[derive(Default)]
pub struct Discoveries {
    running: AtomicUsize,
    pub most_at_once: AtomicUsize,
}

pub struct Heard {
    /// Each detection: the CLI path it was given, and whether an earlier launch may answer.
    pub detections: Vec<(Option<String>, bool)>,
    /// Each path that was asked whether it is signed in.
    pub sign_ins: Vec<String>,
    /// Each path that was asked for its models, and whether anew.
    pub discoveries: Vec<(String, bool)>,
    pub invalidations: usize,
    pub listeners: Vec<CapabilitiesListener>,
}

/// What a test changes between two reads.
pub struct Situation {
    /// `None` when the CLI is not installed.
    pub cli: Option<Cli>,
    /// An earlier launch saw this version.
    pub remembered: Option<&'static str>,
    /// Something has started the agent since the app started.
    pub is_in_use: bool,
    pub discovery_takes: Duration,
    /// Finding the CLI fails with this.
    pub detection_fails: Option<Caught>,
    /// Where the CLI was found, and what was wrong with its path. The rest of it is not used.
    pub found: AgentInfo,
}

pub struct StandIn {
    facts: AgentFacts,
    pub now: Mutex<Situation>,
    pub heard: Mutex<Heard>,
    discoveries: Arc<Discoveries>,
}

impl StandIn {
    pub fn new(facts: AgentFacts, cli: Option<Cli>, discoveries: &Arc<Discoveries>) -> Arc<Self> {
        Arc::new(Self {
            facts,
            now: Mutex::new(Situation {
                cli,
                remembered: None,
                is_in_use: false,
                discovery_takes: Duration::ZERO,
                detection_fails: None,
                found: AgentInfo::default(),
            }),
            heard: Mutex::new(Heard {
                detections: Vec::new(),
                sign_ins: Vec::new(),
                discoveries: Vec::new(),
                invalidations: 0,
                listeners: Vec::new(),
            }),
            discoveries: Arc::clone(discoveries),
        })
    }

    pub fn path(&self) -> String {
        format!("/opt/{}", self.facts.name)
    }

    /// How often the CLI was started to say what it can do.
    pub fn cli_reads(&self) -> usize {
        let heard = held(&self.heard);
        heard.sign_ins.len() + heard.discoveries.len()
    }

    pub fn detections(&self) -> usize {
        held(&self.heard).detections.len()
    }
}

impl AgentAdapter for StandIn {
    fn facts(&self) -> &AgentFacts {
        &self.facts
    }

    fn detect(&self, override_path: Option<&str>, options: DetectOptions) -> Asked<Arc<AgentInfo>> {
        let asked = (override_path.map(str::to_owned), options.allow_remembered);
        held(&self.heard).detections.push(asked);
        let mut now = held(&self.now);
        if let Some(error) = now.detection_fails.clone() {
            return Box::pin(async move { Err(error) });
        }
        let installed = now.cli.as_ref().map(|cli| cli.version);
        let remembered = now
            .remembered
            .filter(|_| options.allow_remembered && !now.is_in_use);
        if remembered.is_none() {
            now.remembered = installed;
        }
        let version = installed.map(|installed| remembered.unwrap_or(installed));
        let info = AgentInfo {
            found: version.is_some(),
            path: version.map(|_| override_path.map_or_else(|| self.path(), str::to_owned)),
            version: version.map(str::to_owned),
            cli_target: now.found.cli_target.clone(),
            detection_error: now.found.detection_error.clone(),
            unsupported_target: now.found.unsupported_target,
            remembered: version.is_some() && remembered.is_some(),
        };
        Box::pin(async move { Ok(Arc::new(info)) })
    }

    fn invalidate_detection_cache(&self) {
        held(&self.heard).invalidations += 1;
    }

    fn discover_capabilities(
        &self,
        cli_path: &str,
        force_refresh: bool,
    ) -> Asked<AgentCapabilities> {
        let asked = (cli_path.to_owned(), force_refresh);
        held(&self.heard).discoveries.push(asked);
        let now = held(&self.now);
        let answer = now.cli.clone().unwrap_or_default().capabilities;
        let (takes, discoveries) = (now.discovery_takes, Arc::clone(&self.discoveries));
        Box::pin(async move {
            let running = discoveries.running.fetch_add(1, Ordering::SeqCst) + 1;
            discoveries
                .most_at_once
                .fetch_max(running, Ordering::SeqCst);
            tokio::time::sleep(takes).await;
            discoveries.running.fetch_sub(1, Ordering::SeqCst);
            answer
        })
    }

    fn on_capabilities_changed(&self, listener: CapabilitiesListener) {
        held(&self.heard).listeners.push(listener);
    }

    fn probe_auth(&self, cli_path: &str) -> Option<Asked<Option<bool>>> {
        if !self.has(Feature::ProbesAuth) {
            return None;
        }
        held(&self.heard).sign_ins.push(cli_path.to_owned());
        let answer = held(&self.now).cli.clone().unwrap_or_default().signed_in;
        Some(Box::pin(async move { answer }))
    }

    fn ensure_trust(&self, _working_directory: &str, _place: Option<&CliPlace>) -> Asked<()> {
        unreachable!("the list starts no agent")
    }

    fn build_command(&self, _options: &SpawnCommandOptions) -> Result<String, Caught> {
        unreachable!("the list starts no agent")
    }

    fn detect_first_output(&self, _data: &str) -> bool {
        unreachable!("the list reads no terminal")
    }

    fn locate_session_history_file(&self, _conversation: Conversation) -> Asked<Option<String>> {
        unreachable!("the list reads no conversation")
    }
}
