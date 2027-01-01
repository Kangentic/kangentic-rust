//! What a phone's board is told, through the steps of `fixtures/record/feeds.ts`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_activity_tracking::Timers;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_automations::app::Failure;
use kangentic_pty_sessions::events::{Events, ManagerEvent};
use kangentic_shared_types::{QueueSnapshot, Session};
use kangentic_transition_engine::spawn::spawn_progress::SpawnProgress;
use serde::Deserialize;
use serde_json::{Value, json};

use super::world::World;
use crate::board_event_bus::BoardEventBus;
use crate::queue_place_feed::QueuePlaceFeed;
use crate::session_lifecycle_feed::SessionLifecycleFeed;
use crate::spawn_progress_feed::SpawnProgressFeed;
use crate::testing::{Log, ManualClock, cases};

fn read<T: for<'de> Deserialize<'de>>(value: &Value) -> T {
    T::deserialize(value).unwrap()
}

fn gone() -> Failure {
    Caught::named("TypeError", "the database is gone").into()
}

struct Stage {
    log: Arc<Log>,
    clock: Rc<ManualClock>,
    timers: Rc<Timers>,
    events: Events,
    held: Rc<World>,
    line: Rc<RefCell<Option<QueueSnapshot>>>,
    owners: Rc<RefCell<HashMap<String, Option<String>>>>,
    words: Rc<SpawnProgress>,
    lifecycle: Rc<SessionLifecycleFeed>,
    queue: Rc<QueuePlaceFeed>,
    progress: Rc<SpawnProgressFeed>,
    listening: HashMap<String, Box<dyn std::any::Any>>,
}

impl Stage {
    fn new() -> Self {
        let log = Arc::new(Log::default());
        let (clock, timers) = ManualClock::with_timers();
        let words = SpawnProgress::new(Rc::clone(&timers), Rc::new(|_, _| {}));
        let held = World::new(json!({}), Arc::clone(&log), Rc::clone(&words));
        let bus = Rc::new(BoardEventBus::new());
        let board_log = Arc::clone(&log);
        let told = bus.subscribe(move |event| {
            let board =
                json!({ "projectId": event.project_id, "change": event.change, "ids": event.ids });
            board_log.note(json!({ "board": board }));
        });
        let line = Rc::new(RefCell::new(Some(QueueSnapshot {
            columns: Vec::new(),
            global: Vec::new(),
        })));
        let (read_line, line_log) = (Rc::clone(&line), Arc::clone(&log));
        let queue = QueuePlaceFeed::new(
            Box::new(move || {
                line_log.note(json!({ "reads": "the line" }));
                read_line.borrow().clone().ok_or_else(gone)
            }),
            Rc::clone(&timers),
            held.clone(),
        );
        let owners: Rc<RefCell<HashMap<String, Option<String>>>> = Rc::default();
        let (owner_of, owner_log) = (Rc::clone(&owners), Arc::clone(&log));
        let progress = SpawnProgressFeed::new(
            Box::new(move |task_id| {
                owner_log.note(json!({ "asks": task_id }));
                match owner_of.borrow().get(task_id).cloned().flatten() {
                    Some(owner) if owner == "throws" => Err(gone()),
                    owner => Ok(owner),
                }
            }),
            Rc::clone(&timers),
            held.clone(),
        );
        Self {
            words,
            lifecycle: SessionLifecycleFeed::new(held.clone(), bus, Rc::clone(&timers)),
            log,
            clock,
            timers,
            events: Events::default(),
            held,
            line,
            owners,
            queue,
            progress,
            listening: HashMap::from([(
                "board".to_owned(),
                Box::new(told) as Box<dyn std::any::Any>,
            )]),
        }
    }

    fn start(&self) {
        self.lifecycle.start(&self.events);
        self.queue.start(&self.events);
        self.progress.start(&self.words);
    }

