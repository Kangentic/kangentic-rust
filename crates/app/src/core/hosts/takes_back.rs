//! Takes back the agents that a quit left running on a host. When that may be done is decided in
//! `kangentic-remote-hosts::rejoin_sessions`.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_ipc_session_handlers::app_thread::{AppThread, app_thread};
use kangentic_pty_sessions::manager::{RemoteAdoption, StartInput};
use kangentic_remote_hosts::error::{HostError, Result};
use kangentic_remote_hosts::rejoin_sessions::{
    AgentOfRecord, RecordAdopterHost, RemoteSessionAdoption, SessionOutputPaths,
};
use kangentic_remote_link::Later;
use kangentic_shared_types::{Session, SessionUsageModel};
use kangentic_transition_engine::session_paths::session_output_paths;
use kangentic_transition_engine::transition_engine::LaunchAgent as _;
use tokio::sync::oneshot;

use super::app_is_gone;
use crate::core::live_sessions::LiveSessions;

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
            let taking = sessions.terminals.0.adopt_remote_session(RemoteAdoption {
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
            });
            tokio::task::spawn_local(async move {
                let taken = taking.await;
                // Whoever asked may be gone.
                let _ = answer.send(taken.map_err(|error| HostError::new(error.to_string())));
            });
        });
        Box::pin(async move { answered.await.unwrap_or_else(|_| Err(app_is_gone())) })
    }
}
