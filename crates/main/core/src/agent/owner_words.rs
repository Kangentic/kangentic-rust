//! Which words of a conversation the owner typed: for a yes to a reset of running tasks, and for a change of the design
//! guide by a Command Terminal.
//!
//! The rules are in `kangentic-agent-launch` and `kangentic-artifacts`. The agent's own files are read by the search
//! worker, and what the app typed is known on the desk's thread.

use std::sync::Arc;

use async_trait::async_trait;
use futures_util::FutureExt as _;
use kangentic_agent_commands::app::SavedDesignGuide;
use kangentic_agent_common::agent::prompt::agent_reply::OwnerReply;
use kangentic_agent_core::adapter::Feature;
use kangentic_agent_core::project_context::AppApprovals;
use kangentic_agent_launch::launch::TurnMessageReading;
use kangentic_agent_launch::running_work::{
    ApprovalHost, ConversationFacts, ConversationSessions, LiveSessions, OwnerApprovals,
};
use kangentic_analytics::analytics::handled_report::{ChokepointDetails, ChokepointReporter};
use kangentic_app_traits::{PartError, Sessions as _};
use kangentic_artifacts::artifacts::design_guide_source::{
    DesignGuideSources, TerminalConversations,
};
use kangentic_artifacts::artifacts::design_guide_store::DesignGuideStore;
use kangentic_artifacts::artifacts::outside::{DesignAgentHost as _, DesignerSessions as _};
use kangentic_automations::turn_end::AGENT_REPLY_TIMEOUT_MS;
use kangentic_retrieval_index::remote_targets::{RemoteTargets, collect_remote_targets};
use kangentic_retrieval_index::worker::calls::{CallTimeout, RetrievalRequest, call};
use kangentic_retrieval_worker::worker::requests::{
    ReadLatestTurnMessages, ReadOwnerReplies, TrailFacts,
};
use kangentic_shared_types::{Session, StoredCliTarget};
use kangentic_workflows::app::{Databases as _, Projects};
use uuid::Uuid;

use crate::artifacts::design_app::{DesignApp, Result, closing, failed};
use crate::outside::Log;
use kangentic_pty_session_access::typing::milliseconds;

/// See the module.
pub struct OwnerWords {
    app: DesignApp,
    reporter: ChokepointReporter,
}

/// The owner's yes. The app has one, because it remembers what was asked.
pub fn approvals(app: &DesignApp) -> AppApprovals<OwnerWords> {
    AppApprovals {
        approvals: Arc::new(OwnerApprovals::new()),
        host: Arc::new(OwnerWords::new(app)),
    }
}

/// The design guide, which a Command Terminal may change when the owner asked for it.
pub fn design_guide(app: &DesignApp, store: Arc<DesignGuideStore>) -> SavedDesignGuide<OwnerWords> {
    SavedDesignGuide {
        store,
        sources: DesignGuideSources::new(Arc::new(OwnerWords::new(app)), Arc::new(Log)),
    }
}

fn facts_for_worker(facts: &ConversationFacts<StoredCliTarget>) -> TrailFacts {
    TrailFacts {
        session_type: facts.session_type.clone(),
        agent_session_id: facts.agent_session_id.clone(),
        cwd: facts.cwd.clone(),
        cli_target: facts.cli_target.clone(),
        transcript_path: facts.transcript_path.clone(),
    }
}

impl OwnerWords {
    fn new(app: &DesignApp) -> Self {
        Self {
            app: app.clone(),
            reporter: ChokepointReporter::new("owner_approval", Arc::new(Log)),
        }
    }

    fn remote_targets(&self) -> RemoteTargets {
        collect_remote_targets(&self.app.0.remotes)
    }

    async fn read<R: RetrievalRequest>(&self, request: &R) -> Result<R::Answer> {
        let timeout = CallTimeout::After(milliseconds(AGENT_REPLY_TIMEOUT_MS));
        let answer = call(&*self.app.0.index, request, timeout).await;
        answer.map_err(|error| failed(&error))
    }

