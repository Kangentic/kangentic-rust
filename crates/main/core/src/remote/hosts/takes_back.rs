//! Takes back the agents that a quit left running on a host. When that may be done is decided in
//! `kangentic-remote-hosts::rejoin_sessions`.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_ipc_session_handlers::app_thread::{AppThread, app_thread};
use kangentic_pty_sessions::agent::SessionAgent;
use kangentic_pty_sessions::manager::{RemoteAdoption, StartInput};
use kangentic_remote_hosts::error::{HostError, Result};
use kangentic_remote_hosts::sessions::rejoin_sessions::{
    AgentOfRecord, RecordAdopterHost, RemoteSessionAdoption, SessionOutputPaths,
};
use kangentic_remote_link::Later;
use kangentic_shared_types::{Session, SessionUsageModel};
use kangentic_transition_engine::sessions::session_paths::session_output_paths;
use kangentic_transition_engine::transition_engine::LaunchAgent as _;
use tokio::sync::oneshot;

use kangentic_pty_session_access::sessions::LiveSessions;
use kangentic_remote_live::updates::app_is_gone;

pub struct TakesBack {
    registry: Arc<AgentRegistry>,
    sessions: AppThread<LiveSessions>,
}

impl TakesBack {
    pub fn new(registry: &Arc<AgentRegistry>, sessions: &Rc<LiveSessions>) -> Self {
        let (of_desk, jobs) = app_thread();
        tokio::task::spawn_local(jobs.serve(sessions));
        Self {
            registry: Arc::clone(registry),
            sessions: of_desk,
        }
    }
}

/// What the running sessions take an agent back with.
fn remote_adoption(
    adoption: RemoteSessionAdoption,
    agent: Option<Rc<dyn SessionAgent>>,
) -> RemoteAdoption {
    RemoteAdoption {
        start: StartInput {
            input: adoption.input,
            agent,
            rebuild_command: None,
        },
        run_so_far: Some(adoption.run_so_far),
        model_so_far: adoption.model_so_far.map(|model| SessionUsageModel {
            id: model.id,
            display_name: model.display_name,
            effort: None,
            reported_by_agent: None,
        }),
        occupancy_so_far: adoption.occupancy_so_far.map(|percent| percent.get()),
        opening_text: Some(adoption.opening_text),
    }
}

impl RecordAdopterHost for TakesBack {
    fn agent_by_session_type(&self, session_type: &str) -> Option<AgentOfRecord> {
        let facts = self.registry.get_by_session_type(session_type)?.facts();
        Some(AgentOfRecord {
            name: facts.name.to_owned(),
            display_name: facts.display_name.to_owned(),
            remote_cli_name: facts.remote_cli_name.map(str::to_owned),
            exit_sequence: Some(facts.exit_sequence.clone()),
        })
    }

    fn session_output_paths(&self, session_directory: &str) -> SessionOutputPaths {
        session_output_paths(Platform::current(), session_directory)
    }

    fn adopt_remote_session(
        &self,
        adoption: RemoteSessionAdoption,
    ) -> Later<Result<Option<Session>>> {
        let (answer, answered) = oneshot::channel();
        self.sessions.tell(move |sessions| {
            let name = adoption.input.agent_name.as_deref();
            let agent = name.and_then(|name| sessions.agents.find(name));
            let agent = agent.map(|agent| (sessions.agents.as_session_agent())(agent.parser()));
            let adoption = remote_adoption(adoption, agent);
            let taking = sessions.terminals.0.adopt_remote_session(adoption);
            tokio::task::spawn_local(async move {
                let taken = taking.await;
                // Whoever asked may be gone.
                let _ = answer.send(taken.map_err(|error| HostError::new(error.to_string())));
            });
        });
        Box::pin(async move { answered.await.unwrap_or_else(|_| Err(app_is_gone())) })
    }
}

#[cfg(test)]
mod tests {
    use kangentic_remote_hosts::sessions::rejoin_sessions::{ModelSoFar, RunSoFar};
    use kangentic_run_guard::RunGuard;
    use kangentic_shared_types::Number;
    use serde_json::json;

    use super::*;
    use crate::agent::agents::{AgentSide, NothingStarts};
    use crate::agent::starting::Starting;

    /// One whose sessions are gone, as at the end of the app.
    fn without_sessions() -> TakesBack {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let starting = Starting::new(&guard, folder.path()).unwrap();
        let known = AgentSide::new(&starting, folder.path(), Arc::new(NothingStarts)).unwrap();
        TakesBack {
            registry: known.registry,
            sessions: app_thread().0,
        }
    }

    /// The row of a session has only the type. Without the agent's program its process on the host is not found.
    #[tokio::test]
    async fn a_record_leads_to_its_agent_and_to_the_program_it_is_on_a_host() {
        let takes_back = without_sessions();
        let claude = takes_back.agent_by_session_type("claude_agent").unwrap();
        assert_eq!(claude.name, "claude");
        assert_eq!(claude.display_name, "Claude Code");
        assert_eq!(claude.remote_cli_name.as_deref(), Some("claude"));
        assert!(claude.exit_sequence.is_some_and(|steps| !steps.is_empty()));
        assert_eq!(takes_back.agent_by_session_type("no such agent"), None);
    }

    fn adoption() -> RemoteSessionAdoption {
        let input = json!({
            "taskId": "t", "projectId": "p", "command": "claude", "cwd": "/srv/work",
            "startPath": "startup_recovery",
        });
        RemoteSessionAdoption {
            input: serde_json::from_value(input).unwrap(),
            run_so_far: RunSoFar {
                tool_breakdown: Vec::new(),
                compaction_count: Number::from(3),
            },
            model_so_far: Some(ModelSoFar {
                id: "opus".to_owned(),
                display_name: "Opus".to_owned(),
            }),
            occupancy_so_far: Some(Number::from(41)),
            opening_text: "claude\nsee the last run".to_owned(),
        }
    }

    /// Without the opening text an id that the prompt names is taken for the agent's own, and a later resume opens that
    /// conversation. The rest is what the card shows until the agent speaks again.
    #[test]
    fn a_session_is_taken_back_with_all_that_its_record_holds() {
        let taken = remote_adoption(adoption(), None);
        assert_eq!(
            taken.opening_text.as_deref(),
            Some("claude\nsee the last run")
        );
        assert_eq!(taken.start.input, adoption().input);
        assert_eq!(taken.run_so_far, Some(adoption().run_so_far));
        let model = taken.model_so_far.unwrap();
        assert_eq!((&*model.id, &*model.display_name), ("opus", "Opus"));
        assert_eq!(taken.occupancy_so_far, Some(41.0));
    }

    /// An answer without a session would say that the agent is not there, and its record would be closed.
    #[tokio::test]
    async fn an_agent_that_comes_back_while_the_app_closes_is_not_taken_for_a_lost_one() {
        let taken = without_sessions().adopt_remote_session(adoption()).await;
        assert_eq!(taken.unwrap_err().message(), "The app is closing.");
    }
}
