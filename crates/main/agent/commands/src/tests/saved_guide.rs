//! The design guide in the app's settings, as an agent changes it, and what the failures of other parts are
//! to the agent that asked.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kangentic_agent_launch::launch::TurnMessageReading;
use kangentic_agent_launch::running_work::{ConversationFacts, ConversationSessions, LiveSessions};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_app_traits::{Announcements, PartError, Settings};
use kangentic_artifacts::artifacts::design_guide_source::{
    DesignGuideSource, DesignGuideSources, TerminalConversations,
};
use kangentic_artifacts::artifacts::design_guide_store::DesignGuideStore;
use kangentic_db_repositories::RepositoryError;
use kangentic_mobile_bridge_relay::push::notifier::BoardChanged;
use kangentic_shared_types::{AppConfig, ArtifactsConfig, DesignGuideChange, Session};
use serde_json::{Value, json};

use crate::app::{DesignGuide, SavedDesignGuide};
use crate::error::CommandError;

/// Settings in memory, and what the windows were told.
#[derive(Default)]
struct Owner {
    changes: Mutex<Vec<DesignGuideChange>>,
    saves: AtomicUsize,
    told: Mutex<Vec<Value>>,
    is_disk_full: bool,
}

impl Settings for Owner {
    fn load(&self) -> AppConfig {
        let artifacts = ArtifactsConfig {
            design_guide_changes: Some(self.changes.lock().unwrap().clone()),
            ..ArtifactsConfig::default()
        };
        AppConfig {
            artifacts: Some(artifacts),
            ..AppConfig::default()
        }
    }

    fn effective(&self, _: Option<&str>) -> AppConfig {
        self.load()
    }

    fn save_artifacts(&self, artifacts: ArtifactsConfig) -> bool {
        self.saves.fetch_add(1, Ordering::SeqCst);
        *self.changes.lock().unwrap() = artifacts.design_guide_changes.unwrap_or_default();
        !self.is_disk_full
    }
}

impl Announcements for Owner {
    fn send_to_renderer(&self, channel: &str, _: &[Value]) {
        panic!("{channel} has to reach the task's own window too")
    }

    fn broadcast(&self, _: &str, arguments: &[Value]) {
        self.told.lock().unwrap().extend_from_slice(arguments);
    }

    fn board_changed(&self, _: BoardChanged) {}
}

/// No session is known.
struct NoConversations;

impl ConversationSessions for NoConversations {
    fn session(&self, _: &str) -> Option<Session> {
        None
    }

    fn reading(&self, _: &str) -> Option<TurnMessageReading> {
        None
    }
}

impl LiveSessions for NoConversations {
    type CliTarget = ();

    fn session_type(&self, _: &str) -> Option<String> {
        None
    }

    fn cli_target(&self, _: &str) -> Option<()> {
        None
    }

    fn transcript_path(&self, _: &str) -> Option<String> {
        None
    }
}

#[async_trait]
impl TerminalConversations for NoConversations {
    async fn latest_turn_messages(
        &self,
        _: &ConversationFacts<()>,
    ) -> Result<Option<Vec<String>>, PartError> {
        Ok(None)
    }

    fn are_owners(&self, _: &Session, _: &[String]) -> Result<Option<Vec<bool>>, PartError> {
        Ok(None)
    }
}

struct NoReports;

impl ErrorReports for NoReports {
    fn report_handled_error(&self, _: &Caught, _: ReportDetails) -> bool {
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

fn guide(owner: &Arc<Owner>) -> SavedDesignGuide<NoConversations> {
    SavedDesignGuide {
        store: Arc::new(DesignGuideStore::new(owner.clone(), owner.clone())),
        sources: DesignGuideSources::new(Arc::new(NoConversations), Arc::new(NoReports)),
    }
}

fn rule(id: &str) -> DesignGuideChange {
    DesignGuideChange {
        id: id.to_owned(),
        at: None,
        text: Some("Be brief.".to_owned()),
        after: None,
    }
}

fn adds_a_rule(current: &[DesignGuideChange]) -> Result<Vec<DesignGuideChange>, CommandError> {
    let mut changed = current.to_vec();
    changed.push(rule("new"));
    Ok(changed)
}

#[test]
fn a_change_of_the_guide_is_kept_and_the_owner_hears_of_it() {
    for is_disk_full in [false, true] {
        let owner = Arc::new(Owner {
            is_disk_full,
            ..Owner::default()
        });
        let guide = guide(&owner);
        let saved = guide.save("Added a rule", &adds_a_rule, Some("task-1"));
        assert_eq!(saved.unwrap(), !is_disk_full);
        assert_eq!(guide.changes(), [rule("new")]);
        let told = owner.told.lock().unwrap().clone();
        assert_eq!(
            told,
            [json!({ "summary": "Added a rule", "taskId": "task-1" })]
        );
    }
}

#[test]
fn a_change_that_is_refused_saves_nothing() {
    let owner = Arc::new(Owner::default());
    let refuses = |_: &[DesignGuideChange]| Err(CommandError::Refused("No such rule.".to_owned()));
    let refused = guide(&owner).save("Changed a rule", &refuses, None);
    assert_eq!(refused.unwrap_err().to_string(), "No such rule.");
    assert_eq!(owner.saves.load(Ordering::SeqCst), 0);
    assert!(owner.told.lock().unwrap().is_empty());
}

/// Settings can save an edit of its own between the check and the save.
#[test]
fn a_change_that_has_no_place_any_more_leaves_the_guide_as_it_is_then() {
    let owner = Arc::new(Owner::default());
    owner.changes.lock().unwrap().push(rule("mine"));
    let asked = AtomicUsize::new(0);
    let only_once = |current: &[DesignGuideChange]| {
        if asked.fetch_add(1, Ordering::SeqCst) == 0 {
            adds_a_rule(current)
        } else {
            Err(CommandError::Refused("That rule moved.".to_owned()))
        }
    };
    let guide = guide(&owner);
    let refused = guide.save("Added a rule", &only_once, None);
    assert_eq!(refused.unwrap_err().to_string(), "That rule moved.");
    assert_eq!(guide.changes(), [rule("mine")]);
    assert_eq!(owner.saves.load(Ordering::SeqCst), 0);
    assert!(owner.told.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_session_that_is_not_known_is_no_terminal_that_may_ask_for_a_change() {
    let owner = Arc::new(Owner::default());
    let source = guide(&owner).source_of("session-1").await;
    assert!(source == DesignGuideSource::NotTerminal);
}

#[test]
fn a_no_of_the_database_stays_a_no_and_its_failure_a_failure() {
    let refused = CommandError::from(RepositoryError::Refused("Not now.".to_owned()));
    assert!(matches!(refused, CommandError::Refused(message) if message == "Not now."));
    let failed = CommandError::from(rusqlite::Error::InvalidQuery);
    assert!(matches!(failed, CommandError::Repository(_)));
}
