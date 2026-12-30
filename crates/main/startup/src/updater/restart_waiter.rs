//! When the app may restart into an update without cutting off an agent (`updater-restart-waiter.ts`).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use kangentic_activity_tracking::{TimerId, Timers};
use kangentic_pty_lifecycle::main_thread::Tasks;
use kangentic_pty_sessions::events::ManagerEvent;
use kangentic_pty_sessions::typing::safe_point::{
    QuickSafePoint, SafePointReader, quick_safe_point,
};
use kangentic_shared_types::UpdatePhase;

/// The sessions, for [`count_working_local_agents`].
pub trait WorkingAgentReader: SafePointReader {
    /// Those that run on this computer. One on another computer goes on without the app.
    fn local_running_session_ids(&self) -> Vec<String>;
}

/// `countWorkingLocalAgents(reader, startsInFlight)`: the agents a restart would cut off, and those that start now. A
/// session the activity engine never heard of does not count, or it would hold the restart for good.
pub fn count_working_local_agents(
    reader: &dyn WorkingAgentReader,
    starts_in_flight: usize,
) -> usize {
    let working = reader
        .local_running_session_ids()
        .into_iter()
        .filter(|id| reader.activity(id).is_some())
        .filter(|id| quick_safe_point(reader, id) != Some(QuickSafePoint::Idle))
        .count();
    starts_in_flight + working
}

/// Whether the count can be another one after this event (`AGENT_ACTIVITY_EVENTS`).
#[must_use]
pub fn changes_agent_activity(event: &ManagerEvent) -> bool {
    matches!(
        event,
        ManagerEvent::Activity { .. }
            | ManagerEvent::TurnEnded(_)
            | ManagerEvent::SessionChanged { .. }
            | ManagerEvent::Exit { .. }
            | ManagerEvent::SessionRemoved { .. }
    )
}

/// The agents of the app.
pub trait AgentActivitySource {
    fn count_working(&self) -> usize;

    /// Calls `on_change` after each event of [`changes_agent_activity`], until the answer is dropped.
    fn subscribe(&self, on_change: Rc<dyn Fn()>) -> Box<dyn std::any::Any>;
}

/// How long every agent has to stay idle.
pub const RESTART_SETTLE: Duration = Duration::from_millis(3000);
/// How often the agents are counted anyway while one works. A start that was given up tells nobody.
pub const RESTART_RECOUNT: Duration = Duration::from_millis(5000);

/// What the waiter tells.
pub trait WaiterEvents {
    /// Never zero, and never the same count twice.
    fn working_count(&self, count: usize);

    /// The waiter has stopped by now.
    fn all_idle(&self);
}

/// Waits until every agent has been idle for a while.
pub struct RestartWaiter {
    this: Weak<Self>,
    timers: Rc<Timers>,
    tasks: Rc<dyn Tasks>,
    agents: Rc<dyn AgentActivitySource>,
    events: Rc<dyn WaiterEvents>,
    subscription: RefCell<Option<Box<dyn std::any::Any>>>,
    settle_timer: Cell<Option<TimerId>>,
    recount_timer: Cell<Option<TimerId>>,
    is_recount_queued: Cell<bool>,
    last_count: Cell<Option<usize>>,
}

