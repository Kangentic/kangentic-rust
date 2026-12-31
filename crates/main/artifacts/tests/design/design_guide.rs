//! Who gets the design guide, and who asked for a change of it. The cases are the ones of
//! `design-guide-delivery.test.ts` and `design-guide-source.test.ts`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kangentic_agent_launch::launch::TurnMessageReading;
use kangentic_agent_launch::running_work::{
    APPROVAL_READ_WAIT, ConversationAgent, ConversationFacts, ConversationSessions,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_artifacts::artifacts::ArtifactError;
use kangentic_artifacts::artifacts::design_guide_delivery::{
    DesignGuideDeliveries, GuideConversation, configured_design_guide,
};
use kangentic_artifacts::artifacts::design_guide_source::{
    DesignGuideSource, DesignGuideSources, TerminalConversations,
};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::DesignGuideDeliveryRepository;
use kangentic_shared_content::artifacts::design_guide::DEFAULT_DESIGN_GUIDE_RULES;
use kangentic_shared_content::artifacts::design_guide_block::design_guide_block;
use kangentic_shared_content::artifacts::design_guide_changes::{
    design_guide_in_effect, guide_changes_from_text,
};
use kangentic_shared_types::{ArtifactsConfig, Session, SessionEvent};
use serde_json::json;
use tokio::time::Instant;

use super::artifact_app::{FakeDatabases, FakeSessions, FakeSettings, PROJECT, Reports, session};

const GUIDE: &str = "One decision per board.";
const EDITED: &str = "Draw every option side by side.";

/// The app before and after a restart shares the database. A new [`Rig`] on it is a restart.
struct Rig {
    databases: Arc<FakeDatabases>,
    sessions: Arc<FakeSessions>,
    reports: Arc<Reports>,
    deliveries: DesignGuideDeliveries,
}

fn conversation(id: Option<&str>, reports_compaction: bool) -> GuideConversation {
    GuideConversation {
        id: id.map(str::to_owned),
        reports_compaction,
    }
}

impl Rig {
    fn on(databases: Arc<FakeDatabases>) -> Self {
        let (sessions, reports) = (
            Arc::new(FakeSessions::default()),
            Arc::new(Reports::default()),
        );
        let asked = sessions.clone();
        let conversation_of = move |session_id: &str| {
            use kangentic_artifacts::artifacts::outside::Sessions as _;
            let session = asked.get(session_id);
            let session = session.ok_or_else(|| Caught::named("Error", "no adapter"))?;
            Ok(conversation(session.agent_session_id.as_deref(), true))
        };
        let deliveries = DesignGuideDeliveries::new(
            databases.clone(),
            sessions.clone(),
            Box::new(conversation_of),
            reports.clone(),
        );
        Self {
            databases,
            sessions,
            reports,
            deliveries,
        }
    }

    fn new() -> Self {
        Self::on(FakeDatabases::new())
    }

    fn restarted(&self) -> Self {
        Self::on(self.databases.clone())
    }

    /// A session of the project, in a conversation its agent may have named.
    fn in_conversation(id: Option<&str>) -> Self {
        let rig = Self::new();
        rig.sessions.add("session-1", |row| {
            row.agent_session_id = id.map(str::to_owned)
        });
        rig
    }

    fn deliver_as(&self, session: &str, conversation: &GuideConversation, guide: &str) -> bool {
        let delivery = self
            .deliveries
            .delivery(PROJECT, Some(session), guide, conversation);
        self.deliveries.delivered(&delivery);
        delivery.guide.is_some()
    }

    fn deliver(&self, session: &str, id: Option<&str>) -> bool {
        self.deliver_as(session, &conversation(id, true), GUIDE)
    }

    fn compact(&self, session: &str) {
        let event = json!({ "ts": 0, "type": "compact" });
        let event: SessionEvent = serde_json::from_value(event).unwrap();
        self.deliveries.session_event(session, &event);
    }

    fn given(&self, text: &str) {
        self.deliveries.text_given(PROJECT, "session-1", text);
    }

    fn has_guide(&self, id: &str) -> bool {
        self.databases.connection(|connection| {
            DesignGuideDeliveryRepository::new(connection, &SystemStamps)
                .has_guide(id)
                .unwrap()
        })
    }

    fn break_database(&self) {
        let error = || Caught::named("TypeError", "The database connection is not open").into();
        self.databases.break_project(PROJECT, error);
    }
}

fn column_message(guide: &str) -> String {
    format!(
        "Design phase. Draw the canvas.\n\n{}",
        design_guide_block(guide.trim())
    )
}

#[test]
fn goes_once_for_each_conversation() {
    let rig = Rig::new();
    assert!(rig.deliver("session-1", Some("a")));
    assert!(!rig.deliver("session-1", Some("a")));
    // An edited guide does not go again.
    assert!(!rig.deliver_as("session-1", &conversation(Some("a"), true), EDITED));
    rig.deliveries.forget("session-1");
    assert!(!rig.deliver("session-2", Some("a")));
    let restarted = rig.restarted();
    assert!(!restarted.deliver_as("session-3", &conversation(Some("a"), true), EDITED));
    assert!(restarted.deliver("session-4", Some("b")));
    // A /clear moves the terminal to a new conversation.
    assert!(rig.deliver("session-2", Some("c")));
}

#[test]
fn goes_again_after_a_compaction() {
    let rig = Rig::in_conversation(Some("c"));
    assert!(rig.deliver("session-1", Some("c")));
    rig.compact("session-1");
    assert!(!rig.has_guide("c"));
    assert!(rig.restarted().deliver("session-2", Some("c")));

    let rig = Rig::in_conversation(Some("i"));
    let delivery = rig.deliveries.delivery(
        PROJECT,
        Some("session-1"),
        GUIDE,
        &conversation(Some("i"), true),
    );
    assert_eq!(delivery.guide.as_deref(), Some(GUIDE));
    rig.compact("session-1");
    rig.deliveries.delivered(&delivery);
    assert!(rig.deliver("session-1", Some("i")));

    // The session is gone, so only the delivery says which conversation it was.
    let rig = Rig::new();
    assert!(rig.deliver("session-1", Some("d")));
    rig.compact("session-1");
    assert!(!rig.has_guide("d"));
    // Another event changes nothing.
    assert!(rig.deliver("session-1", Some("d")));
    let event = json!({ "ts": 0, "type": "idle" });
    let event: SessionEvent = serde_json::from_value(event).unwrap();
    rig.deliveries.session_event("session-1", &event);
    assert!(!rig.deliver("session-1", Some("d")));
}

#[test]
fn an_agent_that_reports_no_compaction_gets_it_in_each_session() {
    let rig = Rig::new();
    let silent = conversation(Some("j"), false);
    assert!(rig.deliver_as("session-1", &silent, GUIDE));
    assert!(!rig.deliver_as("session-1", &silent, GUIDE));
    rig.deliveries.forget("session-1");
    assert!(rig.deliver_as("session-2", &silent, GUIDE));
    assert!(!rig.has_guide("j"));
}

#[test]
fn a_held_message_always_carries_it() {
    let rig = Rig::new();
    for _ in 0..2 {
        let held = rig
            .deliveries
            .delivery(PROJECT, None, GUIDE, &conversation(None, true));
        rig.deliveries.delivered(&held);
        assert_eq!(held.guide.as_deref(), Some(GUIDE));
    }
}

#[test]
fn a_conversation_named_later_has_it_too() {
    let rig = Rig::new();
    assert!(rig.deliver("session-1", None));
    assert!(!rig.deliver("session-1", Some("f")));
    assert!(!rig.restarted().deliver("session-2", Some("f")));
    // A conversation whose name is lost again keeps it.
    assert!(!rig.deliver("session-1", None));
}

#[test]
fn goes_when_the_database_cannot_be_read() {
    let rig = Rig::new();
    rig.break_database();
    assert!(rig.deliver("session-1", Some("g")));
    rig.compact("session-1");
    let stages = ["guide_read", "guide_write", "guide_forget"];
    assert_eq!(rig.reports.stages(), stages);
}

#[test]
fn keeps_the_last_two_hundred_sessions() {
    let rig = Rig::new();
    let silent = conversation(None, false);
    for count in 0..=200 {
        assert!(rig.deliver_as(&format!("session-{count}"), &silent, GUIDE));
    }
    assert!(!rig.deliver_as("session-1", &silent, GUIDE));
    assert!(rig.deliver_as("session-0", &silent, GUIDE));

    // One whose conversation gets its name is the newest again.
    let rig = Rig::new();
    for count in 0..200 {
        assert!(rig.deliver_as(&format!("session-{count}"), &silent, GUIDE));
    }
    assert!(!rig.deliver_as("session-0", &conversation(Some("n"), false), GUIDE));
    assert!(rig.deliver_as("session-200", &silent, GUIDE));
    assert!(!rig.deliver_as("session-0", &silent, GUIDE));
    assert!(rig.deliver_as("session-1", &silent, GUIDE));
}

#[test]
fn a_compaction_loses_the_guide_of_the_conversation_the_session_is_in_now() {
    let rig = Rig::in_conversation(Some("now"));
    assert!(rig.deliver("session-1", Some("before")));
    assert!(rig.deliver("session-2", Some("now")));
    rig.compact("session-1");
    assert!(rig.has_guide("before") && !rig.has_guide("now"));
}

#[test]
fn a_column_message_that_carries_it_counts() {
    for message in [
        column_message(GUIDE),
        column_message(GUIDE).replace('\n', "\r\n"),
    ] {
        let rig = Rig::in_conversation(Some("k"));
        rig.given(&message);
        assert!(!rig.deliver("session-1", Some("k")));
        assert!(!rig.deliver_as("session-1", &conversation(Some("k"), true), EDITED));
        assert!(!rig.restarted().deliver("session-2", Some("k")));
        rig.compact("session-1");
        assert!(rig.deliver("session-1", Some("k")));
    }
    let rig = Rig::in_conversation(Some("m"));
    rig.given("Design phase. Draw the canvas.");
    rig.given("Design phase.\n\n{{design_guide}}");
    assert!(rig.deliver("session-1", Some("m")));

    let rig = Rig::in_conversation(None);
    rig.given(&column_message(GUIDE));
    assert!(!rig.deliver("session-1", Some("p")));
    assert!(!rig.deliver("session-2", Some("p")));
}

#[test]
fn a_message_that_never_went_in_takes_it_back() {
    let text = column_message(GUIDE);
    let rig = Rig::in_conversation(Some("s"));
    rig.given(&text);
    rig.deliveries
        .text_not_delivered(PROJECT, "session-1", "Nudge: carry on.");
    assert!(!rig.deliver("session-1", Some("s")));
    rig.deliveries
        .text_not_delivered(PROJECT, "session-1", &text);
    assert!(!rig.has_guide("s"));
    assert!(rig.deliver("session-1", Some("s")));
    rig.deliveries
        .guide_not_delivered(PROJECT, "session-1", &conversation(Some("s"), true));
    assert!(rig.deliver("session-1", Some("s")));
}

#[test]
fn a_conversation_that_cannot_be_read_stops_no_text() {
    let rig = Rig::new();
    rig.given(&column_message(GUIDE));
    assert_eq!(rig.reports.stages(), ["guide_note"]);
    let rig = Rig::new();
    rig.deliveries
        .text_not_delivered(PROJECT, "session-1", &column_message(GUIDE));
    assert_eq!(rig.reports.stages(), ["guide_take_back"]);
    let rig = Rig::new();
    rig.deliveries
        .text_not_delivered(PROJECT, "session-1", "no guide");
    assert!(rig.reports.stages().is_empty());
    // The original asks for the conversation before it looks for a guide.
    rig.given("no guide");
    assert_eq!(rig.reports.stages(), ["guide_note"]);
}

#[test]
fn the_configured_guide_has_the_owners_changes() {
    let changes = guide_changes_from_text(&DEFAULT_DESIGN_GUIDE_RULES, EDITED, &[], None);
    let settings = FakeSettings::new(Some(ArtifactsConfig {
        design_guide_changes: Some(changes),
        ..ArtifactsConfig::default()
    }));
    for path in [Some("/mock/project"), Some(""), None] {
        assert_eq!(configured_design_guide(&*settings, path), EDITED);
    }
    let asked = [Some("/mock/project".to_owned()), None, None];
    assert_eq!(*settings.asked.lock().unwrap(), asked);
    let default = design_guide_in_effect(&[]);
    assert_eq!(
        configured_design_guide(&*FakeSettings::new(None), None),
        default
    );
}

/// A terminal's conversation: what the newest turn holds, and which of it the app typed.
#[derive(Default)]
struct Conversation {
    messages: Mutex<Vec<String>>,
    typed_by_app: Vec<&'static str>,
    /// The newest turn is there, and holds nothing that was typed.
    has_empty_turn: bool,
    is_ledger_incomplete: bool,
    is_broken: bool,
    is_unnamed: bool,
    reads: Mutex<u32>,
}

/// A Command Terminal and the session of a task.
impl ConversationSessions for Conversation {
    type CliTarget = ();

    fn session(&self, session_id: &str) -> Option<Session> {
        let mut row = session(session_id, PROJECT);
        row.transient = match session_id {
            "terminal" => Some(true),
            "task" => None,
            _ => return None,
        };
        row.agent_session_id = (!self.is_unnamed).then(|| "conversation-1".to_owned());
        Some(row)
    }

    fn agent(&self, _session_id: &str) -> Option<ConversationAgent> {
        Some(ConversationAgent {
            session_type: "agent".to_owned(),
            reading: TurnMessageReading {
                parses_transcript_window: true,
                locates_session_history_file: true,
                reads_queued_user_messages: true,
            },
        })
    }

    fn cli_target(&self, _session_id: &str) -> Option<()> {
        None
    }

    fn transcript_path(&self, _session_id: &str) -> Option<String> {
        None
    }
}

#[async_trait]
impl TerminalConversations for Conversation {
    async fn latest_turn_messages(
        &self,
        facts: &ConversationFacts<()>,
    ) -> Result<Option<Vec<String>>, ArtifactError> {
        assert_eq!(facts.agent_session_id, "conversation-1");
        *self.reads.lock().unwrap() += 1;
        if self.is_broken {
            return Err(Caught::named("Error", "worker gone").into());
        }
        let messages = self.messages.lock().unwrap().clone();
        Ok((self.has_empty_turn || !messages.is_empty()).then_some(messages))
    }

    fn are_owners(
        &self,
        _session: &Session,
        messages: &[String],
    ) -> Result<Option<Vec<bool>>, ArtifactError> {
        let is_owners = |message: &String| !self.typed_by_app.contains(&message.as_str());
        Ok((!self.is_ledger_incomplete).then(|| messages.iter().map(is_owners).collect()))
    }
}

async fn source_of(
    session: &str,
    conversation: Conversation,
) -> (DesignGuideSource, u32, usize, Duration) {
    let conversation = Arc::new(conversation);
    let reports = Arc::new(Reports::default());
    let sources = DesignGuideSources::new(conversation.clone(), reports.clone());
    let start = Instant::now();
    let source = sources.source_of(session).await;
    let reads = *conversation.reads.lock().unwrap();
    let reported = reports.errors.lock().unwrap().len();
    (source, reads, reported, start.elapsed())
}

fn turn(messages: &[&str]) -> Mutex<Vec<String>> {
    Mutex::new(messages.iter().map(|&message| message.to_owned()).collect())
}

#[tokio::test(start_paused = true)]
async fn the_owner_asked_when_one_message_is_theirs() {
    let mixed = Conversation {
        messages: turn(&["from another session", "Add to the design guide"]),
        typed_by_app: vec!["from another session"],
        ..Conversation::default()
    };
    let (source, reads, _, waited) = source_of("terminal", mixed).await;
    assert_eq!(
        (source, reads, waited),
        (DesignGuideSource::Owner, 1, Duration::ZERO)
    );
    let relayed = Conversation {
        messages: turn(&["from another session"]),
        typed_by_app: vec!["from another session"],
        ..Conversation::default()
    };
    let (source, reads, reported, waited) = source_of("terminal", relayed).await;
    assert_eq!(
        (source, reads, reported, waited),
        (DesignGuideSource::NotOwner, 7, 0, APPROVAL_READ_WAIT)
    );
}

#[tokio::test(start_paused = true)]
async fn waits_for_a_message_that_is_not_written_yet() {
    let conversation = Arc::new(Conversation::default());
    let sources = DesignGuideSources::new(conversation.clone(), Arc::new(Reports::default()));
    let typing = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        *conversation.messages.lock().unwrap() = vec!["Add to the design guide".to_owned()];
    };
    let (source, ()) = tokio::join!(sources.source_of("terminal"), typing);
    assert_eq!(source, DesignGuideSource::Owner);
    assert_eq!(*conversation.reads.lock().unwrap(), 2);
}

