//! What a click in the dock and a second start of the app do, by how far the first start is (`startup-gate.ts`).

use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

/// Opens once, when the first window and everything its page asks for exist.
#[derive(Debug, Default)]
pub struct StartupGate(AtomicBool);

impl StartupGate {
    /// `isStartupComplete()`
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// `markStartupComplete()`
    pub fn mark_complete(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// The app when macOS activates it, which it also does while the app starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivateState {
    pub shutting_down: bool,
    pub startup_complete: bool,
    pub open_window_count: usize,
}

/// `shouldCreateWindowOnActivate(state)`
#[must_use]
pub fn should_create_window_on_activate(state: ActivateState) -> bool {
    !state.shutting_down && state.startup_complete && state.open_window_count == 0
}

/// The app when it is started a second time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecondInstanceState {
    pub has_live_window: bool,
    pub shutting_down: bool,
    pub startup_complete: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SecondInstanceAction {
    Focus,
    /// The app outlived its window.
    Rebuild,
    Ignore,
}

/// `decideSecondInstanceAction(state)`
#[must_use]
pub fn decide_second_instance_action(state: SecondInstanceState) -> SecondInstanceAction {
    match state {
        SecondInstanceState {
            shutting_down: true,
            ..
        } => SecondInstanceAction::Ignore,
        SecondInstanceState {
            has_live_window: true,
            ..
        } => SecondInstanceAction::Focus,
        SecondInstanceState {
            startup_complete: false,
            ..
        } => SecondInstanceAction::Ignore,
        SecondInstanceState { .. } => SecondInstanceAction::Rebuild,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn decides_as_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "activate") {
            case.assert_returns(&should_create_window_on_activate(case.argument(0)));
        }
        for case in load(env!("CARGO_MANIFEST_DIR"), "second-instance") {
            case.assert_returns(&decide_second_instance_action(case.argument(0)));
        }
    }

    #[test]
    fn starts_closed_and_stays_open() {
        let gate = StartupGate::default();
        assert!(!gate.is_complete());
        gate.mark_complete();
        assert!(gate.is_complete());
    }
}