impl RestartWaiter {
    #[must_use]
    pub fn new(
        timers: Rc<Timers>,
        tasks: Rc<dyn Tasks>,
        agents: Rc<dyn AgentActivitySource>,
        events: Rc<dyn WaiterEvents>,
    ) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            timers,
            tasks,
            agents,
            events,
            subscription: RefCell::default(),
            settle_timer: Cell::default(),
            recount_timer: Cell::default(),
            is_recount_queued: Cell::default(),
            last_count: Cell::default(),
        })
    }

    #[must_use]
    pub fn is_waiting(&self) -> bool {
        self.subscription.borrow().is_some()
    }

    fn after(&self, delay: Duration, work: impl FnOnce(&Self) + 'static) -> TimerId {
        let this = self.this.clone();
        self.timers.after(delay, move || {
            if let Some(this) = this.upgrade() {
                work(&this);
            }
        })
    }

    pub fn start(&self) {
        if self.is_waiting() {
            return;
        }
        self.last_count.set(None);
        let this = self.this.clone();
        let subscription = self.agents.subscribe(Rc::new(move || {
            if let Some(this) = this.upgrade() {
                this.queue_recount();
            }
        }));
        self.subscription.replace(Some(subscription));
        self.recount();
    }

    pub fn cancel(&self) {
        let subscription = self.subscription.take();
        drop(subscription);
        self.clear(&self.settle_timer);
        self.clear(&self.recount_timer);
        self.is_recount_queued.set(false);
    }

    fn clear(&self, timer: &Cell<Option<TimerId>>) {
        if let Some(timer) = timer.take() {
            self.timers.clear(timer);
        }
    }

    /// One count for a burst of events, once they are over.
    fn queue_recount(&self) {
        if self.is_recount_queued.get() || !self.is_waiting() {
            return;
        }
        self.is_recount_queued.set(true);
        let this = self.this.clone();
        self.tasks.spawn(Box::pin(async move {
            if let Some(this) = this.upgrade() {
                this.is_recount_queued.set(false);
                if this.is_waiting() {
                    this.recount();
                }
            }
        }));
    }

    fn recount(&self) {
        let count = self.agents.count_working();
        if count > 0 && self.last_count.get() != Some(count) {
            self.events.working_count(count);
        }
        self.last_count.set(Some(count));
        if count > 0 {
            self.clear(&self.settle_timer);
            if self.recount_timer.get().is_none() {
                let timer = self.after(RESTART_RECOUNT, |this| {
                    this.recount_timer.set(None);
                    this.queue_recount();
                });
                self.recount_timer.set(Some(timer));
            }
            return;
        }
        self.clear(&self.recount_timer);
        if self.settle_timer.get().is_none() {
            let timer = self.after(RESTART_SETTLE, |this| {
                this.settle_timer.set(None);
                if this.is_waiting() {
                    this.settled();
                }
            });
            self.settle_timer.set(Some(timer));
        }
    }

    fn settled(&self) {
        if self.agents.count_working() > 0 {
            self.recount();
            return;
        }
        self.cancel();
        self.events.all_idle();
    }
}

/// How long nobody may have touched the computer before the app restarts by itself.
pub const AUTO_RESTART_IDLE_SECONDS: f64 = 15.0 * 60.0;
/// How often it looks.
pub const AUTO_RESTART_POLL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoRestartInputs {
    pub phase: UpdatePhase,
    pub auto_update_enabled: bool,
    pub password_required: bool,
    pub system_idle_seconds: f64,
    pub working_agents: usize,
}