    /// `ownersMessageCheck(session, getOpenProjectDb(session.projectId))`, for each text.
    fn whose(&self, session: &Session, texts: &[String]) -> Result<Option<Vec<bool>>> {
        let (session, texts) = (session.clone(), texts.to_vec());
        let projects = self.app.0.projects.clone();
        let asked = self.app.0.desk.ask(move |desk| {
            let database = projects.open(&session.project_id);
            let owners = desk.typed.owners_messages(&session, database.as_deref());
            let owners = owners.map_err(|error| failed(&error))?;
            Ok(owners.map(|owners| texts.iter().map(|text| owners.is_owners(text)).collect()))
        });
        asked.unwrap_or_else(|| Err(closing()))
    }
}

impl LiveSessions for OwnerWords {
    type CliTarget = StoredCliTarget;

    fn session_type(&self, session_id: &str) -> Option<String> {
        let adapter = self.app.0.registry.get(&self.app.agent_name(session_id)?)?;
        Some(adapter.facts().session_type.to_owned())
    }

    fn cli_target(&self, session_id: &str) -> Option<StoredCliTarget> {
        self.app.cli_target(session_id)
    }

    fn transcript_path(&self, session_id: &str) -> Option<String> {
        self.app.reported_transcript_path(session_id)
    }
}

impl ConversationSessions for OwnerWords {
    fn session(&self, session_id: &str) -> Option<Session> {
        self.app.get(session_id)
    }

    fn reading(&self, session_id: &str) -> Option<TurnMessageReading> {
        let adapter = self.app.0.registry.get(&self.app.agent_name(session_id)?)?;
        Some(TurnMessageReading {
            parses_transcript_window: adapter.has(Feature::ParsesTranscriptWindow),
            // Every agent has it.
            locates_session_history_file: true,
            reads_queued_user_messages: adapter.has(Feature::ReadsQueuedUserMessages),
        })
    }
}

impl ApprovalHost for OwnerWords {
    type Failure = PartError;

    async fn turn_started_by_owner(&self, session_id: &str) -> bool {
        let id = session_id.to_owned();
        let asked = self.app.later(move |desk| {
            let owner = desk.owner.get().cloned();
            async move {
                match owner {
                    Some(owner) => owner.started_by_owner(&id).await,
                    None => false,
                }
            }
            .boxed_local()
        });
        asked.await.unwrap_or_default()
    }

    async fn owner_replies(
        &self,
        facts: &ConversationFacts<StoredCliTarget>,
        marker: &str,
    ) -> Result<Option<Vec<OwnerReply>>> {
        let request = ReadOwnerReplies {
            facts: facts_for_worker(facts),
            marker: marker.to_owned(),
            remote_targets: self.remote_targets(),
        };
        let answer = self.read(&request).await?;
        serde_json::from_value(answer).map_err(|error| failed(&error))
    }

    async fn are_owners(&self, session: &Session, texts: Vec<String>) -> Result<Option<Vec<bool>>> {
        self.whose(session, &texts)
    }

    fn report(&self, failure: PartError) {
        self.reporter
            .report(&failure.caught(), ChokepointDetails::default());
    }

    fn project_name(&self, project_id: &str) -> Option<String> {
        let project = Projects::get(&self.app.0.projects, project_id);
        Some(project.ok()??.name)
    }

    fn now_ms(&self) -> i64 {
        jiff::Timestamp::now().as_millisecond()
    }

    /// The first six bytes of this id are random. The seventh has its version.
    fn random_bytes(&self) -> [u8; 6] {
        let [a, b, c, d, e, f, ..] = Uuid::new_v4().into_bytes();
        [a, b, c, d, e, f]
    }
}

#[async_trait]
impl TerminalConversations for OwnerWords {
    async fn latest_turn_messages(
        &self,
        facts: &ConversationFacts<StoredCliTarget>,
    ) -> std::result::Result<Option<Vec<String>>, PartError> {
        let request = ReadLatestTurnMessages {
            facts: facts_for_worker(facts),
            remote_targets: self.remote_targets(),
        };
        self.read(&request).await
    }

    fn are_owners(
        &self,
        session: &Session,
        messages: &[String],
    ) -> std::result::Result<Option<Vec<bool>>, PartError> {
        self.whose(session, messages)
    }
}

#[cfg(test)]
mod tests {
    use kangentic_analytics::analytics::caught::Caught;
    use kangentic_retrieval_index::worker::calls::CallError;
    use serde_json::json;

    use super::*;
    use crate::artifacts::design_app::gone::{Gone, gone};
    use crate::testing::logged;

