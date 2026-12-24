//! Whether this computer can run a task yet: `welcome-readiness.ts`.

use kangentic_shared_types::AgentDetectionInfo;
use serde::Serialize;

/// What is missing. The first that holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum WelcomeBlockedReason {
    Detecting,
    NoGitNoAgent,
    NoGit,
    NoAgent,
    SignIn,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WelcomeReadiness {
    /// Whether both git and the agents were looked for.
    pub detection_resolved: bool,
    /// The agents that are here, without those that are signed out. One that cannot tell counts as signed in.
    pub ready_agents: Vec<AgentDetectionInfo>,
    pub signed_out_agents: Vec<AgentDetectionInfo>,
    pub ready_to_run: bool,
    pub blocked_reason: Option<WelcomeBlockedReason>,
    /// The agent to sign in to, when that is all that is missing.
    pub sign_in_agent: Option<AgentDetectionInfo>,
    /// Whether a sign-in is the next step, and not a side remark.
    pub sign_in_is_action: bool,
    /// The agents that are here, those that need the person first.
    pub ordered_found_agents: Vec<AgentDetectionInfo>,
}

/// `is_git_found` is `None` until git was looked for.
#[must_use]
pub fn derive_welcome_readiness(
    is_git_found: Option<bool>,
    agent_list: &[AgentDetectionInfo],
    is_agent_list_loaded: bool,
) -> WelcomeReadiness {
    let detection_resolved = is_git_found.is_some() && is_agent_list_loaded;
    let is_git_ready = is_git_found.unwrap_or(false);
    let found_agents = agent_list.iter().filter(|agent| agent.found).cloned();
    let (signed_out_agents, ready_agents): (Vec<_>, Vec<_>) =
        found_agents.partition(|agent| agent.authenticated == Some(Some(false)));
    let has_agent = !(ready_agents.is_empty() && signed_out_agents.is_empty());
    let sign_in_is_action = ready_agents.is_empty() && !signed_out_agents.is_empty();
    let blocked_reason = if !detection_resolved {
        Some(WelcomeBlockedReason::Detecting)
    } else if !is_git_ready && !has_agent {
        Some(WelcomeBlockedReason::NoGitNoAgent)
    } else if !is_git_ready {
        Some(WelcomeBlockedReason::NoGit)
    } else if !has_agent {
        Some(WelcomeBlockedReason::NoAgent)
    } else if sign_in_is_action {
        Some(WelcomeBlockedReason::SignIn)
    } else {
        None
    };
    let sign_in_agent = (blocked_reason == Some(WelcomeBlockedReason::SignIn))
        .then(|| signed_out_agents.first().cloned())
        .flatten();
    let ordered_found_agents = if sign_in_is_action {
        [signed_out_agents.as_slice(), &ready_agents].concat()
    } else {
        [ready_agents.as_slice(), &signed_out_agents].concat()
    };
    WelcomeReadiness {
        detection_resolved,
        ready_to_run: detection_resolved && is_git_ready && !ready_agents.is_empty(),
        ready_agents,
        signed_out_agents,
        blocked_reason,
        sign_in_agent,
        sign_in_is_action,
        ordered_found_agents,
    }
}
