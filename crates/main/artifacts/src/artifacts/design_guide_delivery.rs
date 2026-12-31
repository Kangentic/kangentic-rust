//! Sees that a conversation gets the design guide once, and again after it was compacted.
//!
//! Which session had the guide is kept here. Which conversation had it is also in the project's database, so
//! a conversation that goes on after a restart does not get it twice. That holds only for an agent that
//! says when it compacts.

use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{DesignGuideDeliveryRepository, RepositoryError};
use kangentic_shared_content::artifacts::design_guide_changes::design_guide_in_effect;
use kangentic_shared_types::{EventType, SessionEvent};

use super::ArtifactError;
use super::outside::{ProjectDatabases, Sessions, Settings};
use crate::lock;
use kangentic_shared_content::artifacts::design_guide_block::guide_in_text;

const MAX_REMEMBERED: usize = 200;

#[derive(Debug, Clone)]
struct GuideSent {
    conversation: Option<String>,
    project_id: String,
}

/// The conversation of a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideConversation {
    /// The agent's own id for it. `None` until the agent named one.
    pub id: Option<String>,
    /// Whether the agent says when it compacts, which loses the guide.
    pub reports_compaction: bool,
}

impl GuideConversation {
    /// The id to keep in the database.
    fn kept(&self) -> Option<&str> {
        self.id.as_deref().filter(|_| self.reports_compaction)
    }
}

/// What to put in a message, and what to note once it went in.
#[derive(Debug, Clone)]
pub struct GuideDelivery {
    /// The guide, or `None` when the conversation has it.
    pub guide: Option<String>,
    receipt: Option<Receipt>,
}

#[derive(Debug, Clone)]
struct Receipt {
    project_id: String,
    session_id: String,
    guide: String,
    conversation: GuideConversation,
    compactions: u64,
}

#[derive(Default)]
struct State {
    sent: IndexMap<String, GuideSent>,
    compactions: IndexMap<String, u64>,
}

/// Puts an entry last, and drops the oldest past the most that are kept.
fn remember<T>(entries: &mut IndexMap<String, T>, session_id: &str, entry: T) {
    entries.shift_remove(session_id);
    entries.insert(session_id.to_owned(), entry);
    while entries.len() > MAX_REMEMBERED {
        entries.shift_remove_index(0);
    }
}

/// Finds the conversation of a session: `guideConversationOf`.
pub type GuideConversationLookup =
    Box<dyn Fn(&str) -> Result<GuideConversation, ArtifactError> + Send + Sync>;

pub struct DesignGuideDeliveries {
    databases: Arc<dyn ProjectDatabases>,
    sessions: Arc<dyn Sessions>,
    conversation_of: GuideConversationLookup,
    reporter: ChokepointReporter,
    /// Held through each call, database included, because each is one step in the original. The sessions are
    /// never asked under it.
    step: Mutex<()>,
    state: Mutex<State>,
}

impl DesignGuideDeliveries {
    #[must_use]
    pub fn new(
        databases: Arc<dyn ProjectDatabases>,
        sessions: Arc<dyn Sessions>,
        conversation_of: GuideConversationLookup,
        reports: Arc<dyn ErrorReports>,
    ) -> Self {
        Self {
            databases,
            sessions,
            conversation_of,
            reporter: ChokepointReporter::new("local_artifacts", reports),
            step: Mutex::default(),
            state: Mutex::default(),
        }
    }

    /// `guideConversationOf(context, sessionId)`
    pub(super) fn conversation(
        &self,
        session_id: &str,
    ) -> Result<GuideConversation, ArtifactError> {
        (self.conversation_of)(session_id)
    }

    fn report(&self, error: &ArtifactError, stage: &str) {
        let details = ChokepointDetails {
            tags: [("stage".to_owned(), stage.to_owned())].into(),
            ..ChokepointDetails::default()
        };
        self.reporter.report(&error.caught(), details);
    }

