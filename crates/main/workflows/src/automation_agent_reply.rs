//! What a reply about a workflow says when no agent can judge its steps.

use indexmap::IndexSet;

use crate::error::Result;
use crate::turn::turn_app::ConditionGapCause;
use crate::workflows::Workflows;

const NO_AUTOMATION_AGENT: &str = "No Automation agent is ready to judge steps, so cards may wait for the user to drag them on. Set one up in Settings > Workflows > Automation agent.";

impl Workflows {
    /// `describeAutomationAgentForReply`: empty when an agent is ready in each of these projects, because the path of a
    /// CLI is a setting of the project. The caller leaves out a task that is in Done, which has no step left to judge.
    ///
    /// A setup that failed does not count. It is tried again at the step, and no card is left for a person.
    ///
    /// # Errors
    /// When a project cannot be read.
    pub async fn automation_agent_for_reply(&self, project_ids: &[String]) -> Result<String> {
        for project_id in project_ids.iter().collect::<IndexSet<_>>() {
            let project = self.app.projects.get(project_id)?;
            let project_path = project.as_ref().map(|project| project.path.as_str());
            let gap = self.app.judge.gap(project_path).await;
            if gap == Some(ConditionGapCause::Unavailable) {
                return Ok(NO_AUTOMATION_AGENT.to_owned());
            }
        }
        Ok(String::new())
    }
}
