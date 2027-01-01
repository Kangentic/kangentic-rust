//! How a question, or a batch of task summaries, is answered: with which agent, CLI, model, effort, search and
//! account (`answer-run.ts`).
//!
//! It is the agent and the model Settings names. No other agent ever takes their place.

use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::agent_detector::AgentInfo;
use kangentic_agent_common::agent::prompt::answer_run_directory::{
    AnswerDirectories, AnswerDirectoryError,
};
use kangentic_agent_common::agent::prompt::answer_session::{AnswerSession, OnAnswerEvent};
use kangentic_config::outside::Later;
use kangentic_shared_content::retrieval::answer_agent::{
    AgentJob, AnswerAgentCandidate, agent_job_choice, answer_setup_gap, resolve_answer_agent,
};
use kangentic_shared_domain::agent::effort_levels_for_model;
use kangentic_shared_types::{
    AgentCallUsage, AgentCapabilities, AnswerCapabilities, AnswerSetupGap,
};

use crate::app::{Caught, KnownProjects, SearchSettings};

/// The one tool an answer may use: the search of the app's own MCP server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnswerSearch {
    pub url: String,
    pub token: String,
}

/// The account a run goes on (`BackgroundRunAccount`). `env` selects it, and never holds a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundRunAccount {
    pub id: String,
    pub env: IndexMap<String, String>,
}

/// Is told what a call cost.
pub type OnUsage = Box<dyn FnOnce(AgentCallUsage) + Send>;

/// One question to an agent (`answerFromContext`).
pub struct AnswerRequest {
    pub prompt: String,
    pub cli_path: String,
    /// The answer home.
    pub cwd: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub search: Option<AnswerSearch>,
    /// A new folder of this run, which its caller removes.
    pub run_directory: Option<String>,
    pub account_env: Option<IndexMap<String, String>>,
    pub on_event: Option<OnAnswerEvent>,
    pub on_usage: Option<OnUsage>,
}

/// What an answer session is started with (`AnswerSessionInput`). It holds for the session's life.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnswerSessionInput {
    pub cli_path: String,
    pub cwd: String,
    pub run_directory: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub search: Option<AnswerSearch>,
    pub account_env: Option<IndexMap<String, String>>,
}

/// An agent, as far as an answer needs it (`AgentAdapter`).
pub trait AnswerAgent: Send + Sync {
    fn name(&self) -> &str;
    fn display_name(&self) -> &str;
    /// Whether [`AnswerAgent::answer_from_context`] works.
    fn supports_answer_from_context(&self) -> bool;
    fn answer_capabilities(&self) -> Option<&AnswerCapabilities>;
    /// Finds the CLI, at this path when Settings names one.
    fn detect(&self, configured_path: Option<&str>) -> Later<AgentInfo>;
    /// What the CLI can do now. None when it cannot say, or this agent never does.
    fn discover_capabilities(&self, cli_path: &str) -> Later<Option<AgentCapabilities>>;
    fn answer_from_context(&self, request: AnswerRequest) -> Later<Result<String, Caught>>;
    /// Starts a CLI that waits for questions. None when this agent has no such thing.
    ///
    /// # Errors
    /// When the CLI does not start.
    fn open_answer_session(
        &self,
        input: AnswerSessionInput,
    ) -> Result<Option<Arc<dyn AnswerSession>>, Caught>;
}

/// Every agent the app has, in its order (`agentRegistry`).
pub type AnswerAgents = Arc<dyn Fn() -> Vec<Arc<dyn AnswerAgent>> + Send + Sync>;

/// The search for a chat over a project, or none while the MCP server is not up:
/// `appendAnswerCaller(mcpServerHandle.urlForProject(projectId), chatId)`, and the server's token.
pub type FindAnswerSearch = Arc<dyn Fn(&str, &str) -> Option<AnswerSearch> + Send + Sync>;

/// The account for a run of an agent, found at a path (`resolveBackgroundRunAccount`). None is the agent's own
/// login.
pub type PickRunAccount =
    Arc<dyn Fn(&str, &str) -> Later<Option<BackgroundRunAccount>> + Send + Sync>;

/// How a question is answered.
#[derive(Clone)]
pub struct AnswerRun {
    pub agent: Arc<dyn AnswerAgent>,
    pub cli_path: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub search: Option<AnswerSearch>,
    /// Names all of the above. A warm session of another key is of no use to this run.
    pub session_key: String,
    /// The folder every answer starts in.
    pub answer_home: String,
    pub account: Option<BackgroundRunAccount>,
}

impl AnswerRun {
    /// The question `prompt`, asked with what this run found.
    #[must_use]
    pub fn request(&self, prompt: String, run_directory: String) -> AnswerRequest {
        AnswerRequest {
            prompt,
            cli_path: self.cli_path.clone(),
            cwd: self.answer_home.clone(),
            model: self.model.clone(),
            effort: self.effort.clone(),
            search: self.search.clone(),
            run_directory: Some(run_directory),
            account_env: self.account.as_ref().map(|account| account.env.clone()),
            on_event: None,
            on_usage: None,
        }
    }

    #[must_use]
    pub fn session_input(&self, run_directory: String) -> AnswerSessionInput {
        AnswerSessionInput {
            cli_path: self.cli_path.clone(),
            cwd: self.answer_home.clone(),
            run_directory,
            model: self.model.clone(),
            effort: self.effort.clone(),
            search: self.search.clone(),
            account_env: self.account.as_ref().map(|account| account.env.clone()),
        }
    }
}

