use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use crate::{PaneError, ReplyTo};

/// The commands a pane has not answered yet. A page that crashes or a pane that closes never answers
/// them, so whoever sees that happen calls [`Waiting::fail_all`].
#[derive(Debug, Default)]
pub(crate) struct Waiting {
    next: Cell<u64>,
    commands: RefCell<HashMap<u64, ReplyTo<String>>>,
}

impl Waiting {
    pub(crate) fn add(&self, to: ReplyTo<String>) -> u64 {
        let id = self.next.get();
        self.next.set(id + 1);
        self.commands.borrow_mut().insert(id, to);
        id
    }

    /// Answer one command. An answer that comes after [`Waiting::fail_all`] is dropped.
    pub(crate) fn answer(&self, id: u64, answer: Result<String, PaneError>) {
        // Taken out first: answering can run the caller's code, which can send the next command.
        let to = self.commands.borrow_mut().remove(&id);
        if let Some(to) = to {
            to.send(answer);
        }
    }

    pub(crate) fn fail_all(&self, error: &PaneError) {
        let commands = self.commands.take();
        for to in commands.into_values() {
            to.send(Err(error.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reply;

    #[tokio::test]
    async fn answers_each_command_and_fails_the_rest() {
        let waiting = Waiting::default();
        let (first_to, first) = reply();
        let (second_to, second) = reply();
        let first_id = waiting.add(first_to);
        let second_id = waiting.add(second_to);
        waiting.answer(second_id, Ok("{}".into()));
        waiting.fail_all(&PaneError::PageCrashed);
        waiting.answer(first_id, Ok("too late".into()));
        assert_eq!(second.await, Ok("{}".into()));
        assert_eq!(first.await, Err(PaneError::PageCrashed));

        let (third_to, third) = reply();
        let third_id = waiting.add(third_to);
        assert!(third_id > second_id, "an id is never used twice");
        waiting.answer(third_id, Ok("after a reload".into()));
        assert_eq!(third.await, Ok("after a reload".into()));
    }
}
