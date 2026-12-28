//! Sends the Design agent of a task what the task's own agent wants drawn.

use std::sync::Arc;

use kangentic_shared_content::artifacts::design_guide_changes::design_guide_in_effect;
use kangentic_shared_types::SwimlaneRole;

use super::{DesignAgentStarter, DesignAgents, TaskRow, refused};
use crate::artifacts::ArtifactError;
use crate::artifacts::design_agent_prompt::DesignAgentBriefs;
use crate::artifacts::design_guide_delivery::{DesignGuideDeliveries, GuideDelivery};
use crate::artifacts::design_roles::DesignSendRefusal;
use crate::artifacts::outside::{BriefAbout, DesignDeliveries};

/// Whom a message is for, and what it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignSend {
    pub project_id: String,
    pub task_id: String,
    pub message: String,
}

/// A message as it is pasted into the session of the Design agent.
pub struct DesignAgentDelivery {
    pub session_id: String,
    pub text: String,
    briefs: Arc<DesignAgentBriefs>,
    guides: Arc<DesignGuideDeliveries>,
    guide: GuideDelivery,
}

impl DesignAgentDelivery {
    /// The message went in, so the agent has its job and the guide.
    pub fn landed(&self) {
        self.briefs.forget(&self.session_id);
        self.guides.delivered(&self.guide);
    }
}

/// How the rest of the app reaches the Design agents: `designAgentGateway(context)`.
#[derive(Clone)]
pub struct DesignAgentGateway {
    agents: Arc<DesignAgents>,
    deliveries: Arc<dyn DesignDeliveries>,
}

impl DesignAgentGateway {
    #[must_use]
    pub fn new(agents: Arc<DesignAgents>, deliveries: Arc<dyn DesignDeliveries>) -> Self {
        Self { agents, deliveries }
    }

    /// `isSet`
    ///
    /// # Errors
    ///
    /// When the project cannot be read.
    pub fn is_set(&self, project_id: &str) -> Result<bool, ArtifactError> {
        self.agents.is_set(project_id)
    }

    /// `refusal`: why nothing can be sent to the Design agent of a task now, before anything is started.
    ///
    /// # Errors
    ///
    /// When the project or the task cannot be read.
    pub fn refusal(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<Option<DesignSendRefusal>, ArtifactError> {
        if !self.is_set(project_id)? {
            return Ok(Some(DesignSendRefusal::NoneSet));
        }
        // A task that is gone meanwhile is refused by the start.
        let row = self.agents.task_row(project_id, task_id)?;
        Ok(row.and_then(|TaskRow { task, role }| match role {
            Some(SwimlaneRole::Todo) => Some(DesignSendRefusal::InToDo(task.display_id)),
            Some(SwimlaneRole::Done) => Some(DesignSendRefusal::InDone(task.display_id)),
            None => None,
        }))
    }

    /// `isUp`
    #[must_use]
    pub fn is_up(&self, task_id: &str) -> bool {
        self.agents.is_up(task_id)
    }

    /// `liveSession`
    #[must_use]
    pub fn live_session(&self, task_id: &str) -> Option<String> {
        self.agents.live_session(task_id)
    }

    /// `arriving`: a message is on its way to the Design agent of a task, or the agent starts.
    #[must_use]
    pub fn arriving(&self, project_id: &str, task_id: &str) -> bool {
        self.agents.is_starting(task_id) || self.deliveries.in_flight(project_id, task_id)
    }

    /// `deliver`: starts the Design agent when none runs, and has `paste` paste the message. Its place among
    /// the deliveries to the task is taken at the call, before the future is polled. The original's cannot be
    /// called off, so a caller that may go away spawns the future.
    ///
    /// # Errors
    ///
    /// When the agent does not start, the message cannot be written, or `paste` fails.
    pub fn deliver<T, Failure, Pasting, Paste>(
        &self,
        send: DesignSend,
        paste: Paste,
    ) -> impl Future<Output = Result<T, Failure>> + Send + use<T, Failure, Pasting, Paste>
    where
        Paste: FnOnce(DesignAgentDelivery) -> Pasting + Send,
        T: Send,
        Failure: From<ArtifactError> + Send,
        Pasting: Future<Output = Result<T, Failure>> + Send,
    {
        let gateway = self.clone();
        let turn = self.deliveries.take_turn(&send.project_id, &send.task_id);
        async move {
            // Held until the paste has ended.
            let _place = turn.await;
            let delivery = gateway.write(&send).await?;
            // Before the paste, because the agent may save its answer before the paste is confirmed.
            gateway
                .deliveries
                .close_task_builds(&send.project_id, &send.task_id);
            paste(delivery).await
        }
    }

    /// Gets the agent, and writes the message with what goes ahead of it.
    async fn write(&self, send: &DesignSend) -> Result<DesignAgentDelivery, ArtifactError> {
        let DesignSend {
            project_id,
            task_id,
            message,
        } = send;
        let parts = &self.agents.parts;
        let session = self
            .agents
            .session_for(project_id, task_id, DesignAgentStarter::Send);
        let session_id = session
            .await?
            .ok_or_else(|| refused(DesignSendRefusal::NoneSet.to_string()))?;
        // The settings of the app, not those of the project, as the original reads them here.
        let artifacts = parts.settings.load().artifacts.unwrap_or_default();
        let guide = design_guide_in_effect(&artifacts.design_guide_changes.unwrap_or_default());
        let conversation = parts.guides.conversation(&session_id)?;
        let guide = parts
            .guides
            .delivery(project_id, Some(&session_id), &guide, &conversation);
        let project = parts.projects.get(project_id)?;
        let (kit, served, wireframe_boards) = match &project {
            Some(project) => {
                let boards = async {
                    // The guide has the rule for wireframes too. The line about them only reminds of it.
                    let boards = self
                        .deliveries
                        .newest_wireframe_boards(project, task_id)
                        .await;
                    boards.unwrap_or_default()
                };
                tokio::join!(
                    self.deliveries.kit_line(&project.path),
                    self.deliveries.serve_line(&project.path, task_id),
                    boards,
                )
            }
            None => (None, None, Vec::new()),
        };
        let text = self.deliveries.brief_message(
            message,
            &BriefAbout {
                brief: parts.briefs.brief(&session_id),
                guide: guide.guide.as_deref(),
                design_kit: join_design_lines([kit, served]).as_deref(),
                wireframe_boards: &wireframe_boards,
            },
        );
        Ok(DesignAgentDelivery {
            session_id,
            text,
            briefs: Arc::clone(&parts.briefs),
            guides: Arc::clone(&parts.guides),
            guide,
        })
    }
}

/// `joinDesignLines(...lines)`: the lines that say something. `None` when none does.
fn join_design_lines(lines: [Option<String>; 2]) -> Option<String> {
    let present: Vec<String> = lines
        .into_iter()
        .flatten()
        .filter(|line| !line.is_empty())
        .collect();
    (!present.is_empty()).then(|| present.join("\n"))
}
