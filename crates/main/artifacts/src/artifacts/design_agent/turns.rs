//! Writes the turns of a Design agent to the token ledger, at the end of each and as its session ends.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use kangentic_shared_types::Session;

use super::DesignAgents;
use crate::artifacts::design_agent_conversation::report_stage;
use crate::artifacts::outside::TurnWrite;
use crate::lock;

/// The sessions whose turns are being written, each with the write that comes next. A write reads all that is
/// new, so of those that are asked for meanwhile only the last is made.
#[derive(Default)]
pub(super) struct TurnWrites(Mutex<HashMap<String, Option<TurnWrite>>>);

impl DesignAgents {
    /// `recordDesignAgentTurns(context, session)`
    pub(super) fn record_turns(self: &Arc<Self>, session: &Session) {
        let parts = &self.parts;
        let agent = parts.sessions.agent_name(&session.id);
        let adapter = agent.and_then(|agent| parts.designers.get(&agent));
        let session_type = adapter.map(|adapter| adapter.session_type());
        let (Some(session_type), Some(agent_session_id)) =
            (session_type, session.agent_session_id.clone())
        else {
            return;
        };
        if session_type.is_empty() || agent_session_id.is_empty() || session.cwd.is_empty() {
            return;
        }
        let write = TurnWrite {
            project_id: session.project_id.clone(),
            session_id: session.id.clone(),
            agent_session_id,
            session_type,
            cwd: session.cwd.clone(),
            cli_target: parts.sessions.cli_target(&session.id),
            transcript_path: parts.host.reported_transcript_path(&session.id),
        };
        {
            let mut writes = lock(&self.turns.0);
            if let Some(next) = writes.get_mut(&session.id) {
                *next = Some(write);
                return;
            }
            writes.insert(session.id.clone(), None);
        }
        self.parts
            .runtime
            .spawn(Arc::clone(self).write_turns(write));
    }

    async fn write_turns(self: Arc<Self>, mut write: TurnWrite) {
        loop {
            if let Err(error) = self.parts.host.index_turns(&write).await {
                report_stage(&self.parts.reporter, &error, "turn_index");
            }
            let mut writes = lock(&self.turns.0);
            match writes.get_mut(&write.session_id).and_then(Option::take) {
                Some(next) => write = next,
                None => {
                    writes.remove(&write.session_id);
                    return;
                }
            }
        }
    }
}
