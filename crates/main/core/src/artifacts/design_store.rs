//! What the artifacts ask of the agents that run: which one takes a message, the paste into its terminal, and the files
//! that it reads.

use std::rc::Rc;

use async_trait::async_trait;
use futures_util::FutureExt as _;
use kangentic_agent_core::adapter::Feature;
use kangentic_agent_launch::board_prompts::{PasteFailure, TaskSendTarget};
use kangentic_app_traits::{PartError, Sessions as _};
use kangentic_artifacts::artifacts::outside::DesignerSessions;
use kangentic_artifacts::outside::{
    AgentPaste, AgentTerminals, DeliveredFile, SessionFile, SessionFileTarget, SessionFiles,
    TaskAgents,
};
use kangentic_automations::held_messages::{self, task_send_target};
use kangentic_automations::turn_end::turn_app::PasteOptions;
use kangentic_ipc_handlers::register_all::messages::caught;
use kangentic_ipc_task_lifecycle::files::session_file_delivery as delivery;
use kangentic_shared_types::{BoardPromptSendResultOutcome, ChangesCommentResultOutcome};

use super::design_app::{DesignApp, Result, closing};

impl DesignApp {
    /// Whether the agent of a session can do this.
    fn agent_has(&self, session_id: &str, feature: Feature) -> bool {
        let agent = self.agent_name(session_id);
        let adapter = agent.and_then(|name| self.0.registry.get(&name).cloned());
        adapter.is_some_and(|adapter| adapter.has(feature))
    }
}

pub(crate) fn outcome_of(outcome: ChangesCommentResultOutcome) -> BoardPromptSendResultOutcome {
    match outcome {
        ChangesCommentResultOutcome::Sent => BoardPromptSendResultOutcome::Sent,
        ChangesCommentResultOutcome::Held => BoardPromptSendResultOutcome::Held,
    }
}

#[async_trait]
impl TaskAgents for DesignApp {
    fn live_session(&self, task_id: &str) -> Option<String> {
        self.0.sessions.of(task_id, |manager, id| {
            Some(manager.find_live_session_by_task_id(id)?.id)
        })
    }

    fn is_writable(&self, session_id: &str) -> bool {
        let is_writable = self
            .0
            .sessions
            .of(session_id, |manager, id| Some(manager.is_writable(id)));
        is_writable.unwrap_or_default()
    }

    async fn has_agent_left(&self, session_id: &str) -> bool {
        DesignerSessions::has_agent_left(self, session_id).await
    }

    fn is_launch_line_pending(&self, session_id: &str) -> bool {
        DesignerSessions::is_launch_line_pending(self, session_id)
    }

    fn retire(&self, session_id: &str) {
        let id = session_id.to_owned();
        self.0
            .sessions
            .0
            .tell(move |manager| manager.retire_agentless_session(&id));
    }

    fn send_target(&self, task_id: &str) -> TaskSendTarget {
        let task_id = task_id.to_owned();
        let target = self
            .0
            .desk
            .ask(move |desk| task_send_target(&*desk.typing, &task_id));
        match target {
            Some(held_messages::TaskSendTarget::Paste { session_id }) => {
                TaskSendTarget::Paste { session_id }
            }
            Some(held_messages::TaskSendTarget::Hold {
                session_id,
                outcome,
            }) => TaskSendTarget::Hold {
                session_id,
                outcome: outcome_of(outcome),
            },
            None => TaskSendTarget::Hold {
                session_id: None,
                outcome: BoardPromptSendResultOutcome::Held,
            },
        }
    }

    fn command_folder(&self, session_id: &str) -> Option<String> {
        self.0
            .sessions
            .of(session_id, |manager, id| manager.command_cwd(id))
    }

    fn takes_paste_at_tool_result(&self, session_id: &str) -> bool {
        let takes = self.0.sessions.of(session_id, |manager, id| {
            Some(manager.paste_queues_mid_turn(id))
        });
        takes.unwrap_or_default()
    }

    fn reports_compaction(&self, session_id: &str) -> bool {
        self.agent_has(session_id, Feature::ReportsCompaction)
    }

    fn runs_calls_in_order(&self, session_id: &str) -> bool {
        self.agent_has(session_id, Feature::RunsCallsInOrder)
    }
}

#[async_trait]
impl AgentTerminals for DesignApp {
    /// No agent of 0.74.0 tells whether it took a paste, so there is no verifier.
    async fn paste(&self, paste: AgentPaste) -> std::result::Result<(), PasteFailure<PartError>> {
        let pasting = self.later(move |desk| {
            let errors = Rc::clone(&desk.paste_errors);
            let on_entered = paste.on_entered;
            let submitting = desk.paste.submit(
                &paste.session_id,
                &paste.text,
                PasteOptions {
                    source: paste.source.to_owned(),
                    bracketed: true,
                    is_from_person: paste.is_from_person,
                    on_entered: on_entered.map(|entered| Box::new(entered) as Box<dyn FnOnce()>),
                    ..PasteOptions::default()
                },
            );
            async move {
                submitting.await.map_err(|error| {
                    let cause = PartError::from(caught(&*error));
                    match errors.sender_message(&*error) {
                        Some(message) => PasteFailure::Submit { message, cause },
                        None => PasteFailure::Other(cause),
                    }
                })
            }
            .boxed_local()
        });
        pasting
            .await
            .unwrap_or_else(|| Err(PasteFailure::Other(closing())))
    }
}

#[async_trait]
impl SessionFiles for DesignApp {
    async fn deliver(
        &self,
        target: SessionFileTarget,
        files: Vec<SessionFile>,
    ) -> Result<Vec<Option<DeliveredFile>>> {
        let delivering = self.try_later(move |desk| {
            let desk = Rc::clone(desk);
            async move {
                let target = delivery::SessionFileTarget {
                    project_path: target.project_path,
                    session_id: target.session_id,
                    agent_folder: target.agent_folder,
                };
                let files = files.into_iter().map(|file| delivery::SessionFile {
                    name: file.name,
                    content: delivery::SessionFileContent::Bytes(file.content),
                });
                let outcomes = desk.files.deliver(&target, files.collect()).await;
                let outcomes = outcomes.map_err(|error| PartError::from(caught(&*error)))?;
                let kept = outcomes.into_iter().map(|outcome| match outcome {
                    delivery::SessionFileOutcome::Delivered { agent_path, remove } => {
                        Some((agent_path, desk.delivered.keep(remove)))
                    }
                    delivery::SessionFileOutcome::NotOnHost { .. } => None,
                });
                Ok(kept.collect::<Vec<_>>())
            }
            .boxed_local()
        });
        let delivered = delivering.await?.into_iter().map(|file| {
            let (agent_path, number) = file?;
            let app = self.clone();
            let remove = async move {
                let removing = app.later(move |desk| {
                    let file = desk.delivered.take(number);
                    async move {
                        if let Some(file) = file {
                            file.remove().await;
                        }
                    }
                    .boxed_local()
                });
                removing.await;
            };
            Some(DeliveredFile {
                agent_path,
                remove: Box::pin(remove),
            })
        });
        Ok(delivered.collect())
    }
}