    fn dispose(&self) {
        self.lifecycle.dispose();
        self.queue.dispose();
        self.progress.dispose();
    }

    fn listen(&mut self, to: &str) {
        let log = Arc::clone(&self.log);
        let listening: Box<dyn std::any::Any> = if to == "places" {
            Box::new(self.queue.on_changed(move |changed| {
                let places =
                    json!({ "projectId": changed.project_id, "taskIds": changed.task_ids });
                log.note(json!({ "places": places }));
            }))
        } else {
            Box::new(self.progress.on_changed(move |changed| {
                let words = json!({ "projectId": changed.project_id, "taskId": changed.task_id });
                log.note(json!({ "words": words }));
            }))
        };
        self.listening.insert(to.to_owned(), listening);
    }

    fn step(&mut self, what: &str, first: &Value, second: &Value) {
        let text = || first.as_str().unwrap();
        match what {
            "wait" => {
                for _ in 0..first.as_u64().unwrap().div_ceil(100) {
                    self.log.pass(100);
                    self.clock.advance(&self.timers, 100);
                }
            }
            "start" => self.start(),
            "line" => *self.line.borrow_mut() = read(first),
            "held" => self.held.change(&json!({ "sessions": first })),
            "owners" => *self.owners.borrow_mut() = read(first),
            "queue" => {
                self.events.emit(&ManagerEvent::QueueChanged);
            }
            "exit" => {
                self.events.emit(&ManagerEvent::Exit {
                    session_id: text().to_owned(),
                    exit_code: 0,
                    intentional: false,
                });
            }
            "changed" | "removed" => {
                let session: Box<Session> = Box::new(read(first));
                let session_id = session.id.clone();
                self.events.emit(&if what == "changed" {
                    ManagerEvent::SessionChanged {
                        session_id,
                        session,
                    }
                } else {
                    ManagerEvent::SessionRemoved {
                        session_id,
                        session,
                    }
                });
            }
            "words" => self.words.callback(text())(second.as_str().unwrap()),
            "words-end" => self.words.clear(text()),
            "listen" => self.listen(text()),
            "unlisten" => drop(self.listening.remove(text())),
            "flush" => self.queue.flush(),
            "dispose" => self.dispose(),
            other => panic!("no step is called {other}"),
        }
    }
}

#[test]
fn feeds() {
    for case in cases("feeds") {
        let mut stage = Stage::new();
        stage.start();
        for step in case.argument::<Vec<Vec<Value>>>(0) {
            let value = |at: usize| step.get(at).unwrap_or(&Value::Null);
            stage.step(step[0].as_str().unwrap(), value(1), value(2));
        }
        stage.dispose();
        case.assert_returns(&stage.log.entries());
    }
}

/// The window after a change is a timer. It goes with the feed.
#[test]
fn a_feed_that_is_closed_while_it_tells_or_dropped_tells_nothing_later() {
    for closed in [true, false] {
        let (_, words_timers) = ManualClock::with_timers();
        let words = SpawnProgress::new(words_timers, Rc::new(|_, _| {}));
        let held = World::new(json!({}), Arc::default(), Rc::clone(&words));
        let (clock, timers) = ManualClock::with_timers();
        let feed = SpawnProgressFeed::new(
            Box::new(|_| Ok(Some("p1".to_owned()))),
            Rc::clone(&timers),
            held,
        );
        feed.start(&words);
        let told = Rc::new(std::cell::Cell::new(0));
        let (count, own) = (Rc::clone(&told), Rc::downgrade(&feed));
        let _listening = feed.on_changed(move |_| {
            count.set(count.get() + 1);
            if closed {
                own.upgrade().unwrap().dispose();
            }
        });
        words.callback("a")("One");
        words.callback("a")("Two");
        if closed {
            assert_eq!(timers.next_deadline(), None);
        }
        drop(feed);
        clock.advance(&timers, 1000);
        assert_eq!(told.get(), 1, "closed: {closed}");
    }
}
