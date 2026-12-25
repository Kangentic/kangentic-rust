//! Gives a terminal its desktop size back when the phone that set another one is done with it.

use std::cell::Cell;
use std::rc::Rc;

use kangentic_pty_sessions::events::{EventKind, ManagerEvent};
use kangentic_shared_types::PtyResizeOrigin;

use crate::phone_sessions::PhoneSessions;
use crate::session::subscription_registry::SubscriptionRegistry;

pub const SIZE_GUARD_KEY_PREFIX: &str = "terminal-size:";

#[must_use]
pub fn size_guard_key(session_id: &str) -> String {
    format!("{SIZE_GUARD_KEY_PREFIX}{session_id}")
}

/// To be called before each resize from the phone. The size goes back when the phone says so, or when it leaves. A
/// session that ended has no size to go back to.
pub fn arm_terminal_size_guard(
    session_id: &str,
    sessions: &Rc<dyn PhoneSessions>,
    subscriptions: &Rc<SubscriptionRegistry>,
) {
    let key = size_guard_key(session_id);
    if subscriptions.has(&key) {
        return;
    }
    let has_ended = Rc::new(Cell::new(false));
    let (ends, own, id, own_key) = (
        Rc::clone(&has_ended),
        Rc::downgrade(subscriptions),
        session_id.to_owned(),
        key.clone(),
    );
    let listening = sessions.events().on(EventKind::Exit, move |event| {
        if matches!(event, ManagerEvent::Exit { session_id, .. } if *session_id == id) {
            ends.set(true);
            if let Some(subscriptions) = own.upgrade() {
                subscriptions.remove(&own_key);
            }
        }
    });
    let (sessions, session_id) = (Rc::clone(sessions), session_id.to_owned());
    subscriptions.set(&key, move || {
        drop(listening);
        if has_ended.get() {
            return;
        }
        if let Some(size) = sessions.desktop_size(&session_id) {
            sessions.resize(&session_id, size, PtyResizeOrigin::Desktop);
        }
        sessions.reconsider_size(&session_id);
    });
}

pub fn release_terminal_size_guard(session_id: &str, subscriptions: &SubscriptionRegistry) {
    subscriptions.remove(&size_guard_key(session_id));
}
