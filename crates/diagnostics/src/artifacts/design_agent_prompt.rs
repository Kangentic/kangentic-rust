//! What a Design agent is told about its job. An agent reads it, so it stays English.

use std::collections::HashSet;
use std::sync::Mutex;

use crate::lock;

/// The whole job, given once.
pub const DESIGN_AGENT_PROMPT: &str = "You are the Design agent for this task. You only draw.
Never write or change code. The task's own agent does that. If a note asks for a change, draw it.
Start from the app's page as it is, change a copy, and save it with kangentic_artifact_save. Only a board whose options differ in which screens or steps exist is drawn as a wireframe.
The owner is watching and waiting. The sooner a right drawing is saved the better, so spend no time that can be avoided.
If a note names another project, look there with the kangentic tools. Read only.";

/// The one line ahead of every later message.
pub const DESIGN_AGENT_REMINDER: &str = "You only draw. Never write or change code.";

/// The sessions whose agent takes no system prompt, and has not had a message yet. Their first message
/// starts with the whole prompt.
#[derive(Default)]
pub struct DesignAgentBriefs(Mutex<HashSet<String>>);

impl DesignAgentBriefs {
    /// `briefInFirstMessage(sessionId)`
    pub fn brief_in_first_message(&self, session_id: &str) {
        lock(&self.0).insert(session_id.to_owned());
    }

    /// `forgetBriefing(sessionId)`: the prompt went in, or the session ended.
    pub fn forget(&self, session_id: &str) {
        lock(&self.0).remove(session_id);
    }

    /// `designAgentBrief(sessionId)`: what goes ahead of the next message.
    #[must_use]
    pub fn brief(&self, session_id: &str) -> &'static str {
        if lock(&self.0).contains(session_id) {
            DESIGN_AGENT_PROMPT
        } else {
            DESIGN_AGENT_REMINDER
        }
    }
}