/// `shouldAutoRestart(inputs)`
#[must_use]
pub fn should_auto_restart(inputs: AutoRestartInputs) -> bool {
    inputs.auto_update_enabled
        && inputs.phase == UpdatePhase::Ready
        && !inputs.password_required
        && inputs.system_idle_seconds >= AUTO_RESTART_IDLE_SECONDS
        && inputs.working_agents == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{ManualClock, QueuedTasks};
    use kangentic_activity_tracking::OpenWork;
    use kangentic_port_fixtures::load;
    use kangentic_shared_types::{ActivityState, ActivityStatsSnapshot};
    use serde_json::{Value, json};
    use std::collections::BTreeMap;

    type Listener = Rc<dyn Fn()>;

    #[derive(Default)]
    struct Agents {
        working: Cell<usize>,
        counted: Cell<usize>,
        listener: Rc<RefCell<Option<Listener>>>,
        told: RefCell<Vec<Value>>,
    }

    struct Subscription(Rc<RefCell<Option<Listener>>>);

    impl Drop for Subscription {
        fn drop(&mut self) {
            self.0.take();
        }
    }

    impl AgentActivitySource for Agents {
        fn count_working(&self) -> usize {
            self.counted.set(self.counted.get() + 1);
            self.working.get()
        }

        fn subscribe(&self, on_change: Listener) -> Box<dyn std::any::Any> {
            self.listener.replace(Some(on_change));
            Box::new(Subscription(self.listener.clone()))
        }
    }

    impl WaiterEvents for Agents {
        fn working_count(&self, count: usize) {
            self.told.borrow_mut().push(json!(count));
        }

        fn all_idle(&self) {
            self.told.borrow_mut().push(json!("idle"));
        }
    }

    #[test]
    fn waits_as_long_as_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "restart-waiter") {
            let clock = ManualClock::at(0);
            let timers = Rc::new(Timers::new(clock.clone()));
            let agents = Rc::new(Agents::default());
            let tasks = Rc::new(QueuedTasks::default());
            let waiter = RestartWaiter::new(
                timers.clone(),
                tasks.clone(),
                agents.clone(),
                agents.clone(),
            );
            let mut seen = Vec::new();
            for (action, value) in case.argument::<Vec<(String, u64)>>(0) {
                match action.as_str() {
                    "start" => waiter.start(),
                    "cancel" => waiter.cancel(),
                    "working" => agents.working.set(usize::try_from(value).unwrap()),
                    "events" => {
                        for _ in 0..value {
                            let listener = agents.listener.borrow().clone();
                            if let Some(listener) = listener {
                                listener();
                            }
                        }
                    }
                    "pass" => {
                        tasks.run();
                        for _ in 0..value {
                            clock.pass(&timers, 1);
                            tasks.run();
                        }
                    }
                    other => panic!("the recording has a step {other}"),
                }
                seen.push(json!({
                    "told": agents.told.take(),
                    "counted": agents.counted.take(),
                    "waiting": waiter.is_waiting(),
                    "subscribed": agents.listener.borrow().is_some(),
                }));
            }
            case.assert_returns(&seen);
        }
    }

    #[test]
    fn restarts_by_itself_when_the_original_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "auto-restart") {
            let inputs: Value = case.argument(0);
            case.assert_returns(&should_auto_restart(AutoRestartInputs {
                phase: serde_json::from_value(inputs["phase"].clone()).unwrap(),
                auto_update_enabled: inputs["autoUpdateEnabled"] == true,
                password_required: inputs["passwordRequired"] == true,
                system_idle_seconds: inputs["systemIdleSeconds"].as_f64().unwrap(),
                working_agents: usize::try_from(inputs["workingAgents"].as_u64().unwrap()).unwrap(),
            }));
        }
    }

    /// Each session with its activity and its draft.
    struct Sessions(BTreeMap<&'static str, (Option<ActivityState>, &'static str)>);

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

        fn pending_draft(&self, id: &str) -> Option<String> {
            Some(self.0[id].1.to_owned())
        }

        fn activity(&self, id: &str) -> Option<ActivityState> {
            self.0[id].0
        }
    }

    impl WorkingAgentReader for Sessions {
        fn local_running_session_ids(&self) -> Vec<String> {
            self.0.keys().map(|id| (*id).to_owned()).collect()
        }
    }

    #[test]
    fn counts_what_a_restart_would_cut_off() {
        let sessions = Sessions(BTreeMap::from([
            ("works", (Some(ActivityState::Thinking), "")),
            ("waits", (Some(ActivityState::Idle), "")),
            ("has a draft", (Some(ActivityState::Idle), "half a thought")),
            ("never reported", (None, "")),
        ]));
        assert_eq!(count_working_local_agents(&sessions, 0), 2);
        assert_eq!(count_working_local_agents(&sessions, 3), 5);
    }

    #[test]
    fn follows_the_events_that_change_the_count() {
        let id = || "session".to_owned();
        let exit = ManagerEvent::Exit {
            session_id: id(),
            exit_code: 0,
            intentional: false,
        };
        assert!(changes_agent_activity(&exit));
        assert!(!changes_agent_activity(&ManagerEvent::OutputSeen {
            session_id: id()
        }));
        assert!(!changes_agent_activity(&ManagerEvent::QueueChanged));
    }

    #[test]
    fn a_count_that_waits_for_its_turn_ends_with_its_waiter() {
        let timers = Rc::new(Timers::new(ManualClock::at(0)));
        let agents = Rc::new(Agents::default());
        agents.working.set(1);
        let tasks = Rc::new(QueuedTasks::default());
        let waiter = RestartWaiter::new(timers, tasks.clone(), agents.clone(), agents.clone());
        waiter.start();
        tasks.run();
        agents.counted.set(0);
        let listener = agents.listener.borrow().clone().unwrap();
        listener();
        drop(waiter);
        tasks.run();
        assert_eq!(agents.counted.get(), 0);
    }
}