    /// Does one thing in the project's database. A failure is reported with its stage, and answers `None`.
    fn stored<T>(
        &self,
        project_id: &str,
        stage: &str,
        work: impl Fn(&DesignGuideDeliveryRepository<'_>) -> Result<T, RepositoryError>,
    ) -> Option<T> {
        let answer = self.databases.in_existing(project_id, |connection| {
            work(&DesignGuideDeliveryRepository::new(
                connection,
                &SystemStamps,
            ))
        });
        answer.unwrap_or_else(|error| {
            self.report(&error, stage);
            None
        })
    }

    fn store(&self, project_id: &str, conversation: &str, guide: &str) {
        self.stored(project_id, "guide_write", |deliveries| {
            deliveries.record(conversation, guide)
        });
    }

    /// `guideDelivery(projectId, sessionId, guide, conversation)`: what the next message to a session carries.
    /// A message that is held has no session yet, and always carries the guide. Call
    /// [`Self::delivered`] once the message went in.
    pub fn delivery(
        &self,
        project_id: &str,
        session_id: Option<&str>,
        guide: &str,
        conversation: &GuideConversation,
    ) -> GuideDelivery {
        let _step = lock(&self.step);
        self.delivery_in_step(project_id, session_id, guide, conversation)
    }

    fn delivery_in_step(
        &self,
        project_id: &str,
        session_id: Option<&str>,
        guide: &str,
        conversation: &GuideConversation,
    ) -> GuideDelivery {
        const HAS_IT: GuideDelivery = GuideDelivery {
            guide: None,
            receipt: None,
        };
        let Some(session_id) = session_id else {
            return GuideDelivery {
                guide: Some(guide.to_owned()),
                receipt: None,
            };
        };
        let sent = lock(&self.state).sent.get(session_id).cloned();
        if let Some(sent) = sent {
            match (&sent.conversation, &conversation.id) {
                (None, Some(id)) => {
                    if let Some(kept) = conversation.kept() {
                        self.store(project_id, kept, guide);
                    }
                    let named = GuideSent {
                        conversation: Some(id.clone()),
                        project_id: sent.project_id,
                    };
                    remember(&mut lock(&self.state).sent, session_id, named);
                    return HAS_IT;
                }
                (Some(sent), Some(id)) if sent != id => {}
                _ => return HAS_IT,
            }
        }
        if let Some(kept) = conversation.kept() {
            let has_guide = self.stored(project_id, "guide_read", |deliveries| {
                deliveries.has_guide(kept)
            });
            if has_guide == Some(true) {
                let known = GuideSent {
                    conversation: Some(kept.to_owned()),
                    project_id: project_id.to_owned(),
                };
                remember(&mut lock(&self.state).sent, session_id, known);
                return HAS_IT;
            }
        }
        GuideDelivery {
            guide: Some(guide.to_owned()),
            receipt: Some(Receipt {
                project_id: project_id.to_owned(),
                session_id: session_id.to_owned(),
                guide: guide.to_owned(),
                conversation: conversation.clone(),
                compactions: self.compactions_of(session_id),
            }),
        }
    }

    fn compactions_of(&self, session_id: &str) -> u64 {
        let state = lock(&self.state);
        state
            .compactions
            .get(session_id)
            .copied()
            .unwrap_or_default()
    }

    /// `GuideDelivery.delivered()`: the message went in. One that crossed a compaction does not count.
    pub fn delivered(&self, delivery: &GuideDelivery) {
        let _step = lock(&self.step);
        self.delivered_in_step(delivery);
    }

    fn delivered_in_step(&self, delivery: &GuideDelivery) {
        let Some(receipt) = &delivery.receipt else {
            return;
        };
        if self.compactions_of(&receipt.session_id) != receipt.compactions {
            return;
        }
        let sent = GuideSent {
            conversation: receipt.conversation.id.clone(),
            project_id: receipt.project_id.clone(),
        };
        remember(&mut lock(&self.state).sent, &receipt.session_id, sent);
        if let Some(kept) = receipt.conversation.kept() {
            self.store(&receipt.project_id, kept, &receipt.guide);
        }
    }

    /// `forgetGuide(sessionId)`: the session ended.
    pub fn forget(&self, session_id: &str) {
        let _step = lock(&self.step);
        let mut state = lock(&self.state);
        state.sent.shift_remove(session_id);
        state.compactions.shift_remove(session_id);
    }

    /// `event` of the session manager.
    pub fn session_event(&self, session_id: &str, event: &SessionEvent) {
        if event.r#type.known() == Some(EventType::Compact) {
            self.forget_on_compaction(session_id);
        }
    }

