//! Tells the phone link and the notifications that a board changed.

use kangentic_automations::app::Failure;
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::{BoardEvents, TaskBoardChange};

pub use kangentic_mobile_bridge_relay::push::notifier::BoardChanged;

use crate::listeners::{Listeners, Listening};

/// One for the whole app.
#[derive(Default)]
pub struct BoardEventBus {
    listeners: Listeners<BoardChanged>,
}

/// Dropping it ends the listening.
pub type BoardSubscription = Listening<BoardChanged>;

impl BoardEventBus {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `emitBoardChanged`. A listener that is removed while this runs still hears this change.
    pub fn emit(&self, event: &BoardChanged) {
        self.listeners.tell(event);
    }

    /// `onBoardChanged`
    pub fn subscribe(&self, listener: impl Fn(&BoardChanged) + 'static) -> BoardSubscription {
        self.listeners.add(listener)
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
    use std::cell::RefCell;
    use std::rc::Rc;

    use kangentic_protocol::events::event::BoardChange;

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
            [
                event(BoardChange::TaskCreated),
                event(BoardChange::TaskDeleted)
            ]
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
