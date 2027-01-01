//! What the rest of the core asks of the sessions and the agents, one field for each question.
//!
//! Where `may_start.rs` lets no agent start, [`NoAgents`] answers them all. Elsewhere the sessions that run
//! do. Who asks does not know which of the two it is.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_accounts::service::accounts::AccountsOfApp;
use kangentic_agent_core::project_context::{AgentSlotSessions, Approvals};
use kangentic_automations::app::{AnswerAgents, BackgroundAccounts, PasteErrors, StoppedTasks};
use kangentic_automations::turn_end::turn_app::{
    AgentSessions, CommentHost, KeyScheduler, MessageRules, PromptVariables, TerminalPaste,
    TurnWaits,
};
use kangentic_config::config::RuntimeSettings;
use kangentic_ipc_handlers::app::RestartedSessions;
use kangentic_ipc_handlers::board::{AutomationReruns, PlanApprovals};
use kangentic_ipc_handlers::browser::PaneSessions;
use kangentic_ipc_handlers::sessions::auto_spawn_reconcile::{TaskStarts, TypedMessages};
use kangentic_ipc_handlers::sessions::session_metrics::{MeteredSessions, TranscriptAgents};
use kangentic_ipc_handlers::sessions::session_reconcile::Resumes;
use kangentic_ipc_session_handlers::task_parts::TaskAgents;
use kangentic_ipc_session_handlers::usage_stats::LiveUsage;
use kangentic_ipc_task_handlers::leftover_processes::ReportedProcesses;
use kangentic_ipc_task_handlers::projects::{
    AgentPasses, HostedTerminals, ProjectSessions, TerminalRestores,
};
use kangentic_ipc_task_handlers::sessions::own_call_turn_wait::OwnCalls;
use kangentic_ipc_task_handlers::task_move::outside::{Keystrokes, MoveSessions};
use kangentic_ipc_task_lifecycle::app::{Agents, ColumnSlots, Sessions};
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::outside::{
    DesignAgentEnds, TaskSessions, TerminalStops,
};
use kangentic_ipc_task_lifecycle::messages::owed_message_delivery::BackgroundMessages;
use kangentic_ipc_task_lifecycle::tasks::task_windows::TaskBrowsers;
use kangentic_monitor::MonitorSessions;
use kangentic_pr::git_actions::action_target::GitActionSessions;
use kangentic_retrieval_index::retrieval_service::IndexedSessions;
use kangentic_transition_engine::messages::injection_plan::EffortReports;
use kangentic_transition_engine::messages::turn_completion::TurnSessions;
use kangentic_transition_engine::sessions::session_lifecycle::BrowserHolds;
use kangentic_workflows::app as workflows;

use crate::projects::NothingRuns;
use kangentic_agent_no_agents::no_agents::{NoAgents, NoPanes};

/// See the module. A copy is the same one.
#[derive(Clone)]
pub struct AgentParts {
    // The list of sessions, as each part sees it.
    pub sessions: Rc<dyn Sessions>,
    pub restarted: Rc<dyn RestartedSessions>,
    pub metered: Rc<dyn MeteredSessions>,
    pub of_projects: Rc<dyn ProjectSessions>,
    /// The settings that a running session has to hear of.
    pub runtime: Rc<dyn RuntimeSettings>,
    pub of_workflows: Rc<dyn workflows::Sessions>,
    pub of_tasks: Rc<dyn TaskAgents>,
    pub live_usage: Rc<dyn LiveUsage>,
    /// What the tools of agents ask of the slots.
    pub tool_slots: Rc<dyn AgentSlotSessions>,
    pub of_moves: Rc<dyn MoveSessions>,
    /// What the agent limit of a column counts.
    pub slots: Rc<dyn ColumnSlots>,
    pub efforts: Rc<dyn EffortReports>,
    /// The mark of a task that a column has stopped.
    pub stopped: Rc<dyn StoppedTasks>,
    /// The sessions whose own call the app answers right now.
    pub own_calls: OwnCalls,
    /// Ends a task's agent and what it left running, before its worktree goes.
    pub cleanup: Rc<dyn TaskSessions>,
    // The same list for the parts with threads of their own.
    pub of_git_actions: Arc<dyn GitActionSessions>,
    pub of_links: Arc<dyn kangentic_app_traits::Sessions>,
    pub indexed: Arc<dyn IndexedSessions>,
    pub monitored: Arc<dyn MonitorSessions>,

