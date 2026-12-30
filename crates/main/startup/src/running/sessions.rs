//! The sessions of the main thread, for the parts of the app that listen from any thread.

use std::rc::Rc;
use std::sync::{Arc, Mutex, Weak};

use kangentic_config::outside::{SessionEvent, SessionEvents};
use kangentic_pty_sessions::events::{EventKind, Events, ManagerEvent, Subscription};
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_pty_sessions::registry::SessionCounts;
use kangentic_shared_types::Session;

use crate::lock;

/// What the mirror reads of the session manager.
pub trait MirroredSessions {
    fn events(&self) -> &Events;
    fn list(&self) -> Vec<Session>;
    fn counts(&self) -> SessionCounts;
}

impl MirroredSessions for SessionManager {
    fn events(&self) -> &Events {
        self.events()
    }

    fn list(&self) -> Vec<Session> {
        self.list_sessions()
    }

    fn counts(&self) -> SessionCounts {
        self.session_counts()
    }
}

type Listener = Arc<dyn Fn(SessionEvent<'_>) + Send + Sync>;
type Listeners = Mutex<Vec<(u64, Listener)>>;

#[derive(Default)]
struct Shared {
    sessions: Mutex<Vec<Session>>,
    /// None until the mirror is attached.
    counts: Mutex<Option<SessionCounts>>,
    listeners: Arc<Listeners>,
    listened: Mutex<u64>,
}

/// A copy of the session list, taken anew before each event is told.
#[derive(Clone, Default)]
pub struct SessionMirror(Arc<Shared>);

/// Ends the listening when it is dropped.
struct Listening {
    number: u64,
    listeners: Weak<Listeners>,
}

impl Drop for Listening {
    fn drop(&mut self) {
        if let Some(listeners) = self.listeners.upgrade() {
            let mut listeners = lock(&listeners);
            let index = listeners
                .iter()
                .position(|(number, _)| *number == self.number);
            let removed = index.map(|index| listeners.remove(index));
            drop(listeners);
            // What it held may ask the mirror while it goes.
            drop(removed);
        }
    }
}

const KINDS: [EventKind; 6] = [
    EventKind::Activity,
    EventKind::SessionChanged,
    EventKind::Exit,
    EventKind::SessionRemoved,
    EventKind::HostLost,
    EventKind::HostRestarted,
];

fn told(event: &ManagerEvent) -> Option<SessionEvent<'_>> {
    Some(match event {
        ManagerEvent::Activity {
            session_id,
            activity,
            ..
        } => SessionEvent::Activity {
            session_id,
            activity: *activity,
        },
        ManagerEvent::SessionChanged {
            session_id,
            session,
        } => SessionEvent::Changed {
            session_id,
            session,
        },
        ManagerEvent::Exit { session_id, .. } => SessionEvent::Exit { session_id },
        ManagerEvent::SessionRemoved { session_id, .. } => SessionEvent::Removed { session_id },
        ManagerEvent::HostLost { .. } => SessionEvent::PtyHostLost,
        ManagerEvent::HostRestarted => SessionEvent::PtyHostRestarted,
        _ => return None,
    })
}

impl SessionMirror {
    /// Follows the sessions for as long as the answer is kept.
    #[must_use = "the mirror stands still when this is dropped"]
    pub fn attach(&self, sessions: &Rc<impl MirroredSessions + 'static>) -> Vec<Subscription> {
        self.take(&**sessions);
        let subscribe = |kind| {
            let (mirror, weak) = (self.clone(), Rc::downgrade(sessions));
            sessions.events().on(kind, move |event| {
                // An activity changes neither the list nor the counts, and it comes many times a second.
                if kind != EventKind::Activity
                    && let Some(sessions) = weak.upgrade()
                {
                    mirror.take(&*sessions);
                }
                if let Some(event) = told(event) {
                    mirror.tell(event);
                }
            })
        };
        KINDS.into_iter().map(subscribe).collect()
    }

    fn take(&self, sessions: &impl MirroredSessions) {
        let (list, counts) = (sessions.list(), sessions.counts());
        *lock(&self.0.sessions) = list;
        *lock(&self.0.counts) = Some(counts);
    }

    fn tell(&self, event: SessionEvent<'_>) {
        // A listener may listen, stop, or read the list, so no lock is held while it runs.
        let listeners: Vec<Listener> = {
            let listeners = lock(&self.0.listeners);
            listeners
                .iter()
                .map(|(_, listener)| listener.clone())
                .collect()
        };
        for listener in listeners {
            listener(event);
        }
    }

    /// `getSessionCounts()`. None before there are sessions to count.
    #[must_use]
    pub fn counts(&self) -> Option<SessionCounts> {
        *lock(&self.0.counts)
    }

    /// The list and its events. It is the same one each time and lives as long as the mirror, because a part may keep
    /// it only weakly, as `attach_stay_awake` does.
    #[must_use]
    pub fn events(&self) -> Arc<dyn SessionEvents> {
        self.0.clone()
    }
}

impl SessionEvents for Shared {
    fn list_sessions(&self) -> Vec<Session> {
        lock(&self.sessions).clone()
    }