    fn session(project_id: &str) -> Session {
        serde_json::from_value(json!({
            "id": "session", "taskId": "task", "projectId": project_id, "pid": null,
            "status": "running", "shell": "bash", "cwd": "/work", "exitCode": null,
            "startedAt": "2026-01-02T03:04:05.000Z", "resuming": false, "agentSessionId": null,
        }))
        .unwrap()
    }

    fn facts() -> ConversationFacts<StoredCliTarget> {
        ConversationFacts {
            session_type: "type".to_owned(),
            agent_session_id: "conversation".to_owned(),
            cwd: "/work".to_owned(),
            cli_target: None,
            transcript_path: Some("/transcript".to_owned()),
        }
    }

    /// A yes that nobody can look up any more is no yes, or running tasks would be reset without the owner.
    // runs-here: it makes the parts that know the agents, and starts none of them.
    #[tokio::test]
    async fn a_core_that_ends_takes_no_word_for_the_owners() {
        let Gone { app, project, .. } = &gone().await;
        let words = OwnerWords::new(app);
        let (session, texts) = (session(&project.id), vec!["yes".to_owned()]);
        let asked = ApprovalHost::are_owners(&words, &session, texts.clone()).await;
        assert_eq!(asked.unwrap_err().to_string(), "Kangentic is closing.");
        let asked = TerminalConversations::are_owners(&words, &session, &texts);
        assert_eq!(asked.unwrap_err().to_string(), "Kangentic is closing.");

        assert!(!words.turn_started_by_owner("session").await);
        assert_eq!(words.session("session"), None);
        assert!(words.session_type("session").is_none());
        assert!(words.reading("session").is_none());
        assert_eq!(words.cli_target("session"), None);
        assert_eq!(words.transcript_path("session"), None);
        assert_eq!(words.project_name(&project.id), Some(project.name.clone()));
        assert_eq!(words.project_name("unknown"), None);
    }

    // runs-here: it makes the parts that know the agents, and starts none of them.
    #[tokio::test]
    async fn a_yes_that_cannot_be_looked_for_is_reported_once() {
        let words = OwnerWords::new(&gone().await.app);
        let lines = logged(|| {
            for _ in 0..2 {
                words.report(Caught::named("Error", "it broke").into());
            }
        });
        assert_eq!(lines.matches("[report]").count(), 1, "{lines}");
        assert!(lines.contains("owner_approval"), "{lines}");
    }

    // runs-here: it makes the parts that know the agents, and starts none of them.
    #[tokio::test]
    async fn what_the_owner_wrote_is_read_by_the_search_worker() {
        let Gone { app, index, .. } = &gone().await;
        let words = OwnerWords::new(app);
        let answer = |answer| *index.answer.lock().unwrap() = answer;
        let of_conversation = json!({
            "sessionType": "type", "agentSessionId": "conversation", "cwd": "/work",
            "cliTarget": null, "transcriptPath": "/transcript",
        });

        assert_eq!(words.owner_replies(&facts(), "mark").await.unwrap(), None);
        answer(Ok(
            json!([{ "kind": "message", "text": "yes", "shown": "Reset?" }]),
        ));
        let replies = words.owner_replies(&facts(), "mark").await.unwrap();
        let expected = OwnerReply::Message {
            text: "yes".to_owned(),
            shown: "Reset?".to_owned(),
        };
        assert_eq!(replies, Some(vec![expected]));
        answer(Ok(json!(["change it"])));
        let typed = words.latest_turn_messages(&facts()).await.unwrap();
        assert_eq!(typed, Some(vec!["change it".to_owned()]));
        answer(Err(CallError::Unavailable("It is not there.".to_owned())));
        let failed = words.owner_replies(&facts(), "mark").await.unwrap_err();
        assert_eq!(failed.to_string(), "It is not there.");

        let replies = json!({ "facts": of_conversation, "marker": "mark", "remoteTargets": [] });
        let typed = json!({ "facts": of_conversation, "remoteTargets": [] });
        let expected = [
            ("transcript.ownerReplies", replies.clone()),
            ("transcript.ownerReplies", replies.clone()),
            ("transcript.latestTurnMessages", typed),
            ("transcript.ownerReplies", replies),
        ];
        assert_eq!(*index.asked.lock().unwrap(), expected);
    }
}
