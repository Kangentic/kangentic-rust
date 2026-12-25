//! Tells a phone's board when a queued task's place in line changes.
//!
//! A task moves up when another one gets its slot, and nothing about its own session changes then. So this reads
//! the line whenever it may have moved, and tells of the tasks whose place is another one.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_activity_tracking::{TimerId, Timers};
use kangentic_analytics_push::mobile_bridge::report::{BridgeReport, BridgeReports, Failure};
use kangentic_mobile_protocol::events::payloads::BoardTaskQueuePlace;
use kangentic_pty_sessions::events::{EventKind, Events, Subscription};
use kangentic_shared_domain::sessions::queue_places_by_task_id;
use kangentic_shared_types::QueueSnapshot;

use crate::handlers::wire_mappers::queue_place_wire;
use crate::listeners::{Listeners, Listening};

/// As long as the desktop's own list of the queue waits.
const QUEUE_PLACE_COALESCE: Duration = Duration::from_millis(100);
const QUEUE_EVENTS: [EventKind; 3] = [
    EventKind::QueueChanged,
    EventKind::SessionChanged,
    EventKind::SessionRemoved,
];

/// The queued tasks of one project whose place changed, or that left the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuePlacesChanged {
    pub project_id: String,
    pub task_ids: Vec<String>,
}

#[derive(PartialEq)]
struct AnnouncedPlace {
    project_id: String,
    place: BoardTaskQueuePlace,
}

type Places = IndexMap<String, AnnouncedPlace>;

/// The place of every queued task that is on a board. A Command Terminal has no title, and is on none.
///
/// The limit of all agents is left out. No event tells of a change to it, and a phone reads it with its next
/// board.
fn places_of(snapshot: &QueueSnapshot) -> Places {
    queue_places_by_task_id(snapshot)
        .into_iter()
        .filter(|(_, (queued, _))| queued.title.is_some())
        .map(|(task_id, (queued, place))| {
            let place = AnnouncedPlace {
                project_id: queued.project_id.clone(),
                place: queue_place_wire(&place, None),
            };
            (task_id.to_owned(), place)
        })
        .collect()
}

/// The line as it stands.
pub type ReadSnapshot = Box<dyn Fn() -> Result<QueueSnapshot, Failure>>;

/// With no phone at a board it reads nothing.
pub struct QueuePlaceFeed {
    read_snapshot: ReadSnapshot,
    timers: Rc<Timers>,
    reports: Arc<dyn BridgeReports>,
    listeners: Listeners<QueuePlacesChanged>,
    announced: RefCell<Places>,
    timer: Cell<Option<TimerId>>,
    subscriptions: RefCell<Vec<Subscription>>,
    disposed: Cell<bool>,
    this: Weak<Self>,
}

impl QueuePlaceFeed {
    #[must_use]
    pub fn new(read_snapshot: ReadSnapshot, timers: Rc<Timers>, reports: Arc<dyn BridgeReports>) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            read_snapshot,
            timers,
            reports,
            listeners: Listeners::default(),
            announced: RefCell::default(),
            timer: Cell::default(),
            subscriptions: RefCell::default(),
            disposed: Cell::new(false),
            this: Weak::clone(this),
        })
    }

    pub fn start(&self, events: &Events) {
        if self.disposed.get() || !self.subscriptions.borrow().is_empty() {
            return;
        }
        let subscriptions = QUEUE_EVENTS.map(|kind| {
            let this = Weak::clone(&self.this);
            events.on(kind, move |_| {
                if let Some(this) = this.upgrade() {
                    this.schedule();
                }
            })
        });
        self.subscriptions.borrow_mut().extend(subscriptions);
    }

    pub fn on_changed(
        &self,
        listener: impl Fn(&QueuePlacesChanged) + 'static,
    ) -> Listening<QueuePlacesChanged> {
        self.listeners.add(listener)
    }

    fn schedule(&self) {
        if self.disposed.get() || self.timer.get().is_some() {
            return;
        }
        if self.listeners.is_empty() {
            // Nobody was told, so whoever listens next hears of every queued task once.
            self.announced.take();
            return;
        }
        let this = Weak::clone(&self.this);
        let timer = self.timers.after(QUEUE_PLACE_COALESCE, move || {
            if let Some(this) = this.upgrade() {
                this.timer.take();
                this.flush();
            }
        });
        self.timer.set(Some(timer));
    }

    /// Reads the line now, and tells of every task whose place changed since the last time.
    pub fn flush(&self) {
        if self.disposed.get() {
            return;
        }
        if self.listeners.is_empty() {
            self.announced.take();
            return;
        }
        let current = match (self.read_snapshot)() {
            Ok(snapshot) => places_of(&snapshot),
            Err(failure) => {
                tracing::warn!(
                    error = failure.message,
                    "[mobile-bridge] could not read the queue for the board feed"
                );
                self.reports.report(BridgeReport::at("queue_feed", failure));
                return;
            }
        };
        let mut changed: IndexMap<String, Vec<String>> = IndexMap::new();
        {
            let announced = self.announced.borrow();
            // A task keeps its project, so only the place can be another one.
            let moved = current.iter().filter(|(task_id, place)| {
                announced.get(*task_id).map(|before| &before.place) != Some(&place.place)
            });
            let gone = announced
                .iter()
                .filter(|(task_id, _)| !current.contains_key(*task_id));
            for (task_id, place) in moved.chain(gone) {
                changed
                    .entry(place.project_id.clone())
                    .or_default()
                    .push(task_id.clone());
            }
        }
        self.announced.replace(current);
        for (project_id, task_ids) in changed {
            self.listeners.tell(&QueuePlacesChanged { project_id, task_ids });
        }
    }

    pub fn dispose(&self) {
        self.disposed.set(true);
        self.subscriptions.take();
        if let Some(timer) = self.timer.take() {
            self.timers.clear(timer);
        }
        self.listeners.clear();
    }
}
