//! Typing commands into a running agent.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_pty_lifecycle::terminal_submit::{
    InjectionCommand, PasteEngine, SubmitKeystrokesOptions, SubmitKeystrokesResult, TerminalSubmit,
};

/// [`TerminalSubmit`], whatever pastes for it.
pub trait Keystrokes {
    /// Types each command and presses its Enter.
    fn submit_keystrokes(
        &self,
        session_id: &str,
        commands: Vec<InjectionCommand>,
        options: SubmitKeystrokesOptions,
    ) -> LocalBoxFuture<'static, Result<SubmitKeystrokesResult, Caught>>;
}

impl<Engine: PasteEngine + 'static> Keystrokes for Rc<TerminalSubmit<Engine>> {
    fn submit_keystrokes(
        &self,
        session_id: &str,
        commands: Vec<InjectionCommand>,
        options: SubmitKeystrokesOptions,
    ) -> LocalBoxFuture<'static, Result<SubmitKeystrokesResult, Caught>> {
        let (typing, session_id) = (Rc::clone(self), session_id.to_owned());
        Box::pin(
            async move { TerminalSubmit::submit_keystrokes(&typing, &session_id, &commands, options).await },
        )
    }
}
