//! An agent that finds in its output what the recording says it does.

use std::rc::Rc;

use kangentic_activity_tracking::SessionParser;
use kangentic_agent_launch::hooks::HookNodeState;
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_pty_lifecycle::spawn::typed_launch::TypedLaunchRoute;
use kangentic_shared_content::error_reporting::user_configuration_error::{UserSetupFailure, UserSetupMatch};
use kangentic_shared_types::{AgentStartupScreen, StartupScreenFacts};
use serde::{Deserialize, Deserializer};
use serde_json::json;

use crate::agent::SessionAgent;

/// `Agent` of the recordings.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FakeAgent {
    setup: Option<RecordedSetup>,
    missing: Option<String>,
    screen: Option<AgentStartupScreen>,
    waits: bool,
    records_turns: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct RecordedSetup {
    failure: String,
    line: String,
}

impl AgentParser for FakeAgent {
    fn session_parser(&self) -> Option<Rc<dyn SessionParser>> {
        None
    }
}

impl SessionAgent for FakeAgent {
    fn identify_user_setup_failure(&self, _: &str) -> Option<UserSetupMatch> {
        let setup = self.setup.as_ref()?;
        let failures = [
            UserSetupFailure::LoginRequired,
            UserSetupFailure::BadConfiguration,
        ];
        Some(UserSetupMatch {
            failure: failures
                .into_iter()
                .find(|failure| failure.as_str() == setup.failure)
                .unwrap(),
            line: setup.line.clone(),
        })
    }

    fn names_missing_conversation(&self, _: &str, agent_session_id: &str) -> bool {
        self.missing.as_deref() == Some(agent_session_id)
    }

    fn names_startup_screen(&self, _: &str) -> Option<AgentStartupScreen> {
        self.screen
    }

    fn startup_screen_waits_on_user(&self, _: AgentStartupScreen, _: &StartupScreenFacts) -> bool {
        self.waits
    }

    fn records_every_turn(&self, _: Option<&str>) -> bool {
        self.records_turns
    }
}

/// The agent of a recorded row.
pub fn recorded<'de, D: Deserializer<'de>>(value: D) -> Result<Option<Rc<dyn SessionAgent>>, D::Error> {
    let agent = Option::<FakeAgent>::deserialize(value)?;
    Ok(agent.map(|agent| Rc::new(agent) as Rc<dyn SessionAgent>))
}

pub fn recorded_route<'de, D: Deserializer<'de>>(value: D) -> Result<Option<TypedLaunchRoute>, D::Error> {
    let word = Option::<String>::deserialize(value)?;
    let routes = [
        TypedLaunchRoute::Typed,
        TypedLaunchRoute::Launcher,
        TypedLaunchRoute::ShimDirect,
    ];
    Ok(word.map(|word| routes.into_iter().find(|route| route.as_str() == word).unwrap()))
}

pub fn recorded_node<'de, D: Deserializer<'de>>(value: D) -> Result<Option<HookNodeState>, D::Error> {
    let word = Option::<String>::deserialize(value)?;
    let states = [
        HookNodeState::Yes,
        HookNodeState::LoginShell,
        HookNodeState::No,
        HookNodeState::Unknown,
    ];
    Ok(word.map(|word| {
        states
            .into_iter()
            .find(|state| json!(state) == json!(word))
            .unwrap()
    }))
}