#[tokio::test(start_paused = true)]
async fn cannot_say_what_it_cannot_read() {
    let unreadable = DesignGuideSource::Unreadable;
    let broken = Conversation {
        is_broken: true,
        ..Conversation::default()
    };
    let (source, _, reported, _) = source_of("terminal", broken).await;
    // The reporter sends one error for one cause, however often it was read.
    assert_eq!((source, reported), (unreadable, 1));
    let unnamed = Conversation {
        is_unnamed: true,
        ..Conversation::default()
    };
    let (source, reads, _, _) = source_of("terminal", unnamed).await;
    assert_eq!((source, reads), (unreadable, 0));
    let incomplete = Conversation {
        messages: turn(&["Add to the design guide"]),
        is_ledger_incomplete: true,
        ..Conversation::default()
    };
    assert_eq!(source_of("terminal", incomplete).await.0, unreadable);
    let empty = Conversation {
        has_empty_turn: true,
        ..Conversation::default()
    };
    let not_owner = DesignGuideSource::NotOwner;
    assert_eq!(source_of("terminal", empty).await.0, not_owner);
    for session in ["task", "gone"] {
        let (source, reads, _, _) = source_of(session, Conversation::default()).await;
        assert_eq!((source, reads), (DesignGuideSource::NotTerminal, 0));
    }
}
