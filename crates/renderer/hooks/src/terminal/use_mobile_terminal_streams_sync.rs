//! Knows which sessions' terminals a paired phone shows. The bottom panel shows no terminal for those, because
//! a terminal has one size and the phone's counts.

use std::rc::Rc;

use dioxus::prelude::use_context;
use kangentic_ui_stores::sessions::SessionState;
use kangentic_ui_stores::{Shared, Store, Subscription};
use kangentic_ui_utils_board::page::Spawn;

use crate::reactive::use_effect_with;
use crate::window::{Answer, until_dropped};

pub trait MobileStreamsWindow: Spawn {
    /// `mobile.getTerminalStreams`
    fn terminal_streams(&self) -> Answer<Vec<String>>;
    /// `mobile.onTerminalStreamsChanged`
    fn on_terminal_streams_changed(&self, hear: Box<dyn Fn(Vec<String>)>) -> Subscription;
}

/// The root makes one and gives it as a context.
#[derive(Clone)]
pub struct MobileStreamsPage {
    pub window: Rc<dyn MobileStreamsWindow>,
    pub sessions: Store<SessionState>,
}

/// Writes only when the sessions are others, in any order. Every write draws the panel again.
///
/// The original compares the lengths and looks for each old session in the new list, not the other way round.
/// So `['a', 'b']` after `['a', 'a']` counts as the same.
fn apply_if_changed(sessions: &Store<SessionState>, session_ids: Vec<String>) {
    let current = Shared::clone(&sessions.get().mobile_terminal_streamed_session_ids);
    let is_same =
        current.len() == session_ids.len() && current.iter().all(|id| session_ids.contains(id));
    if !is_same {
        sessions.set(|state| state.mobile_terminal_streamed_session_ids = Shared::new(session_ids));
    }
}

/// Asks once, for a phone that was there before this window, and then follows the changes until what comes back
/// is dropped.
#[must_use = "dropping it ends the following"]
pub fn follow_mobile_terminal_streams(page: &MobileStreamsPage) -> Subscription {
    let (is_over, asking) = until_dropped();
    let answer = page.window.terminal_streams();
    let sessions = page.sessions.clone();
    page.window.spawn(Box::pin(async move {
        // A failed answer is put right by the next change.
        if let Ok(session_ids) = answer.await
            && !is_over.get()
        {
            apply_if_changed(&sessions, session_ids);
        }
    }));
    let sessions = page.sessions.clone();
    let hear = Box::new(move |session_ids| apply_if_changed(&sessions, session_ids));
    let following = page.window.on_terminal_streams_changed(hear);
    Subscription::new(move || drop((asking, following)))
}

/// `useMobileTerminalStreamsSync`. The layout of the main window calls it, the only one with a bottom panel.
pub fn use_mobile_terminal_streams_sync() {
    let page = use_context::<MobileStreamsPage>();
    use_effect_with((), move |()| Some(follow_mobile_terminal_streams(&page)));
}