    // What types into a terminal.
    pub typing: Rc<dyn AgentSessions>,
    pub waits: Rc<dyn TurnWaits>,
    pub turns: Rc<dyn TurnSessions>,
    pub keys: Rc<dyn KeyScheduler>,
    pub paste: Rc<dyn TerminalPaste>,
    pub paste_errors: Rc<dyn PasteErrors>,
    /// The files that a message to an agent names.
    pub captures: Rc<dyn CommentHost>,
    pub rules: Rc<dyn MessageRules>,
    pub typed: Rc<dyn TypedMessages>,
    pub keystrokes: Rc<dyn Keystrokes>,
    pub background_messages: Rc<dyn BackgroundMessages>,

    // The agents themselves.
    pub agents: Rc<dyn Agents>,
    pub transcripts: Rc<dyn TranscriptAgents>,
    pub answerers: Rc<dyn AnswerAgents>,
    pub background_accounts: Rc<dyn BackgroundAccounts>,
    /// Made after most that asks it.
    pub accounts: AccountsOfApp,
    pub design_agents: Rc<dyn DesignAgentEnds>,
    pub variables: Rc<dyn PromptVariables>,

    // What starts an agent, or brings one back.
    pub starts: Rc<dyn TaskStarts>,
    pub resumes: Rc<dyn Resumes>,
    pub passes: Rc<dyn AgentPasses>,
    pub terminal_restores: Rc<dyn TerminalRestores>,
    pub hosted_terminals: Rc<dyn HostedTerminals>,
    pub plan_approvals: Rc<dyn PlanApprovals>,
    pub reruns: Rc<dyn AutomationReruns>,
    pub stop_scripts: Rc<dyn TerminalStops>,

    /// What a finished task left running.
    pub leftovers: Rc<dyn ReportedProcesses>,
    /// The owner's yes, read from a session.
    pub approvals: Rc<dyn Approvals>,

    // What the browser asks of the sessions, and what a session and a task have of the browser. The browser is made
    // before all that asks.
    pub of_panes: Rc<dyn PaneSessions>,
    pub browser_holds: Rc<dyn BrowserHolds>,
    pub task_browsers: Rc<dyn TaskBrowsers>,
}

impl AgentParts {
    /// The core that runs no agent.
    pub fn none(none: NoAgents) -> Self {
        let shared = Arc::new(none.clone());
        let none = Rc::new(none);
        Self {
            sessions: none.clone(),
            restarted: none.clone(),
            metered: none.clone(),
            of_projects: none.clone(),
            runtime: Rc::new(NothingRuns::default()),
            of_workflows: none.clone(),
            of_tasks: none.clone(),
            live_usage: none.clone(),
            tool_slots: none.clone(),
            of_moves: none.clone(),
            slots: none.clone(),
            efforts: none.clone(),
            stopped: none.clone(),
            own_calls: OwnCalls::default(),
            cleanup: none.clone(),
            of_git_actions: shared.clone(),
            of_links: shared.clone(),
            indexed: shared.clone(),
            monitored: shared,
            typing: none.clone(),
            waits: none.clone(),
            turns: none.clone(),
            keys: none.clone(),
            paste: none.clone(),
            paste_errors: none.clone(),
            captures: none.clone(),
            rules: none.clone(),
            typed: none.clone(),
            keystrokes: none.clone(),
            background_messages: none.clone(),
            agents: none.clone(),
            transcripts: none.clone(),
            answerers: none.clone(),
            background_accounts: none.clone(),
            accounts: AccountsOfApp::default(),
            design_agents: none.clone(),
            variables: none.clone(),
            starts: none.clone(),
            resumes: none.clone(),
            passes: none.clone(),
            terminal_restores: none.clone(),
            hosted_terminals: none.clone(),
            plan_approvals: none.clone(),
            reruns: none.clone(),
            stop_scripts: none.clone(),
            leftovers: none.clone(),
            approvals: none.clone(),
            of_panes: none,
            browser_holds: Rc::new(NoPanes),
            task_browsers: Rc::new(NoPanes),
        }
    }
}
