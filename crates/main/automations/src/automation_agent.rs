//! `automation-agent.ts`: the agent that Settings names for the app's own small jobs.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use kangentic_agent_common::agent::cli::agent_cli_not_found::agent_cli_not_found_message;
use kangentic_agent_common::shared::abort_utils::is_abort_error;
use kangentic_shared_content::retrieval::answer_agent::{
    AnswerAgentCandidate, answer_setup_gap, automation_agent_choice, resolve_answer_agent,
};
use kangentic_shared_domain::agent::effort_levels_for_model;
use kangentic_shared_types::{
    AgentCapabilities, AnswerCapabilities, AnswerSetupGap, AppConfig, BackgroundCallJob,
};
use serde::Serialize;

use crate::app::{
    AgentRun, AnswerAgent, AnswerAgents, AnswerFolders, BackgroundAccounts, BackgroundRunAccount,
    Failure,
};
use crate::background_calls::{BackgroundCallMeta, BackgroundCalls};

/// What the Automation agent is wanted for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutomationAgentJob {
    Check,
    Naming,
    Drafting,
}

/// Why it cannot do it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AutomationAgentGapCause {
    /// Something is not set up, so another try gives the same.
    Unavailable,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationAgentGap {
    pub reason: String,
    pub cause: AutomationAgentGapCause,
}

/// The Automation agent, ready to run.
#[derive(Clone)]
pub struct ResolvedAutomationAgent {
    pub adapter: Rc<dyn AnswerAgent>,
    pub agent_name: String,
    pub cli_path: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// `None` is the agent's own login.
    pub account: Option<BackgroundRunAccount>,
}

impl fmt::Debug for ResolvedAutomationAgent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut fields = formatter.debug_struct("ResolvedAutomationAgent");
        fields
            .field("agent_name", &self.agent_name)
            .finish_non_exhaustive()
    }
}

/// A run that names something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamingCall {
    pub project_id: Option<String>,
    /// A task's title or a terminal's name.
    pub job: BackgroundCallJob,
    pub task_id: Option<String>,
}

const DETECTION_TTL_MS: f64 = 5.0 * 60_000.0;
const FAILED_DISCOVERY_TTL_MS: f64 = 30_000.0;

/// The chosen agent, able to do the job, with its CLI found.
struct LocatedAgent<'a> {
    adapter: Rc<dyn AnswerAgent>,
    agent_name: String,
    model: Option<&'a str>,
    effort: Option<&'a str>,
    cache_key: CliKey,
    cli_path: String,
    /// What is known of this CLI. `None` when nothing is, or when it is old.
    cached: Option<CachedCli>,
}

/// The agent's name and the path Settings has for it.
type CliKey = (String, String);

#[derive(Clone)]
struct CachedCli {
    path: String,
    /// Only the effort levels of it.
    capabilities: AgentCapabilities,
    at_ms: f64,
    ttl_ms: f64,
}

impl AutomationAgentJob {
    const fn agent_reason(self) -> &'static str {
        match self {
            Self::Check => {
                "Set up an Automation agent in Settings > Workflows to check this condition."
            }
            Self::Naming => "Set up an Automation agent in Settings > Workflows to name tasks.",
            Self::Drafting => {
                "Set up an Automation agent in Settings > Workflows to draft commit and pull request text."
            }
        }
    }

    const fn model_reason(self) -> &'static str {
        match self {
            Self::Check => {
                "Choose a model for the Automation agent in Settings > Workflows to check this condition."
            }
            Self::Naming => {
                "Choose a model for the Automation agent in Settings > Workflows to name tasks."
            }
            Self::Drafting => {
                "Choose a model for the Automation agent in Settings > Workflows to draft commit and pull request text."
            }
        }
    }

    fn unsupported(self, agent_name: &str) -> String {
        let cannot = match self {
            Self::Check => "answer checks",
            Self::Naming => "name tasks",
            Self::Drafting => "draft commit and pull request text",
        };
        format!("The Automation agent \"{agent_name}\" cannot {cannot}.")
    }

    fn not_found(self, display_name: &str) -> String {
        match self {
            Self::Check => {
                format!("{display_name} CLI not found, so the condition could not be checked.")
            }
            Self::Naming | Self::Drafting => agent_cli_not_found_message(display_name),
        }
    }

    fn setup_failed(self, detail: &str) -> String {
        let outcome = match self {
            Self::Check => "the condition was not checked",
            Self::Naming => "the task was not named",
            Self::Drafting => "nothing was drafted",
        };
        format!("The Automation agent could not be set up, so {outcome}: {detail}")
    }
}

struct Candidate(Rc<dyn AnswerAgent>);

impl AnswerAgentCandidate for Candidate {
    fn name(&self) -> &str {
        self.0.name()
    }