/// Why no agent can answer. The text is shown to the user.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NoAnswerRun {
    #[error("choose {} in Settings > Knowledge Graph", match .0 {
        AnswerSetupGap::Agent => "an agent",
        AnswerSetupGap::Model => "a model",
    })]
    Setup(AnswerSetupGap),
    #[error("{0} CLI not found")]
    CliNotFound(String),
}

impl NoAnswerRun {
    /// What the user has to choose first.
    #[must_use]
    pub const fn setup(&self) -> Option<AnswerSetupGap> {
        match self {
            Self::Setup(gap) => Some(*gap),
            Self::CliNotFound(_) => None,
        }
    }
}

/// Why a run could not be put together.
#[derive(Debug, Clone, thiserror::Error)]
pub enum AnswerRunError {
    #[error("{}", .0.message)]
    Projects(Caught),
    #[error(transparent)]
    Home(#[from] AnswerDirectoryError),
}

/// For whom a run is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnswerRunFor<'a> {
    /// The project whose CLI paths count, and which is searched.
    pub home_project_id: &'a str,
    pub chat_id: &'a str,
    /// A summary needs no search: it summarizes what it is given.
    pub with_search: bool,
    /// Decides the effort alone. A summary runs at the one the agent recommends.
    pub job: AgentJob,
}

/// Puts a run together.
#[derive(Clone)]
pub struct AnswerRuns {
    pub agents: AnswerAgents,
    pub settings: Arc<dyn SearchSettings>,
    pub projects: Arc<dyn KnownProjects>,
    pub search: FindAnswerSearch,
    pub accounts: PickRunAccount,
    pub directories: Arc<AnswerDirectories>,
}

struct Candidate(Arc<dyn AnswerAgent>);

impl AnswerAgentCandidate for Candidate {
    fn name(&self) -> &str {
        self.0.name()
    }

    /// It is looked for once it is chosen.
    fn is_found(&self) -> bool {
        false
    }

    fn supports_answer_from_context(&self) -> bool {
        self.0.supports_answer_from_context()
    }

    fn answer_capabilities(&self) -> Option<&AnswerCapabilities> {
        self.0.answer_capabilities()
    }

    fn supports_summarize(&self) -> bool {
        false
    }
}

impl AnswerRuns {
    /// `resolveAnswerRun`
    ///
    /// # Errors
    /// When the projects cannot be read or the answer home cannot be made. That Settings misses something, or
    /// the CLI, is an answer of its own.
    pub async fn resolve(
        &self,
        wanted: AnswerRunFor<'_>,
    ) -> Result<Result<AnswerRun, NoAnswerRun>, AnswerRunError> {
        let config = self.settings.app();
        let candidates: Vec<Candidate> = (self.agents)().into_iter().map(Candidate).collect();
        let choice = agent_job_choice(config.knowledge_graph.as_ref(), wanted.job);
        if let Some(gap) = answer_setup_gap(&candidates, choice.agent, choice.model, false) {
            return Ok(Err(NoAnswerRun::Setup(gap)));
        }
        let Some(Candidate(agent)) = resolve_answer_agent(&candidates, choice.agent, false) else {
            return Ok(Err(NoAnswerRun::Setup(AnswerSetupGap::Agent)));
        };

        let home = self
            .projects
            .get(wanted.home_project_id)
            .map_err(AnswerRunError::Projects)?;
        let of_home = home
            .filter(|project| !project.path.is_empty())
            .map(|project| self.settings.of_project(&project.path));
        let cli_paths = &of_home.as_ref().unwrap_or(&config).agent.cli_paths;
        let configured_path = cli_paths.get(agent.name()).and_then(Option::as_deref);
        let info = agent.detect(configured_path).await;
        let Some(cli_path) = info.path.filter(|path| info.found && !path.is_empty()) else {
            return Ok(Err(NoAnswerRun::CliNotFound(
                agent.display_name().to_owned(),
            )));
        };

        let capabilities = agent.answer_capabilities();
        let effort = match capabilities.filter(|capabilities| capabilities.effort) {
            Some(capabilities) => {
                let discovered = agent.discover_capabilities(&cli_path).await;
                // Several CLIs end on a level they do not know, so one they do not list is left out.
                let levels = effort_levels_for_model(discovered.as_ref(), choice.model);
                let recommended = capabilities.default_effort.as_deref();
                [choice.effort, recommended]
                    .into_iter()
                    .flatten()
                    .find(|effort| !effort.is_empty() && levels.iter().any(|level| level == effort))
                    .map(str::to_owned)
            }
            None => None,
        };
        let may_search =
            wanted.with_search && capabilities.is_some_and(|capabilities| capabilities.search);
        let search = may_search
            .then(|| (self.search)(wanted.home_project_id, wanted.chat_id))
            .flatten();
        let account = (self.accounts)(agent.name(), &cli_path).await;
        let session_key = serde_json::json!([
            agent.name(),
            cli_path,
            choice.model,
            effort,
            search.as_ref().map(|search| &search.url),
            account.as_ref().map(|account| &account.id),
        ])
        .to_string();
        Ok(Ok(AnswerRun {
            agent: Arc::clone(agent),
            cli_path,
            model: choice.model.map(str::to_owned),
            effort,
            search,
            session_key,
            answer_home: self.directories.ensure_answer_home_directory().await?,
            account,
        }))
    }
}
