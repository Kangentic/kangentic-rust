//! A core that is not there: answers a test or an example page gives.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use kangentic_core_link::{Failure, JoinFrom, Request, TerminalId, Topic};
use serde_json::Value;

use super::{Answer, CoreLink, Following, Joined, RawUpdate, TerminalEnds, TerminalUpdate};

type Answers = HashMap<&'static str, Box<dyn FnMut(Value) -> Result<Value, Failure>>>;
type Hear = Rc<RefCell<Box<dyn FnMut(RawUpdate)>>>;
type HearTerminal = Rc<RefCell<Box<dyn FnMut(TerminalUpdate)>>>;

#[derive(Default)]
struct State {
    answers: Answers,
    asked: Vec<(&'static str, Value)>,
    topics: HashMap<&'static str, Told>,
    followers: Vec<(u64, &'static str, Hear)>,
    last_follower: u64,
    /// Updates on their way, each with the number of the follower it is for.
    waiting: VecDeque<(u64, RawUpdate)>,
    is_telling: bool,
    /// The terminals a page has joined, and what it typed into each.
    joined: Vec<(u64, TerminalId, HearTerminal)>,
    typed: Vec<(TerminalId, String)>,
}

/// What a state's followers were told: the last whole state, and the changes since.
#[derive(Default)]
struct Told {
    revision: u64,
    updates: Vec<RawUpdate>,
}

/// Answers what it was told to, and remembers what it was asked.
#[derive(Clone, Default)]
pub struct FakeCore(Rc<RefCell<State>>);

impl FakeCore {
    /// Answers every request of this kind.
    pub fn answer<R: Request>(
        &self,
        mut answer: impl FnMut(R) -> Result<R::Answer, Failure> + 'static,
    ) {
        let answer = move |params: Value| {
            let request =
                serde_json::from_value(params).map_err(|error| super::unreadable(&error))?;
            serde_json::to_value(answer(request)?).map_err(|error| super::unreadable(&error))
        };
        self.0
            .borrow_mut()
            .answers
            .insert(R::NAME, Box::new(answer));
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
        self.tell(T::NAME, |told| {
            told.updates.clear();
            let revision = told.revision;
            RawUpdate::Whole { revision, state }
        });
        Ok(())
    }

    /// Sends one change to the followers. A later follower hears the published state and then this.
    ///
    /// # Errors
    /// When the change cannot be written as JSON.
    pub fn change<T: Topic>(&self, change: &T::Change) -> Result<(), serde_json::Error> {
        let change = serde_json::to_value(change)?;
        self.tell(T::NAME, |told| {
            let revision = told.revision;
            RawUpdate::Change { revision, change }
        });
        Ok(())
    }

    /// Sends one update to everything that has joined this terminal.
    pub fn tell_terminal(&self, terminal: TerminalId, update: &TerminalUpdate) {
        let hearing: Vec<HearTerminal> = {
            let joined = &self.0.borrow().joined;
            let of_it = joined.iter().filter(|(_, joined, _)| *joined == terminal);
            of_it.map(|(_, _, hear)| hear.clone()).collect()
        };
        for hear in hearing {
            hear.borrow_mut()(update.clone());
        }
    }

    /// Everything a page has typed so far, and into which terminal.
    #[must_use]
    pub fn typed(&self) -> Vec<(TerminalId, String)> {
        self.0.borrow().typed.clone()
    }

    fn tell(&self, topic: &'static str, update: impl FnOnce(&mut Told) -> RawUpdate) {
        {
            let mut fake = self.0.borrow_mut();
            let State {
                topics,
                followers,
                waiting,
                ..
            } = &mut *fake;
            let told = topics.entry(topic).or_default();
            told.revision += 1;
            let update = update(told);
            told.updates.push(update.clone());
            let hearing = followers
                .iter()
                .filter(|(_, followed, _)| *followed == topic);
            waiting.extend(hearing.map(|(number, ..)| (*number, update.clone())));
        }
        self.deliver();
    }

    /// A follower may follow, stop, publish or change a state while it hears an update. What it publishes
    /// waits until the updates before it are heard, as it does in the window.
    fn deliver(&self) {
        if std::mem::replace(&mut self.0.borrow_mut().is_telling, true) {
            return;
        }
        loop {
            let next = self.0.borrow_mut().waiting.pop_front();
            let Some((number, update)) = next else {
                break;
            };
            let fake = self.0.borrow();
            let follower = fake
                .followers
                .iter()
                .find(|(follower, ..)| *follower == number);
            let hear = follower.map(|(_, _, hear)| hear.clone());
            drop(fake);
            if let Some(hear) = hear {
                hear.borrow_mut()(update);
            }
        }
        self.0.borrow_mut().is_telling = false;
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
        let number = {
            let mut fake = self.0.borrow_mut();
            fake.last_follower += 1;
            let number = fake.last_follower;
            fake.followers.push((number, topic, hear));
            let told = fake.topics.get(topic).map(|told| told.updates.clone());
            let updates = told.unwrap_or_default().into_iter();
            fake.waiting.extend(updates.map(|update| (number, update)));
            number
        };
        self.deliver();
        let fake = self.0.clone();
        Following::new(move || {
            let stopped = {
                let followers = &mut fake.borrow_mut().followers;
                let place = followers
                    .iter()
                    .position(|(follower, ..)| *follower == number);
                place.map(|place| followers.remove(place))
            };
            // What it holds may stop following too, so the fake is not in use while it is dropped.
            drop(stopped);
        })
    }

    /// Says nothing by itself. A test or an example page calls [`FakeCore::tell_terminal`].
    fn join(
        &self,
        terminal: TerminalId,
        _: JoinFrom,
        hear: Box<dyn FnMut(TerminalUpdate)>,
    ) -> Joined {
        let mut fake = self.0.borrow_mut();
        fake.last_follower += 1;
        let number = fake.last_follower;
        fake.joined
            .push((number, terminal, Rc::new(RefCell::new(hear))));
        Joined::new(FakeEnds {
            fake: self.0.clone(),
            number,
            terminal,
        })
    }
}

struct FakeEnds {
    fake: Rc<RefCell<State>>,
    number: u64,
    terminal: TerminalId,
}

impl TerminalEnds for FakeEnds {
    fn drawn(&self) {}

    fn type_text(&self, text: &str) {
        let typed = (self.terminal, text.to_owned());
        self.fake.borrow_mut().typed.push(typed);
    }

    fn leave(&self) {
        let left = {
            let joined = &mut self.fake.borrow_mut().joined;
            let place = joined
                .iter()
                .position(|(number, ..)| *number == self.number);
            place.map(|place| joined.remove(place))
        };
        drop(left);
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
        assert_eq!(
            now(core.request(&rename)),
            Err(Failure::new("TypeError", "no"))
        );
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

    #[test]
    fn a_terminal_is_heard_and_typed_into_until_it_is_left() {
        let fake = FakeCore::default();
        let terminal: TerminalId = serde_json::from_str("7").unwrap();
        let heard = Rc::new(RefCell::new(Vec::new()));
        let joined = Core::new(fake.clone()).join(terminal, JoinFrom::Oldest, {
            let heard = heard.clone();
            move |update| heard.borrow_mut().push(update)
        });
        let output = TerminalUpdate::Output("a".to_owned());
        fake.tell_terminal(terminal, &output);
        joined.type_text("b");
        drop(joined);
        fake.tell_terminal(terminal, &TerminalUpdate::Ended);
        assert_eq!(*heard.borrow(), [output]);
        assert_eq!(fake.typed(), [(terminal, "b".to_owned())]);
    }

    fn revision(update: &Update<Titles>) -> u64 {
        match update {
            Update::Whole { revision, .. } | Update::Change { revision, .. } => *revision,
        }
    }

    #[test]
    fn a_late_follower_hears_the_state_and_the_changes_since() {
        let fake = FakeCore::default();
        fake.publish::<Titles>(&vec!["a".to_owned()]).unwrap();
        fake.publish::<Titles>(&vec!["b".to_owned()]).unwrap();
        fake.change::<Titles>(&"c".to_owned()).unwrap();
        let heard = Rc::new(RefCell::new(Vec::new()));
        let _following = Core::new(fake).follow::<Titles>({
            let heard = heard.clone();
            move |update| heard.borrow_mut().push(revision(&update))
        });
        assert_eq!(*heard.borrow(), [2, 3]);
    }

    #[test]
    fn a_follower_may_change_the_state_and_stop_another_while_it_hears() {
        let fake = FakeCore::default();
        let core = Core::new(fake.clone());
        let heard = Rc::new(RefCell::new(Vec::new()));
        let other = core.follow::<Titles>({
            let heard = heard.clone();
            move |update| heard.borrow_mut().push(("other", revision(&update)))
        });
        // It holds the other one, and lets it go with itself.
        let following = core.follow::<Titles>({
            let (fake, heard) = (fake.clone(), heard.clone());
            move |update| {
                let _ = &other;
                heard.borrow_mut().push(("first", revision(&update)));
                if revision(&update) == 1 {
                    fake.change::<Titles>(&"b".to_owned()).unwrap();
                }
            }
        });
        fake.publish::<Titles>(&Vec::new()).unwrap();
        drop(following);
        fake.change::<Titles>(&"c".to_owned()).unwrap();
        assert_eq!(
            *heard.borrow(),
            [("other", 1), ("first", 1), ("other", 2), ("first", 2)]
        );
    }
}