    /// The original does not say, and nobody asks for it.
    fn is_found(&self) -> bool {
        false
    }

    fn supports_answer_from_context(&self) -> bool {
        self.0.can_answer()
    }

    fn answer_capabilities(&self) -> Option<&AnswerCapabilities> {
        self.0.answer_capabilities()
    }

    fn supports_summarize(&self) -> bool {
        self.0.can_summarize()
    }
}

const fn unavailable(reason: String) -> AutomationAgentGap {
    AutomationAgentGap {
        reason,
        cause: AutomationAgentGapCause::Unavailable,
    }
}

/// Finds the Automation agent and runs it.
pub struct AutomationAgent {
    pub(crate) agents: Rc<dyn AnswerAgents>,
    pub(crate) accounts: Rc<dyn BackgroundAccounts>,
    pub(crate) folders: Rc<dyn AnswerFolders>,
    pub(crate) calls: BackgroundCalls,
    cli_cache: RefCell<HashMap<CliKey, CachedCli>>,
}

impl AutomationAgent {
    #[must_use]
    pub fn new(
        agents: Rc<dyn AnswerAgents>,
        accounts: Rc<dyn BackgroundAccounts>,
        folders: Rc<dyn AnswerFolders>,
        calls: BackgroundCalls,
    ) -> Self {
        Self {
            agents,
            accounts,
            folders,
            calls,
            cli_cache: RefCell::default(),
        }
    }

    /// `resolveAutomationAgent`, from the settings of the app or of a project.
    ///
    /// # Errors
    /// Why it cannot do the job, for the user.
    pub async fn resolve(
        &self,
        config: &AppConfig,
        job: AutomationAgentJob,
    ) -> Result<ResolvedAutomationAgent, AutomationAgentGap> {
        let located = self.locate(config, job).await?;
        let cli = match located.cached {
            Some(cached) => cached,
            None => {
                self.discover(&*located.adapter, located.cache_key, located.cli_path)
                    .await
            }
        };
        let (adapter, agent_name) = (located.adapter, located.agent_name);
        let capabilities = adapter
            .answer_capabilities()
            .filter(|capabilities| capabilities.effort);
        let effort = capabilities.and_then(|capabilities| {
            let levels = effort_levels_for_model(Some(&cli.capabilities), located.model);
            [located.effort, capabilities.default_effort.as_deref()]
                .into_iter()
                .flatten()
                .find(|effort| !effort.is_empty() && levels.iter().any(|level| level == effort))
                .map(str::to_owned)
        });
        let account = if adapter.has_folder_accounts() {
            self.accounts.for_run(&agent_name, &cli.path).await
        } else {
            None
        };
        Ok(ResolvedAutomationAgent {
            adapter,
            agent_name,
            cli_path: cli.path,
            model: located.model.map(str::to_owned),
            effort,
            account,
        })
    }

    /// What keeps the job from running, or `None` when an agent is ready. It makes the same checks as
    /// [`resolve`](Self::resolve), so the two never disagree. It does not ask the CLI for its effort levels,
    /// which starts it and can take seconds.
    pub async fn gap(
        &self,
        config: &AppConfig,
        job: AutomationAgentJob,
    ) -> Option<AutomationAgentGap> {
        self.locate(config, job).await.err()
    }

