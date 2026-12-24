//! What the screens here read and ask for. The window makes one [`ArtifactsApp`] and hands it over once.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{ActivityReason, ActivityState};
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::ids::IdWindow;
use kangentic_ui_stores::local_artifacts::LocalArtifacts;
use kangentic_ui_stores::projects::Projects;
use kangentic_ui_stores_board::Sessions;

/// The page's `localStorage`. One that cannot be read or written answers nothing.
pub trait Storage {
    fn read(&self, key: &str) -> Option<String>;
    fn write(&self, key: &str, value: &str);
}

/// What other crates own. `open` in `Cargo.toml` names the original behind each.
pub trait Elsewhere {
    /// Whether the agent waits for a person: `agentWaitKind(activity, reason) !== null`.
    fn agent_waits(&self, activity: Option<ActivityState>, reason: Option<&ActivityReason>) -> bool;
}

/// The stores, and what other crates own.
pub struct ArtifactsApp {
    pub configs: Configs,
    pub projects: Projects,
    pub sessions: Sessions,
    pub local_artifacts: LocalArtifacts,
    /// Ids and the clock.
    pub ids: Rc<dyn IdWindow>,
    pub storage: Rc<dyn Storage>,
    pub elsewhere: Rc<dyn Elsewhere>,
}

/// Hands the app over to every component below.
pub fn use_artifacts_app_provider(make: impl FnOnce() -> ArtifactsApp) -> Rc<ArtifactsApp> {
    use_context_provider(|| Rc::new(make()))
}

/// The app of the window.
#[must_use]
pub fn use_artifacts_app() -> Rc<ArtifactsApp> {
    use_context()
}