    /// `forgetGuideOnCompaction(context, sessionId)`
    pub fn forget_on_compaction(&self, session_id: &str) {
        let (session_project, session_conversation) = self
            .sessions
            .get(session_id)
            .map(|session| (session.project_id, session.agent_session_id))
            .unzip();
        let _step = lock(&self.step);
        let sent = {
            let mut state = lock(&self.state);
            let count = state
                .compactions
                .get(session_id)
                .copied()
                .unwrap_or_default()
                + 1;
            remember(&mut state.compactions, session_id, count);
            state.sent.shift_remove(session_id)
        };
        let (sent_project, sent_conversation) = sent
            .map(|sent| (sent.project_id, sent.conversation))
            .unzip();
        let conversation = session_conversation
            .flatten()
            .or_else(|| sent_conversation.flatten());
        let project_id = session_project.or(sent_project).filter(|id| !id.is_empty());
        if let (Some(project_id), Some(conversation)) = (project_id, conversation) {
            self.forget_stored(&project_id, &conversation);
        }
    }

    fn forget_stored(&self, project_id: &str, conversation: &str) {
        self.stored(project_id, "guide_forget", |deliveries| {
            deliveries.forget(conversation)
        });
    }

    /// `given` of `onKangenticText`: the app put a text of its own into a session. One that carries a guide
    /// counts as its delivery.
    pub fn text_given(&self, project_id: &str, session_id: &str, text: &str) {
        // Kept from the original: a conversation that cannot be read is reported for a text with no guide too.
        let conversation = match (self.conversation_of)(session_id) {
            Ok(conversation) => conversation,
            Err(error) => return self.report(&error, "guide_note"),
        };
        if let Some(guide) = guide_in_text(text) {
            let _step = lock(&self.step);
            let delivery =
                self.delivery_in_step(project_id, Some(session_id), &guide, &conversation);
            self.delivered_in_step(&delivery);
        }
    }

    /// `notDelivered` of `onKangenticText`: a text the app gave never went in.
    pub fn text_not_delivered(&self, project_id: &str, session_id: &str, text: &str) {
        if guide_in_text(text).is_none() {
            return;
        }
        match (self.conversation_of)(session_id) {
            Ok(conversation) => self.guide_not_delivered(project_id, session_id, &conversation),
            Err(error) => self.report(&error, "guide_take_back"),
        }
    }

    /// `guideNotDelivered(projectId, sessionId, conversation)`
    pub fn guide_not_delivered(
        &self,
        project_id: &str,
        session_id: &str,
        conversation: &GuideConversation,
    ) {
        let _step = lock(&self.step);
        lock(&self.state).sent.shift_remove(session_id);
        if let Some(kept) = conversation.kept() {
            self.forget_stored(project_id, kept);
        }
    }
}

/// `configuredDesignGuide(configManager, projectPath)`: the guide with the owner's changes.
#[must_use]
pub fn configured_design_guide(settings: &dyn Settings, project_path: Option<&str>) -> String {
    let config = settings.effective(project_path.filter(|path| !path.is_empty()));
    let artifacts = config.artifacts.unwrap_or_default();
    design_guide_in_effect(&artifacts.design_guide_changes.unwrap_or_default())
}
