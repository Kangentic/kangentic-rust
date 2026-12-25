//! Tells the phone link and the notifications that a board changed.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use kangentic_app_services::task_write_announce::{BoardEvents, TaskBoardChange};
use kangentic_automations::app::Failure;

pub use kangentic_analytics_push::mobile_bridge::push::notifier::BoardChanged;

type Listener = Rc<dyn Fn(&BoardChanged)>;

#[derive(Default)]
struct Listeners {
    so_far: u64,
    /// In the order they came.
    listening: Vec<(u64, Listener)>,
}

/// One for the whole app.
#[derive(Default)]
pub struct BoardEventBus {
    listeners: Rc<RefCell<Listeners>>,
}

/// Dropping it ends the listening.
#[must_use = "the listener is removed when this is dropped"]
pub struct BoardSubscription {
    listeners: Weak<RefCell<Listeners>>,
    number: u64,
}

impl Drop for BoardSubscription {
    fn drop(&mut self) {
        let Some(listeners) = self.listeners.upgrade() else {
            return;
        };
        let mut listeners = listeners.borrow_mut();
        let at = listeners
            .listening
            .iter()
            .position(|(number, _)| *number == self.number);
        let removed = at.map(|at| listeners.listening.remove(at));
        drop(listeners);
        // It can hold anything, so it goes once nothing is borrowed.
        drop(removed);
    }
}

impl BoardEventBus {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `emitBoardChanged`. A listener that is removed while this runs still hears this change.
    pub fn emit(&self, event: &BoardChanged) {
        let listening: Vec<Listener> = self
            .listeners
            .borrow()
            .listening
            .iter()
            .map(|(_, listener)| Rc::clone(listener))
            .collect();
        for listener in listening {
            listener(event);
        }
    }

    /// `onBoardChanged`
    pub fn subscribe(&self, listener: impl Fn(&BoardChanged) + 'static) -> BoardSubscription {
        let mut listeners = self.listeners.borrow_mut();
        listeners.so_far += 1;
        let number = listeners.so_far;
        listeners.listening.push((number, Rc::new(listener)));
        BoardSubscription {
            listeners: Rc::downgrade(&self.listeners),
            number,
        }
    }
}

impl BoardEvents for BoardEventBus {
    fn board_changed(&self, project_id: &str, change: &TaskBoardChange) -> Result<(), Failure> {
        self.emit(&BoardChanged {
            project_id: project_id.to_owned(),
            change: change.change,
            ids: change.ids.clone(),
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use kangentic_mobile_protocol::events::event::BoardChange;

    use super::*;

    fn event(change: BoardChange) -> BoardChanged {
        BoardChanged {
            project_id: "project-1".to_owned(),
            change,
            ids: vec!["task-1".to_owned()],
        }
    }

    #[test]
    fn a_listener_hears_every_change_until_it_is_dropped() {
        let bus = BoardEventBus::new();
        let heard = Rc::new(RefCell::new(Vec::new()));
        let writer = Rc::clone(&heard);
        let subscription = bus.subscribe(move |event| writer.borrow_mut().push(event.clone()));
        bus.emit(&event(BoardChange::TaskCreated));
        let change = TaskBoardChange {
            change: BoardChange::TaskDeleted,
            ids: vec!["task-1".to_owned()],
        };
        bus.board_changed("project-1", &change).unwrap();
        drop(subscription);
        bus.emit(&event(BoardChange::TaskUpdated));
        assert_eq!(
            *heard.borrow(),
            [event(BoardChange::TaskCreated), event(BoardChange::TaskDeleted)]
        );
    }

    #[test]
    fn a_listener_may_end_another_one() {
        let bus = BoardEventBus::new();
        let second: Rc<RefCell<Option<BoardSubscription>>> = Rc::default();
        let heard = Rc::new(RefCell::new(0));
        let ends = Rc::clone(&second);
        let _first = bus.subscribe(move |_| drop(ends.borrow_mut().take()));
        let counter = Rc::clone(&heard);
        *second.borrow_mut() = Some(bus.subscribe(move |_| *counter.borrow_mut() += 1));
        bus.emit(&event(BoardChange::TaskUpdated));
        bus.emit(&event(BoardChange::TaskUpdated));
        // Node calls the listeners there were when the event was sent.
        assert_eq!(*heard.borrow(), 1);
    }
}
