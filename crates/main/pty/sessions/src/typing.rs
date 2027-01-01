//! Typing into a running agent: what the paste engine and its helpers need of the manager.

use std::any::Any;

use futures_util::future::LocalBoxFuture;
use regex::Regex;

use crate::events::Events;

pub mod automated_keys;
pub mod output_settle;
pub mod paste_engine;
pub mod prompt_drafts;
pub mod safe_point;
pub mod slash_command;

/// The part of the session manager that typing uses.
pub trait TypingSessions {
    fn events(&self) -> &Events;

    /// Has the terminal host send the session's output, until the answer is dropped.
    fn subscribe_data_tap(&self, session_id: &str) -> Box<dyn Any>;

    /// Why the app may not type now, from what the manager knows.
    fn automated_keys_blocker(&self, session_id: &str) -> Option<String>;

    /// The same, from what is on the session's screen.
    fn automated_keys_screen_blocker(
        &self,
        session_id: &str,
    ) -> LocalBoxFuture<'static, Option<String>>;

    /// Writes behind everything else that waits to be written.
    fn write(&self, session_id: &str, data: &str);

    /// Writes at once, in one piece.
    fn write_raw(&self, session_id: &str, data: &str);

    /// Tells of a whole text before its pieces are written, so that no id in it is taken for the agent's own.
    fn note_sent_text(&self, session_id: &str, text: &str);

    /// Done once everything written has reached the terminal, or it is gone.
    fn drain(&self, session_id: &str) -> LocalBoxFuture<'static, ()>;

    /// Whether a message sent now starts a turn that a hook tells of.
    fn expects_turn_after_submit(&self, session_id: &str) -> bool;

    /// What the agent shows in place of a paste of this many UTF-16 units.
    fn paste_shown_as(&self, session_id: &str, units: usize) -> Option<Regex>;
}