    fn listen(
        &self,
        listener: Box<dyn Fn(SessionEvent<'_>) + Send + Sync>,
    ) -> Box<dyn Send + Sync> {
        let number = {
            let mut listened = lock(&self.listened);
            *listened += 1;
            *listened
        };
        lock(&self.listeners).push((number, listener.into()));
        Box::new(Listening {
            number,
            listeners: Arc::downgrade(&self.listeners),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_config::platform::{
        StayAwake, StayAwakeBlocker, StayAwakeBlockerState, StayAwakeHolder,
    };
    use kangentic_shared_types::ActivityState;
    use serde_json::json;
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Default)]
    struct Sessions {
        events: Events,
        list: RefCell<Vec<Session>>,
    }

    impl MirroredSessions for Sessions {
        fn events(&self) -> &Events {
            &self.events
        }

        fn list(&self) -> Vec<Session> {
            self.list.borrow().clone()
        }

        fn counts(&self) -> SessionCounts {
            let total = self.list.borrow().len();
            SessionCounts {
                active: total,
                suspended: 0,
                total,
            }
        }
    }

    fn session(id: &str) -> Session {
        serde_json::from_value(json!({
            "id": id, "taskId": "task", "projectId": "project", "pid": null, "status": "running",
            "shell": "sh", "cwd": "/work", "startedAt": "2026-08-01T10:00:00.000Z", "exitCode": null,
            "resuming": false, "agentSessionId": null, "accountId": null,
        }))
        .unwrap()
    }

    #[test]
    fn a_listener_finds_the_list_as_it_is_after_the_event() {
        let sessions = Rc::new(Sessions::default());
        let mirror = SessionMirror::default();
        assert!(mirror.counts().is_none());
        let attached = mirror.attach(&sessions);
        assert_eq!(mirror.counts().unwrap().active, 0);

        let seen = Arc::new(Mutex::new(Vec::new()));
        let listening = mirror.events().listen(Box::new({
            let (mirror, seen) = (mirror.events(), seen.clone());
            move |event| {
                let name = match event {
                    SessionEvent::Activity { .. } => "activity",
                    SessionEvent::Changed { .. } => "changed",
                    SessionEvent::Exit { .. } => "exit",
                    SessionEvent::Removed { .. } => "removed",
                    SessionEvent::PtyHostLost => "lost",
                    SessionEvent::PtyHostRestarted => "restarted",
                };
                lock(&seen).push((name, mirror.list_sessions().len()));
            }
        }));
        let id = || "one".to_owned();
        let row = || Box::new(session("one"));
        sessions.list.borrow_mut().push(session("one"));
        sessions.events.emit(&ManagerEvent::SessionChanged {
            session_id: id(),
            session: row(),
        });
        sessions.events.emit(&ManagerEvent::Activity {
            session_id: id(),
            activity: ActivityState::Idle,
            reason: None,
        });
        sessions.events.emit(&ManagerEvent::QueueChanged);
        sessions.events.emit(&ManagerEvent::Exit {
            session_id: id(),
            exit_code: 0,
            intentional: true,
        });
        sessions.list.borrow_mut().clear();
        sessions.events.emit(&ManagerEvent::SessionRemoved {
            session_id: id(),
            session: row(),
        });
        sessions.events.emit(&ManagerEvent::HostLost {
            session_ids: vec![],
        });
        sessions.events.emit(&ManagerEvent::HostRestarted);
        let expected = [
            ("changed", 1),
            ("activity", 1),
            ("exit", 1),
            ("removed", 0),
            ("lost", 0),
            ("restarted", 0),
        ];
        assert_eq!(*lock(&seen), expected);

        drop(listening);
        sessions.events.emit(&ManagerEvent::HostRestarted);
        assert_eq!(lock(&seen).len(), expected.len());
        drop(attached);
        assert_eq!(sessions.events.listener_count(), 0);
    }

    /// Whether the computer is kept awake.
    #[derive(Clone, Default)]
    struct Blocker(Arc<AtomicBool>);

    impl StayAwakeBlocker for Blocker {
        fn hold(&self) {
            self.0.store(true, Ordering::SeqCst);
        }

        fn release(&self) {
            self.0.store(false, Ordering::SeqCst);
        }

        fn state(&self) -> StayAwakeBlockerState {
            StayAwakeBlockerState::None
        }
    }

    #[test]
    fn the_computer_may_sleep_again_once_the_last_session_is_over() {
        let sessions = Rc::new(Sessions::default());
        sessions.list.borrow_mut().push(session("one"));
        let mirror = SessionMirror::default();
        let _attached = mirror.attach(&sessions);
        let (blocker, stay_awake) = (Blocker::default(), StayAwake::default());
        // Nobody but the mirror keeps the list that is handed over here.
        stay_awake.start_once(&mirror.events(), || {
            StayAwakeHolder::new(Box::new(blocker.clone()), true, Box::new(|_| {}))
        });
        assert!(blocker.0.load(Ordering::SeqCst));
        let gone = sessions.list.borrow_mut().remove(0);
        sessions.events.emit(&ManagerEvent::SessionRemoved {
            session_id: gone.id.clone(),
            session: Box::new(gone),
        });
        assert!(!blocker.0.load(Ordering::SeqCst));
    }

    #[test]
    fn output_of_a_terminal_is_no_news_for_the_mirror() {
        let output = ManagerEvent::OutputSeen {
            session_id: "s".to_owned(),
        };
        assert!(told(&output).is_none());
    }
}
