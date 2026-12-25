//! What the page and the core say to each other beside the messages of the original, which are in
//! `kangentic-artifact-viewer`. Both programs of this crate use it.

#[cfg(any(not(target_family = "wasm"), test))]
use kangentic_artifact_viewer::bridge::messages::Push;
#[cfg(not(target_family = "wasm"))]
use kangentic_core_link::{Failure, TerminalId};
use kangentic_core_link::{Request, Topic};
#[cfg(not(target_family = "wasm"))]
use kangentic_shared_types::{Swimlane, SwimlaneRole};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Everything the original's main process sends a window by itself, on one line and in its order.
///
/// A window gets the whole state when it connects, and again when it fell behind or another core answers.
/// Then it has missed pushes, so it loads its lists again.
pub struct AppPushes;

impl Topic for AppPushes {
    const NAME: &'static str = "app.push";
    type State = AppStarted;
    type Change = SentPush;
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStarted {
    /// Why no project is open, when one could not be opened.
    pub trouble: Option<String>,
    /// How many pushes were sent. The link numbers them the same way, so it need not go with the state.
    #[serde(skip)]
    pub sent: u64,
}

/// One [`Push`] of the original.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SentPush {
    /// The original's channel, on which its page listens: `task:auto-moved`.
    pub channel: String,
    /// The original's method: `tasks.onAutoMoved`. The rig of `scripts/port-spec/` tells its listeners by it.
    pub method: String,
    pub params: Value,
}

impl SentPush {
    /// None for a push that cannot be written as JSON, which none of them is.
    #[cfg(any(not(target_family = "wasm"), test))]
    pub fn of<P: Push>(push: &P) -> Option<Self> {
        let params = serde_json::to_value(push).ok()?;
        Some(Self {
            channel: P::CHANNEL.to_owned(),
            method: P::METHOD.to_owned(),
            params,
        })
    }

    /// The push, when it is a `P`.
    #[cfg(test)]
    pub fn read<P: Push>(&self) -> Option<P> {
        if self.method != P::METHOD {
            return None;
        }
        serde_json::from_value(self.params.clone()).ok()
    }
}

/// What a person reads where a part is missing. It is in no catalog, since the finished app never says it.
pub const NOT_YET: &str = "This part of the app is not available yet.";

/// The answer to everything that no crate on `main` can do yet.
#[cfg(not(target_family = "wasm"))]
pub fn not_yet() -> Failure {
    Failure::new("RefusalError", NOT_YET)
}

#[cfg(not(target_family = "wasm"))]
pub fn is_done(column: &Swimlane) -> bool {
    column.role.as_ref().and_then(|role| role.known()) == Some(SwimlaneRole::Done)
}

/// The terminal of one task. The core starts its recording the first time somebody asks. No page asks: its
/// terminals are those of the sessions, and the core runs none yet.
#[cfg(not(target_family = "wasm"))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenTerminalOf {
    pub task_id: String,
}

#[cfg(not(target_family = "wasm"))]
impl Request for OpenTerminalOf {
    const NAME: &'static str = "firstApp.openTerminal";
    type Answer = TaskTerminal;
}

#[cfg(not(target_family = "wasm"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskTerminal {
    pub terminal: TerminalId,
    pub columns: usize,
    pub rows: usize,
}

/// Which build of this program the core is. A window of another build starts it again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskBuild {}

impl Request for AskBuild {
    const NAME: &'static str = "firstApp.build";
    type Answer = String;
}

/// Asks for everything the first board needs. The window asks it before its page is there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskFirstBoard {}

impl Request for AskFirstBoard {
    const NAME: &'static str = "firstApp.firstBoard";
    type Answer = FirstBoard;
}

/// The page says it when its board can be used, and again to a core that takes the place of another. The core starts
/// its services then (`core/services.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardCanBeUsed {}

impl Request for BoardCanBeUsed {
    const NAME: &'static str = "firstApp.boardCanBeUsed";
    type Answer = ();
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirstBoard {
    /// How many pushes the core had sent before it read any of this. A page that has heard of another one asks
    /// again, because something may have changed since.
    pub pushes: u64,
    pub answers: Vec<Ready>,
}

/// A message, and its answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ready {
    pub name: String,
    pub params: Value,
    pub answer: Value,
}

/// Asks the core to end by itself, once what it is writing is written. No page asks for that.
#[cfg(not(target_family = "wasm"))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopCore {}

#[cfg(not(target_family = "wasm"))]
impl Request for StopCore {
    const NAME: &'static str = "firstApp.stop";
    type Answer = ();
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_artifact_viewer::bridge::messages::{board_config, config};

    #[test]
    fn a_push_is_read_as_what_it_is_and_as_nothing_else() {
        let sent = SentPush::of(&board_config::OnWarnings {
            project_id: "p".to_owned(),
            warnings: vec!["one".to_owned()],
        })
        .unwrap();
        // The page listens on the channel.
        assert_eq!(sent.channel, "boardConfig:warnings");
        let read: board_config::OnWarnings = sent.read().unwrap();
        assert_eq!((read.project_id.as_str(), read.warnings.len()), ("p", 1));
        assert!(sent.read::<config::OnChanged>().is_none());
    }
}
