//! What the updater asks of the app: `updaterAgentActivity` of `index.ts`, and the setting for automatic updates.

use std::any::Any;
use std::rc::Rc;

use kangentic_config::config::ConfigManager;
use kangentic_pty_sessions::events::{EventKind, Events, Subscription};
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_transition_engine::spawn::spawn_progress::SpawnProgress;

use super::is_on;
use crate::updater::{
    AgentActivitySource, UpdaterDeps, WorkingAgentReader, changes_agent_activity,
    count_working_local_agents,
};

/// The session manager, as far as the updater asks it.
pub trait SessionsOfUpdater: WorkingAgentReader {
    fn events(&self) -> &Events;
}

impl WorkingAgentReader for SessionManager {
    /// Without the agents that work on while the app is replaced. A restart cuts none of them off.
    fn local_running_session_ids(&self) -> Vec<String> {
        let mut ids = self.local_running_session_ids();
        ids.retain(|id| !self.works_on_through_an_update(id));
        ids
    }
}

impl SessionsOfUpdater for SessionManager {
    fn events(&self) -> &Events {
        self.events()
    }
}

/// `AGENT_ACTIVITY_EVENTS`
const KINDS: [EventKind; 5] = [
    EventKind::Activity,
    EventKind::TurnEnded,
    EventKind::SessionChanged,
    EventKind::Exit,
    EventKind::SessionRemoved,
];

/// The agents that a restart into an update would cut off. Before the parts of an open project are there, no agent
/// counts.
struct AgentsOfApp<Sessions> {
    is_registered: Box<dyn Fn() -> bool>,
    sessions: Rc<Sessions>,
    starts: Rc<SpawnProgress>,
}

/// Ends when it is dropped. An aborted start may never reach the sessions, so the starts are listened to as well.
struct Following {
    _sessions: Vec<Subscription>,
    _starts: Box<dyn Any>,
}

impl<Sessions: SessionsOfUpdater + 'static> AgentActivitySource for AgentsOfApp<Sessions> {
    fn count_working(&self) -> usize {
        if !(self.is_registered)() {
            return 0;
        }
        count_working_local_agents(&*self.sessions, self.starts.in_flight().len())
    }

    fn subscribe(&self, on_change: Rc<dyn Fn()>) -> Box<dyn Any> {
        let kinds: &[EventKind] = if (self.is_registered)() { &KINDS } else { &[] };
        let follow = |kind: &EventKind| {
            let on_change = on_change.clone();
            self.sessions.events().on(*kind, move |event| {
                if changes_agent_activity(event) {
                    on_change();
                }
            })
        };
        let sessions = kinds.iter().map(follow).collect();
        Box::new(Following {
            _sessions: sessions,
            _starts: self.starts.on_change(Rc::new(move |_, _| on_change())),
        })
    }
}