    /// The checks that decide whether the job can run at all. A CLI that was looked for here is not kept, because its
    /// effort levels are not known yet.
    async fn locate<'a>(
        &self,
        config: &'a AppConfig,
        job: AutomationAgentJob,
    ) -> Result<LocatedAgent<'a>, AutomationAgentGap> {
        let choice = automation_agent_choice(config.automation.as_ref());
        let candidates: Vec<Candidate> = self.agents.list().into_iter().map(Candidate).collect();
        match answer_setup_gap(&candidates, choice.agent, choice.model, false) {
            Some(AnswerSetupGap::Agent) => return Err(unavailable(job.agent_reason().to_owned())),
            Some(AnswerSetupGap::Model) => return Err(unavailable(job.model_reason().to_owned())),
            None => {}
        }
        let agent = resolve_answer_agent(&candidates, choice.agent, false);
        let adapter = agent.map(|candidate| candidate.0.clone());
        let agent_name = adapter
            .as_ref()
            .map_or_else(String::new, |adapter| adapter.name().to_owned());
        let Some(adapter) = adapter.filter(|adapter| match job {
            AutomationAgentJob::Naming => adapter.can_summarize(),
            AutomationAgentJob::Check | AutomationAgentJob::Drafting => adapter.can_answer(),
        }) else {
            return Err(unavailable(job.unsupported(&agent_name)));
        };

        let override_path = config.agent.cli_paths.get(&agent_name).cloned().flatten();
        let cache_key = (
            agent_name.clone(),
            override_path.clone().unwrap_or_default(),
        );
        let cached = self.cli_cache.borrow().get(&cache_key).cloned();
        let now_ms = self.calls.timers.now_ms();
        let cached = cached.filter(|cached| now_ms - cached.at_ms <= cached.ttl_ms);
        let cli_path = if let Some(cached) = &cached {
            cached.path.clone()
        } else {
            let info = adapter.detect(override_path.as_deref()).await;
            let info = info.map_err(|error| AutomationAgentGap {
                reason: job.setup_failed(&error.to_string()),
                cause: AutomationAgentGapCause::Failed,
            })?;
            let found = info.path.filter(|path| info.found && !path.is_empty());
            found.ok_or_else(|| unavailable(job.not_found(adapter.display_name())))?
        };
        Ok(LocatedAgent {
            adapter,
            agent_name,
            model: choice.model,
            effort: choice.effort,
            cache_key,
            cli_path,
            cached,
        })
    }

    /// Asks the CLI for its effort levels, and keeps both for the next time.
    async fn discover(&self, adapter: &dyn AnswerAgent, key: CliKey, path: String) -> CachedCli {
        let takes_effort = adapter
            .answer_capabilities()
            .is_some_and(|capabilities| capabilities.effort);
        let discovered = if takes_effort && adapter.can_discover_capabilities() {
            adapter.discover_capabilities(&path).await
        } else {
            Ok(None)
        };
        let ttl_ms = if discovered.is_err() {
            FAILED_DISCOVERY_TTL_MS
        } else {
            DETECTION_TTL_MS
        };
        let discovered = discovered.ok().flatten().unwrap_or_default();
        let cached = CachedCli {
            path,
            capabilities: AgentCapabilities {
                effort_levels: discovered.effort_levels,
                effort_levels_by_model: discovered.effort_levels_by_model,
                ..AgentCapabilities::default()
            },
            at_ms: self.calls.timers.now_ms(),
            ttl_ms,
        };
        self.cli_cache.borrow_mut().insert(key, cached.clone());
        cached
    }

    /// `noteBackgroundRunFailed`: the account may be out of room, which a run that was stopped does not say.
    pub fn note_run_failed(&self, account: Option<&BackgroundRunAccount>, error: &Failure) {
        if let Some(account) = account
            && !is_abort_error(&**error)
        {
            self.accounts.check_plan_after_failed_run(&account.id);
        }
    }

    /// `runNamingCall`: asks the agent for a name.
    ///
    /// # Errors
    /// When the agent cannot name anything, or its run fails.
    pub async fn run_naming_call(
        &self,
        agent: &ResolvedAutomationAgent,
        prompt: String,
        call: NamingCall,
    ) -> Result<String, Failure> {
        if !agent.adapter.can_summarize() {
            return Err(AutomationAgentJob::Naming
                .unsupported(&agent.agent_name)
                .into());
        }
        let home = self.folders.home().await?;
        let meta = BackgroundCallMeta {
            project_id: call.project_id,
            job: call.job,
            task_id: call.task_id,
            swimlane_id: None,
            agent: agent.agent_name.clone(),
            requested_model: agent.model.clone(),
            effort: agent.effort.clone(),
        };
        let (folders, run) = (self.folders.clone(), agent.clone());
        let started = self.calls.start(meta, |on_usage| async move {
            let work = move |run_directory| {
                let adapter = run.adapter.clone();
                let run = run.of(prompt, home, run_directory, on_usage);
                Box::pin(async move { adapter.summarize(run).await }) as _
            };
            folders.with_run_folder(Box::new(work)).await
        });
        let answer = started.done.await;
        if let Err(error) = &answer {
            self.note_run_failed(agent.account.as_ref(), error);
        }
        answer
    }
}

impl ResolvedAutomationAgent {
    /// One run of it.
    pub(crate) fn of(
        self,
        prompt: String,
        cwd: String,
        run_directory: String,
        on_usage: crate::app::OnUsage,
    ) -> AgentRun {
        AgentRun {
            prompt,
            cli_path: self.cli_path,
            cwd,
            run_directory,
            model: self.model,
            effort: self.effort,
            account_env: self.account.map(|account| account.env),
            on_usage,
        }
    }
}

impl fmt::Debug for AutomationAgent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AutomationAgent")
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::AutomationAgentJob::{Check, Drafting};

    /// The words a user reads where the chosen agent cannot do the job.
    #[test]
    fn says_which_job_the_automation_agent_cannot_do() {
        assert_eq!(
            Check.unsupported("Aider"),
            r#"The Automation agent "Aider" cannot answer checks."#
        );
        assert_eq!(
            Drafting.unsupported("Aider"),
            r#"The Automation agent "Aider" cannot draft commit and pull request text."#
        );
    }
}
