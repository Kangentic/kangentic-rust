//! A core that is not there: answers a test or an example page gives.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use kangentic_core_link::{Failure, Request, Topic};
use serde_json::Value;

use super::{Answer, CoreLink, Following, RawUpdate};

type Answers = HashMap<&'static str, Box<dyn FnMut(Value) -> Result<Value, Failure>>>;
type Hear = Rc<RefCell<Box<dyn FnMut(RawUpdate)>>>;

#[derive(Default)]
struct State {
    answers: Answers,
    asked: Vec<(&'static str, Value)>,
    topics: HashMap<&'static str, (u64, Value)>,
    followers: Vec<(u64, &'static str, Hear)>,
    last_follower: u64,
}

/// Answers what it was told to, and remembers what it was asked.
#[derive(Clone, Default)]
pub struct FakeCore(Rc<RefCell<State>>);

impl FakeCore {
    /// Answers every request of this kind.
    pub fn answer<R: Request>(&self, mut answer: impl FnMut(R) -> Result<R::Answer, Failure> + 'static) {
        let answer = move |params: Value| {
            let request = serde_json::from_value(params).map_err(|error| super::unreadable(&error))?;
            serde_json::to_value(answer(request)?).map_err(|error| super::unreadable(&error))
        };
        self.0.borrow_mut().answers.insert(R::NAME, Box::new(answer));
    }

    /// The name and the parameters of every request so far.
    #[must_use]
    pub fn asked(&self) -> Vec<(&'static str, Value)> {
        self.0.borrow().asked.clone()
    }

    /// Sets a state. Its followers hear it whole.
    ///
    /// # Errors
    /// When the state cannot be written as JSON.
    pub fn publish<T: Topic>(&self, state: &T::State) -> Result<(), serde_json::Error> {
        let state = serde_json::to_value(state)?;
        let revision = {
            let mut fake = self.0.borrow_mut();
            let entry = fake.topics.entry(T::NAME).or_default();
            *entry = (entry.0 + 1, state.clone());
            entry.0
        };
        self.tell(T::NAME, &RawUpdate::Whole { revision, state });
        Ok(())
    }

    /// Sends one change to the followers. The state a later follower hears stays the published one.
    ///
    /// # Errors
    /// When the change cannot be written as JSON.
    pub fn change<T: Topic>(&self, change: &T::Change) -> Result<(), serde_json::Error> {
        let change = serde_json::to_value(change)?;
        let revision = {
            let mut fake = self.0.borrow_mut();
            let entry = fake.topics.entry(T::NAME).or_default();
            entry.0 += 1;
            entry.0
        };
        self.tell(T::NAME, &RawUpdate::Change { revision, change });
        Ok(())
    }

    fn tell(&self, topic: &str, update: &RawUpdate) {
        // Copied first: a follower may follow or stop while it hears this.
        let followers: Vec<Hear> = self
            .0
            .borrow()
            .followers
            .iter()
            .filter(|(_, followed, _)| *followed == topic)
            .map(|(_, _, hear)| hear.clone())
            .collect();
        for hear in followers {
            hear.borrow_mut()(update.clone());
        }
    }
}

impl CoreLink for FakeCore {
    fn request(&self, name: &'static str, params: Value) -> Answer {
        self.0.borrow_mut().asked.push((name, params.clone()));
        // Taken out while it runs, so it may ask or publish itself.
        let found = self.0.borrow_mut().answers.remove(name);
        let answer = match found {
            Some(mut answer) => {
                let given = answer(params);
                self.0.borrow_mut().answers.entry(name).or_insert(answer);
                given
            }
            None => Err(Failure::new(
                "NoAnswer",
                format!("The fake core has no answer for {name}"),
            )),
        };
        Box::pin(std::future::ready(answer))
    }

    fn follow(&self, topic: &'static str, hear: Box<dyn FnMut(RawUpdate)>) -> Following {
        let hear: Hear = Rc::new(RefCell::new(hear));
        let (number, state) = {
            let mut fake = self.0.borrow_mut();
            fake.last_follower += 1;
            let number = fake.last_follower;
            fake.followers.push((number, topic, hear.clone()));
            (number, fake.topics.get(topic).cloned())
        };
        if let Some((revision, state)) = state {
            hear.borrow_mut()(RawUpdate::Whole { revision, state });
        }
        let fake = self.0.clone();
        Following::new(move || {
            fake.borrow_mut()
                .followers
                .retain(|(follower, ..)| *follower != number)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::future::Future;
    use std::rc::Rc;
    use std::task::{Context, Poll, Waker};

    use kangentic_core_link::Update;
    use serde::{Deserialize, Serialize};
    use serde_json::json;

    use super::*;
    use crate::link::Core;

    #[derive(Serialize, Deserialize)]
    struct Rename {
        title: String,
    }
    impl Request for Rename {
        const NAME: &'static str = "rename";
        type Answer = usize;
    }

    struct Titles;
    impl Topic for Titles {
        const NAME: &'static str = "titles";
        type State = Vec<String>;
        type Change = String;
    }

    /// The fake answers at once.
    fn now<T>(answer: impl Future<Output = T>) -> T {
        match std::pin::pin!(answer).poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("the fake core made the request wait"),
        }
    }

    #[test]
    fn answers_and_remembers_a_request() {
        let fake = FakeCore::default();
        let core = Core::new(fake.clone());
        let rename = Rename {
            title: "New".to_owned(),
        };
        assert_eq!(now(core.request(&rename)).unwrap_err().name, "NoAnswer");
        fake.answer::<Rename>(|request| Ok(request.title.len()));
        assert_eq!(now(core.request(&rename)), Ok(3));
        fake.answer::<Rename>(|_| Err(Failure::new("TypeError", "no")));
        assert_eq!(now(core.request(&rename)), Err(Failure::new("TypeError", "no")));
        assert_eq!(fake.asked()[0], ("rename", json!({ "title": "New" })));
    }

    #[test]
    fn a_follower_hears_the_state_then_the_changes_until_it_stops() {
        let fake = FakeCore::default();
        fake.publish::<Titles>(&vec!["a".to_owned()]).unwrap();
        let heard = Rc::new(RefCell::new(Vec::new()));
        let following = Core::new(fake.clone()).follow::<Titles>({
            let heard = heard.clone();
            move |update| {
                heard.borrow_mut().push(match update {
                    Update::Whole { revision, state } => format!("{revision} {state:?}"),
                    Update::Change { revision, change } => format!("{revision} +{change}"),
                });
            }
        });
        fake.change::<Titles>(&"b".to_owned()).unwrap();
        drop(following);
        fake.change::<Titles>(&"c".to_owned()).unwrap();
        assert_eq!(*heard.borrow(), [r#"1 ["a"]"#, "2 +b"]);
    }
}