/// What `initUpdater` is given, for the parts of the [`Updater`](crate::updater::Updater). `is_registered` says
/// whether the parts of an open project are there.
#[must_use]
pub fn updater_deps(
    settings: ConfigManager,
    is_registered: impl Fn() -> bool + 'static,
    sessions: Rc<SessionManager>,
    starts: Rc<SpawnProgress>,
) -> UpdaterDeps {
    UpdaterDeps {
        is_auto_update_enabled: Box::new(move || is_on(&settings.load(), "autoUpdate")),
        agents: Rc::new(AgentsOfApp {
            is_registered: Box::new(is_registered),
            sessions,
            starts,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::ManualClock;
    use kangentic_activity_tracking::{OpenWork, Timers};
    use kangentic_pty_sessions::events::{ManagerEvent, TurnEnded};
    use kangentic_pty_sessions::typing::safe_point::SafePointReader;
    use kangentic_quiet_sessions::{QuietSessions, play};
    use kangentic_shared_types::{ActivityState, ActivityStatsSnapshot, Session};
    use kangentic_transition_engine::spawn::spawn_progress::SpawnPhase;
    use serde_json::json;
    use std::cell::Cell;

    /// One session that works.
    #[derive(Default)]
    struct Sessions(Events);

    impl SafePointReader for Sessions {
        fn automated_keys_blocker(&self, _: &str) -> Option<String> {
            None
        }

        fn open_work(&self, _: &str) -> OpenWork {
            OpenWork::default()
        }

        fn activity_stats_snapshot(&self, _: &str) -> Option<ActivityStatsSnapshot> {
            None
        }

        fn pending_draft(&self, _: &str) -> Option<String> {
            None
        }

        fn activity(&self, _: &str) -> Option<ActivityState> {
            Some(ActivityState::Thinking)
        }
    }

    impl WorkingAgentReader for Sessions {
        fn local_running_session_ids(&self) -> Vec<String> {
            vec!["one".to_owned()]
        }
    }

    impl SessionsOfUpdater for Sessions {
        fn events(&self) -> &Events {
            &self.0
        }
    }

    struct World {
        is_registered: Rc<Cell<bool>>,
        sessions: Rc<Sessions>,
        starts: Rc<SpawnProgress>,
        agents: AgentsOfApp<Sessions>,
        changes: Rc<Cell<usize>>,
    }

    fn world(is_registered: bool) -> World {
        let is_registered = Rc::new(Cell::new(is_registered));
        let sessions = Rc::new(Sessions::default());
        let timers = Rc::new(Timers::new(ManualClock::at(0)));
        let starts = SpawnProgress::new(timers, Rc::new(|_, _| {}));
        let asked = is_registered.clone();
        World {
            agents: AgentsOfApp {
                is_registered: Box::new(move || asked.get()),
                sessions: sessions.clone(),
                starts: starts.clone(),
            },
            is_registered,
            sessions,
            starts,
            changes: Rc::default(),
        }
    }

    impl World {
        fn subscribe(&self) -> Box<dyn Any> {
            let changes = self.changes.clone();
            self.agents
                .subscribe(Rc::new(move || changes.set(changes.get() + 1)))
        }
    }

    fn events_of_a_session() -> [ManagerEvent; 5] {
        let id = || "one".to_owned();
        let session: Session = serde_json::from_value(json!({
            "id": "one", "taskId": "task", "projectId": "project", "pid": null, "status": "running",
            "shell": "sh", "cwd": "/work", "startedAt": "2026-08-01T10:00:00.000Z", "exitCode": null,
            "resuming": false, "agentSessionId": null, "accountId": null,
        }))
        .unwrap();
        [
            ManagerEvent::Activity {
                session_id: id(),
                activity: ActivityState::Idle,
                reason: None,
            },
            ManagerEvent::TurnEnded(Box::new(TurnEnded {
                session_id: id(),
                task_id: "task".to_owned(),
                project_id: "project".to_owned(),
                agent_session_id: None,
                isolated_swimlane_id: None,
                turn_started_at: None,
                work_serial: 1,
                transcript_anchor: None,
                held_reported: false,
            })),
            ManagerEvent::SessionChanged {
                session_id: id(),
                session: Box::new(session.clone()),
            },
            ManagerEvent::Exit {
                session_id: id(),
                exit_code: 0,
                intentional: false,
            },
            ManagerEvent::SessionRemoved {
                session_id: id(),
                session: Box::new(session),
            },
        ]
    }

    #[test]
    fn counts_the_agents_that_work_and_those_that_start() {
        let world = world(true);
        assert_eq!(world.agents.count_working(), 1);
        world.starts.emit("task", SpawnPhase::StartingAgent);
        assert_eq!(world.agents.count_working(), 2);
        world.is_registered.set(false);
        assert_eq!(world.agents.count_working(), 0);
    }

    #[test]
    fn hears_of_each_event_that_can_change_the_count() {
        let world = world(true);
        let subscribed = world.subscribe();
        for (index, event) in events_of_a_session().iter().enumerate() {
            world.sessions.0.emit(event);
            assert_eq!(world.changes.get(), index + 1, "{event:?}");
        }
        world.sessions.0.emit(&ManagerEvent::QueueChanged);
        assert_eq!(world.changes.take(), 5);
        world.starts.emit("task", SpawnPhase::StartingAgent);
        world.starts.clear("task");
        assert_eq!(world.changes.take(), 2);

        drop(subscribed);
        for event in events_of_a_session() {
            world.sessions.0.emit(&event);
        }
        world.starts.emit("task", SpawnPhase::StartingAgent);
        assert_eq!(
            (world.changes.get(), world.sessions.0.listener_count()),
            (0, 0)
        );
    }

    #[test]
    fn hears_only_of_starts_before_the_parts_of_a_project_are_there() {
        let world = world(false);
        let _subscribed = world.subscribe();
        for event in events_of_a_session() {
            world.sessions.0.emit(&event);
        }
        assert_eq!(world.changes.get(), 0);
        world.starts.emit("task", SpawnPhase::StartingAgent);
        assert_eq!(world.changes.get(), 1);
    }

    // runs-here: the terminal host is a fake, so no process starts or ends.
    #[test]
    fn asks_the_real_session_manager_which_agents_run_here_and_hears_it() {
        play(async {
            let quiet = QuietSessions::new().await.unwrap();
            for (session, task) in [("s-1", "task-1"), ("s-2", "task-2")] {
                let input = quiet.input(session, task, "project").unwrap();
                quiet.start(input).await.unwrap();
            }
            let manager: &SessionManager = &quiet.manager;
            let running = || {
                let mut ids = WorkingAgentReader::local_running_session_ids(manager);
                ids.sort();
                ids
            };
            assert_eq!(running(), ["s-1", "s-2"]);

            let exits = Rc::new(Cell::new(0));
            let heard = exits.clone();
            let _listening = SessionsOfUpdater::events(manager)
                .on(EventKind::Exit, move |_| heard.set(heard.get() + 1));
            quiet.exit("s-1", 0).await;
            assert_eq!(exits.get(), 1);
            assert_eq!(running(), ["s-2"]);

            // An update leaves this one alone, so nobody waits for its turn to end.
            let input = quiet.input("s-3", "task-3", "project").unwrap();
            quiet.start_agent(input).await.unwrap();
            assert!(
                quiet
                    .host
                    .tell(json!({ "type": "altScreen", "sessionId": "s-3", "inAltScreen": true }))
            );
            quiet.advance(1).await;
            manager.set_agents_can_stay(|| true);
            assert_eq!(running(), ["s-2"]);
            manager.set_agents_can_stay(|| false);
            assert_eq!(running(), ["s-2", "s-3"]);
        })
        .unwrap();
    }
}
